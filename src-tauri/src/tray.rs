// 系统托盘图标安装、菜单构建与刷新、暂停/隐私快捷切换及托盘文案中英回退逻辑。
// System tray installation, menu construction and refresh, pause/privacy toggles, and Chinese/English tray label fallback.

use crate::app_log;
use tauri::{AppHandle, Emitter, Manager, menu::{Menu, MenuItem}, tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent}};

#[cfg(target_os = "windows")]
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

pub fn install_tray(app: &AppHandle) -> tauri::Result<()> {
    let labels = tray_labels(app);
    let menu = build_tray_menu(app, &labels)?;
    let mut builder = TrayIconBuilder::with_id("clipanchor-tray")
        .tooltip(labels.tooltip)
        .menu(&menu)
        // Windows 用户通常期望左键打开主界面、右键打开菜单，因此这里关闭左键弹菜单以避免和唤醒窗口的行为冲突。
        // Windows users usually expect left click to open the app and right click to open the menu, so this disables left-click menus to avoid conflicting with window wake-up.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                if let Some(state) = app.try_state::<crate::models::AppState>() { app_log::info(&state.paths, "tray", "show menu clicked"); }
                // 托盘菜单统一走强激活入口，是为了修复 Windows 上 show 成功但窗口仍停在后台的问题。
                // The tray menu uses the strong activation path to fix Windows cases where show succeeds but the window stays behind other apps.
                let _ = crate::window_control::activate_main_window(app, false);
            }
            "privacy" | "pause" => {
                if let Some(state) = app.try_state::<crate::models::AppState>() {
                    // 托盘使用同一提交入口，保存失败时不发布看似成功的隐私状态。
                    // Tray actions share the commit path so persistence failures cannot publish a misleading privacy state.
                    let result = crate::settings::commit(state.inner(), |settings| {
                        if event.id.as_ref() == "pause" { settings.clipboard_paused = !settings.clipboard_paused; }
                        else {
                            settings.privacy_filter_mode = if settings.privacy_filter_mode == "off" { "light".into() } else { "off".into() };
                            settings.privacy_mode = settings.privacy_filter_mode != "off";
                        }
                    });
                    match result {
                        Ok(updated) => crate::commands::emit_settings(app, &updated),
                        Err(error) => {
                            app_log::warn(&state.paths, "settings", format!("Tray settings change failed: {}", error));
                            let _ = app.emit_to("main", "clipanchor-log", "Settings could not be saved; the previous state was preserved.");
                        }
                    }
                }
            }
            "quit" => {
                if let Some(state) = app.try_state::<crate::models::AppState>() { app_log::warn(&state.paths, "tray", "quit menu clicked"); }
                app.exit(0);
            },
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, .. } = event {
                if matches!(button, MouseButton::Left) {
                    if let Some(state) = tray.app_handle().try_state::<crate::models::AppState>() { app_log::info(&state.paths, "tray", "left click activated main window"); }
                    // 托盘左键/双击都可能由系统合并为点击事件，因此这里也使用同一个强激活入口。
                    // Left click and double click can be coalesced by the OS, so this uses the same strong activation path.
                    let _ = crate::window_control::activate_main_window(tray.app_handle(), false);
                }
                // 不能在右键弹出菜单的同一帧重建菜单，否则 Windows 会先打开旧菜单再因句柄替换而立即关闭。
                // Do not rebuild the menu on the same frame as a right-click, because Windows can open the old menu and then close it when its handle is replaced.
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    if let Some(state) = app.try_state::<crate::models::AppState>() { app_log::info(&state.paths, "tray", "tray installed"); }
    Ok(())
}

pub fn refresh_tray(app: &AppHandle) -> tauri::Result<()> {
    if let Some(tray) = app.tray_by_id("clipanchor-tray") {
        let labels = tray_labels(app);
        let menu = build_tray_menu(app, &labels)?;
        // 直接替换菜单而不是先传入 None，是为了兼容 Tauri v2 对 set_menu 泛型参数的推断，同时仍让托盘使用最新语言文本。
        // Replacing the menu directly instead of passing None keeps Tauri v2 generic inference valid while still applying the latest localized labels.
        tray.set_menu(Some(menu))?;
        let _ = tray.set_tooltip(Some(labels.tooltip));
    }
    Ok(())
}

fn build_tray_menu<R: tauri::Runtime>(app: &AppHandle<R>, labels: &TrayLabels) -> tauri::Result<Menu<R>> {
    let show = MenuItem::with_id(app, "show", labels.show.as_str(), true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", labels.pause.as_str(), true, None::<&str>)?;
    let privacy = MenuItem::with_id(app, "privacy", labels.privacy.as_str(), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", labels.quit.as_str(), true, None::<&str>)?;
    Menu::with_items(app, &[&show, &pause, &privacy, &quit])
}

struct TrayLabels {
    tooltip: &'static str,
    show: String,
    pause: String,
    privacy: String,
    quit: String,
}

fn tray_labels<R: tauri::Runtime>(app: &AppHandle<R>) -> TrayLabels {
    let settings = app.try_state::<crate::models::AppState>()
        .and_then(|state| state.settings.lock().ok().map(|settings| settings.clone()));
    let is_chinese = settings.as_ref().map(|settings| locale_is_chinese(&settings.locale)).unwrap_or_else(system_locale_is_chinese);
    let privacy_enabled = settings.as_ref().map(|settings| settings.privacy_filter_mode != "off").unwrap_or(true);
    let paused = settings.as_ref().map(|settings| settings.clipboard_paused).unwrap_or(false);
    let tooltip = match (is_chinese, paused) {
        (true, true) => "ClipAnchor — 已暂停",
        (false, true) => "ClipAnchor — paused",
        (_, false) => "ClipAnchor",
    };
    let pause = match (is_chinese, paused) {
        (true, true) => "恢复剪贴板监听".to_string(),
        (true, false) => "暂停剪贴板监听".to_string(),
        (false, true) => "Resume clipboard listening".to_string(),
        (false, false) => "Pause clipboard listening".to_string(),
    };
    match (is_chinese, privacy_enabled) {
        (true, true) => TrayLabels { tooltip, show: "显示 ClipAnchor".into(), pause, privacy: "关闭隐私过滤".into(), quit: "退出".into() },
        (true, false) => TrayLabels { tooltip, show: "显示 ClipAnchor".into(), pause, privacy: "开启隐私过滤".into(), quit: "退出".into() },
        (false, true) => TrayLabels { tooltip, show: "Show ClipAnchor".into(), pause, privacy: "Disable privacy filter".into(), quit: "Quit".into() },
        (false, false) => TrayLabels { tooltip, show: "Show ClipAnchor".into(), pause, privacy: "Enable privacy filter".into(), quit: "Quit".into() },
    }
}

fn has_chinese_language(locale: &str) -> bool {
    locale.split(['-', '_', '.']).next().is_some_and(|lang| lang.eq_ignore_ascii_case("zh"))
}

fn locale_is_chinese(locale: &str) -> bool {
    if has_chinese_language(locale) {
        return true;
    }
    if locale == "en" {
        return false;
    }
    // 自动语言要和系统 UI 语言一致，否则主界面是中文但托盘仍可能显示英文。
    // Auto language must follow the OS UI language, otherwise the main UI can be Chinese while the tray stays English.
    system_locale_is_chinese()
}

fn system_locale_is_chinese() -> bool {
    #[cfg(target_os = "windows")]
    {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        if (lang_id & 0x03ff) == 0x0004 {
            return true;
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(chinese) = objc::rc::autoreleasepool(|| unsafe {
        use objc::{msg_send, runtime::{Class, Object}, sel, sel_impl};
        let class = Class::get("NSLocale")?;
        let languages: *mut Object = msg_send![class, preferredLanguages];
        if languages.is_null() { return None; }
        let first: *mut Object = msg_send![languages, firstObject];
        if first.is_null() { return None; }
        let value: *const std::ffi::c_char = msg_send![first, UTF8String];
        if value.is_null() { return None; }
        Some(has_chinese_language(std::ffi::CStr::from_ptr(value).to_str().ok()?))
    }) {
        return chinese;
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.trim().is_empty())
        .is_some_and(|value| has_chinese_language(value.trim()))
}
