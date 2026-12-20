use crate::{app_log, models::{AppSettings, AppState, ClipItem, ClipKind}};
#[cfg(not(target_os = "linux"))]
use crate::settings;
use std::{thread, time::Duration};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, Position, Size, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(target_os = "linux"))]
use tauri::Monitor;

pub fn create_popup(app: &AppHandle, state: &AppState, item: &ClipItem, settings: &AppSettings) -> Result<(), String> {
    schedule_popup(app, state, item, settings, false)
}

pub fn create_pinned_popup(app: &AppHandle, state: &AppState, item: &ClipItem, settings: &AppSettings) -> Result<(), String> {
    schedule_popup(app, state, item, settings, true)
}

fn schedule_popup(app: &AppHandle, state: &AppState, item: &ClipItem, settings: &AppSettings, pinned: bool) -> Result<(), String> {
    app_log::info(&state.paths, "popup", format!("popup scheduled id={} pinned={}", item.id, pinned));
    let app_for_window = app.clone();
    let state_for_window = state.clone();
    let item_for_window = item.clone();
    let settings_for_window = settings.clone();

    // Tauri/WebView 窗口必须回到主线程创建，否则剪贴板监听线程直接建窗在 Windows 上可能出现不弹窗或 WebView 卡死。
    // Tauri/WebView windows must be created on the main thread; building them from the clipboard monitor thread can make Windows popups fail or freeze.
    let scheduled = app.run_on_main_thread(move || {
        if let Err(error) = build_popup_window(&app_for_window, &state_for_window, &item_for_window, &settings_for_window, pinned) {
            app_log::error(&state_for_window.paths, "popup", format!("popup creation failed id={}: {}", item_for_window.id, error));
            let _ = app_for_window.emit("clipanchor-log", format!("Popup creation failed: {}", error));
            if let Some(window) = app_for_window.get_webview_window(&popup_label(&item_for_window.id)) { let _ = window.close(); }
            // 异步建窗失败也必须释放临时引用，不能让没有窗口的图片永远留在磁盘。
            // Asynchronous window creation failures must release temporary references so windowless images cannot stay on disk forever.
            std::thread::spawn(move || { let _ = crate::resource_store::release_popup(&state_for_window, &item_for_window.id); });
        }
    }).map_err(|error| error.to_string());
    if scheduled.is_err() {
        // 连主线程队列都未接收时也不会触发 Destroyed，必须主动回收无窗口引用。
        // A rejected main-thread schedule cannot emit Destroyed, so release its windowless reference explicitly.
        let release_state = state.clone();
        let release_id = item.id.clone();
        std::thread::spawn(move || { let _ = crate::resource_store::release_popup(&release_state, &release_id); });
    }
    scheduled
}

fn build_popup_window(app: &AppHandle, state: &AppState, item: &ClipItem, settings: &AppSettings, pinned: bool) -> Result<(), String> {
    // 排队期间卡片可能已被用户关闭或去重回收，已释放的卡片不能再次创建窗口。
    // Cards may close or be deduplicated while queued; released cards must not recreate windows.
    if !state.temp_items.lock().map_err(|error| error.to_string())?.contains_key(&item.id) { return Ok(()); }
    // macOS 后台弹窗先切换为辅助应用策略，是为了让提示卡跟随当前 Space 而不是被 Dock 主应用状态固定在首个桌面。
    // macOS background popups switch to the accessory app policy first so hint cards follow the current Space instead of the Dock-backed main app Space.
    crate::macos_native::prepare_background_popup(app);
    prune_transient_popups(app, state, pinned)?;
    let (popup_width, popup_height) = popup_size_for_item(settings, item);
    #[cfg(not(target_os = "linux"))]
    let (popup_width, popup_height, position) = if let Some(monitor) = popup_anchor_monitor(app) {
        let area = monitor_work_area(&monitor);
        let popup_width = popup_width.clamp(260.0, (area.width / area.scale).max(260.0));
        let popup_height = popup_height.clamp(118.0, (area.height / area.scale).max(118.0));
        let offset = ((active_popup_count(app) % 6) as f64) * 20.0;
        let (x, y) = area.clamp_logical_offset(settings.popup_x + offset, settings.popup_y + offset, popup_width, popup_height);
        let position = desktop_position(area.left + x * area.scale, area.top + y * area.scale);
        (popup_width, popup_height, Some(position))
    } else {
        (popup_width, popup_height, None)
    };
    #[cfg(target_os = "linux")]
    let position = None;
    let label = popup_label(&item.id);
    let url = WebviewUrl::App(format!("index.html?view=popup&id={}", encode_query_component(&item.id)).into());

    if let Some(existing) = app.get_webview_window(&label) {
        app_log::info(&state.paths, "popup", format!("existing popup restored label={}", label));
        // 已存在弹窗时只恢复置顶，不主动抢焦点，避免打断用户当前正在输入的应用。
        // When a popup already exists, only restore top-most state without stealing focus from the active application.
        existing.set_always_on_top(true).map_err(|error| error.to_string())?;
        crate::macos_native::configure_popup_for_current_space(&existing);
        let _ = existing.show();
        return Ok(());
    }

    // 使用独立窗口承载每次复制的弹窗，保证新内容不会覆盖旧内容，也便于系统级置顶。
    // Each copy uses its own window so new content never replaces existing popups and can stay always-on-top.
    // 窗口创建时就启用原生可缩放性，是为了避免用户刚点击 Pin 后角标已出现但后端尚未切换 resizable 导致拖拽失效。
    // Native resizability is enabled from creation so the handle cannot appear before the backend has made the window resizable.
    let builder = WebviewWindowBuilder::new(app, label.clone(), url)
        .title(label.clone())
        .inner_size(popup_width, popup_height)
        .min_inner_size(260.0, 118.0);
    let window = builder
        .decorations(false)
        // 透明窗口是弹窗圆角生效的原生前提；仅靠 CSS 圆角无法裁掉 WebView 宿主窗口的直角底板。
        // A transparent native window is required for popup corners; CSS radius alone cannot clip the square WebView host surface.
        .transparent(true)
        .shadow(false)
        .resizable(true)
        .focused(false)
        .always_on_top(true)
        // 弹窗窗口声明为所有工作区可见，是为了让 macOS 全屏 Space 中的复制提示不被限制到主窗口所在桌面。
        // The popup is declared visible on all workspaces so macOS fullscreen Space hints are not confined to the main window's desktop.
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .build()
        .map_err(|error| error.to_string())?;
    // 关闭原生阴影后再裁剪窗口，是因为 Windows 的无边框阴影会额外画出 1px 白色直角边框。
    // Native shadow is disabled before clipping because Windows borderless shadows can draw an extra 1px white square border.
    let release_state = state.clone();
    let release_id = item.id.clone();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            let release_state = release_state.clone();
            let release_id = release_id.clone();
            std::thread::spawn(move || { let _ = crate::resource_store::release_popup(&release_state, &release_id); });
        }
    });
    let _ = window.set_shadow(false);
    crate::macos_native::configure_popup_for_current_space(&window);
    // 显示前应用桌面坐标，Windows 使用目标显示器的实际像素和原点。
    // Apply the desktop position before showing the window, using the destination monitor's actual pixels and origin on Windows.
    if let Some(position) = position {
        window.set_position(position).map_err(|error| error.to_string())?;
        #[cfg(target_os = "windows")]
        // 跨屏移动后按目标 DPI 还原逻辑尺寸，裁切使用的尺寸才与实际窗口一致。
        // Set the logical size on the destination DPI so the work-area calculation matches the actual window.
        window.set_size(LogicalSize::new(popup_width, popup_height)).map_err(|error| error.to_string())?;
    }
    apply_native_popup_shape(&window);
    if pinned {
        // 历史记录回放需要一出生就是置顶态，同时启用原生可缩放性，让前端角标能调用系统级 resize 拖拽而不是高频手动改尺寸。
        // History replay must be born pinned and resizable so the frontend corner can use OS-level resize dragging instead of high-frequency manual resizing.
        window.set_always_on_top(true).map_err(|error| error.to_string())?;
        window.set_resizable(true).map_err(|error| error.to_string())?;
    }
    let placement = match position {
        Some(Position::Physical(position)) => format!("{},{}", position.x, position.y),
        Some(Position::Logical(position)) => format!("{:.0},{:.0}", position.x, position.y),
        None if cfg!(target_os = "linux") => "compositor".to_string(),
        None => "system default".to_string(),
    };
    app_log::info(&state.paths, "popup", format!("popup window built label={} size={:.0}x{:.0} placement={}", label, popup_width, popup_height, placement));
    delayed_show_popup(app, &popup_label(&item.id), pinned, position);
    Ok(())
}

fn delayed_show_popup(app: &AppHandle, label: &str, pinned: bool, position: Option<Position>) {
    let handle = app.clone();
    let label = label.to_string();
    thread::spawn(move || {
        // 先让 WebView 完成初始导航再显示窗口，是为了减少历史记录 Pin 弹窗短暂白屏甚至卡住的概率。
        // The window is shown after the first WebView navigation window has a moment to settle, reducing white or frozen popups from history pinning.
        thread::sleep(Duration::from_millis(if pinned { 260 } else { 120 }));
        let ui_handle = handle.clone();
        let label_for_show = label.clone();
        let _ = handle.run_on_main_thread(move || {
            if let Some(window) = ui_handle.get_webview_window(&label_for_show) {
                // 支持精确定位的平台在显示前后各应用一次坐标，是为了避免窗口映射阶段产生可见跳动；Linux 则由合成器负责落点。
                // Platforms with exact positioning apply coordinates around mapping to avoid a visible jump, while Linux leaves placement to the compositor.
                if let Some(position) = position {
                    let _ = window.set_position(position);
                }
                let _ = window.set_shadow(false);
                crate::macos_native::configure_popup_for_current_space(&window);
                let _ = window.show();
                if let Some(position) = position {
                    let _ = window.set_position(position);
                }
                // 显示后再次应用圆角 Region，是为了覆盖 WebView2 首次显示时重建底层窗口导致的裁剪丢失。
                // The rounded region is reapplied after show to survive WebView2 recreating its backing window during first paint.
                apply_native_popup_shape(&window);
            }
        });
    });
}

pub fn popup_position_supported() -> bool {
    !cfg!(target_os = "linux")
}



fn apply_native_popup_shape(window: &tauri::WebviewWindow) {
    // 弹窗仍使用原生 Region 裁剪，是因为小型置顶窗口没有主界面的隐藏缩放边框问题，可以稳定保留既有圆角效果。
    // Popups still use native Region clipping because small always-on-top windows do not have the main UI's hidden resize-border artifact and can keep the existing radius.
    crate::window_shape::apply_clipanchor_radius(window);
}

pub fn close_popup(app: &AppHandle, id: &str) -> Result<(), String> {
    if let Some(state) = app.try_state::<AppState>() { app_log::info(&state.paths, "popup", format!("close window by id={}", id)); }
    if let Some(window) = app.get_webview_window(&popup_label(id)) {
        window.close().map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub fn pin_popup(app: &AppHandle, id: &str) -> Result<(), String> {
    if let Some(state) = app.try_state::<AppState>() { app_log::info(&state.paths, "popup", format!("pin window by id={}", id)); }
    if let Some(window) = app.get_webview_window(&popup_label(id)) {
        window.set_always_on_top(true).map_err(|error| error.to_string())?;
        // Pin 后启用原生可缩放性，是为了让右下角角标走系统级 resize 拖拽，避免前端逐帧调用后端 resize 导致鼠标跟随延迟。
        // Pinned popups enable native resizability so the lower-right handle uses OS-level resize dragging instead of per-frame backend resize calls.
        window.set_resizable(true).map_err(|error| error.to_string())?;
        apply_native_popup_shape(&window);
    }
    Ok(())
}

pub fn resize_popup(app: &AppHandle, id: &str, width: f64, height: f64) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(&popup_label(id)) {
        let width = width.clamp(260.0, 720.0);
        let height = height.clamp(118.0, 520.0);
        // 调整的是窗口本身尺寸而不是内容缩放，是为了让用户拖动弹窗右下角时获得接近原生应用的尺寸反馈。
        // The window itself is resized rather than only scaling content so the custom lower-right handle feels like a native resize control.
        window.set_size(Size::Logical(LogicalSize { width, height })).map_err(|error| error.to_string())?;
        apply_native_popup_shape(&window);
    }
    Ok(())
}


pub fn refresh_popup_shape(app: &AppHandle, id: &str) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(&popup_label(id)) {
        // 原生缩放结束后刷新窗口裁剪，是为了保持 Windows 圆角 Region 与最新尺寸一致，而不是在拖动过程中高频刷新。
        // The native clipping region is refreshed after resizing settles so Windows corners match the latest size without high-frequency redraws during drag.
        apply_native_popup_shape(&window);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn save_position(_app: &AppHandle, state: &AppState, _x: f64, _y: f64) -> Result<(), String> {
    // Linux 设置页已隐藏定位功能；后端仍接受旧客户端调用但不写入无效坐标，以避免迁移后产生误导状态。
    // The Linux settings UI hides positioning; the backend still accepts legacy calls but does not persist ineffective coordinates, avoiding misleading migrated state.
    app_log::warn(&state.paths, "settings", "popup anchor save ignored because Linux compositor placement is not controllable");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn save_position(app: &AppHandle, state: &AppState, x: f64, y: f64) -> Result<(), String> {
    app_log::info(&state.paths, "settings", format!("save popup anchor requested: {:.0},{:.0}", x, y));
    let settings_snapshot = state.settings.lock().map_err(|error| error.to_string())?.clone();
    let (popup_width, popup_height) = popup_size(&settings_snapshot);
    let monitor = popup_anchor_monitor(app).ok_or_else(|| "No monitor available for popup placement".to_string())?;
    let (safe_x, safe_y) = monitor_work_area(&monitor).clamp_logical_offset(x, y, popup_width.max(260.0), popup_height.max(118.0));
    let updated = settings::commit(state, |settings| {
        settings.popup_x = safe_x;
        settings.popup_y = safe_y;
    })?;
    crate::commands::emit_settings(app, &updated);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn popup_anchor_monitor(app: &AppHandle) -> Option<Monitor> {
    // 设置地图保存的是屏幕内的偏移，用主窗口所在屏幕解释这些坐标。
    // The settings map saves offsets within a screen, so resolve them against the main window's monitor.
    app.get_webview_window("main")
        .and_then(|window| window.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

#[cfg(not(target_os = "linux"))]
pub(crate) struct MonitorWorkArea {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) scale: f64,
}

#[cfg(not(target_os = "linux"))]
impl MonitorWorkArea {
    fn clamp_logical_offset(&self, x: f64, y: f64, width: f64, height: f64) -> (f64, f64) {
        let x = if x.is_finite() { x } else { 24.0 };
        let y = if y.is_finite() { y } else { 24.0 };
        (
            x.clamp(0.0, (self.width / self.scale - width).max(0.0)),
            y.clamp(0.0, (self.height / self.scale - height).max(0.0)),
        )
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn monitor_work_area(monitor: &Monitor) -> MonitorWorkArea {
    let area = monitor.work_area();
    // Tauri 用物理值报告工作区。Windows 桌面坐标保留物理值，macOS 转回全局逻辑点。
    // Tauri reports a physical work area. Keep desktop coordinates physical on Windows and convert to global logical points on macOS.
    let scale = if cfg!(target_os = "windows") { monitor.scale_factor() } else { 1.0 };
    let position_scale = scale / monitor.scale_factor();
    MonitorWorkArea {
        left: f64::from(area.position.x) * position_scale,
        top: f64::from(area.position.y) * position_scale,
        width: f64::from(area.size.width) * position_scale,
        height: f64::from(area.size.height) * position_scale,
        scale,
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn desktop_position(x: f64, y: f64) -> Position {
    Position::Physical(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32))
}

#[cfg(target_os = "macos")]
pub(crate) fn desktop_position(x: f64, y: f64) -> Position {
    Position::Logical(tauri::LogicalPosition::new(x, y))
}

// Linux 不提供可保存的绝对弹窗锚点，因此通用定位尺寸仅在支持应用控制坐标的平台参与编译，避免 Linux 产生未使用函数警告。
// Linux does not expose a persistable absolute popup anchor, so this positioning size helper is compiled only where application-controlled coordinates are supported.
#[cfg(not(target_os = "linux"))]
fn popup_size(settings: &AppSettings) -> (f64, f64) {
    let scale = (settings.popup_scale_percent as f64).clamp(50.0, 200.0) / 100.0;
    let base_width = if settings.popup_width.is_finite() { settings.popup_width.clamp(280.0, 520.0) } else { 340.0 };
    let base_height = if settings.popup_height.is_finite() { settings.popup_height.clamp(160.0, 360.0) } else { 220.0 };
    // 设置页的位置地图仍使用通用尺寸，是为了让用户保存的默认锚点不会随某一次复制内容类型跳变。
    // The settings position map keeps using the generic size so the saved anchor does not jump because of one copied content type.
    (base_width * scale, base_height * scale)
}

fn popup_size_for_item(settings: &AppSettings, item: &ClipItem) -> (f64, f64) {
    let scale = (settings.popup_scale_percent as f64).clamp(50.0, 200.0) / 100.0;
    let base_width = if settings.popup_width.is_finite() { settings.popup_width.clamp(280.0, 520.0) } else { 340.0 };
    let (base_height, max_height) = match item.kind {
        ClipKind::Image => (150.0, 248.0),
        ClipKind::File | ClipKind::Mixed => {
            let rows = ((item.file_paths.len().max(1) as f64) / 2.0).ceil();
            let content_height = 82.0 + rows.min(9.0) * 50.0;
            let default_height = if settings.popup_height.is_finite() { settings.popup_height.clamp(160.0, 360.0) } else { 220.0 };
            // 文件弹窗保留设置中的默认初始高度，是为了少量文件也有舒适边距；这不是最小值，用户 Pin 后仍可继续缩小窗口。
            // File popups keep the configured default initial height so small selections have comfortable margins; this is not a minimum because pinned windows remain resizable.
            (content_height.max(default_height), 500.0)
        }
        ClipKind::Text => (estimate_text_popup_height(item, base_width), 360.0),
    };
    // 初始高度按内容估算，是为了让隐藏按钮成为覆盖层而不是看起来给按钮预留一块空白区域。
    // The initial height is content-based so hidden actions behave like an overlay instead of looking like reserved blank space.
    (base_width * scale, base_height.clamp(112.0, max_height) * scale)
}

fn estimate_text_popup_height(item: &ClipItem, base_width: f64) -> f64 {
    let text = item.text_content.as_deref().unwrap_or(&item.summary);
    let usable_width = (base_width - 32.0).max(220.0);
    let chars_per_line = (usable_width / 8.6).floor().max(24.0);
    let wrapped_lines = text.lines().map(|line| {
        let count = line.chars().count().max(1) as f64;
        (count / chars_per_line).ceil().max(1.0)
    }).sum::<f64>().max(1.0);
    // 文本高度用轻量估算而不等前端回传尺寸，是为了复制后首帧就贴近内容，避免底部出现明显空带。
    // Text height is estimated without a frontend roundtrip so the first frame fits the content and avoids a visible bottom blank band.
    48.0 + wrapped_lines.min(7.0) * 20.0
}

fn prune_transient_popups(app: &AppHandle, state: &AppState, incoming_pinned: bool) -> Result<(), String> {
    if incoming_pinned {
        return Ok(());
    }
    let candidates = {
        let guard = state.temp_items.lock().map_err(|error| error.to_string())?;
        guard.iter()
            .filter(|(_, item)| !item.is_pinned)
            .map(|(id, item)| (id.clone(), item.created_at.clone()))
            .collect::<Vec<_>>()
    };
    if candidates.len() <= 8 {
        return Ok(());
    }
    let mut ordered = candidates;
    ordered.sort_by(|a, b| a.1.cmp(&b.1));
    for (id, _) in ordered.into_iter().take(3) {
        // 未置顶弹窗过多时先回收最旧的临时窗口，是为了避免 Windows WebView 同时创建过多置顶小窗导致白屏或卡死。
        // Old transient popups are recycled when too many are open to avoid Windows WebView freezes from too many always-on-top windows.
        let _ = close_popup(app, &id);
        crate::resource_store::release_popup(state, &id)?;
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn active_popup_count(app: &AppHandle) -> usize {
    // 只根据当前仍然存在的弹窗计算堆叠偏移，是为了让所有未钉住弹窗消失后新弹窗回到用户保存的默认位置。
    // The stack offset is based only on currently existing popup windows so a new popup returns to the saved default position after previous temporary popups disappear.
    app.webview_windows().keys().filter(|label| label.starts_with("clipanchor-popup-")).count()
}

fn popup_label(id: &str) -> String {
    format!("clipanchor-popup-{}", id)
}


fn encode_query_component(value: &str) -> String {
    value.bytes().map(|byte| {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            _ => format!("%{:02X}", byte),
        }
    }).collect::<Vec<_>>().join("")
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn popup_position_fits_a_scaled_work_area_with_negative_origin() {
        let area = MonitorWorkArea { left: -2400.0, top: 60.0, width: 2400.0, height: 1440.0, scale: 1.5 };
        let (x, y) = area.clamp_logical_offset(1600.0, 1000.0, 340.0, 220.0);
        assert_eq!((x, y), (1260.0, 740.0));
        assert_eq!(
            desktop_position(area.left + x * area.scale, area.top + y * area.scale),
            Position::Physical(tauri::PhysicalPosition::new(-510, 1170)),
        );
    }
}
