// 快捷入口跨平台会话状态机、面板构建布局与 IPC 命令入口。
// Cross-platform Quick Entry session state machine, panel layout, and IPC command entry points.

use crate::{app_log, database, models::AppState};
#[cfg(target_os = "macos")]
use crate::quick_entry_macos as native;
#[cfg(target_os = "windows")]
use crate::quick_entry_windows as native;
use std::{
    sync::{mpsc, Arc, Mutex, Weak},
    thread,
    time::Duration,
};
use tauri::{AppHandle, Manager, Size, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

#[cfg(target_os = "windows")]
#[path = "quick_entry_windows_input.rs"]
mod windows_input;

// 快捷条目的 CRUD 命令供主窗口调用，直接透传至数据库层；辅助功能设置入口仅在 macOS 编译并联动引导浮窗。
// Quick Entry CRUD commands serve the main window and forward directly to the database layer; the Accessibility entry compiles only on macOS and opens the guide window.
#[tauri::command]
pub fn list_quick_entries(state: State<'_, AppState>) -> Result<Vec<database::QuickEntry>, String> {
    database::list_quick_entries(&state.paths, None)
}

#[tauri::command]
pub fn create_quick_entry(
    text: String,
    state: State<'_, AppState>,
) -> Result<database::QuickEntry, String> {
    database::create_quick_entry(&state.paths, &text)
}

#[tauri::command]
pub fn update_quick_entry(
    id: String,
    text: String,
    state: State<'_, AppState>,
) -> Result<database::QuickEntry, String> {
    database::update_quick_entry(&state.paths, &id, &text)
}

#[tauri::command]
pub fn delete_quick_entry(id: String, state: State<'_, AppState>) -> Result<(), String> {
    database::delete_quick_entry(&state.paths, &id)
}

#[tauri::command]
pub fn move_quick_entry(
    id: String,
    before_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    database::move_quick_entry(&state.paths, &id, before_id.as_deref())
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn open_quick_entry_accessibility(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || run_main(&app, move || {
        native::open_accessibility_settings()?;
        crate::accessibility_guide::show(&window)
    }))
        .await
        .map_err(|error| error.to_string())??
}

#[derive(Clone, serde::Serialize)]
pub struct PanelPayload {
    recent: Vec<database::QuickEntry>,
    entries: Vec<database::QuickEntry>,
    theme: String,
    animation_mode: String,
    locale: String,
    visible_rows: usize,
    quick_entry_default_selection: u8,
    feedback: Option<&'static str>,
    non_activating: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    messages: Option<std::collections::HashMap<String, String>>,
}

#[derive(serde::Serialize)]
pub struct SelectionOutcome {
    copied: bool,
    pasted: bool,
    message: Option<&'static str>,
}

const LABEL: &str = "clipanchor-quick-entry";
const PANEL_WIDTH: f64 = 380.0;
const PANEL_FRAME_HEIGHT: f64 = 64.0;
const ROW_HEIGHT: f64 = 32.0;
const PREVIEW_HEIGHT: f64 = 100.0;
const MAX_VISIBLE_ROWS: usize = 4;
const ANCHOR_GAP: f64 = 6.0;

// 会话状态机按 Idle -> Opening -> Active -> Committing -> Feedback -> Closing 流转，防止面板失焦或重入快捷键破坏提交流程。
// The session state machine transitions through Idle -> Opening -> Active -> Committing -> Feedback -> Closing to prevent focus loss or repeated shortcuts from breaking commits.
#[derive(Default)]
pub(crate) struct SessionState(Mutex<Phase>);

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Opening,
    Active {
        target: Option<Arc<native::Target>>,
        panel: Arc<PanelPayload>,
        #[cfg(target_os = "macos")]
        focused: bool,
    },
    Committing(Arc<PanelPayload>),
    Feedback(Arc<PanelPayload>),
    Closing,
}

// 快捷键入口立即切换阶段并在后台线程采集目标，窗口构建与定位统一回到主线程执行以避免阻塞与平台线程违例。
// The hotkey entry flips phase immediately and captures the target on a worker thread, while window creation and placement run on the main thread to avoid blocking and UI thread violations.
pub(crate) fn open(app: &AppHandle) {
    let state = app.state::<SessionState>();
    let Ok(mut phase) = state.0.lock() else { return };
    match &*phase {
        Phase::Idle => *phase = Phase::Opening,
        Phase::Opening => {
            *phase = Phase::Closing;
            return;
        }
        Phase::Active { .. } | Phase::Feedback(_) => {
            drop(phase);
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(window) = handle.get_webview_window(LABEL) {
                    let _ = cancel(&window, false);
                }
            });
            return;
        }
        _ => return,
    }
    drop(phase);

    let app = app.clone();
    thread::spawn(move || {
        if let Err(error) = open_session(&app) {
            log_issue(&app, &error);
            if let Some(window) = app.get_webview_window(LABEL) {
                let _ = destroy(&window);
            } else {
                reset(&app);
            }
        }
    });
}

fn open_session(app: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let capture = native::capture_target();
    #[cfg(target_os = "macos")]
    let capture = run_main(app, native::capture_target)?;
    let (target, feedback) = match capture {
        Ok(Some(target)) => (Some(Arc::new(target)), None),
        #[cfg(target_os = "macos")]
        Err(error) if error == native::ACCESSIBILITY_REQUIRED => (None, Some("quickEntryPermissionRequired")),
        Ok(None) => (None, Some("quickEntryNoTarget")),
        Err(error) => return Err(error),
    };
    let state = app.state::<AppState>();
    let mut recent = Vec::new();
    let mut entries = Vec::new();
    if target.is_some() {
        for record in database::list(&state.paths, "", "text", 2)? {
            if let Some(text) = record.text_content {
                recent.push(database::QuickEntry {
                    id: format!("recent:{}", record.id),
                    text,
                    position: recent.len() as i64 + 1,
                });
            }
        }
        entries = database::list_quick_entries(&state.paths, Some(10))?;
        for entry in &mut entries {
            entry.id.insert_str(0, "entry:");
        }
    }

    let settings = state.settings.lock().map_err(|error| error.to_string())?;
    let panel = PanelPayload {
        recent,
        entries,
        theme: settings.theme.clone(),
        animation_mode: settings.animation_mode.clone(),
        locale: settings.locale.clone(),
        visible_rows: 0,
        quick_entry_default_selection: settings.quick_entry_default_selection,
        feedback,
        non_activating: cfg!(target_os = "windows") || target.is_none(),
        messages: None,
    };
    drop(settings);

    let handle = app.clone();
    run_main(app, move || build_panel(&handle, target, panel))?
}

fn build_panel(
    app: &AppHandle,
    target: Option<Arc<native::Target>>,
    mut panel: PanelPayload,
) -> Result<(), String> {
    let anchor = target.as_ref().map(|t| t.anchor());
    let (x, y, width, height, rows, scale) =
        panel_placement(app, anchor, panel.recent.len() + panel.entries.len())?;
    panel.visible_rows = rows;
    let focusable = !panel.non_activating;
    let state = app.state::<SessionState>();
    let mut phase = state.0.lock().map_err(|error| error.to_string())?;
    if matches!(*phase, Phase::Closing) {
        *phase = Phase::Idle;
        return Ok(());
    }
    *phase = Phase::Active {
        target,
        panel: Arc::new(panel),
        #[cfg(target_os = "macos")]
        focused: false,
    };
    drop(phase);

    let builder = WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::App("index.html?view=quick-entry".into()),
    )
    .title("ClipAnchor Quick Entry")
    .inner_size(width / scale, height / scale)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .always_on_top(true)
    .visible_on_all_workspaces(true)
    .skip_taskbar(true)
    .visible(false)
    .focused(false)
    .focusable(focusable);
    let window = builder.build().map_err(|error| error.to_string())?;
    let event_window = window.clone();
    window.on_window_event(move |event| handle_window_event(&event_window, event));
    crate::macos_native::configure_popup_for_current_space(&window);
    #[cfg(target_os = "windows")]
    let position = tauri::Position::Physical(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32));
    #[cfg(target_os = "macos")]
    let position = tauri::Position::Logical(tauri::LogicalPosition::new(x, y));
    window.set_position(position).map_err(|error| error.to_string())?;
    #[cfg(target_os = "windows")]
    let size = Size::Physical(tauri::PhysicalSize::new(
        width.round() as u32,
        height.round() as u32,
    ));
    #[cfg(target_os = "macos")]
    let size = Size::Logical(tauri::LogicalSize::new(width, height));
    window.set_size(size).map_err(|error| error.to_string())
}

fn panel_placement(
    app: &AppHandle,
    anchor: Option<(f64, f64, f64, f64)>,
    total: usize,
) -> Result<(f64, f64, f64, f64, usize, f64), String> {
    let (left, top, right, bottom) = anchor.unwrap_or_default();
    #[cfg(target_os = "windows")]
    let (work_left, work_top, work_width, work_height, scale) = {
        let monitor = if anchor.is_some() {
            app.monitor_from_point((left + right) / 2.0, (top + bottom) / 2.0)
                .map_err(|error| error.to_string())?
        } else {
            None
        };
        let monitor = match monitor {
            Some(monitor) => monitor,
            None => app.primary_monitor().map_err(|error| error.to_string())?
                .ok_or("No screen is available for Quick Entry")?,
        };
        let area = monitor.work_area();
        (
            f64::from(area.position.x),
            f64::from(area.position.y),
            f64::from(area.size.width),
            f64::from(area.size.height),
            monitor.scale_factor(),
        )
    };
    #[cfg(target_os = "macos")]
    let (work_left, work_top, work_width, work_height, scale) = {
        let _ = app;
        let (work_left, work_top, work_width, work_height) =
            native::work_area_for_anchor((left, top, right, bottom))?;
        (work_left, work_top, work_width, work_height, 1.0)
    };
    let width = (PANEL_WIDTH * scale).min(work_width);
    if anchor.is_none() {
        let height = 72.0 * scale;
        return Ok((work_left + (work_width - width) / 2.0, work_top + (work_height - height) / 2.0, width, height, 0, scale));
    }
    let work_bottom = work_top + work_height;
    let below_top = (bottom + ANCHOR_GAP * scale).clamp(work_top, work_bottom);
    let above_bottom = (top - ANCHOR_GAP * scale).clamp(work_top, work_bottom);
    let below_space = work_bottom - below_top;
    let above_space = above_bottom - work_top;
    let desired_rows = total.clamp(1, MAX_VISIBLE_ROWS);
    let preview = if total == 0 { 0.0 } else { PREVIEW_HEIGHT };
    let desired_height = (PANEL_FRAME_HEIGHT + ROW_HEIGHT * desired_rows as f64 + preview) * scale;
    let below = below_space >= desired_height || below_space >= above_space;
    let space = if below { below_space } else { above_space };
    let rows = (((space / scale - PANEL_FRAME_HEIGHT) / ROW_HEIGHT).floor() as usize)
        .clamp(1, desired_rows);
    let height = desired_height.min(space).max((PANEL_FRAME_HEIGHT + ROW_HEIGHT) * scale).min(work_height);
    let x = left.clamp(work_left, work_left + work_width - width);
    let y = (if below {
        below_top
    } else {
        above_bottom - height
    })
    .clamp(work_top, work_bottom - height);
    Ok((x, y, width, height, rows, scale))
}

fn handle_window_event(window: &WebviewWindow, event: &WindowEvent) {
    match event {
        #[cfg(target_os = "macos")]
        WindowEvent::Focused(true) => {
            let state = window.app_handle().state::<SessionState>();
            if let Ok(mut phase) = state.0.lock() {
                if let Phase::Active { focused, .. } = &mut *phase {
                    *focused = true;
                }
            };
        }
        #[cfg(target_os = "macos")]
        WindowEvent::Focused(false) => {
            let state = window.app_handle().state::<SessionState>();
            let was_focused = state.0.lock()
                .is_ok_and(|phase| matches!(*phase, Phase::Active { focused: true, .. }));
            if was_focused {
                let _ = cancel(window, true);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = cancel(window, false);
        }
        WindowEvent::Destroyed => reset(window.app_handle()),
        _ => {}
    }
}

#[tauri::command]
pub fn get_quick_entry_panel(
    window: WebviewWindow,
    system_locale: Option<String>,
) -> Result<PanelPayload, String> {
    let state = window.app_handle().state::<SessionState>();
    let mut phase = state.0.lock().map_err(|error| error.to_string())?;
    let (mut panel, target, feedback) = match &*phase {
        Phase::Active { panel, target: Some(target), .. } => ((**panel).clone(), Some(Arc::clone(target)), None),
        Phase::Active { panel, target: None, .. } => {
            let snapshot = ((**panel).clone(), None, Some(Arc::downgrade(panel)));
            *phase = Phase::Feedback(Arc::clone(panel));
            snapshot
        }
        Phase::Feedback(panel) => ((**panel).clone(), None, None),
        _ => return Err("No Quick Entry session is active".into()),
    };
    drop(phase);
    let locale = if panel.locale == "auto" {
        system_locale.as_deref().unwrap_or("auto")
    } else {
        &panel.locale
    };
    if let Some((code, messages)) = crate::commands::quick_entry_language_pack(
        &window.app_handle().state::<AppState>(),
        locale,
    ) {
        panel.locale = code;
        panel.messages = Some(messages);
    }
    let Some(target) = target else {
        if let Some(generation) = feedback {
            show_feedback(window, generation);
        }
        return Ok(panel);
    };
    if !target.foreground_matches() {
        cancel(&window, true)?;
        return Err("The original window lost focus before Quick Entry opened".into());
    }
    #[cfg(target_os = "windows")]
    let reveal = windows_input::attach(
        &window,
        target,
        !panel.recent.is_empty() || !panel.entries.is_empty(),
    ).and_then(|()| show_without_activation(&window));
    #[cfg(target_os = "macos")]
    let reveal = window.show().and_then(|_| window.set_focus()).map_err(|error| error.to_string());
    if let Err(error) = reveal {
        log_issue(window.app_handle(), &error);
        let _ = cancel(&window, true);
        return Err(error);
    }
    Ok(panel)
}

#[tauri::command]
pub fn cancel_quick_entry(window: WebviewWindow) -> Result<(), String> {
    cancel(&window, false)
}

fn cancel(window: &WebviewWindow, _external: bool) -> Result<(), String> {
    let state = window.app_handle().state::<SessionState>();
    let mut phase = state.0.lock().map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    let restore = match &*phase {
        Phase::Active { target, .. } if !_external => target.clone(),
        _ => None,
    };
    if !matches!(*phase, Phase::Active { .. } | Phase::Feedback(_)) {
        return Ok(());
    }
    *phase = Phase::Closing;
    drop(phase);
    #[cfg(target_os = "windows")]
    windows_input::detach(window);
    #[cfg(target_os = "macos")]
    if let Some(target) = restore {
        if window.is_focused().unwrap_or(false) {
            if let Err(error) = target.activate() {
                log_issue(window.app_handle(), &error);
            }
        }
    }
    destroy(window)
}

fn destroy(window: &WebviewWindow) -> Result<(), String> {
    window.destroy().map_err(|error| {
        reset(window.app_handle());
        error.to_string()
    })
}

#[tauri::command]
pub async fn select_quick_entry(id: String, window: WebviewWindow) -> Result<SelectionOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || select(window, &id))
        .await
        .map_err(|error| error.to_string())?
}

fn select(window: WebviewWindow, id: &str) -> Result<SelectionOutcome, String> {
    let app = window.app_handle();
    let state = app.state::<SessionState>();
    let (target, text, generation) = {
        let mut phase = state.0.lock().map_err(|error| error.to_string())?;
        let Phase::Active { target: Some(target), panel, .. } = &*phase else {
            return Err("No Quick Entry session is active".into());
        };
        let item = panel
            .recent
            .iter()
            .chain(&panel.entries)
            .find(|item| item.id == id)
            .ok_or("Quick Entry selection not found")?;
        let selected = (Arc::clone(target), item.text.clone(), Arc::clone(panel));
        // 激活原应用之前锁定提交状态，面板自己触发的失焦事件不会取消这次选择。
        // Enter the committing phase before activating the original app so our own focus change cannot cancel the selection.
        *phase = Phase::Committing(Arc::clone(panel));
        selected
    };

    let outcome = match transfer(&window, target, text) {
        Ok(outcome) => outcome,
        Err(error) => {
            log_issue(app, &error);
            SelectionOutcome { copied: false, pasted: false, message: Some("quickEntryTargetLost") }
        }
    };
    let mut phase = state.0.lock().map_err(|error| error.to_string())?;
    let Phase::Committing(panel) = &mut *phase else { return Ok(outcome) };
    if !Arc::ptr_eq(panel, &generation) {
        return Ok(outcome);
    }
    drop(generation);
    if outcome.pasted {
        *phase = Phase::Closing;
        drop(phase);
        let _ = destroy(&window);
    } else {
        Arc::make_mut(panel).feedback = outcome.message;
        let generation = Arc::downgrade(panel);
        *phase = Phase::Feedback(Arc::clone(panel));
        drop(phase);
        show_feedback(window, generation);
    }
    Ok(outcome)
}

#[cfg(target_os = "macos")]
fn check_panel_focus(window: &WebviewWindow) -> Result<(), String> {
    if window.is_focused().map_err(|error| error.to_string())? {
        Ok(())
    } else {
        Err("Quick Entry lost focus before the selection was committed".into())
    }
}

#[cfg(target_os = "windows")]
fn transfer(
    window: &WebviewWindow,
    target: Arc<native::Target>,
    text: String,
) -> Result<SelectionOutcome, String> {
    let panel = window.clone();
    run_main(window.app_handle(), move || {
        windows_input::detach(&panel);
        panel.hide().map_err(|error| error.to_string())
    })??;
    // Windows 面板从未激活，因此只重新核对控件，避免在启动栏失焦后抢回已关闭的目标。
    // The Windows panel never activates. Verify the still-focused control without trying to revive a closed launcher.
    target.restore()?;
    Ok(write_and_paste(window, &target, &text))
}

#[cfg(target_os = "macos")]
fn transfer(
    window: &WebviewWindow,
    target: Arc<native::Target>,
    text: String,
) -> Result<SelectionOutcome, String> {
    let app = window.app_handle();
    let panel = window.clone();
    let activate_target = Arc::clone(&target);
    run_main(app, move || {
        check_panel_focus(&panel)?;
        activate_target.activate()?;
        panel.hide().map_err(|error| error.to_string())
    })??;

    // AppKit 跨应用激活是异步的。只在 ClipAnchor 仍为前台的短暂切换期间重试。
    // AppKit activates other apps asynchronously. Retry only while ClipAnchor is still foreground during the handoff.
    let text: Arc<str> = text.into();
    let deadline = std::time::Instant::now() + Duration::from_millis(150);
    loop {
        let panel = window.clone();
        let target = Arc::clone(&target);
        let text = Arc::clone(&text);
        let outcome = run_main(app, move || {
            target.restore()?;
            Ok::<_, String>(write_and_paste(&panel, &target, &text))
        })?;
        if outcome.as_ref().err().map(String::as_str) != Some(native::ACTIVATION_PENDING)
            || std::time::Instant::now() >= deadline
        {
            return outcome;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn write_and_paste(
    window: &WebviewWindow,
    target: &native::Target,
    text: &str,
) -> SelectionOutcome {
    #[cfg(target_os = "windows")]
    if text.contains('\0') {
        return SelectionOutcome { copied: false, pasted: false, message: Some("quickEntryWriteFailed") };
    }
    if let Err(error) = native::write_text(window, text) {
        log_issue(window.app_handle(), &error);
        return SelectionOutcome { copied: false, pasted: false, message: Some("quickEntryWriteFailed") };
    }
    let message = target.paste().err().map(|error| {
        log_issue(window.app_handle(), &error);
        "quickEntryCopied"
    });
    SelectionOutcome { copied: true, pasted: message.is_none(), message }
}

// 反馈条以无激活方式展示并在固定时长后按会话代际校验销毁；run_main 通过容量为 1 的通道将主线程闭包结果同步回传调用线程。
// Feedback banners appear without activation and destroy themselves after a timeout with generation checks; run_main synchronously returns main-thread closure results over a bounded channel.
fn show_feedback(window: WebviewWindow, generation: Weak<PanelPayload>) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        let panel = window.clone();
        let current = generation.clone();
        let result = run_main(window.app_handle(), move || {
            current.upgrade().map(|_| show_without_activation(&panel))
        });
        match result {
            Ok(None) => return,
            Ok(Some(Ok(()))) => thread::sleep(Duration::from_secs(3)),
            Ok(Some(Err(error))) | Err(error) => log_issue(window.app_handle(), &error),
        }
        let app = window.app_handle().clone();
        let _ = run_main(&app, move || {
            if generation.upgrade().is_some() {
                let _ = destroy(&window);
            }
        });
    });
}

#[cfg(target_os = "windows")]
fn show_without_activation(window: &WebviewWindow) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
    window
        .set_focusable(false)
        .map_err(|error| error.to_string())?;
    let hwnd = crate::window_control::native_window_hwnd(window)
        .ok_or("Cannot obtain the Quick Entry panel window")?;
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn show_without_activation(window: &WebviewWindow) -> Result<(), String> {
    use objc::{msg_send, runtime::Object, sel, sel_impl};
    window
        .set_focusable(false)
        .map_err(|error| error.to_string())?;
    let ns_window = window
        .ns_window()
        .map_err(|error| error.to_string())?
        .cast::<Object>();
    let _: () = unsafe { msg_send![ns_window, orderFrontRegardless] };
    Ok(())
}

pub(crate) fn run_main<T: Send + 'static>(
    app: &AppHandle,
    operation: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = send.send(operation());
    })
    .map_err(|error| error.to_string())?;
    receive.recv().map_err(|error| error.to_string())
}

fn reset(app: &AppHandle) {
    let state = app.state::<SessionState>();
    if let Ok(mut phase) = state.0.lock() {
        *phase = Phase::Idle;
    };
}

fn log_issue(app: &AppHandle, error: &str) {
    app_log::warn(&app.state::<AppState>().paths, "quick_entry", error);
}
