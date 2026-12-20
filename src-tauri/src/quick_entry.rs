use crate::{database, models::AppState};
use tauri::{State, WebviewWindow};

#[cfg(target_os = "windows")]
#[path = "quick_entry_windows_input.rs"]
mod windows_input;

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
pub fn create_quick_entry_from_favorite(
    record_id: String,
    state: State<'_, AppState>,
) -> Result<database::QuickEntry, String> {
    database::create_quick_entry_from_favorite(&state.paths, &record_id)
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

#[derive(Clone, serde::Serialize)]
pub struct PanelPayload {
    recent: Vec<database::QuickEntry>,
    entries: Vec<database::QuickEntry>,
    theme: String,
    animation_mode: String,
    locale: String,
    visible_rows: usize,
    non_activating: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    messages: Option<std::collections::HashMap<String, String>>,
}

#[derive(serde::Serialize)]
pub struct SelectionOutcome {
    copied: bool,
    pasted: bool,
    message: Option<String>,
}

#[tauri::command]
pub fn get_quick_entry_panel(
    window: WebviewWindow,
    system_locale: Option<String>,
) -> Result<PanelPayload, String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    return desktop::payload(&window, system_locale.as_deref());
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (window, system_locale);
        Err("Quick Entry is unavailable on this platform".into())
    }
}

#[tauri::command]
pub async fn select_quick_entry(
    id: String,
    window: WebviewWindow,
) -> Result<SelectionOutcome, String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    return tauri::async_runtime::spawn_blocking(move || desktop::select(window, &id))
        .await
        .map_err(|error| error.to_string())?;
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (id, window);
        Err("Quick Entry is unavailable on this platform".into())
    }
}

#[tauri::command]
pub fn cancel_quick_entry(window: WebviewWindow) -> Result<(), String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    return desktop::cancel(&window, false);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = window;
        Err("Quick Entry is unavailable on this platform".into())
    }
}

#[tauri::command]
pub async fn open_quick_entry_accessibility(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return tauri::async_runtime::spawn_blocking(move || {
        desktop::run_main(&app, crate::quick_entry_macos::open_accessibility_settings)
    })
    .await
    .map_err(|error| error.to_string())??;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Quick Entry Accessibility settings are available on macOS".into())
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) use desktop::{open, SessionState};

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(crate) fn open(_app: &tauri::AppHandle) {}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod desktop {
    #[cfg(target_os = "windows")]
    use super::windows_input;
    use super::{database, AppState, PanelPayload, SelectionOutcome, WebviewWindow};
    use crate::app_log;
    #[cfg(target_os = "macos")]
    use crate::quick_entry_macos as native;
    #[cfg(target_os = "windows")]
    use crate::quick_entry_windows as native;
    use std::{
        sync::{mpsc, Arc, Mutex},
        thread,
        time::Duration,
    };
    #[cfg(target_os = "macos")]
    use tauri::webview::PageLoadEvent;
    use tauri::{AppHandle, Manager, Size, WebviewUrl, WebviewWindowBuilder, WindowEvent};

    const LABEL: &str = "clipanchor-quick-entry";
    const PANEL_WIDTH: f64 = 360.0;
    const PANEL_FRAME_HEIGHT: f64 = 64.0;
    const ROW_HEIGHT: f64 = 30.0;
    const MAX_VISIBLE_ROWS: usize = 4;
    const ANCHOR_GAP: f64 = 6.0;

    #[derive(Default)]
    pub(crate) struct SessionState(Mutex<Phase>);

    #[derive(Default)]
    enum Phase {
        #[default]
        Idle,
        Opening,
        Active {
            target: Arc<native::Target>,
            panel: PanelPayload,
            focused: bool,
        },
        Committing,
        Feedback,
        Closing,
    }

    pub(crate) fn open(app: &AppHandle) {
        let state = app.state::<SessionState>();
        let Ok(mut phase) = state.0.lock() else {
            return;
        };
        if !matches!(*phase, Phase::Idle) {
            return;
        }
        *phase = Phase::Opening;
        drop(phase);

        let app = app.clone();
        thread::spawn(move || match open_session(&app) {
            Ok(true) => {}
            result => {
                if let Err(error) = result {
                    log_issue(&app, &error);
                }
                if let Some(window) = app.get_webview_window(LABEL) {
                    let _ = window.destroy();
                } else {
                    reset(&app);
                }
            }
        });
    }

    fn open_session(app: &AppHandle) -> Result<bool, String> {
        // 先捕获当前应用和文本控件，面板出现后仍能核对原始输入目标。
        // Capture the current app and text control first so the panel can verify the original input target.
        #[cfg(target_os = "windows")]
        let target = native::capture_target()?;
        #[cfg(target_os = "macos")]
        let target = run_main(app, native::capture_target)??;
        let Some(target) = target else {
            return Ok(false);
        };

        let state = app.state::<AppState>();
        let recent = database::list(&state.paths, "", "text", 2)?
            .into_iter()
            .filter_map(|record| {
                record.text_content.map(|text| database::QuickEntry {
                    id: format!("recent:{}", record.id),
                    text,
                })
            })
            .collect();
        let entries = database::list_quick_entries(&state.paths, Some(10))?
            .into_iter()
            .map(|entry| database::QuickEntry {
                id: format!("entry:{}", entry.id),
                text: entry.text,
            })
            .collect();
        let settings = state.settings.lock().map_err(|error| error.to_string())?;
        let panel = PanelPayload {
            recent,
            entries,
            theme: settings.theme.clone(),
            animation_mode: settings.animation_mode.clone(),
            locale: settings.locale.clone(),
            visible_rows: MAX_VISIBLE_ROWS,
            non_activating: cfg!(target_os = "windows"),
            messages: None,
        };
        drop(settings);

        let handle = app.clone();
        run_main(app, move || build_panel(&handle, Arc::new(target), panel))??;
        Ok(true)
    }

    fn build_panel(
        app: &AppHandle,
        target: Arc<native::Target>,
        mut panel: PanelPayload,
    ) -> Result<(), String> {
        let anchor = target.anchor();
        let (x, y, width, height, rows, scale) =
            panel_placement(app, anchor, panel.recent.len() + panel.entries.len())?;
        panel.visible_rows = rows;
        let state = app.state::<SessionState>();
        *state.0.lock().map_err(|error| error.to_string())? = Phase::Active {
            target,
            panel,
            focused: false,
        };

        crate::macos_native::prepare_background_popup(app);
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
        .focusable(!cfg!(target_os = "windows"));
        #[cfg(target_os = "macos")]
        let builder = builder.on_page_load(|window, event| {
            if event.event() == PageLoadEvent::Finished {
                // 页面事件发生时建窗可能尚未返回，从其他线程排队可让首次显示发生在建窗之后。
                // A page event can arrive during window creation. Queue from another thread so the first show follows creation.
                thread::spawn(move || {
                    let app = window.app_handle().clone();
                    let _ = run_main(&app, move || reveal(&window));
                });
            }
        });
        let window = builder.build().map_err(|error| error.to_string())?;
        let event_window = window.clone();
        window.on_window_event(move |event| handle_window_event(&event_window, event));
        crate::macos_native::configure_popup_for_current_space(&window);
        window
            .set_position(crate::popup::desktop_position(x, y))
            .map_err(|error| error.to_string())?;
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
        (left, top, right, bottom): (f64, f64, f64, f64),
        total: usize,
    ) -> Result<(f64, f64, f64, f64, usize, f64), String> {
        #[cfg(target_os = "windows")]
        let (work_left, work_top, work_width, work_height, scale) = {
            let monitor = app
                .monitor_from_point((left + right) / 2.0, (top + bottom) / 2.0)
                .map_err(|error| error.to_string())?
                .or(app.primary_monitor().map_err(|error| error.to_string())?)
                .ok_or("No screen is available for Quick Entry")?;
            let work = crate::popup::monitor_work_area(&monitor);
            (work.left, work.top, work.width, work.height, work.scale)
        };
        #[cfg(target_os = "macos")]
        let (work_left, work_top, work_width, work_height, scale) = {
            let _ = app;
            let (work_left, work_top, work_width, work_height) =
                native::work_area_for_anchor((left, top, right, bottom))?;
            (work_left, work_top, work_width, work_height, 1.0)
        };

        // 锚点与工作区使用同一坐标系。优先放在下方，必要时移到上方或减少可见行数。
        // Keep the anchor and work area in the same coordinates. Prefer below, moving above or showing fewer rows when needed.
        let width = (PANEL_WIDTH * scale).min(work_width);
        let work_bottom = work_top + work_height;
        let below_top = (bottom + ANCHOR_GAP * scale).clamp(work_top, work_bottom);
        let above_bottom = (top - ANCHOR_GAP * scale).clamp(work_top, work_bottom);
        let below_space = work_bottom - below_top;
        let above_space = above_bottom - work_top;
        let desired_rows = total.clamp(1, MAX_VISIBLE_ROWS);
        let desired_height = (PANEL_FRAME_HEIGHT + ROW_HEIGHT * desired_rows as f64) * scale;
        let below = below_space >= desired_height || below_space >= above_space;
        let space = if below { below_space } else { above_space };
        let rows = (((space / scale - PANEL_FRAME_HEIGHT) / ROW_HEIGHT).floor() as usize)
            .clamp(1, desired_rows);
        let height = ((PANEL_FRAME_HEIGHT + ROW_HEIGHT * rows as f64) * scale).min(work_height);
        let x = left.clamp(work_left, work_left + work_width - width);
        let y = (if below {
            below_top
        } else {
            above_bottom - height
        })
        .clamp(work_top, work_bottom - height);
        Ok((x, y, width, height, rows, scale))
    }

    #[cfg(target_os = "macos")]
    fn reveal(window: &WebviewWindow) {
        let app = window.app_handle();
        let state = app.state::<SessionState>();
        let active = state
            .0
            .lock()
            .is_ok_and(|phase| matches!(*phase, Phase::Active { .. }));
        if !active {
            return;
        }
        if let Err(error) = window.show().and_then(|_| window.set_focus()) {
            log_issue(app, &error.to_string());
            let _ = cancel(window, false);
        }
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
                let _ = cancel(window, true);
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = cancel(window, false);
            }
            WindowEvent::Destroyed => reset(window.app_handle()),
            _ => {}
        }
    }

    pub(super) fn payload(
        window: &WebviewWindow,
        system_locale: Option<&str>,
    ) -> Result<PanelPayload, String> {
        let state = window.app_handle().state::<SessionState>();
        let phase = state.0.lock().map_err(|error| error.to_string())?;
        let Phase::Active {
            panel,
            target: _target,
            ..
        } = &*phase
        else {
            return Err("No Quick Entry session is active".into());
        };
        let mut panel = panel.clone();
        #[cfg(target_os = "windows")]
        let target = Arc::clone(_target);
        drop(phase);
        let locale = if panel.locale == "auto" {
            system_locale.unwrap_or("auto")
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
        #[cfg(target_os = "windows")]
        {
            // 页面在订阅导航后请求载荷，此时才显示面板，原启动栏继续持有键盘焦点。
            // The page requests its payload after subscribing to navigation. Show it only then, leaving the launcher focused.
            let reveal = || {
                if !target.foreground_matches() {
                    return Err(
                        "The original input window lost focus before Quick Entry opened".into(),
                    );
                }
                windows_input::attach(
                    window,
                    target,
                    !panel.recent.is_empty() || !panel.entries.is_empty(),
                )?;
                show_without_activation(window)
            };
            if let Err(error) = reveal() {
                log_issue(window.app_handle(), &error);
                let _ = cancel(window, false);
                return Err(error);
            }
        }
        Ok(panel)
    }

    pub(super) fn cancel(window: &WebviewWindow, lost_focus: bool) -> Result<(), String> {
        let state = window.app_handle().state::<SessionState>();
        let mut phase = state.0.lock().map_err(|error| error.to_string())?;
        let should_close = match &*phase {
            Phase::Active { focused, .. } => !lost_focus || *focused,
            Phase::Feedback => !lost_focus,
            _ => false,
        };
        if should_close {
            *phase = Phase::Closing;
            drop(phase);
            #[cfg(target_os = "windows")]
            windows_input::detach(window);
            window.destroy().map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(super) fn select(window: WebviewWindow, id: &str) -> Result<SelectionOutcome, String> {
        let app = window.app_handle();
        let state = app.state::<SessionState>();
        let (target, text) = {
            let mut phase = state.0.lock().map_err(|error| error.to_string())?;
            let Phase::Active { target, panel, .. } = &*phase else {
                return Err("No Quick Entry session is active".into());
            };
            let item = panel
                .recent
                .iter()
                .chain(&panel.entries)
                .find(|item| item.id == id)
                .ok_or("Quick Entry selection not found")?;
            let selected = (Arc::clone(target), item.text.clone());
            // 激活原应用之前锁定提交状态，面板自己触发的失焦事件不会取消这次选择。
            // Enter the committing phase before activating the original app so our own focus change cannot cancel the selection.
            *phase = Phase::Committing;
            selected
        };

        let outcome = match transfer(&window, target, text) {
            Ok(outcome) => outcome,
            Err(error) => SelectionOutcome {
                copied: false,
                pasted: false,
                message: Some(error),
            },
        };
        if let Some(message) = outcome.message.as_deref() {
            log_issue(app, message);
        }
        if outcome.copied && !outcome.pasted {
            *state.0.lock().map_err(|error| error.to_string())? = Phase::Feedback;
            show_feedback(window.clone());
        } else {
            let _ = window.destroy();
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
        if text.contains('\0') {
            return Err("Windows clipboard text cannot contain a NUL character".into());
        }
        let panel = window.clone();
        run_main(window.app_handle(), move || {
            windows_input::detach(&panel);
            panel.hide().map_err(|error| error.to_string())
        })??;
        // Windows 面板从未激活，因此只重新核对控件，避免在启动栏失焦后抢回已关闭的目标。
        // The Windows panel never activates. Verify the still-focused control without trying to revive a closed launcher.
        target.restore()?;
        write_and_paste(window, &target, &text)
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
                write_and_paste(&panel, &target, &text)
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
    ) -> Result<SelectionOutcome, String> {
        // 只有确认原输入控件后才改剪贴板，粘贴失败仍保留已成功写入的正文。
        // Write the clipboard only after verifying the original field, keeping the text available if pasting fails.
        native::write_text(window, text)?;
        let failure = target.paste().err();
        Ok(SelectionOutcome {
            copied: true,
            pasted: failure.is_none(),
            message: failure,
        })
    }

    fn show_feedback(window: WebviewWindow) {
        thread::spawn(move || {
            // 先让页面处理已复制结果，再以不激活的方式显示短提示。
            // Give the page time to render the copied result before showing short feedback without activating it.
            thread::sleep(Duration::from_millis(50));
            let panel = window.clone();
            let result = run_main(window.app_handle(), move || show_without_activation(&panel));
            match result {
                Ok(Ok(())) => thread::sleep(Duration::from_secs(3)),
                Ok(Err(error)) | Err(error) => log_issue(window.app_handle(), &error),
            }
            let _ = window.destroy();
        });
    }

    #[cfg(target_os = "windows")]
    fn show_without_activation(window: &WebviewWindow) -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
        window
            .set_focusable(false)
            .map_err(|error| error.to_string())?;
        let hwnd = window.hwnd().map_err(|error| error.to_string())?;
        unsafe {
            ShowWindow(hwnd.0.cast(), SW_SHOWNOACTIVATE);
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

    pub(super) fn run_main<T: Send + 'static>(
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
}
