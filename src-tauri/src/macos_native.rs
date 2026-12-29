// macOS 原生桥接：应用束路径探测、访达定位、剪贴板文件 URL 读写、Dock 图标策略与全屏 Space 浮窗配置。
// macOS native bridge: app bundle lookup, Finder reveal, pasteboard file URL I/O, Dock visibility policy, and fullscreen Space popup configuration.

#![allow(unexpected_cfgs)]
// 旧版 objc 消息宏内部仍会声明 cargo-clippy cfg；新版 Rust 会把它报告为依赖宏噪声，因此在本模块内收敛该告警，避免正式构建输出被无关警告污染。
// Legacy objc messaging macros still declare the cargo-clippy cfg; newer Rust reports it as dependency-macro noise, so this module contains the allowance to keep release builds free of unrelated warnings.

#[cfg(target_os = "macos")]
#[allow(unused_imports)]
use objc::{msg_send, sel, sel_impl};
#[cfg(target_os = "macos")]
use objc::{rc::autoreleasepool, runtime::{Class, Object, BOOL, YES}};
#[cfg(target_os = "macos")]
use std::{collections::HashSet, ffi::{CStr, CString}, os::raw::c_char, path::Path};
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(target_os = "macos")]
use tauri::{AppHandle, Manager, WebviewWindow};


#[cfg(target_os = "macos")]
pub(crate) fn current_app_bundle() -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
    let directory = executable.parent()?;
    let bundle = directory.parent()?.parent()?;
    (directory.ends_with("Contents/MacOS") && bundle.extension()? == "app")
        .then(|| bundle.to_path_buf())
}

#[cfg(target_os = "macos")]
pub(crate) fn reveal_current_app() -> Result<(), String> {
    let path = match current_app_bundle() {
        Some(bundle) => bundle,
        None => std::env::current_exe().map_err(|error| error.to_string())?,
    };
    autoreleasepool(|| unsafe {
        let workspace_class = Class::get("NSWorkspace").ok_or("NSWorkspace is unavailable")?;
        let workspace: *mut Object = msg_send![workspace_class, sharedWorkspace];
        if workspace.is_null() {
            return Err("Cannot open the macOS workspace".into());
        }
        let url_class = Class::get("NSURL").ok_or("NSURL is unavailable")?;
        let array_class = Class::get("NSArray").ok_or("NSArray is unavailable")?;
        let ns_path = ns_string(path.to_str().ok_or("Application path is not valid UTF-8")?)?;
        let url: *mut Object = msg_send![url_class, fileURLWithPath: ns_path];
        if url.is_null() {
            return Err("Cannot create the application file URL".into());
        }
        let urls: *mut Object = msg_send![array_class, arrayWithObject: url];
        if urls.is_null() {
            return Err("Cannot create the application URL list".into());
        }
        let _: () = msg_send![workspace, activateFileViewerSelectingURLs: urls];
        Ok(())
    })
}

#[cfg(target_os = "macos")]
pub fn read_file_paths_from_pasteboard() -> Result<Vec<String>, String> {
    // macOS Finder 复制文件时优先暴露 pasteboard item 的 file-url，读取它可以得到真实文件对象而不是退化文本。
    // macOS Finder exposes file-url pasteboard items for file copies; reading them preserves real file objects instead of falling back to text.
    autoreleasepool(|| unsafe {
        let pasteboard = general_pasteboard()?;
        let mut paths = read_file_url_items_from_pasteboard(pasteboard);
        if paths.is_empty() {
            // 旧应用可能只提供 NSFilenamesPboardType；保留该兜底可以兼容非 Finder 来源的多文件复制。
            // Older apps may only expose NSFilenamesPboardType, so this fallback keeps multi-file copies from non-Finder sources compatible.
            paths = read_legacy_filenames_from_pasteboard(pasteboard);
        }
        Ok(paths)
    })
}

#[cfg(target_os = "macos")]
pub fn write_file_paths_to_pasteboard(paths: &[String]) -> Result<(), String> {
    // 写回剪贴板时使用 NSURL 数组，是为了让 Finder、访达和桌面应用执行真实文件粘贴而不是粘贴路径字符串。
    // Writing an NSURL array back to the pasteboard makes Finder and desktop apps paste real files instead of path strings.
    let valid_paths: Vec<String> = paths
        .iter()
        .filter(|path| Path::new(path.as_str()).exists())
        .cloned()
        .collect();
    if valid_paths.is_empty() {
        return Err("No valid files to copy".into());
    }

    autoreleasepool(|| unsafe {
        let pasteboard = general_pasteboard()?;
        let Some(array_class) = Class::get("NSMutableArray") else {
            return Err("NSMutableArray is unavailable".into());
        };
        let Some(url_class) = Class::get("NSURL") else {
            return Err("NSURL is unavailable".into());
        };
        let urls: *mut Object = msg_send![array_class, arrayWithCapacity: valid_paths.len()];
        if urls.is_null() {
            return Err("Cannot create macOS file clipboard payload".into());
        }

        let mut written_count = 0usize;
        for path in valid_paths {
            let ns_path = ns_string(&path)?;
            let url: *mut Object = msg_send![url_class, fileURLWithPath: ns_path];
            if !url.is_null() {
                let _: () = msg_send![urls, addObject: url];
                written_count += 1;
            }
        }
        if written_count == 0 {
            return Err("Cannot create macOS file URLs".into());
        }

        let _: isize = msg_send![pasteboard, clearContents];
        let ok: BOOL = msg_send![pasteboard, writeObjects: urls];
        if ok == YES {
            Ok(())
        } else {
            Err("Cannot place files on macOS clipboard".into())
        }
    })
}

#[cfg(target_os = "macos")]
pub fn pasteboard_change_count() -> Option<isize> {
    // 轮询时读取 changeCount，是为了区分“用户再次复制同一内容”和“同一次复制的多种剪贴板表示”，避免 macOS 文件复制在文本与文件弹窗间循环刷新。
    // Reading changeCount during polling distinguishes a repeated copy of the same content from multiple representations of one pasteboard change, preventing macOS file copies from cycling between text and file popups.
    autoreleasepool(|| unsafe {
        let pasteboard = general_pasteboard().ok()?;
        let change_count: isize = msg_send![pasteboard, changeCount];
        Some(change_count)
    })
}

#[cfg(target_os = "macos")]
unsafe fn general_pasteboard() -> Result<*mut Object, String> {
    let Some(pasteboard_class) = Class::get("NSPasteboard") else {
        return Err("NSPasteboard is unavailable".into());
    };
    let pasteboard: *mut Object = msg_send![pasteboard_class, generalPasteboard];
    if pasteboard.is_null() {
        Err("Cannot open macOS pasteboard".into())
    } else {
        Ok(pasteboard)
    }
}

#[cfg(target_os = "macos")]
unsafe fn read_file_url_items_from_pasteboard(pasteboard: *mut Object) -> Vec<String> {
    let items: *mut Object = msg_send![pasteboard, pasteboardItems];
    if items.is_null() {
        return Vec::new();
    }
    let count: usize = msg_send![items, count];
    let file_url_types = ["public.file-url", "com.apple.pasteboard.promised-file-url"];
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..count {
        let item: *mut Object = msg_send![items, objectAtIndex: index];
        if item.is_null() {
            continue;
        }
        for type_name in file_url_types {
            let Ok(ns_type) = ns_string(type_name) else {
                continue;
            };
            let value: *mut Object = msg_send![item, stringForType: ns_type];
            if let Some(text) = ns_string_to_string(value) {
                push_normalized_pasteboard_path(&mut paths, &mut seen, &text);
            }
        }
    }
    paths
}

#[cfg(target_os = "macos")]
unsafe fn read_legacy_filenames_from_pasteboard(pasteboard: *mut Object) -> Vec<String> {
    let Ok(ns_type) = ns_string("NSFilenamesPboardType") else {
        return Vec::new();
    };
    let list: *mut Object = msg_send![pasteboard, propertyListForType: ns_type];
    if list.is_null() {
        return Vec::new();
    }
    let (Some(array_class), Some(string_class)) = (Class::get("NSArray"), Class::get("NSString")) else {
        return Vec::new();
    };
    let is_array: BOOL = msg_send![list, isKindOfClass: array_class];
    if is_array != YES {
        return Vec::new();
    }
    let count: usize = msg_send![list, count];
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..count {
        let value: *mut Object = msg_send![list, objectAtIndex: index];
        let is_string: BOOL = msg_send![value, isKindOfClass: string_class];
        if is_string != YES {
            continue;
        }
        if let Some(text) = ns_string_to_string(value) {
            push_normalized_pasteboard_path(&mut paths, &mut seen, &text);
        }
    }
    paths
}

// SAFETY: 以下 ObjC 辅助函数返回 autoreleased 对象，调用链必须位于 autoreleasepool 内以避免无 RunLoop 线程泄漏内存。
// SAFETY: These ObjC helpers return autoreleased objects; callers must run inside an autoreleasepool to prevent leaks on threads without an NSRunLoop.
#[cfg(target_os = "macos")]
unsafe fn ns_string(value: &str) -> Result<*mut Object, String> {
    let c_value = CString::new(value).map_err(|_| "String contains an interior NUL byte".to_string())?;
    let Some(string_class) = Class::get("NSString") else {
        return Err("NSString is unavailable".into());
    };
    let ns_value: *mut Object = msg_send![string_class, stringWithUTF8String: c_value.as_ptr()];
    if ns_value.is_null() {
        Err("Cannot create NSString".into())
    } else {
        Ok(ns_value)
    }
}

#[cfg(target_os = "macos")]
unsafe fn ns_string_to_string(value: *mut Object) -> Option<String> {
    if value.is_null() {
        return None;
    }
    let raw: *const c_char = msg_send![value, UTF8String];
    if raw.is_null() {
        return None;
    }
    Some(CStr::from_ptr(raw).to_string_lossy().to_string())
}

#[cfg(target_os = "macos")]
fn push_normalized_pasteboard_path(paths: &mut Vec<String>, seen: &mut HashSet<String>, value: &str) {
    if let Some(path) = normalize_macos_pasteboard_path(value) {
        if seen.insert(path.clone()) {
            paths.push(path);
        }
    }
}

#[cfg(target_os = "macos")]
fn normalize_macos_pasteboard_path(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = if let Some(rest) = trimmed.strip_prefix("file:") {
        let path = if let Some(authority_path) = rest.strip_prefix("//") {
            authority_path.strip_prefix("localhost").unwrap_or(authority_path)
        } else {
            rest
        };
        if !path.starts_with('/') {
            return None;
        }
        path
    } else {
        trimmed
    };
    let decoded = percent_decode_macos_path(path);
    if Path::new(&decoded).exists() {
        Some(decoded)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn percent_decode_macos_path(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &bytes[index + 1..index + 3];
            if let (Some(high), Some(low)) = ((hex[0] as char).to_digit(16), (hex[1] as char).to_digit(16)) {
                output.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).to_string()
}

#[cfg(target_os = "macos")]
const NS_APPLICATION_ACTIVATION_POLICY_REGULAR: isize = 0;
#[cfg(target_os = "macos")]
const NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY: isize = 1;
#[cfg(target_os = "macos")]
const NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES: u64 = 1 << 0;
#[cfg(target_os = "macos")]
const NS_WINDOW_COLLECTION_TRANSIENT: u64 = 1 << 3;
#[cfg(target_os = "macos")]
const NS_WINDOW_COLLECTION_IGNORES_CYCLE: u64 = 1 << 6;
#[cfg(target_os = "macos")]
const NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY: u64 = 1 << 8;
#[cfg(target_os = "macos")]
const NS_FLOATING_WINDOW_LEVEL: isize = 3;

#[cfg(target_os = "macos")]
pub fn show_dock_icon(app: &AppHandle) {
    set_activation_policy(app, NS_APPLICATION_ACTIVATION_POLICY_REGULAR);
}

#[cfg(target_os = "macos")]
pub fn hide_dock_icon(app: &AppHandle) {
    set_activation_policy(app, NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY);
}

#[cfg(target_os = "macos")]
pub fn configure_popup_for_current_space(window: &WebviewWindow) {
    apply_popup_native_behavior(window, false);
}

#[cfg(target_os = "macos")]
pub fn show_popup(window: &WebviewWindow) {
    apply_popup_native_behavior(window, true);
}

#[cfg(target_os = "macos")]
fn set_activation_policy(app: &AppHandle, policy: isize) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let ok = unsafe { set_activation_policy_now(policy) };
        if !ok {
            if let Some(state) = app_handle.try_state::<crate::models::AppState>() {
                crate::app_log::warn(&state.paths, "macos", "setActivationPolicy returned false");
            }
        }
    });
}

#[cfg(target_os = "macos")]
unsafe fn set_activation_policy_now(policy: isize) -> bool {
    let Some(ns_application_class) = Class::get("NSApplication") else {
        return false;
    };
    // 通过运行时查找类名而不是 class! 宏，是为了避开新版 Rust 对 objc 旧宏内部 cfg 的告警，同时保留 AppKit 原生能力。
    // Looking up the class at runtime instead of using class! avoids new Rust cfg warnings from older objc macros while keeping native AppKit behavior.
    let ns_app: *mut Object = msg_send![ns_application_class, sharedApplication];
    if ns_app.is_null() {
        return false;
    }
    let ok: BOOL = msg_send![ns_app, setActivationPolicy: policy];
    ok == YES
}

#[cfg(target_os = "macos")]
fn apply_popup_native_behavior(window: &WebviewWindow, show: bool) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    let ns_view = appkit.ns_view.as_ptr() as *mut Object;
    if ns_view.is_null() {
        return;
    }
    unsafe {
        let ns_window: *mut Object = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        let behavior = NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES
            | NS_WINDOW_COLLECTION_TRANSIENT
            | NS_WINDOW_COLLECTION_IGNORES_CYCLE
            | NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY;
        // 弹窗加入所有 Space 并作为全屏辅助窗口，是为了复制发生在全屏应用中时，提示卡仍出现在用户正在看的桌面上。
        // Joining all Spaces as a fullscreen auxiliary window keeps the hint card on the desktop the user is currently viewing, including fullscreen apps.
        let _: () = msg_send![ns_window, setCollectionBehavior: behavior];
        let _: () = msg_send![ns_window, setLevel: NS_FLOATING_WINDOW_LEVEL];
        if show {
            let _: () = msg_send![ns_window, orderFrontRegardless];
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn show_dock_icon(_app: &tauri::AppHandle) {}

#[cfg(not(target_os = "macos"))]
pub fn hide_dock_icon(_app: &tauri::AppHandle) {}

#[cfg(not(target_os = "macos"))]
pub fn configure_popup_for_current_space(_window: &tauri::WebviewWindow) {}

#[cfg(not(target_os = "macos"))]
pub fn show_popup(window: &tauri::WebviewWindow) {
    let _ = window.show();
}
