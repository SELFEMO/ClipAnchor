// 管理受支持平台的全局快捷键注册、Windows 轮询后备与 Linux 历史配置清理。
// Manages global shortcut registration on supported platforms, the Windows polling fallback, and legacy Linux cleanup.
use crate::{
    app_log,
    models::{ShortcutConflictPayload, ShortcutSettings},
    settings,
};
#[cfg(target_os = "windows")]
use std::{collections::HashSet, sync::{Mutex, OnceLock}, thread, time::Duration};
#[cfg(target_os = "linux")]
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

// 报告当前平台是否启用全局快捷键能力（Linux 因桌面授权碎片化而关闭）。
// Reports whether global shortcuts are enabled on the current platform (disabled on Linux due to fragmented desktop authorization).
pub(crate) fn global_shortcuts_supported() -> bool {
    !cfg!(target_os = "linux")
}

// 定义可绑定到全局快捷键的应用动作；QuickEntry 仅在 Windows 与 macOS 启用。
// Defines application actions bindable to global shortcuts; QuickEntry is enabled only on Windows and macOS.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ShortcutAction {
    TogglePinService,
    ToggleHistoryService,
    ToggleMainWindow,
    EnterLightMode,
    ToggleThemeMode,
    ToggleClipboardPause,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    QuickEntry,
}

// 记录 Windows 轮询线程启动标志与原生注册失败后交由轮询接管的键集合。
// Tracks Windows polling-thread startup and bindings handed off to polling after native registration failure.
#[cfg(target_os = "windows")]
static WINDOWS_FALLBACK_STARTED: OnceLock<()> = OnceLock::new();
#[cfg(target_os = "windows")]
static WINDOWS_FALLBACK_BINDINGS: OnceLock<Mutex<HashSet<NormalizedChord>>> = OnceLock::new();

// 构建 Tauri 全局快捷键插件，仅在按下事件时按当前设置快照匹配并派发动作。
// Builds the Tauri global-shortcut plugin, matching and dispatching actions against the current settings snapshot on key press only.
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new().with_handler(|app, shortcut, event| {
        if event.state != ShortcutState::Pressed {
            return;
        }
        let Some(state) = app.try_state::<crate::models::AppState>() else { return; };
        app_log::info(
            &state.paths,
            "shortcut",
            "native shortcut event received",
        );
        let settings_snapshot = match state.settings.lock() {
            Ok(guard) => guard.clone(),
            Err(error) => {
                app_log::warn(
                    &state.paths,
                    "shortcut",
                    format!("native shortcut event ignored because settings lock is poisoned: {}", error),
                );
                return;
            }
        };
        let Some(action) = action_for_pressed_shortcut(&settings_snapshot.shortcuts, shortcut) else {
            app_log::warn(
                &state.paths,
                "shortcut",
                "native shortcut event did not match current settings",
            );
            return;
        };
        if let Err(error) = handle_action(app, &state, action) {
            app_log::warn(
                &state.paths,
                "shortcut",
                format!("native shortcut action {:?} failed: {}", action, error),
            );
        }
    }).build()
}

// 将设置中的快捷键同步到当前平台后端；Linux 仅清理历史配置而不启用监听。
// Synchronizes configured shortcuts with the current platform backend; Linux only cleans up legacy entries without enabling listeners.
pub fn sync_shortcuts(app: &AppHandle, shortcuts: &ShortcutSettings) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = shortcuts;
        let _ = app.global_shortcut().unregister_all();
        if let Some(state) = app.try_state::<crate::models::AppState>() {
            let mut cleanup_errors = Vec::new();
            if let Err(error) = remove_linux_gnome_fallback_shortcuts(&state.paths) {
                cleanup_errors.push(error);
            }
            remove_legacy_linux_dbus_activation_service(&state.paths);
            let trigger_dir = linux_trigger_dir(&state.paths.data);
            if trigger_dir.exists() {
                if let Err(error) = fs::remove_dir_all(&trigger_dir) {
                    cleanup_errors.push(format!(
                        "cannot remove retired Linux shortcut relay directory {}: {}",
                        trigger_dir.display(),
                        error
                    ));
                }
            }
            if cleanup_errors.is_empty() {
                // Linux 不再初始化全局快捷键，是为了避免不同 Wayland 门户、GNOME 版本和桌面安全策略造成“设置存在但按键不生效”的错误预期。
                // Linux no longer initializes global shortcuts because differing Wayland portals, GNOME versions, and desktop security policies can expose settings without delivering key events.
                app_log::info(
                    &state.paths,
                    "shortcut",
                    "Linux global shortcuts disabled by platform policy; legacy registrations cleaned",
                );
                return Ok(());
            }
            app_log::warn(
                &state.paths,
                "shortcut",
                format!(
                    "Linux global shortcuts remain disabled; legacy cleanup was incomplete: {}",
                    cleanup_errors.join("; ")
                ),
            );
            return Ok(());
        }
        return Ok(());
    }

    #[cfg(not(target_os = "linux"))]
    {
        let manager = app.global_shortcut();
        manager.unregister_all().map_err(|error| error.to_string())?;
        let mut errors = Vec::new();
        #[cfg(target_os = "windows")]
        let mut failed_bindings = HashSet::new();
        #[cfg(target_os = "windows")]
        let mut fallback_errors = Vec::new();
        for (_, shortcut) in shortcut_entries(shortcuts) {
            let chord = NormalizedChord::new(shortcut);
            match chord.parse_shortcut() {
                Ok(parsed) => {
                    if let Err(error) = manager.register(parsed) {
                        #[cfg(target_os = "windows")]
                        if key_code_from_name(&chord.key).is_some() {
                            failed_bindings.insert(chord);
                            fallback_errors.push(format!("{}: {}", shortcut, error));
                            continue;
                        }
                        errors.push(format!("{}: {}", shortcut, error));
                    }
                }
                Err(error) => errors.push(format!("{}: {}", shortcut, error)),
            }
        }

        // 已注册的组合只由原生回调执行；后备集合随每次同步替换，避免同一次按键反向切换两次。
        // Registered bindings execute only through native callbacks; replace the fallback set on every sync to prevent two opposite toggles from one press.
        #[cfg(target_os = "windows")]
        {
            *WINDOWS_FALLBACK_BINDINGS.get_or_init(|| Mutex::new(HashSet::new())).lock().map_err(|error| error.to_string())? = failed_bindings;
            if !fallback_errors.is_empty() {
                ensure_windows_keyboard_fallback(app.clone());
                if let Some(state) = app.try_state::<crate::models::AppState>() {
                    app_log::warn(
                        &state.paths,
                        "shortcut",
                        format!("Windows polling fallback enabled: {}", fallback_errors.join("; ")),
                    );
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        // 仅当所有失败键均能被轮询后备映射时，后备启动才可视作同步成功；上面已对不支持键返回 Err。
        // Starting the fallback counts as a successful sync only when every failed binding maps to the polling fallback; unsupported keys already returned Err above.
        #[cfg(target_os = "windows")]
        if !fallback_errors.is_empty() {
            return Ok(());
        }
        if let Some(state) = app.try_state::<crate::models::AppState>() {
            app_log::info(
                &state.paths,
                "shortcut",
                "native global shortcut backend accepted all registrations",
            );
        }
        Ok(())
    }
}

// 从 GNOME custom-keybindings 中移除 ClipAnchor 管理的旧版快捷方式并重置对应子项。
// Removes legacy ClipAnchor-managed entries from GNOME custom-keybindings and resets their child schemas.
#[cfg(target_os = "linux")]
pub(crate) fn remove_linux_gnome_fallback_shortcuts(
    log_paths: &crate::paths::DataPaths,
) -> Result<(), String> {
    if !linux_supports_gnome_custom_shortcuts() {
        return Ok(());
    }
    if ensure_linux_gsettings_schema().is_err() {
        return Ok(());
    }

    let existing = linux_read_custom_shortcut_paths().unwrap_or_default();
    let (managed, retained): (Vec<_>, Vec<_>) = existing
        .into_iter()
        .partition(|path| linux_is_managed_custom_shortcut_path(path));
    if managed.is_empty() {
        return Ok(());
    }
    linux_gsettings_set(
        LINUX_MEDIA_KEYS_SCHEMA,
        "custom-keybindings",
        &gvariant_string_array(&retained),
    )?;

    // 从总列表移除后再重置每个旧子项，可释放组合键并防止后续桌面会话重新加载已经废弃的桥接命令。
    // Resetting each legacy child after removing it from the shared list releases the combinations and prevents later sessions from restoring obsolete bridge commands.
    for path in &managed {
        let schema = format!("{}:{}", LINUX_CUSTOM_KEY_SCHEMA, path);
        let output = Command::new("gsettings")
            .arg("reset-recursively")
            .arg(&schema)
            .output();
        if let Ok(output) = output {
            if !output.status.success() {
                app_log::warn(
                    log_paths,
                    "shortcut",
                    format!(
                        "legacy GNOME shortcut entry could not be reset: path={} detail={}",
                        path,
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                );
            }
        }
    }
    thread::sleep(Duration::from_millis(260));
    app_log::info(
        log_paths,
        "shortcut",
        format!(
            "removed {} GNOME GSettings compatibility shortcut entries",
            managed.len()
        ),
    );
    Ok(())
}

// 在当前快捷键配置中查找与原生按键事件匹配的动作。
// Looks up the configured action matching a native shortcut press event.
fn action_for_pressed_shortcut(shortcuts: &ShortcutSettings, pressed: &Shortcut) -> Option<ShortcutAction> {
    if shortcut_matches(&shortcuts.toggle_pin_service, pressed) {
        Some(ShortcutAction::TogglePinService)
    } else if shortcut_matches(&shortcuts.toggle_history_service, pressed) {
        Some(ShortcutAction::ToggleHistoryService)
    } else if shortcut_matches(&shortcuts.toggle_main_window, pressed) {
        Some(ShortcutAction::ToggleMainWindow)
    } else if shortcut_matches(&shortcuts.enter_light_mode, pressed) {
        Some(ShortcutAction::EnterLightMode)
    } else if shortcut_matches(&shortcuts.toggle_theme_mode, pressed) {
        Some(ShortcutAction::ToggleThemeMode)
    } else if shortcut_matches(&shortcuts.toggle_clipboard_pause, pressed) {
        Some(ShortcutAction::ToggleClipboardPause)
    } else {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if shortcut_matches(&shortcuts.quick_entry, pressed) {
            return Some(ShortcutAction::QuickEntry);
        }
        None
    }
}

// 执行快捷键动作：窗口/快捷入口直接调用对应模块，开关类动作经 settings::commit 原子持久化并广播。
// Executes a shortcut action: window/quick-entry calls its module directly, while toggles commit atomically via settings::commit and broadcast.
fn handle_action(app: &AppHandle, state: &crate::models::AppState, action: ShortcutAction) -> Result<(), String> {
    app_log::info(&state.paths, "shortcut", format!("shortcut action: {:?}", action));
    match action {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        ShortcutAction::QuickEntry => {
            crate::quick_entry::open(app);
            return Ok(());
        }
        ShortcutAction::ToggleMainWindow => return toggle_main_window(app),
        ShortcutAction::EnterLightMode => return crate::window_control::hide_main_window(app, crate::window_control::HideReason::Lite),
        ShortcutAction::ToggleThemeMode => {}
        ShortcutAction::ToggleClipboardPause => {}
        ShortcutAction::TogglePinService | ShortcutAction::ToggleHistoryService => {}
    }

    let system_is_dark = action == ShortcutAction::ToggleThemeMode
        && app.get_webview_window("main").ok_or("Main window unavailable")?
            .theme().map_err(|error| error.to_string())? == tauri::Theme::Dark;
    let updated = settings::commit(state, |settings| {
        match action {
            ShortcutAction::TogglePinService => settings.pin_service_enabled = !settings.pin_service_enabled,
            ShortcutAction::ToggleHistoryService => settings.history_service_enabled = !settings.history_service_enabled,
            ShortcutAction::ToggleThemeMode => {
                let dark = settings.theme == "dark" || (settings.theme == "system" && system_is_dark);
                settings.theme = if dark { "light".into() } else { "dark".into() };
            }
            ShortcutAction::ToggleClipboardPause => settings.clipboard_paused = !settings.clipboard_paused,
            ShortcutAction::ToggleMainWindow | ShortcutAction::EnterLightMode => {}
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            ShortcutAction::QuickEntry => {}
        }
    })?;
    // 快捷键与界面共享原子提交和脱敏广播，避免保存失败或凭据跨窗口暴露。
    // Shortcuts share atomic commits and redacted broadcasts with the UI to prevent failed saves or cross-window credential exposure.
    crate::commands::emit_settings(app, &updated);
    Ok(())
}

// 若主窗口当前聚焦则常规隐藏，否则通过强激活入口显示并置前。
// Hides the main window when focused; otherwise shows and focuses it through the strong activation path.
fn toggle_main_window(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_focused().map_err(|error| error.to_string())? {
            return crate::window_control::hide_main_window(app, crate::window_control::HideReason::Regular);
        }
    }
    // 快捷键唤醒与托盘菜单共享同一个强激活入口，是为了避免隐藏窗口只能 show 不能置前的 Windows 边缘情况。
    // Shortcut wake shares the same strong activation path as the tray menu to avoid Windows edge cases where a hidden window shows but does not come forward.
    crate::window_control::activate_main_window(app, true)
}

// 将配置字符串解析后与原生 Shortcut 事件比较是否等价。
// Parses a configured binding string and checks equality with a native Shortcut event.
fn shortcut_matches(configured: &str, pressed: &Shortcut) -> bool {
    NormalizedChord::new(configured).parse_shortcut().is_ok_and(|shortcut| &shortcut == pressed)
}

// 按 '+' 拆分并规范化修饰键顺序、单字母大小写与常见导航键别名，确保冲突检测与原生注册同源一致。
// Splits on '+' and normalizes modifier order, letter casing, and navigation aliases so conflict checks and registration share one source.
#[derive(Clone, Eq, Hash, PartialEq)]
struct NormalizedChord {
    modifiers: Vec<String>,
    key: String,
}

impl NormalizedChord {
    fn new(value: &str) -> Self {
        let value = value.trim();
        let (prefix, key) = if let Some(prefix) = value.strip_suffix("++") {
            (prefix, "Plus")
        } else {
            value.rsplit_once('+').unwrap_or(("", value))
        };
        let mut modifiers = prefix.split_terminator('+')
            .map(|token| canonical_shortcut_token(token.trim()))
            .collect::<Vec<_>>();
        modifiers.sort_by_key(|token| match token.as_str() {
            "Ctrl" => 0,
            "Meta" => 1,
            "Alt" => 2,
            "Shift" => 3,
            _ => 4,
        });
        modifiers.dedup();
        Self { modifiers, key: canonical_shortcut_token(key.trim()) }
    }

    fn canonical(&self) -> String {
        self.modifiers.iter().chain([&self.key]).map(String::as_str).collect::<Vec<_>>().join("+")
    }

    fn conflict_key(&self) -> Result<String, String> {
        let parsed = self.parse_shortcut()?;
        if cfg!(target_os = "linux") {
            Ok(self.canonical().to_ascii_lowercase())
        } else {
            Ok(parsed.into_string())
        }
    }

    // 将规范化后的组合键转换为 tauri_plugin_global_shortcut::Shortcut。
    // Converts a normalized chord into a tauri_plugin_global_shortcut::Shortcut.
    fn parse_shortcut(&self) -> Result<Shortcut, String> {
        let mut native = String::new();
        for token in &self.modifiers {
            native.push_str(if token == "Meta" { "Super" } else { token });
            native.push('+');
        }
        native.push_str(if self.key == "Plus" { "Equal" } else { &self.key });
        Shortcut::try_from(native.as_str()).map_err(|error| error.to_string())
    }
}

fn canonical_shortcut_token(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "ctrl" | "control" => "Ctrl".into(),
        "shift" => "Shift".into(),
        "alt" | "option" => "Alt".into(),
        "meta" | "command" | "cmd" | "super" | "win" | "windows" => "Meta".into(),
        "commandorcontrol" | "commandorctrl" | "cmdorctrl" | "cmdorcontrol" =>
            if cfg!(target_os = "macos") { "Meta".into() } else { "Ctrl".into() },
        "esc" | "escape" => "Esc".into(),
        "up" | "arrowup" => "Up".into(),
        "down" | "arrowdown" => "Down".into(),
        "left" | "arrowleft" => "Left".into(),
        "right" | "arrowright" => "Right".into(),
        "enter" | "return" => "Enter".into(),
        "delete" | "del" => "Delete".into(),
        "insert" | "ins" => "Insert".into(),
        "plus" | "equal" | "=" => "Plus".into(),
        _ => token.to_ascii_uppercase(),
    }
}


// 返回当前平台参与校验与注册的 (配置键, 绑定字符串) 列表。
// Returns the (config key, binding string) entries validated and registered on the current platform.
fn shortcut_entries(shortcuts: &ShortcutSettings) -> impl IntoIterator<Item = (&'static str, &str)> {
    [
        ("toggle_pin_service", shortcuts.toggle_pin_service.as_str()),
        ("toggle_history_service", shortcuts.toggle_history_service.as_str()),
        ("toggle_main_window", shortcuts.toggle_main_window.as_str()),
        ("enter_light_mode", shortcuts.enter_light_mode.as_str()),
        ("toggle_theme_mode", shortcuts.toggle_theme_mode.as_str()),
        ("toggle_clipboard_pause", shortcuts.toggle_clipboard_pause.as_str()),
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        ("quick_entry", shortcuts.quick_entry.as_str()),
    ]
}

// validate_shortcut_settings 严格拒绝无效或重复绑定；detect_shortcut_conflicts 返回供设置页展示的全部冲突项。
// validate_shortcut_settings rejects invalid or duplicate bindings; detect_shortcut_conflicts returns all conflicts for display in Settings.
pub(crate) fn validate_shortcut_settings(shortcuts: &ShortcutSettings) -> Result<(), String> {
    let mut seen = Vec::new();
    for (_, value) in shortcut_entries(shortcuts) {
        let normalized = NormalizedChord::new(value).conflict_key().map_err(|_| format!("Invalid shortcut: {}", value))?;
        if seen.contains(&normalized) {
            return Err(format!("Shortcut conflict: {}", value));
        }
        seen.push(normalized);
    }
    Ok(())
}

pub(crate) fn detect_shortcut_conflicts(
    shortcuts: &ShortcutSettings,
) -> Vec<ShortcutConflictPayload> {
    let entries = shortcut_entries(shortcuts);
    let mut conflicts = Vec::new();
    let mut normalized_entries = Vec::new();

    for (shortcut_key, value) in entries {
        let Ok(normalized) = NormalizedChord::new(value).conflict_key() else {
            conflicts.push(ShortcutConflictPayload {
                shortcut_key: shortcut_key.to_string(),
                shortcut: value.to_string(),
                kind: "invalid".to_string(),
                source: "ClipAnchor".to_string(),
            });
            continue;
        };
        normalized_entries.push((shortcut_key, value, normalized));
    }

    for (index, (shortcut_key, value, normalized)) in normalized_entries.iter().enumerate() {
        if normalized_entries
            .iter()
            .enumerate()
            .any(|(other_index, (_, _, other))| other_index != index && other == normalized)
        {
            conflicts.push(ShortcutConflictPayload {
                shortcut_key: (*shortcut_key).to_string(),
                shortcut: (*value).to_string(),
                kind: "duplicate".to_string(),
                source: "ClipAnchor".to_string(),
            });
        }
    }

    conflicts
}

// 定位升级时需移除的旧版 Linux 快捷键触发目录。
// Locates the legacy Linux shortcut trigger directory for removal during upgrades.
#[cfg(target_os = "linux")]
fn linux_trigger_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("runtime").join("shortcut-triggers")
}

// 确认旧 D-Bus 激活文件属于 ClipAnchor 后再删除。
// Removes the legacy D-Bus activation file after confirming it belongs to ClipAnchor.
#[cfg(target_os = "linux")]
fn remove_legacy_linux_dbus_activation_service(log_paths: &crate::paths::DataPaths) {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".local").join("share"))
        });
    let Some(data_home) = data_home else {
        return;
    };
    let service_path = data_home
        .join("dbus-1")
        .join("services")
        .join("com.clipanchor.Shortcuts.service");
    let Ok(content) = fs::read_to_string(&service_path) else {
        return;
    };
    if !content.contains("Name=com.clipanchor.Shortcuts") {
        return;
    }

    // 旧 D-Bus 激活文件会在应用退出后尝试拉起已经废弃的服务入口；仅在确认是 ClipAnchor 自身文件时删除，避免触碰用户的其他服务配置。
    // The legacy D-Bus activation file can relaunch an obsolete service entry after exit; it is removed only after confirming ownership so unrelated user services are never touched.
    match fs::remove_file(&service_path) {
        Ok(()) => app_log::info(
            log_paths,
            "shortcut",
            format!(
                "removed legacy Linux shortcut D-Bus activation service at {}",
                service_path.display()
            ),
        ),
        Err(error) => app_log::warn(
            log_paths,
            "shortcut",
            format!(
                "legacy Linux shortcut D-Bus activation service could not be removed: path={} detail={}",
                service_path.display(),
                error
            ),
        ),
    }
}

// 清理旧版快捷键时使用的 GNOME MediaKeys 和自定义快捷键 schema。
// GNOME MediaKeys and custom keybinding schemas used to clean up legacy shortcuts.
#[cfg(target_os = "linux")]
const LINUX_MEDIA_KEYS_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
#[cfg(target_os = "linux")]
const LINUX_CUSTOM_KEY_SCHEMA: &str =
    "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";

#[cfg(target_os = "linux")]
fn linux_supports_gnome_custom_shortcuts() -> bool {
    let desktop = [
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        std::env::var("XDG_SESSION_DESKTOP").unwrap_or_default(),
        std::env::var("DESKTOP_SESSION").unwrap_or_default(),
    ]
    .join(":")
    .to_ascii_lowercase();
    // 这里只在 GNOME 家族桌面写入 gsettings，避免在 KDE 等 Wayland 会话中误用不存在的 GNOME schema。
    // gsettings is used only for the GNOME desktop family so KDE and other Wayland sessions are not sent through schemas they do not provide.
    desktop.contains("gnome")
        || desktop.contains("ubuntu")
        || desktop.contains("unity")
        || desktop.contains("cinnamon")
}

// 清理前检查 GNOME schema，并通过 gsettings 和 GVariant 数组读写自定义快捷键列表。
// Checks GNOME schemas before cleanup and uses gsettings and GVariant arrays to read and update the custom keybinding list.
#[cfg(target_os = "linux")]
fn ensure_linux_gsettings_schema() -> Result<(), String> {
    let fixed = Command::new("gsettings")
        .arg("list-schemas")
        .output()
        .map_err(|error| format!("gsettings is unavailable: {}", error))?;
    if !fixed.status.success() {
        return Err(command_error("gsettings list-schemas", &fixed));
    }
    let fixed_schemas = String::from_utf8_lossy(&fixed.stdout);
    if !fixed_schemas
        .lines()
        .any(|line| line.trim() == LINUX_MEDIA_KEYS_SCHEMA)
    {
        return Err("GNOME media-key schema is unavailable on this desktop environment".to_string());
    }

    let relocatable = Command::new("gsettings")
        .arg("list-relocatable-schemas")
        .output()
        .map_err(|error| format!("cannot inspect relocatable gsettings schemas: {}", error))?;
    if !relocatable.status.success() {
        return Err(command_error(
            "gsettings list-relocatable-schemas",
            &relocatable,
        ));
    }
    let relocatable_schemas = String::from_utf8_lossy(&relocatable.stdout);
    // 自定义快捷键 schema 是可重定位 schema；使用专用列表检测才能避免在 Ubuntu 上把实际存在的能力误判为缺失。
    // The custom-keybinding schema is relocatable; checking the dedicated list prevents Ubuntu from treating an available capability as missing.
    if !relocatable_schemas
        .lines()
        .any(|line| line.trim() == LINUX_CUSTOM_KEY_SCHEMA)
    {
        return Err(
            "GNOME custom-keybinding schema is unavailable on this desktop environment"
                .to_string(),
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_is_managed_custom_shortcut_path(path: &str) -> bool {
    if path.starts_with(
        "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/clipanchor-",
    ) {
        return true;
    }

    let schema = format!("{}:{}", LINUX_CUSTOM_KEY_SCHEMA, path);
    let name = linux_gsettings_get(&schema, "name")
        .ok()
        .and_then(|value| first_gvariant_string(&value))
        .unwrap_or_default();
    if name.starts_with("ClipAnchor:") {
        return true;
    }

    let command = linux_gsettings_get(&schema, "command")
        .ok()
        .and_then(|value| first_gvariant_string(&value))
        .unwrap_or_default();
    command.contains("--clipanchor-shortcut=")
        || command.contains("--clipanchor-trigger-file=")
}

#[cfg(target_os = "linux")]
fn linux_read_custom_shortcut_paths() -> Result<Vec<String>, String> {
    let output = Command::new("gsettings")
        .args([
            "get",
            LINUX_MEDIA_KEYS_SCHEMA,
            "custom-keybindings",
        ])
        .output()
        .map_err(|error| format!("cannot read GNOME custom shortcuts: {}", error))?;
    if !output.status.success() {
        return Err(command_error("gsettings get custom-keybindings", &output));
    }
    Ok(parse_gvariant_string_array(
        &String::from_utf8_lossy(&output.stdout),
    ))
}

#[cfg(target_os = "linux")]
fn linux_gsettings_set(schema: &str, key: &str, value: &str) -> Result<(), String> {
    let output = Command::new("gsettings")
        .args(["set", schema, key, value])
        .output()
        .map_err(|error| format!("cannot update Linux shortcut setting: {}", error))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(command_error(
            &format!("gsettings set {} {}", schema, key),
            &output,
        ))
    }
}

#[cfg(target_os = "linux")]
fn linux_gsettings_get(schema: &str, key: &str) -> Result<String, String> {
    let output = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .map_err(|error| format!("cannot read Linux shortcut setting: {}", error))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(command_error(
            &format!("gsettings get {} {}", schema, key),
            &output,
        ))
    }
}

#[cfg(target_os = "linux")]
fn first_gvariant_string(value: &str) -> Option<String> {
    parse_gvariant_string_array(value).into_iter().next()
}

#[cfg(target_os = "linux")]
fn command_error(label: &str, output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    if detail.is_empty() {
        format!("{} failed with status {}", label, output.status)
    } else {
        format!("{} failed: {}", label, detail)
    }
}

#[cfg(target_os = "linux")]
fn gvariant_string(value: &str) -> String {
    format!(
        "'{}'",
        value.replace('\\', "\\\\").replace('\'', "\\'")
    )
}

#[cfg(target_os = "linux")]
fn gvariant_string_array(values: &[String]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| gvariant_string(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

#[cfg(target_os = "linux")]
fn parse_gvariant_string_array(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quote = None::<char>;
    let mut escaped = false;

    for character in value.chars() {
        match quote {
            None if character == '\'' || character == '"' => {
                quote = Some(character);
                current.clear();
            }
            None => {}
            Some(_) if escaped => {
                current.push(character);
                escaped = false;
            }
            Some(_) if character == '\\' => escaped = true,
            Some(active_quote) if character == active_quote => {
                quote = None;
                result.push(current.clone());
            }
            Some(_) => current.push(character),
        }
    }

    result
}

// 启动一次性 70ms 轮询线程，仅对原生注册失败且可映射到 Win32 虚拟键的组合调用 GetAsyncKeyState 检测边沿触发。
// Spawns a one-shot 70ms polling thread calling GetAsyncKeyState for edge-triggered detection only on bindings that failed native registration and map to Win32 virtual keys.
#[cfg(target_os = "windows")]
fn ensure_windows_keyboard_fallback(app: AppHandle) {
    if WINDOWS_FALLBACK_STARTED.set(()).is_err() {
        return;
    }
    thread::spawn(move || {
        let mut active = HashSet::new();
        loop {
            thread::sleep(Duration::from_millis(70));
            let Some(state) = app.try_state::<crate::models::AppState>() else { continue; };
            let failed = match WINDOWS_FALLBACK_BINDINGS.get().unwrap().lock() {
                Ok(bindings) => bindings.clone(),
                Err(error) => {
                    app_log::warn(&state.paths, "shortcut", format!("fallback lock poisoned: {}", error));
                    return;
                }
            };
            if failed.is_empty() {
                active.clear();
                continue;
            }
            let shortcuts = match state.settings.lock() {
                Ok(guard) => guard.shortcuts.clone(),
                Err(error) => {
                    app_log::warn(&state.paths, "shortcut", format!("settings lock poisoned: {}", error));
                    return;
                }
            };
            let candidates = [
                (ShortcutAction::TogglePinService, shortcuts.toggle_pin_service.as_str()),
                (ShortcutAction::ToggleHistoryService, shortcuts.toggle_history_service.as_str()),
                (ShortcutAction::ToggleMainWindow, shortcuts.toggle_main_window.as_str()),
                (ShortcutAction::EnterLightMode, shortcuts.enter_light_mode.as_str()),
                (ShortcutAction::ToggleThemeMode, shortcuts.toggle_theme_mode.as_str()),
                (ShortcutAction::ToggleClipboardPause, shortcuts.toggle_clipboard_pause.as_str()),
                (ShortcutAction::QuickEntry, shortcuts.quick_entry.as_str()),
            ];
            let mut currently_down = HashSet::new();
            for (action, shortcut) in candidates {
                let chord = NormalizedChord::new(shortcut);
                if failed.contains(&chord) && windows_shortcut_is_down(&chord) {
                    let binding = (action, chord);
                    if !active.contains(&binding) {
                        let app = app.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let state = app.state::<crate::models::AppState>();
                            if let Err(error) = handle_action(&app, state.inner(), action) {
                                app_log::warn(&state.paths, "shortcut", format!("fallback action {:?} failed: {}", action, error));
                            }
                        });
                    }
                    currently_down.insert(binding);
                }
            }
            active = currently_down;
        }
    });
}

#[cfg(target_os = "windows")]
fn windows_shortcut_is_down(chord: &NormalizedChord) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN,
    };
    const KEY_DOWN_MASK: i16 = i16::MIN;
    let has = |name: &str| chord.modifiers.iter().any(|token| token == name);
    let Some(key) = key_code_from_name(&chord.key) else { return false; };
    // SAFETY: GetAsyncKeyState 仅接收整型虚拟键码且无指针解引用；按高位掩码 i16::MIN (0x8000) 判断按键当前是否按下。
    // SAFETY: GetAsyncKeyState takes an integer virtual-key code with no pointer dereference; mask i16::MIN (0x8000) tests whether the key is currently down.
    unsafe {
        let down = |key| (GetAsyncKeyState(key) & KEY_DOWN_MASK) != 0;
        modifiers_match(has("Ctrl"), has("Shift"), has("Alt"), has("Meta"),
            down(VK_CONTROL.into()), down(VK_SHIFT.into()), down(VK_MENU.into()),
            down(VK_LWIN.into()) || down(VK_RWIN.into())) && down(key)
    }
}

// 精确比较修饰键状态，避免较长组合同时触发其较短子组合。
// Match modifier states exactly so a longer chord cannot also trigger its shorter subset.
#[cfg(any(target_os = "windows", test))]
fn modifiers_match(ctrl: bool, shift: bool, alt: bool, meta: bool, actual_ctrl: bool, actual_shift: bool, actual_alt: bool, actual_meta: bool) -> bool {
    (ctrl, shift, alt, meta) == (actual_ctrl, actual_shift, actual_alt, actual_meta)
}

#[cfg(target_os = "windows")]
fn key_code_from_name(name: &str) -> Option<i32> {
    let upper = name.to_ascii_uppercase();
    if upper.len() == 1 {
        let byte = upper.as_bytes()[0];
        if byte.is_ascii_alphanumeric() {
            return Some(byte as i32);
        }
    }
    match upper.as_str() {
        "PLUS" => Some(windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_OEM_PLUS.into()),
        "ESC" => Some(0x1B),
        "SPACE" => Some(0x20),
        "TAB" => Some(0x09),
        "ENTER" => Some(0x0D),
        "BACKSPACE" => Some(0x08),
        "DELETE" => Some(0x2E),
        "INSERT" => Some(0x2D),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PAGEUP" => Some(0x21),
        "PAGEDOWN" => Some(0x22),
        "UP" => Some(0x26),
        "DOWN" => Some(0x28),
        "LEFT" => Some(0x25),
        "RIGHT" => Some(0x27),
        _ if upper.starts_with('F') => upper[1..].parse::<i32>().ok().filter(|n| (1..=24).contains(n)).map(|n| 0x70 + n - 1),
        _ => None,
    }
}

// 覆盖修饰键精确匹配与默认/重复快捷键校验的纯逻辑单元测试。
// Pure unit tests covering exact modifier matching and default/duplicate shortcut validation.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ShortcutSettings;

    #[test]
    fn fallback_rejects_extra_modifiers_and_requires_meta() {
        assert!(modifiers_match(true, false, false, false, true, false, false, false));
        assert!(!modifiers_match(true, false, false, false, true, true, false, false));
        assert!(!modifiers_match(false, false, false, true, false, false, false, false));
    }

    #[test]
    fn accepts_unique_default_shortcuts_including_pause() {
        let shortcuts = ShortcutSettings::default();
        assert_eq!(shortcuts.toggle_clipboard_pause, "Ctrl+Shift+S");
        assert!(validate_shortcut_settings(&shortcuts).is_ok());
    }

    #[test]
    fn rejects_duplicate_pause_and_theme_shortcuts() {
        let mut shortcuts = ShortcutSettings::default();
        shortcuts.toggle_clipboard_pause = shortcuts.toggle_theme_mode.clone();
        let error = validate_shortcut_settings(&shortcuts).unwrap_err();
        assert!(error.to_ascii_lowercase().contains("conflict"));
    }
}
