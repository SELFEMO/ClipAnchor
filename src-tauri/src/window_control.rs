// 主窗口显隐状态机、轻量自启动参数检测、Dock 可见性联动与 Windows 强激活逻辑。
// Main-window show/hide state machine, Lite startup flag detection, Dock visibility policy sync, and strong Windows activation.

use crate::models::{AppState, DockVisibility};
use tauri::{AppHandle, Emitter, Manager};

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HideReason {
    Regular,
    Lite,
}

const STARTUP_LITE_ARGS: [&str; 5] = [
    "--clipanchor-startup",
    "--clipanchor-dbus-activated",
    "--startup",
    "--background",
    "--lite",
];

pub fn should_start_in_lite_mode() -> bool {
    std::env::args().any(|arg| STARTUP_LITE_ARGS.iter().any(|candidate| arg == *candidate))
}

pub fn apply_open_dock_policy(app: &AppHandle, visibility: DockVisibility) {
    match visibility {
        DockVisibility::Always | DockVisibility::WhenOpen => crate::macos_native::show_dock_icon(app),
        DockVisibility::Never => crate::macos_native::hide_dock_icon(app),
    }
}

pub fn activate_main_window(app: &AppHandle, from_shortcut: bool) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or_else(|| "Main window not found".to_string())?;
    let visibility = app.state::<AppState>().settings.lock().map_err(|error| error.to_string())?.dock_visibility;
    apply_open_dock_policy(app, visibility);
    // 先恢复窗口再请求焦点，是为了覆盖“隐藏到托盘”“最小化”和“自启动轻量模式”三种不同后台状态。
    // Restoring before focusing covers the three background states: hidden-to-tray, minimized, and startup Lite mode.
    window.show().map_err(|error| error.to_string())?;
    // 主窗口不再套用 Windows Region，是因为无边框可缩放窗口存在隐藏边框，Region 会把该边框裁成截图中的直线残边。
    // The main window no longer uses a Windows Region because borderless resizable windows have hidden borders that Region clipping turns into visible straight artifacts.
    let _ = window.unminimize();
    #[cfg(not(target_os = "macos"))]
    let _ = window.set_shadow(false);
    #[cfg(target_os = "windows")]
    native_activate_window(&window);
    let _ = window.set_focus();
    // 激活完成后广播事件，后续若需要前端刷新状态栏或动效，可以复用同一个可靠唤醒入口。
    // Emitting after activation gives the frontend a single reliable wake signal for future status refreshes or animations.
    let _ = app.emit("clipanchor-main-window-activated", from_shortcut);
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn main_window_hwnd<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<windows_sys::Win32::Foundation::HWND> {
    native_window_hwnd(app.get_webview_window("main").as_ref()?)
}

#[cfg(target_os = "windows")]
pub fn native_window_hwnd<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::HWND;

    let handle = window.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    let hwnd = win32.hwnd.get() as *mut c_void as HWND;
    if hwnd.is_null() {
        None
    } else {
        Some(hwnd)
    }
}

pub fn hide_main_window(app: &AppHandle, reason: HideReason) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        let keep_dock = matches!(reason, HideReason::Regular)
            && matches!(app.state::<AppState>().settings.lock().map_err(|error| error.to_string())?.dock_visibility, DockVisibility::Always);
        #[cfg(not(target_os = "macos"))]
        let _ = window.set_shadow(false);
        window.hide().map_err(|error| error.to_string())?;
        if keep_dock {
            crate::macos_native::show_dock_icon(app);
        } else {
            crate::macos_native::hide_dock_icon(app);
        }
        let _ = app.emit("clipanchor-main-window-hidden", ());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn native_activate_window<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, IsIconic, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOP, SWP_NOMOVE,
        SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
    };

    let Some(hwnd) = native_window_hwnd(window) else {
        return;
    };

    // Windows 对后台程序抢前台有额外限制；组合使用 ShowWindow/SetForegroundWindow 可以修复托盘菜单或快捷键只显示不置前的问题。
    // Windows restricts foreground activation for background apps; combining ShowWindow and SetForegroundWindow fixes tray or shortcut wakes that only show without surfacing.
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        BringWindowToTop(hwnd);
        SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetForegroundWindow(hwnd);
    }
}
