// macOS 辅助功能权限引导浮窗生命周期及按系统主/次版本分流（accessibility/device_control/system_override）的 IPC 命令。
// macOS Accessibility permission guide window lifecycle and IPC commands branched by OS version (accessibility/device_control/system_override).

use crate::{commands, macos_native, models::AppState, quick_entry, quick_entry_macos as native};
use std::collections::HashMap;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "clipanchor-accessibility-guide";
const WIDTH: f64 = 360.0;
const HEIGHT: f64 = 440.0;

fn pane(version: (isize, isize)) -> &'static str {
    match version {
        (major, _) if major < 27 => "accessibility",
        (27, 0..=2) => "device_control",
        _ => "system_override",
    }
}

pub(crate) fn uses_app_picker(version: (isize, isize)) -> bool {
    pane(version) == "system_override"
}

pub(crate) fn show(main: &WebviewWindow) -> Result<(), String> {
    let app = main.app_handle();
    if let Some(guide) = app.get_webview_window(LABEL) {
        macos_native::show_popup(&guide);
        return Ok(());
    }

    let monitor = main.current_monitor().map_err(|error| error.to_string())?
        .ok_or("No screen is available for the permission guide")?;
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let origin = area.position.to_logical::<f64>(scale);
    let size = area.size.to_logical::<f64>(scale);
    let guide = WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::App("index.html?view=accessibility-guide".into()),
    )
    .title("ClipAnchor")
    .inner_size(WIDTH, HEIGHT)
    .position(origin.x + (size.width - WIDTH - 16.0).max(0.0), origin.y + ((size.height - HEIGHT) / 2.0).max(0.0))
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .always_on_top(true)
    .visible_on_all_workspaces(true)
    .skip_taskbar(true)
    .visible(false)
    .focused(false)
    .build()
    .map_err(|error| error.to_string())?;
    macos_native::show_popup(&guide);
    Ok(())
}

#[derive(serde::Serialize)]
pub struct GuidePayload {
    trusted: bool,
    pane: &'static str,
    has_bundle: bool,
    shortcut: String,
    theme: String,
    locale: String,
    messages: Option<HashMap<String, String>>,
}

#[tauri::command]
pub fn get_accessibility_guide(
    system_locale: Option<String>,
    state: State<'_, AppState>,
) -> Result<GuidePayload, String> {
    let settings = state.settings.lock().map_err(|error| error.to_string())?;
    let mut guide = GuidePayload {
        trusted: native::accessibility_trusted(),
        pane: pane(native::macos_version()?),
        has_bundle: macos_native::current_app_bundle().is_some(),
        shortcut: settings.shortcuts.quick_entry.clone(),
        theme: settings.theme.clone(),
        locale: settings.locale.clone(),
        messages: None,
    };
    drop(settings);
    let locale = if guide.locale == "auto" {
        system_locale.as_deref().unwrap_or("auto")
    } else {
        &guide.locale
    };
    if let Some((code, messages)) = commands::window_language_pack(&state, locale, |key| key.starts_with("accessibilityGuide")) {
        guide.locale = code;
        guide.messages = Some(messages);
    }
    Ok(guide)
}

#[tauri::command]
pub fn is_accessibility_trusted() -> bool {
    native::accessibility_trusted()
}

#[tauri::command]
pub async fn show_accessibility_app(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_entry::run_main(&app, macos_native::reveal_current_app))
        .await
        .map_err(|error| error.to_string())??
}
