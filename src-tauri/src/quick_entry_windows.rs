// Windows 快捷入口原生适配：Scintilla 与 UI Automation 目标捕获、Per-Monitor DPI 锚点换算、剪贴板标记与 SendInput 粘贴。
// Windows Quick Entry native adapter: Scintilla and UI Automation target capture, per-monitor DPI anchor mapping, clipboard marker, and SendInput pasting.

use std::{mem, ptr, sync::OnceLock};
use windows::{
    core::w,
    Win32::{
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            Ole::{
                SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetLBound,
                SafeArrayGetUBound, SafeArrayGetVartype,
            },
            Variant::{VT_BOOL, VT_I4},
        },
        UI::Accessibility::{
            CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
            IUIAutomationValuePattern, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
            UIA_IsPasswordPropertyId, UIA_IsReadOnlyAttributeId, UIA_TextPatternId,
            UIA_ValuePatternId,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL, HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, IsClipboardFormatAvailable, OpenClipboard,
            RegisterClipboardFormatW, SetClipboardData,
        },
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
    },
    UI::{
        HiDpi::{
            GetWindowDpiAwarenessContext, LogicalToPhysicalPointForPerMonitorDPI,
            SetThreadDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, IsWindowEnabled, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD,
            KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
        },
        WindowsAndMessaging::{
            GetAncestor, GetClassNameW, GetClientRect, GetForegroundWindow, GetGUIThreadInfo,
            GetWindowThreadProcessId, IsWindowVisible, SendMessageTimeoutW, GA_ROOT, GUITHREADINFO,
            SMTO_ABORTIFHUNG, SMTO_BLOCK,
        },
    },
};

const CF_UNICODETEXT: u32 = 13;
const FOREGROUND_TIMEOUT_MS: u32 = 250;
const SCI_GETREADONLY: u32 = 2140;
type Anchor = (f64, f64, f64, f64);

enum Control {
    Automation(Vec<i32>),
    Scintilla(isize),
}

pub(crate) struct Target {
    hwnd: isize,
    process_id: u32,
    control: Control,
    anchor: Anchor,
}

pub(crate) fn capture_target() -> Result<Option<Target>, String> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return Ok(None);
    }
    let mut process_id = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) };
    if thread_id == 0 {
        return Ok(None);
    }

    // ClipAnchor 自己也有可编辑输入框，是否能键入应由焦点控件的能力决定。
    // ClipAnchor has editable fields of its own, so eligibility comes from the focused control's capabilities.
    let info = gui_thread_info(thread_id);
    if let Some(info) = &info {
        let editor = info.hwndFocus;
        // Notepad++ 的文档窗由 Scintilla 管理，原生只读状态比通用辅助功能属性更可靠。
        // Notepad++ uses Scintilla for its document view, whose native read-only state is more reliable than generic accessibility properties.
        if !editor.is_null()
            && unsafe { GetAncestor(editor, GA_ROOT) } == hwnd
            && window_process_id(editor) == process_id
            && is_scintilla(editor)
        {
            if !scintilla_is_writable(editor) {
                return Ok(None);
            }
            let anchor = caret_anchor(hwnd, info).or_else(|| {
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if unsafe { GetClientRect(editor, &mut rect) } == 0 {
                    return None;
                }
                client_rect_anchor(editor, rect)
            });
            return Ok(anchor
                .filter(|_| unsafe { GetForegroundWindow() } == hwnd)
                .map(|anchor| Target {
                    hwnd: hwnd as isize,
                    process_id,
                    control: Control::Scintilla(editor as isize),
                    anchor,
                }));
        }
    }

    with_automation(|automation| {
        let Ok(element) = (unsafe { automation.GetFocusedElement() }) else {
            return Ok(None);
        };
        if !is_editable(&element).unwrap_or(false) {
            return Ok(None);
        }
        let Some(runtime_id) = runtime_id(&element) else {
            return Ok(None);
        };
        let anchor = info
            .as_ref()
            .and_then(|info| caret_anchor(hwnd, info))
            .or_else(|| {
                let rect = unsafe { element.CurrentBoundingRectangle() }.ok()?;
                (rect.left < rect.right && rect.top < rect.bottom).then_some((
                    rect.left.into(),
                    rect.top.into(),
                    rect.right.into(),
                    rect.bottom.into(),
                ))
            });
        let Some(anchor) = anchor else {
            return Ok(None);
        };
        if unsafe { GetForegroundWindow() } != hwnd {
            return Ok(None);
        }
        Ok(Some(Target {
            hwnd: hwnd as isize,
            process_id,
            control: Control::Automation(runtime_id),
            anchor,
        }))
    })
}

impl Target {
    pub(crate) fn anchor(&self) -> Anchor {
        self.anchor
    }

    pub(crate) fn foreground_matches(&self) -> bool {
        let hwnd = self.hwnd as HWND;
        (unsafe { GetForegroundWindow() == hwnd }) && window_process_id(hwnd) == self.process_id
    }

    pub(crate) fn restore(&self) -> Result<(), String> {
        // 无激活面板保留原应用前台，提交时只需复核，避免启动栏因失焦关闭。
        // The non-activating panel preserves the original foreground. Verify it on submit so launchers do not close on focus loss.
        self.verify_focus()
    }

    pub(crate) fn paste(&self) -> Result<(), String> {
        self.verify_focus()?;
        let keys = [
            keyboard_input(VK_CONTROL, 0),
            keyboard_input(VK_V, 0),
            keyboard_input(VK_V, KEYEVENTF_KEYUP),
            keyboard_input(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        // 物理修饰键会改变快捷键含义，按键入队前须确认仍是原窗口。
        // Held modifiers change the shortcut. Verify the original window again immediately before queueing the keystrokes.
        if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key)) } < 0)
        {
            return Err("Release the modifier keys before pasting".into());
        }
        if !self.foreground_matches() {
            return Err("The foreground changed before paste".into());
        }
        let sent = unsafe {
            SendInput(
                keys.len() as u32,
                keys.as_ptr(),
                mem::size_of::<INPUT>() as i32,
            )
        };
        if sent != keys.len() as u32 {
            return Err(format!(
                "Windows queued only {sent} of {} paste keystrokes",
                keys.len()
            ));
        }
        Ok(())
    }

    fn verify_focus(&self) -> Result<(), String> {
        if !self.foreground_matches() {
            return Err("The original input window is no longer in the foreground".into());
        }
        let same_control = match &self.control {
            Control::Automation(expected) => with_automation(|automation| {
                let focused =
                    unsafe { automation.GetFocusedElement() }.map_err(|error| error.to_string())?;
                Ok(runtime_id(&focused).as_ref() == Some(expected)
                    && is_editable(&focused).unwrap_or(false))
            })?,
            Control::Scintilla(editor) => {
                let editor = *editor as HWND;
                // 同一窗口可有分栏和搜索框，必须核对最初的 Scintilla 子窗口仍持有键盘焦点。
                // A window can contain split editors and search fields. The original Scintilla child must still have keyboard focus.
                gui_thread_info(0).is_some_and(|info| info.hwndFocus == editor)
                    && is_scintilla(editor)
                    && scintilla_is_writable(editor)
            }
        };
        if !same_control {
            return Err("The original editable control is no longer focused".into());
        }
        if !self.foreground_matches() {
            return Err("The foreground changed while checking the original input".into());
        }
        Ok(())
    }
}

// UI Automation 对象只在当前 worker 的 COM 公寓内存活，Target 只保存可比较的标量和运行时 ID。
// Keep UI Automation objects inside this worker's COM apartment. Target carries only scalar data and the comparable runtime ID.
struct AutomationApartment;

impl Drop for AutomationApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// SAFETY: CoInitializeEx 返回 S_OK/S_FALSE 均须配对 CoUninitialize；SafeArray 读取完成后无论成功与否均须调用 SafeArrayDestroy。
// SAFETY: Both S_OK and S_FALSE from CoInitializeEx require a matching CoUninitialize; SafeArrayDestroy must run after reading runtime IDs regardless of outcome.
fn with_automation<T>(
    operation: impl FnOnce(&IUIAutomation) -> Result<T, String>,
) -> Result<T, String> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
        .map_err(|error| error.to_string())?;
    let _apartment = AutomationApartment;
    let automation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(|error| error.to_string())?;
    operation(&automation)
}

fn is_editable(element: &IUIAutomationElement) -> windows::core::Result<bool> {
    unsafe {
        let control_type = element.CurrentControlType()?;
        if (control_type != UIA_EditControlTypeId && control_type != UIA_DocumentControlTypeId)
            || !element.CurrentHasKeyboardFocus()?.as_bool()
            || !element.CurrentIsEnabled()?.as_bool()
            || element.CurrentIsOffscreen()?.as_bool()
        {
            return Ok(false);
        }
        // 不采用 UIA 的默认密码属性值，且只有控件明确可写时才允许快捷输入。
        // Use the provider's password property and require positive evidence that the control is writable.
        let password = element.GetCurrentPropertyValueEx(UIA_IsPasswordPropertyId, true)?;
        if password.vt() != VT_BOOL || bool::try_from(&password)? {
            return Ok(false);
        }
        if let Ok(value) =
            element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        {
            return Ok(!value.CurrentIsReadOnly()?.as_bool());
        }
        let Ok(text) = element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        else {
            return Ok(false);
        };
        let read_only = text
            .DocumentRange()?
            .GetAttributeValue(UIA_IsReadOnlyAttributeId)?;
        Ok(read_only.vt() == VT_BOOL && !bool::try_from(&read_only)?)
    }
}

fn runtime_id(element: &IUIAutomationElement) -> Option<Vec<i32>> {
    unsafe {
        let array = element.GetRuntimeId().ok()?;
        if array.is_null() {
            return None;
        }
        let result = (|| {
            if SafeArrayGetDim(array) != 1 || SafeArrayGetVartype(array).ok()? != VT_I4 {
                return None;
            }
            let first = SafeArrayGetLBound(array, 1).ok()?;
            let last = SafeArrayGetUBound(array, 1).ok()?;
            if first > last {
                return None;
            }
            (first..=last)
                .map(|index| {
                    let mut value = 0i32;
                    SafeArrayGetElement(array, &index, (&mut value as *mut i32).cast()).ok()?;
                    Some(value)
                })
                .collect()
        })();
        let _ = SafeArrayDestroy(array);
        result
    }
}

fn is_scintilla(hwnd: HWND) -> bool {
    let mut name = [0u16; 16];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    len > 0
        && name[..len as usize]
            .iter()
            .copied()
            .eq("Scintilla".encode_utf16())
}

fn scintilla_is_writable(hwnd: HWND) -> bool {
    // 单独判断消息是否成功，避免把超时或权限拒绝时的默认零值当成可编辑。
    // Check message success separately so a timeout or access denial cannot turn a default zero into writable state.
    let mut read_only = 0usize;
    unsafe {
        IsWindowEnabled(hwnd) != 0
            && IsWindowVisible(hwnd) != 0
            && SendMessageTimeoutW(
                hwnd,
                SCI_GETREADONLY,
                0,
                0,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                FOREGROUND_TIMEOUT_MS,
                &mut read_only,
            ) != 0
            && read_only == 0
    }
}

fn gui_thread_info(thread_id: u32) -> Option<GUITHREADINFO> {
    let mut info: GUITHREADINFO = unsafe { mem::zeroed() };
    info.cbSize = mem::size_of::<GUITHREADINFO>() as u32;
    (unsafe { GetGUIThreadInfo(thread_id, &mut info) } != 0).then_some(info)
}

fn caret_anchor(hwnd: HWND, info: &GUITHREADINFO) -> Option<Anchor> {
    if info.hwndCaret.is_null() || unsafe { GetAncestor(info.hwndCaret, GA_ROOT) } != hwnd {
        return None;
    }
    client_rect_anchor(info.hwndCaret, info.rcCaret)
}

fn client_rect_anchor(hwnd: HWND, rect: RECT) -> Option<Anchor> {
    unsafe {
        let mut start = POINT {
            x: rect.left,
            y: rect.top,
        };
        let mut end = POINT {
            x: rect.right,
            y: rect.bottom,
        };
        // 系统插入点是目标窗口的逻辑坐标，先映射到其屏幕空间再转换为全局物理像素。
        // The native caret is in the target window's logical coordinates. Map to its screen space, then convert to global physical pixels.
        let context = GetWindowDpiAwarenessContext(hwnd);
        let previous = SetThreadDpiAwarenessContext(context);
        if previous.is_null() {
            return None;
        }
        let mapped = ClientToScreen(hwnd, &mut start) != 0 && ClientToScreen(hwnd, &mut end) != 0;
        SetThreadDpiAwarenessContext(previous);
        if !mapped
            || LogicalToPhysicalPointForPerMonitorDPI(hwnd, &mut start) == 0
            || LogicalToPhysicalPointForPerMonitorDPI(hwnd, &mut end) == 0
            || start.x > end.x
            || start.y >= end.y
        {
            return None;
        }
        Some((start.x.into(), start.y.into(), end.x.into(), end.y.into()))
    }
}

fn window_process_id(hwnd: HWND) -> u32 {
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) };
    process_id
}

fn keyboard_input(key: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub(crate) fn write_text(window: &tauri::WebviewWindow, text: &str) -> Result<(), String> {
    let hwnd = crate::window_control::native_window_hwnd(window)
        .ok_or_else(|| "Cannot obtain the quick-entry clipboard owner".to_string())?;
    let format = marker_format()?;
    // CF_UNICODETEXT 的换行使用 CRLF，保留多行输入在原生编辑器中的换行。
    // CF_UNICODETEXT uses CRLF so native editors retain the line breaks in multiline input.
    let text = text.replace("\r\n", "\n").replace(['\r', '\n'], "\r\n");
    let text = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mut unicode = ClipboardMemory::new(&text)?;
    let mut marker = ClipboardMemory::new(&[1])?;
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return Err(format!(
                "OpenClipboard failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        // 在同一次持有中先写标记再写 Unicode 文本，监听器才能将此内容与用户复制区分开。
        // Write the marker before Unicode text while holding the clipboard once so the monitor can distinguish this write from a user copy.
        let result = if EmptyClipboard() == 0 {
            Err(format!(
                "EmptyClipboard failed: {}",
                std::io::Error::last_os_error()
            ))
        } else {
            marker
                .place(format)
                .and_then(|()| unicode.place(CF_UNICODETEXT))
        };
        let closed = CloseClipboard();
        result?;
        if closed == 0 {
            return Err(format!(
                "CloseClipboard failed: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

pub(crate) fn clipboard_has_quick_entry_marker() -> bool {
    marker_format().is_ok_and(|format| unsafe { IsClipboardFormatAvailable(format) } != 0)
}

fn marker_format() -> Result<u32, String> {
    static FORMAT: OnceLock<u32> = OnceLock::new();
    if let Some(format) = FORMAT.get() {
        return Ok(*format);
    }
    let format = unsafe { RegisterClipboardFormatW(w!("ClipAnchor.QuickEntry").as_ptr()) };
    if format == 0 {
        return Err(format!(
            "RegisterClipboardFormatW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(*FORMAT.get_or_init(|| format))
}

// SetClipboardData 成功后所有权移交操作系统，置空内部句柄以防 Drop 重复调用 GlobalFree。
// After SetClipboardData succeeds, ownership transfers to the OS and the handle is cleared so Drop does not double-free via GlobalFree.
struct ClipboardMemory(HGLOBAL);

impl ClipboardMemory {
    fn new(data: &[u16]) -> Result<Self, String> {
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, mem::size_of_val(data));
            if handle.is_null() {
                return Err(format!(
                    "GlobalAlloc failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let memory = Self(handle);
            let buffer = GlobalLock(handle).cast::<u16>();
            if buffer.is_null() {
                return Err(format!(
                    "GlobalLock failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            ptr::copy_nonoverlapping(data.as_ptr(), buffer, data.len());
            GlobalUnlock(handle);
            Ok(memory)
        }
    }

    unsafe fn place(&mut self, format: u32) -> Result<(), String> {
        if SetClipboardData(format, self.0).is_null() {
            return Err(format!(
                "SetClipboardData failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        self.0 = ptr::null_mut();
        Ok(())
    }
}

impl Drop for ClipboardMemory {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { GlobalFree(self.0) };
        }
    }
}
