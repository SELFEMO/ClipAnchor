// macOS 快捷入口原生适配：AX 可编辑目标捕获、焦点恢复、剪贴板防回环标记与 CGEvent 粘贴投递。
// macOS Quick Entry native adapter: AX editable-target capture, focus restoration, clipboard loop marker, and CGEvent paste delivery.

use objc::{
    msg_send,
    rc::autoreleasepool,
    runtime::{Class, Object, BOOL, YES},
    sel, sel_impl,
};
use std::{
    cell::RefCell,
    ffi::{c_char, c_void},
    ptr::{self, NonNull},
    sync::OnceLock,
};
use tauri::WebviewWindow;

const AX_SUCCESS: i32 = 0;
const AX_FAILURE: i32 = -25200;
const AX_ATTRIBUTE_UNSUPPORTED: i32 = -25205;
const AX_NO_VALUE: i32 = -25212;
const AX_VALUE_POINT: u32 = 1;
const AX_VALUE_SIZE: u32 = 2;
const AX_VALUE_RECT: u32 = 3;
const CF_UTF8: u32 = 0x0800_0100;
const KEY_V: u16 = 0x09;
const COMMAND_MASK: u64 = 1 << 20;
const ACTIVATE_IGNORING_OTHER_APPS: usize = 1 << 1;
const RTLD_DEFAULT: *mut c_void = -2_isize as *mut c_void;
const CLIPBOARD_MARKER: &str = "com.clipanchor.desktop.quick-entry";
const TARGET_CHANGED: &str = "The original text field is no longer focused";
pub(crate) const ACCESSIBILITY_REQUIRED: &str = "Enable Accessibility for ClipAnchor to use Quick Entry";
pub(crate) const ACTIVATION_PENDING: &str = "The original application has not regained focus";

type CfRef = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CfRef) -> u8;
    static kAXTrustedCheckOptionPrompt: CfRef;
    fn AXUIElementCreateApplication(pid: i32) -> CfRef;
    fn AXUIElementCreateSystemWide() -> CfRef;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementCopyAttributeValue(element: CfRef, attribute: CfRef, value: *mut CfRef) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: CfRef,
        attribute: CfRef,
        parameter: CfRef,
        value: *mut CfRef,
    ) -> i32;
    fn AXUIElementIsAttributeSettable(element: CfRef, attribute: CfRef, settable: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(element: CfRef, attribute: CfRef, value: CfRef) -> i32;
    fn AXUIElementPerformAction(element: CfRef, action: CfRef) -> i32;
    fn AXUIElementSetMessagingTimeout(element: CfRef, seconds: f32) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: CfRef, kind: u32, output: *mut c_void) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: CfRef;
    fn CFRelease(value: CfRef);
    fn CFEqual(first: CfRef, second: CfRef) -> u8;
    fn CFGetTypeID(value: CfRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringCreateWithBytes(
        allocator: CfRef,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> CfRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreateKeyboardEvent(source: CfRef, key: u16, key_down: bool) -> CfRef;
    fn CGEventSetFlags(event: CfRef, flags: u64);
    fn CGEventPostToPid(pid: i32, event: CfRef);
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSPasteboardTypeString: *const Object;
}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        callback: extern "C" fn(*mut c_void),
    );
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn pthread_main_np() -> i32;
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Default)]
struct Size {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Default)]
struct Rect {
    origin: Point,
    size: Size,
}

// CfObject 接管 CoreFoundation +1 引用并在 Drop 时 CFRelease；NativeTarget 滞留主线程 TLS，跨线程仅传递会话编号 id。
// CfObject owns a +1 CoreFoundation reference and calls CFRelease on Drop; NativeTarget stays in main-thread TLS while only the numeric session ID crosses threads.
struct CfObject(NonNull<c_void>);

impl CfObject {
    fn from_owned(value: CfRef) -> Option<Self> {
        NonNull::new(value.cast_mut()).map(Self)
    }

    fn string(text: &str) -> Option<Self> {
        Self::from_owned(unsafe {
            CFStringCreateWithBytes(ptr::null(), text.as_ptr(), text.len() as isize, CF_UTF8, 0)
        })
    }

    fn as_ptr(&self) -> CfRef {
        self.0.as_ptr()
    }

    fn equals(&self, other: &Self) -> bool {
        unsafe { CFEqual(self.as_ptr(), other.as_ptr()) != 0 }
    }

    fn equals_string(&self, text: &str) -> bool {
        Self::string(text).is_some_and(|value| self.equals(&value))
    }

    fn attribute(&self, name: &str) -> Result<Option<Self>, i32> {
        let name = Self::string(name).ok_or(AX_FAILURE)?;
        let mut value = ptr::null();
        match unsafe { AXUIElementCopyAttributeValue(self.as_ptr(), name.as_ptr(), &mut value) } {
            AX_SUCCESS => Ok(Self::from_owned(value)),
            AX_ATTRIBUTE_UNSUPPORTED | AX_NO_VALUE => Ok(None),
            error => Err(error),
        }
    }

    fn element(&self, name: &str) -> Option<Self> {
        let element = self.attribute(name).ok()??;
        if unsafe { CFGetTypeID(element.as_ptr()) } != unsafe { AXUIElementGetTypeID() } {
            return None;
        }
        // 卡住的外部应用不应长时间阻塞 ClipAnchor 的主线程。
        // An unresponsive target must not block ClipAnchor's main thread for the default AX timeout.
        unsafe { AXUIElementSetMessagingTimeout(element.as_ptr(), 0.25) };
        Some(element)
    }

    fn is_focused_control(&self, name: &str, expected: &Self) -> bool {
        self.attribute(name)
            .ok()
            .flatten()
            .is_some_and(|current| current.equals(expected))
    }

    // SAFETY: 调用方必须保证请求的 AXValue 类型枚举与输出结构体 C 内存布局严格一致。
    // SAFETY: The caller must pair the requested AXValue kind with its matching C layout.
    unsafe fn ax_value<T: Default>(&self, kind: u32) -> Option<T> {
        if CFGetTypeID(self.as_ptr()) != AXValueGetTypeID() {
            return None;
        }
        let mut value = T::default();
        (AXValueGetValue(self.as_ptr(), kind, (&mut value as *mut T).cast()) != 0).then_some(value)
    }
}

impl Drop for CfObject {
    fn drop(&mut self) {
        unsafe { CFRelease(self.as_ptr()) };
    }
}

struct NativeTarget {
    pid: i32,
    system: CfObject,
    app: CfObject,
    window: CfObject,
    element: CfObject,
}

thread_local! {
    static NATIVE_TARGET: RefCell<(usize, Option<NativeTarget>)> = const { RefCell::new((0, None)) };
}

pub(crate) struct Target {
    // Tauri 可以跨线程持有会话编号，AX 对象的使用与释放只发生在主线程。
    // Tauri can hold a session ID across threads. AX objects are used and released on the main thread.
    id: usize,
    anchor: (f64, f64, f64, f64),
}

impl Target {
    pub(crate) fn anchor(&self) -> (f64, f64, f64, f64) {
        self.anchor
    }

    pub(crate) fn foreground_matches(&self) -> bool {
        self.with_native(|target| Ok(frontmost_pid() == Some(target.pid))).unwrap_or(false)
    }

    pub(crate) fn activate(&self) -> Result<(), String> {
        self.with_native(|target| {
            match frontmost_pid() {
                Some(pid) if pid == target.pid => return Ok(()),
                Some(pid) if pid == std::process::id() as i32 => {}
                _ => return Err(TARGET_CHANGED.into()),
            }

            autoreleasepool(|| unsafe {
                let running_class = Class::get("NSRunningApplication")
                    .ok_or("NSRunningApplication is unavailable")?;
                let running: *mut Object =
                    msg_send![running_class, runningApplicationWithProcessIdentifier: target.pid];
                if running.is_null() {
                    return Err("The original application has closed".into());
                }
                let ns_app_class =
                    Class::get("NSApplication").ok_or("NSApplication is unavailable")?;
                let ns_app: *mut Object = msg_send![ns_app_class, sharedApplication];
                if ns_app.is_null() {
                    return Err("NSApplication is unavailable".into());
                }
                let cooperative: BOOL =
                    msg_send![ns_app, respondsToSelector: sel!(yieldActivationToApplication:)];
                // 激活只发起请求，提交必须等事件循环处理后再核对系统焦点。
                // Activation is a request. The caller verifies system focus on a later event-loop turn.
                let requested: BOOL = if cooperative == YES {
                    let current: *mut Object = msg_send![running_class, currentApplication];
                    let _: () = msg_send![ns_app, yieldActivationToApplication: running];
                    msg_send![running, activateFromApplication: current options: 0usize]
                } else {
                    msg_send![running, activateWithOptions: ACTIVATE_IGNORING_OTHER_APPS]
                };
                if requested == YES {
                    Ok(())
                } else {
                    Err("Could not activate the original application".into())
                }
            })
        })
    }

    pub(crate) fn restore(&self) -> Result<(), String> {
        self.with_native(|target| {
            match frontmost_pid() {
                Some(pid) if pid == target.pid => {}
                Some(pid) if pid == std::process::id() as i32 => {
                    return Err(ACTIVATION_PENDING.into())
                }
                _ => return Err(TARGET_CHANGED.into()),
            }
            if !is_editable_text(&target.element) {
                return Err(TARGET_CHANGED.into());
            }

            if !target.window_is_focused() {
                let raise = CfObject::string("AXRaise").ok_or(TARGET_CHANGED)?;
                unsafe { AXUIElementPerformAction(target.window.as_ptr(), raise.as_ptr()) };
                if !target.window_is_focused() {
                    return Err(TARGET_CHANGED.into());
                }
            }
            if !target.element_is_focused() {
                let focused = CfObject::string("AXFocused").ok_or(TARGET_CHANGED)?;
                unsafe {
                    AXUIElementSetAttributeValue(
                        target.element.as_ptr(),
                        focused.as_ptr(),
                        kCFBooleanTrue,
                    )
                };
            }

            target.verify_focus()
        })
    }

    pub(crate) fn paste(&self) -> Result<(), String> {
        self.with_native(|target| unsafe {
            if !accessibility_trusted() || !has_post_event_access() {
                return Err("Enable Accessibility for ClipAnchor to paste".into());
            }
            let down = CfObject::from_owned(CGEventCreateKeyboardEvent(ptr::null(), KEY_V, true))
                .ok_or("Could not create the macOS paste key event")?;
            let up = CfObject::from_owned(CGEventCreateKeyboardEvent(ptr::null(), KEY_V, false))
                .ok_or("Could not create the macOS paste key event")?;
            CGEventSetFlags(down.as_ptr(), COMMAND_MASK);
            CGEventSetFlags(up.as_ptr(), COMMAND_MASK);

            // 写剪贴板后再复核原窗口和控件，按键只投递给捕获的进程。
            // Recheck the original window and control after writing. Post the keys only to the captured PID.
            if !is_editable_text(&target.element) {
                return Err(TARGET_CHANGED.into());
            }
            target.verify_focus()?;
            CGEventPostToPid(target.pid, down.as_ptr());
            CGEventPostToPid(target.pid, up.as_ptr());
            // Quartz 投递没有回执，目标应用自行决定是否消费该粘贴事件。
            // Quartz has no delivery receipt. The target application decides whether to consume the paste event.
            Ok(())
        })
    }

    fn with_native<T>(
        &self,
        call: impl FnOnce(&NativeTarget) -> Result<T, String>,
    ) -> Result<T, String> {
        require_main_thread()?;
        NATIVE_TARGET.with_borrow(|(id, target)| {
            let target = target
                .as_ref()
                .filter(|_| *id == self.id)
                .ok_or(TARGET_CHANGED)?;
            call(target)
        })
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // libdispatch 原样传递会话编号。回调不解引用它，也不将原生对象跨线程移动。
        // libdispatch passes the session ID through unchanged. No pointer is dereferenced and no native object crosses threads.
        let context = self.id as *mut c_void;
        unsafe {
            if pthread_main_np() != 0 {
                release_target(context);
            } else {
                dispatch_async_f(ptr::addr_of!(_dispatch_main_q), context, release_target);
            }
        }
    }
}

extern "C" fn release_target(context: *mut c_void) {
    let _ = NATIVE_TARGET.try_with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else { return };
        if slot.0 == context as usize {
            slot.1 = None;
        }
    });
}

impl NativeTarget {
    fn window_is_focused(&self) -> bool {
        self.app.is_focused_control("AXFocusedWindow", &self.window)
    }

    fn element_is_focused(&self) -> bool {
        self.system
            .is_focused_control("AXFocusedUIElement", &self.element)
    }

    fn verify_focus(&self) -> Result<(), String> {
        if !self.window_is_focused()
            || !self.element_is_focused()
            || frontmost_pid() != Some(self.pid)
        {
            return Err(TARGET_CHANGED.into());
        }
        Ok(())
    }
}

pub(crate) fn capture_target() -> Result<Option<Target>, String> {
    require_main_thread()?;
    if !accessibility_trusted() {
        return Err(ACCESSIBILITY_REQUIRED.into());
    }
    // 本应用的输入框也走同一套可编辑性检查，面板重复唤起由会话状态拦截。
    // Check ClipAnchor's own fields for editability too. The session state blocks reopening the panel.
    let Some(pid) = frontmost_pid() else {
        return Ok(None);
    };
    let Some(system) = CfObject::from_owned(unsafe { AXUIElementCreateSystemWide() }) else {
        return Ok(None);
    };
    unsafe { AXUIElementSetMessagingTimeout(system.as_ptr(), 0.25) };
    let Some(app) = CfObject::from_owned(unsafe { AXUIElementCreateApplication(pid) }) else {
        return Ok(None);
    };
    unsafe { AXUIElementSetMessagingTimeout(app.as_ptr(), 0.25) };
    let Some(window) = app.element("AXFocusedWindow") else {
        return Ok(None);
    };
    let Some(element) = app.element("AXFocusedUIElement") else {
        return Ok(None);
    };
    if !is_editable_text(&element) {
        return Ok(None);
    }
    let Some(anchor) = text_anchor(&element) else {
        return Ok(None);
    };
    let target = NativeTarget {
        pid,
        system,
        app,
        window,
        element,
    };
    if target.verify_focus().is_err() {
        return Ok(None);
    }

    Ok(Some(NATIVE_TARGET.with_borrow_mut(|(id, native)| {
        *id += 1;
        *native = Some(target);
        Target { id: *id, anchor }
    })))
}

fn is_editable_text(element: &CfObject) -> bool {
    let Ok(Some(role)) = element.attribute("AXRole") else {
        return false;
    };
    if !role.equals_string("AXTextField") && !role.equals_string("AXTextArea") {
        return false;
    }
    match element.attribute("AXSubrole") {
        Ok(Some(subrole)) => {
            if unsafe { CFGetTypeID(subrole.as_ptr()) != CFStringGetTypeID() }
                || subrole.equals_string("AXSecureTextField")
            {
                return false;
            }
        }
        Ok(None) => {}
        Err(_) => return false,
    }
    if !element
        .attribute("AXEnabled")
        .ok()
        .flatten()
        .is_some_and(|enabled| unsafe { enabled.as_ptr() == kCFBooleanTrue })
    {
        return false;
    }

    // 文本角色也可能是只读，检查值是否可修改，无需获取控件内容。
    // Text roles can be read-only. Check whether the value is writable without reading the control's contents.
    let Some(value) = CfObject::string("AXValue") else {
        return false;
    };
    let mut settable = 0;
    (unsafe { AXUIElementIsAttributeSettable(element.as_ptr(), value.as_ptr(), &mut settable) })
        == AX_SUCCESS
        && settable != 0
}

fn text_anchor(element: &CfObject) -> Option<(f64, f64, f64, f64)> {
    if let (Ok(Some(range)), Some(attribute)) = (
        element.attribute("AXSelectedTextRange"),
        CfObject::string("AXBoundsForRange"),
    ) {
        let mut bounds = ptr::null();
        // 优先使用选区（含零长度插入点）的坐标，再回退到已确认可编辑控件的矩形。
        // Prefer the selection's position, including a zero-length caret, then fall back to the verified editable control's rectangle.
        if unsafe {
            AXUIElementCopyParameterizedAttributeValue(
                element.as_ptr(),
                attribute.as_ptr(),
                range.as_ptr(),
                &mut bounds,
            )
        } == AX_SUCCESS
        {
            let rect = CfObject::from_owned(bounds)
                .and_then(|value| unsafe { value.ax_value::<Rect>(AX_VALUE_RECT) });
            if let Some(anchor) = rect.and_then(anchor_rect) {
                return Some(anchor);
            }
        }
    }

    let origin = unsafe {
        element
            .attribute("AXPosition")
            .ok()??
            .ax_value::<Point>(AX_VALUE_POINT)?
    };
    let size = unsafe {
        element
            .attribute("AXSize")
            .ok()??
            .ax_value::<Size>(AX_VALUE_SIZE)?
    };
    if size.width <= 0.0 {
        return None;
    }
    anchor_rect(Rect { origin, size })
}

fn anchor_rect(rect: Rect) -> Option<(f64, f64, f64, f64)> {
    let Rect { origin, size } = rect;
    let right = origin.x + size.width;
    let bottom = origin.y + size.height;
    (size.width >= 0.0
        && size.height > 0.0
        && [origin.x, origin.y, right, bottom]
            .into_iter()
            .all(f64::is_finite))
    .then_some((origin.x, origin.y, right, bottom))
}

pub(crate) fn work_area_for_anchor(
    (left, top, right, bottom): (f64, f64, f64, f64),
) -> Result<(f64, f64, f64, f64), String> {
    require_main_thread()?;
    autoreleasepool(|| unsafe {
        let class = Class::get("NSScreen").ok_or("NSScreen is unavailable")?;
        let screens: *mut Object = msg_send![class, screens];
        let primary: *mut Object = msg_send![screens, firstObject];
        if primary.is_null() {
            return Err("No screen is available for Quick Entry".into());
        }
        let primary_frame: Rect = msg_send![primary, frame];
        let primary_top = primary_frame.origin.y + primary_frame.size.height;
        // NSScreen 从左下角起算 Y，AX 从主屏左上角起算。两套坐标都用逻辑点。
        // NSScreen measures Y from the bottom and AX from the primary display's top. Both use logical points.
        let x = (left + right) / 2.0;
        let y = primary_top - (top + bottom) / 2.0;
        let count: usize = msg_send![screens, count];
        let mut closest = primary;
        let mut shortest = f64::INFINITY;
        for index in 0..count {
            let screen: *mut Object = msg_send![screens, objectAtIndex: index];
            let frame: Rect = msg_send![screen, frame];
            let dx = x - x.clamp(frame.origin.x, frame.origin.x + frame.size.width);
            let dy = y - y.clamp(frame.origin.y, frame.origin.y + frame.size.height);
            let distance = dx * dx + dy * dy;
            if distance < shortest {
                closest = screen;
                shortest = distance;
            }
        }
        let work: Rect = msg_send![closest, visibleFrame];
        Ok((
            work.origin.x,
            primary_top - work.origin.y - work.size.height,
            work.size.width,
            work.size.height,
        ))
    })
}

pub(crate) fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

fn has_post_event_access() -> bool {
    // 保留仓库现有的最低 macOS 版本。旧版系统以辅助功能授权为准。
    // Preserve this app's existing macOS minimum. Older systems rely on Accessibility trust.
    type Preflight = unsafe extern "C" fn() -> bool;
    static PREFLIGHT: OnceLock<Option<Preflight>> = OnceLock::new();
    let preflight = PREFLIGHT.get_or_init(|| unsafe {
        let symbol = dlsym(RTLD_DEFAULT, c"CGPreflightPostEventAccess".as_ptr());
        (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, Preflight>(symbol))
    });
    preflight.is_none_or(|check| unsafe { check() })
}

pub(crate) fn macos_version() -> Result<(isize, isize), String> {
    #[repr(C)]
    struct OperatingSystemVersion {
        major: isize,
        minor: isize,
        patch: isize,
    }
    autoreleasepool(|| unsafe {
        let class = Class::get("NSProcessInfo").ok_or("NSProcessInfo is unavailable")?;
        let info: *mut Object = msg_send![class, processInfo];
        if info.is_null() {
            return Err("Could not read the macOS version".into());
        }
        let version: OperatingSystemVersion = msg_send![info, operatingSystemVersion];
        Ok((version.major, version.minor))
    })
}

pub(crate) fn open_accessibility_settings() -> Result<(), String> {
    require_main_thread()?;
    autoreleasepool(|| unsafe {
        let workspace = workspace().ok_or("NSWorkspace is unavailable")?;
        let url_class = Class::get("NSURL").ok_or("NSURL is unavailable")?;
        let version = macos_version()?;
        let address = CfObject::string(if version.0 >= 13 {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"
        } else {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        })
        .ok_or("Could not create the macOS Accessibility settings URL")?;
        let url: *mut Object = msg_send![url_class, URLWithString: address.as_ptr()];
        if url.is_null() {
            return Err("Could not create the macOS Accessibility settings URL".into());
        }
        if crate::accessibility_guide::uses_app_picker(version) && !accessibility_trusted() {
            let dictionary = Class::get("NSDictionary").ok_or("NSDictionary is unavailable")?;
            let options: CfRef = msg_send![dictionary, dictionaryWithObject: kCFBooleanTrue forKey: kAXTrustedCheckOptionPrompt];
            AXIsProcessTrustedWithOptions(options);
        }
        let opened: BOOL = msg_send![workspace, openURL: url];
        if opened == YES {
            Ok(())
        } else {
            Err("Could not open macOS Accessibility settings".into())
        }
    })
}

pub(crate) fn write_text(_window: &WebviewWindow, text: &str) -> Result<(), String> {
    require_main_thread()?;
    autoreleasepool(|| unsafe {
        let pasteboard = general_pasteboard().ok_or("Could not open the macOS clipboard")?;
        let item_class = Class::get("NSPasteboardItem").ok_or("NSPasteboardItem is unavailable")?;
        let array_class = Class::get("NSArray").ok_or("NSArray is unavailable")?;
        let text = CfObject::string(text).ok_or("Could not prepare the clipboard text")?;
        let marker =
            CfObject::string(CLIPBOARD_MARKER).ok_or("Could not prepare the clipboard marker")?;
        let marker_value = CfObject::string("1").ok_or("Could not prepare the clipboard marker")?;
        let item: *mut Object = msg_send![item_class, new];
        if item.is_null() {
            return Err("Could not prepare the macOS clipboard item".into());
        }
        let item: *mut Object = msg_send![item, autorelease];
        let text_set: BOOL =
            msg_send![item, setString: text.as_ptr() forType: NSPasteboardTypeString];
        let marker_set: BOOL =
            msg_send![item, setString: marker_value.as_ptr() forType: marker.as_ptr()];
        if text_set != YES || marker_set != YES {
            return Err("Could not prepare the macOS clipboard item".into());
        }
        let items: *mut Object = msg_send![array_class, arrayWithObject: item];
        if items.is_null() {
            return Err("Could not prepare the macOS clipboard items".into());
        }
        // 标记与原文放在同一个 item，目标应用照常读取纯文本，本应用监听可以跳过该次写入。
        // The marker and the original text share one item. The destination reads plain text and ClipAnchor's monitor skips this write.
        let _: isize = msg_send![pasteboard, clearContents];
        let written: BOOL = msg_send![pasteboard, writeObjects: items];
        if written == YES {
            Ok(())
        } else {
            Err("Could not write to the macOS clipboard".into())
        }
    })
}

pub(crate) fn clipboard_has_quick_entry_marker() -> bool {
    autoreleasepool(|| unsafe {
        let Some(pasteboard) = general_pasteboard() else {
            return false;
        };
        let Some(marker) = CfObject::string(CLIPBOARD_MARKER) else {
            return false;
        };
        let types: *mut Object = msg_send![pasteboard, types];
        if types.is_null() {
            return false;
        }
        let contains: BOOL = msg_send![types, containsObject: marker.as_ptr()];
        contains == YES
    })
}

fn require_main_thread() -> Result<(), String> {
    if unsafe { pthread_main_np() } != 0 {
        Ok(())
    } else {
        Err("macOS Quick Entry requires the main thread".into())
    }
}

fn frontmost_pid() -> Option<i32> {
    autoreleasepool(|| unsafe {
        let application: *mut Object = msg_send![workspace()?, frontmostApplication];
        if application.is_null() {
            return None;
        }
        let pid: i32 = msg_send![application, processIdentifier];
        (pid > 0).then_some(pid)
    })
}

unsafe fn workspace() -> Option<*mut Object> {
    let class = Class::get("NSWorkspace")?;
    let workspace: *mut Object = msg_send![class, sharedWorkspace];
    (!workspace.is_null()).then_some(workspace)
}

unsafe fn general_pasteboard() -> Option<*mut Object> {
    let class = Class::get("NSPasteboard")?;
    let pasteboard: *mut Object = msg_send![class, generalPasteboard];
    (!pasteboard.is_null()).then_some(pasteboard)
}
