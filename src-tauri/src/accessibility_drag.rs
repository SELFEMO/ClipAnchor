// 旧版 macOS 辅助功能引导的原生拖拽覆盖视图，用于将 ClipAnchor.app 直接拖入系统设置列表。
// Native drag overlay view for legacy macOS Accessibility onboarding so users can drag ClipAnchor.app directly into System Settings.

use objc::{
    declare::ClassDecl,
    msg_send,
    rc::{autoreleasepool, StrongPtr},
    runtime::{Class, Object, Protocol, Sel, BOOL, NO, YES},
    sel, sel_impl, Encode, Encoding,
};
use std::{ffi::CString, os::unix::ffi::OsStrExt, ptr};

// SAFETY: Rect 实现 CGRect 的 ObjC 编码布局；三个不同值的静态字节地址用作关联对象键，session 强引用 view 以防拖拽途中被提前释放。
// SAFETY: Rect encodes the CGRect ObjC layout; three distinct static byte addresses serve as associated-object keys, and session retains view to keep it alive mid-drag.
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

unsafe impl Encode for Rect {
    fn encode() -> Encoding {
        unsafe { Encoding::from_str("{CGRect={CGPoint=dd}{CGSize=dd}}") }
    }
}

const RETAIN_NONATOMIC: usize = 1;
static REGION: u8 = 0;
static BUNDLE: u8 = 1;
static MOUSE_DOWN: u8 = 2;

extern "C" {
    fn objc_getAssociatedObject(object: *const Object, key: *const u8) -> *mut Object;
    fn objc_setAssociatedObject(object: *const Object, key: *const u8, value: *mut Object, policy: usize);
}

extern "C" fn accepts_first_mouse(_: &Object, _: Sel, _: *mut Object) -> BOOL {
    YES
}

extern "C" fn mouse_down_can_move_window(_: &Object, _: Sel) -> BOOL {
    NO
}

extern "C" fn mouse_down(view: &Object, _: Sel, event: *mut Object) {
    unsafe { objc_setAssociatedObject(view, &MOUSE_DOWN, event, RETAIN_NONATOMIC) }
}

extern "C" fn mouse_up(view: &Object, _: Sel, _: *mut Object) {
    unsafe { objc_setAssociatedObject(view, &MOUSE_DOWN, ptr::null_mut(), RETAIN_NONATOMIC) }
}

extern "C" fn mouse_dragged(view: &Object, _: Sel, _: *mut Object) {
    unsafe {
        let down = objc_getAssociatedObject(view, &MOUSE_DOWN);
        if down.is_null() {
            return;
        }
        let down = StrongPtr::retain(down);
        objc_setAssociatedObject(view, &MOUSE_DOWN, ptr::null_mut(), RETAIN_NONATOMIC);
        let url = objc_getAssociatedObject(view, &BUNDLE);
        if url.is_null() {
            return;
        }
        let (Some(workspace_class), Some(item_class), Some(array_class)) = (
            Class::get("NSWorkspace"), Class::get("NSDraggingItem"), Class::get("NSArray"),
        ) else {
            return;
        };
        let path: *mut Object = msg_send![url, path];
        let workspace: *mut Object = msg_send![workspace_class, sharedWorkspace];
        if path.is_null() || workspace.is_null() {
            return;
        }
        let icon: *mut Object = msg_send![workspace, iconForFile: path];
        let item: *mut Object = msg_send![item_class, alloc];
        let item: *mut Object = msg_send![item, initWithPasteboardWriter: url];
        if item.is_null() {
            return;
        }
        let item = StrongPtr::new(item);
        let frame: Rect = msg_send![view, bounds];
        let _: () = msg_send![*item, setDraggingFrame: frame contents: icon];
        let items: *mut Object = msg_send![array_class, arrayWithObject: *item];
        if items.is_null() {
            return;
        }
        let session: *mut Object = msg_send![view, beginDraggingSessionWithItems: items event: *down source: view];
        if !session.is_null() {
            objc_setAssociatedObject(session, &REGION, view as *const Object as *mut Object, RETAIN_NONATOMIC);
        }
    }
}

extern "C" fn operation_mask(_: &Object, _: Sel, _: *mut Object, context: isize) -> usize {
    const OUTSIDE_APPLICATION: isize = 0;
    const COPY: usize = 1;
    if context == OUTSIDE_APPLICATION { COPY } else { 0 }
}

fn drag_view_class() -> Option<&'static Class> {
    const NAME: &str = "ClipAnchorAccessibilityDragView";
    if let Some(class) = Class::get(NAME) {
        return Some(class);
    }
    let mut class = ClassDecl::new(NAME, Class::get("NSView")?)?;
    class.add_protocol(Protocol::get("NSDraggingSource")?);
    unsafe {
        class.add_method(sel!(acceptsFirstMouse:), accepts_first_mouse as extern "C" fn(&Object, Sel, *mut Object) -> BOOL);
        class.add_method(sel!(mouseDownCanMoveWindow), mouse_down_can_move_window as extern "C" fn(&Object, Sel) -> BOOL);
        class.add_method(sel!(mouseDown:), mouse_down as extern "C" fn(&Object, Sel, *mut Object));
        class.add_method(sel!(mouseUp:), mouse_up as extern "C" fn(&Object, Sel, *mut Object));
        class.add_method(sel!(mouseDragged:), mouse_dragged as extern "C" fn(&Object, Sel, *mut Object));
        class.add_method(
            sel!(draggingSession:sourceOperationMaskForDraggingContext:),
            operation_mask as extern "C" fn(&Object, Sel, *mut Object, isize) -> usize,
        );
    }
    Some(class.register())
}

#[tauri::command]
pub fn set_accessibility_drag_region(
    window: tauri::WebviewWindow,
    rect: Option<[f64; 4]>,
) -> Result<(), String> {
    let region = if let Some([x, y, width, height]) = rect {
        if ![x, y, width, height].iter().all(|v| v.is_finite()) || width <= 0.0 || height <= 0.0 {
            return Err("Invalid accessibility drag region".into());
        }
        if crate::accessibility_guide::uses_app_picker(crate::quick_entry_macos::macos_version()?) {
            return Err("This macOS version uses the app picker".into());
        }
        let bundle = crate::macos_native::current_app_bundle().ok_or("No running app bundle")?;
        let path = CString::new(bundle.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        Some((Rect { x, y, width, height }, path))
    } else {
        None
    };
    window.with_webview(move |webview| autoreleasepool(|| unsafe {
        let webview = webview.inner().cast::<Object>();
        let view = objc_getAssociatedObject(webview, &REGION);
        let Some((mut frame, path)) = region else {
            if !view.is_null() {
                let _: () = msg_send![view, removeFromSuperview];
                objc_setAssociatedObject(webview, &REGION, ptr::null_mut(), RETAIN_NONATOMIC);
            }
            return;
        };
        let bounds: Rect = msg_send![webview, bounds];
        let flipped: BOOL = msg_send![webview, isFlipped];
        frame.x += bounds.x;
        frame.y = bounds.y + if flipped == YES { frame.y } else { bounds.height - frame.y - frame.height };
        if !view.is_null() {
            let _: () = msg_send![view, setFrame: frame];
            return;
        }
        let (Some(url_class), Some(view_class)) = (Class::get("NSURL"), drag_view_class()) else {
            return;
        };
        let url: *mut Object = msg_send![url_class,
            fileURLWithFileSystemRepresentation: path.as_ptr() isDirectory: YES relativeToURL: ptr::null_mut::<Object>()
        ];
        if url.is_null() {
            return;
        }
        let view: *mut Object = msg_send![view_class, alloc];
        let view: *mut Object = msg_send![view, initWithFrame: frame];
        if view.is_null() {
            return;
        }
        let view = StrongPtr::new(view);
        objc_setAssociatedObject(*view, &BUNDLE, url, RETAIN_NONATOMIC);
        objc_setAssociatedObject(webview, &REGION, *view, RETAIN_NONATOMIC);
        let _: () = msg_send![webview, addSubview: *view];
    })).map_err(|error| error.to_string())
}
