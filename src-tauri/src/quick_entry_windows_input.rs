use crate::quick_entry_windows::Target;
use std::{cell::RefCell, ptr, sync::Arc};
use tauri::{Emitter, WebviewWindow};
use windows::Win32::{
    Foundation::HWND as EventWindow,
    UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LWIN, VK_RETURN, VK_RWIN,
            VK_SHIFT, VK_UP,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            CallNextHookEx, GetWindowRect, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
            EVENT_SYSTEM_FOREGROUND, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN,
            LLKHF_INJECTED, MA_NOACTIVATE, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL,
            WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
            WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_RBUTTONDOWN, WM_XBUTTONDOWN,
        },
    },
};

const NAVIGATE: u32 = WM_APP + 0x63;
const SUBCLASS_ID: usize = 0x63;

struct InputSession {
    hwnd: HWND,
    panel: WebviewWindow,
    target: Arc<Target>,
    has_choices: bool,
    held_keys: u8,
    keyboard: HHOOK,
    mouse: HHOOK,
    foreground: HWINEVENTHOOK,
}

// 钩子创建在窗口线程，回调和卸载也使用同一个消息循环。
// The window thread installs the hooks so delivery and removal share its message loop.
thread_local! {
    static INPUT_SESSION: RefCell<Option<InputSession>> = const { RefCell::new(None) };
}

impl Drop for InputSession {
    fn drop(&mut self) {
        unsafe {
            if !self.keyboard.is_null() {
                UnhookWindowsHookEx(self.keyboard);
            }
            if !self.mouse.is_null() {
                UnhookWindowsHookEx(self.mouse);
            }
            if !self.foreground.is_invalid() {
                let _ = UnhookWinEvent(self.foreground);
            }
            RemoveWindowSubclass(self.hwnd, Some(panel_message), SUBCLASS_ID);
        }
    }
}

pub(super) fn attach(
    panel: &WebviewWindow,
    target: Arc<Target>,
    has_choices: bool,
) -> Result<(), String> {
    if INPUT_SESSION.with(|session| session.borrow().is_some()) {
        return Ok(());
    }
    let hwnd = panel.hwnd().map_err(|error| error.to_string())?.0.cast();
    let mut session = InputSession {
        hwnd,
        panel: panel.clone(),
        target,
        has_choices,
        held_keys: 0,
        keyboard: ptr::null_mut(),
        mouse: ptr::null_mut(),
        foreground: HWINEVENTHOOK(ptr::null_mut()),
    };
    unsafe {
        if SetWindowSubclass(hwnd, Some(panel_message), SUBCLASS_ID, 0) == 0 {
            return Err("Quick Entry could not attach its non-activating window handler".into());
        }
        let module = GetModuleHandleW(ptr::null());
        session.keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_event), module, 0);
        session.mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_event), module, 0);
        session.foreground = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
    if session.keyboard.is_null() || session.mouse.is_null() || session.foreground.is_invalid() {
        return Err("Quick Entry could not attach its session input handlers".into());
    }
    INPUT_SESSION.with(|slot| *slot.borrow_mut() = Some(session));
    Ok(())
}

pub(super) fn detach(panel: &WebviewWindow) {
    if let Ok(hwnd) = panel.hwnd() {
        detach_hwnd(hwnd.0.cast());
    }
}

fn detach_hwnd(hwnd: HWND) {
    let previous = INPUT_SESSION.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|session| session.hwnd == hwnd) {
            slot.take()
        } else {
            None
        }
    });
    drop(previous);
}

fn navigation_key(key: u16) -> Option<(&'static str, u8, bool)> {
    match key {
        VK_UP => Some(("ArrowUp", 1, false)),
        VK_DOWN => Some(("ArrowDown", 2, false)),
        VK_RETURN => Some(("Enter", 4, true)),
        VK_ESCAPE => Some(("Escape", 8, true)),
        _ => None,
    }
}

unsafe extern "system" fn keyboard_event(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(message as u32, WM_KEYDOWN | WM_KEYUP) {
        let event = &*(data as *const KBDLLHOOKSTRUCT);
        let key = event.vkCode as u16;
        if let Some((_, mask, terminal)) = navigation_key(key) {
            let captured = INPUT_SESSION.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(session) = slot.as_mut() else {
                    return false;
                };
                if event.flags & LLKHF_INJECTED != 0 || !session.target.foreground_matches() {
                    return false;
                }
                if message as u32 == WM_KEYUP {
                    if session.held_keys & mask == 0 {
                        return false;
                    }
                    session.held_keys &= !mask;
                    // 确认和取消在松键后才关闭，避免把配对的松键交给仍保持焦点的启动栏。
                    // Commit or cancel after key-up so the still-focused launcher does not receive an unmatched release.
                    if terminal {
                        PostMessageW(session.hwnd, NAVIGATE, key.into(), 0);
                    }
                    return true;
                }
                if (key != VK_ESCAPE && !session.has_choices)
                    || event.flags & LLKHF_ALTDOWN != 0
                    || [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                        .into_iter()
                        .any(|modifier| GetAsyncKeyState(i32::from(modifier)) < 0)
                {
                    return false;
                }
                session.held_keys |= mask;
                // 回调只投递短消息，实际的 WebView 通信在窗口消息循环中处理。
                // The hook only posts a short message. WebView delivery runs in the window's message loop.
                if !terminal {
                    PostMessageW(session.hwnd, NAVIGATE, key.into(), 0);
                }
                true
            });
            if captured {
                return 1;
            }
        }
    }
    CallNextHookEx(ptr::null_mut(), code, message, data)
}

unsafe extern "system" fn mouse_event(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            message as u32,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        )
    {
        INPUT_SESSION.with(|slot| {
            if let Some(session) = slot.borrow().as_ref() {
                let point = (*(data as *const MSLLHOOKSTRUCT)).pt;
                let mut rect: RECT = std::mem::zeroed();
                if GetWindowRect(session.hwnd, &mut rect) != 0
                    && (point.x < rect.left
                        || point.x >= rect.right
                        || point.y < rect.top
                        || point.y >= rect.bottom)
                {
                    // 关闭通知排队，而原点击继续交给目标，包括同一个启动栏内的其他位置。
                    // Queue the close and forward the click, including clicks elsewhere in the same launcher.
                    PostMessageW(session.hwnd, WM_CLOSE, 0, 0);
                }
            }
        });
    }
    CallNextHookEx(ptr::null_mut(), code, message, data)
}

unsafe extern "system" fn foreground_event(
    _: HWINEVENTHOOK,
    _: u32,
    _: EventWindow,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    INPUT_SESSION.with(|slot| {
        if let Some(session) = slot
            .borrow()
            .as_ref()
            .filter(|session| !session.target.foreground_matches())
        {
            PostMessageW(session.hwnd, WM_CLOSE, 0, 0);
        }
    });
}

unsafe extern "system" fn panel_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        NAVIGATE => {
            let panel = INPUT_SESSION.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .filter(|session| session.hwnd == hwnd && session.target.foreground_matches())
                    .map(|session| session.panel.clone())
            });
            if let (Some(panel), Some((key, _, _))) = (panel, navigation_key(wparam as u16)) {
                let _ = panel.emit_to(panel.label(), "quick-entry:navigate", key);
            }
            return 0;
        }
        WM_NCDESTROY => detach_hwnd(hwnd),
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_panel_navigation_keys_are_routed() {
        assert!(navigation_key(u16::from(b'A')).is_none());
        assert!(navigation_key(0x09).is_none());
        assert_eq!(navigation_key(VK_UP), Some(("ArrowUp", 1, false)));
        assert_eq!(navigation_key(VK_DOWN), Some(("ArrowDown", 2, false)));
        assert_eq!(navigation_key(VK_RETURN), Some(("Enter", 4, true)));
        assert_eq!(navigation_key(VK_ESCAPE), Some(("Escape", 8, true)));
    }
}
