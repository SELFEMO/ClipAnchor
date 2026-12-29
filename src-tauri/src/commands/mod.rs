mod window;
mod i18n;
mod history;
mod update;

pub use window::*;
pub use i18n::*;
pub use history::*;
pub use update::*;

use crate::{app_log, autostart, models::{AppSettings, AppState, BootstrapPayload, PathPayload, PlatformCapabilities, ShortcutConflictPayload, ShortcutSettings}, popup, settings};
use std::{fs, path::Path, process::Command};
use tauri::{AppHandle, Emitter, Manager, State};
use std::sync::atomic::Ordering;

#[tauri::command]
// ACL 已限制凭据命令仅主窗口可调，后端仍显式核验窗口 label 作为纵深防御；弹窗 bootstrap 必须保持脱敏视图。
// ACL restricts credential commands to the main window, and the backend re-checks the label for defense in depth; popup bootstraps stay redacted.
pub fn get_bootstrap(window: tauri::WebviewWindow, state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let is_popup = window.label().starts_with("clipanchor-popup-");
    let settings = state.settings.lock().map_err(|error| error.to_string())?.clone();
    let mut payload = serde_json::to_value(BootstrapPayload {
        settings: settings.clone(),
        paths: PathPayload {
            data: state.paths.data.to_string_lossy().to_string(),
            database: state.paths.database.to_string_lossy().to_string(),
            resources: state.paths.resources.to_string_lossy().to_string(),
            locales: state.paths.locales.to_string_lossy().to_string(),
            logs: state.paths.logs.to_string_lossy().to_string(),
        },
        capabilities: PlatformCapabilities {
            platform: std::env::consts::OS.to_string(),
            // Linux 桌面尤其是 Wayland 不允许应用可靠指定顶层窗口坐标，因此前端必须隐藏会产生错误预期的定位入口。
            // Linux desktops, especially Wayland, do not let apps reliably choose top-level window coordinates, so the UI must hide a control that would create a false promise.
            popup_position_supported: popup::popup_position_supported(),
            // Linux 桌面对全局快捷键的授权与实现差异较大；显式关闭能力可让前端像弹窗定位一样隐藏不可靠的入口。
            // Linux desktop authorization and global-shortcut implementations vary widely; disabling the capability lets the frontend hide the unreliable entry just like popup positioning.
            global_shortcuts_supported: crate::shortcut::global_shortcuts_supported(),
        },
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        startup_issues: state.startup_issues.lock().map_err(|error| error.to_string())?.clone(),
    }).map_err(|error| error.to_string())?;
    if is_popup {
        payload["settings"] = popup_settings(&settings);
        payload["paths"] = serde_json::json!({});
        payload["startup_issues"] = serde_json::json!([]);
    }
    #[cfg(target_os = "macos")]
    if window.label() == "main" {
        payload["capabilities"]["quick_entry_accessibility_trusted"] = crate::quick_entry_macos::accessibility_trusted().into();
    }
    Ok(payload)
}

#[tauri::command]
pub fn check_shortcut_conflicts(
    shortcuts: ShortcutSettings,
) -> Result<Vec<ShortcutConflictPayload>, String> {
    if !crate::shortcut::global_shortcuts_supported() {
        // Linux 不展示快捷键设置，因此也不执行无意义的系统冲突探测，避免触发桌面环境兼容逻辑。
        // Linux does not expose shortcut settings, so system conflict probing is skipped to avoid invoking desktop-integration compatibility paths.
        return Ok(Vec::new());
    }
    // 冲突扫描是只读诊断，独立于保存流程运行；这样默认组合一打开设置页就能提示，而不会先修改系统快捷键。
    // Conflict scanning is read-only and separate from saving, so default bindings can warn immediately when Settings opens without first changing OS shortcuts.
    Ok(crate::shortcut::detect_shortcut_conflicts(&shortcuts))
}

// 凭据从模型序列化中排除，弹窗再只接收显示字段，防止事件绕过命令权限边界。
// Credentials are excluded from model serialization and popups receive only display fields so events cannot bypass command boundaries.
fn popup_settings(settings: &AppSettings) -> serde_json::Value {
    serde_json::json!({
        "settings_epoch": settings.settings_epoch,
        "theme": settings.theme, "locale": settings.locale,
        "ui_scale_percent": settings.ui_scale_percent,
        "popup_scale_percent": settings.popup_scale_percent,
        "auto_hide_actions": settings.auto_hide_actions,
        "auto_destroy_seconds": settings.auto_destroy_seconds,
        "animation_mode": settings.animation_mode
    })
}

pub(crate) fn emit_settings(app: &AppHandle, settings: &AppSettings) {
    let _ = app.emit_to("main", "clipanchor-settings-changed", settings);
    let popup_settings = popup_settings(settings);
    for (label, _) in app.webview_windows() {
        if label.starts_with("clipanchor-popup-") {
            let _ = app.emit_to(label, "clipanchor-settings-changed", &popup_settings);
        }
    }
    let _ = crate::tray::refresh_tray(app);
}

#[tauri::command]
pub fn save_settings(patch: settings::SettingsPatch, app: AppHandle, state: State<'_, AppState>) -> Result<AppSettings, String> {
    // 与捕获共用写入顺序，让暂停确认后不再出现使用旧设置的延迟提交。
    // Sharing the capture write order prevents delayed commits using old settings after a pause has been acknowledged.
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    for (key, range) in [("ui_scale_percent", 50..=200), ("auto_destroy_seconds", 2..=60), ("history_limit", 0..=10_000)] {
        if patch.0.get(key).and_then(serde_json::Value::as_u64).is_some_and(|value| !range.contains(&value)) {
            return Err(format!("Setting value out of range: {}", key));
        }
    }
    for key in ["popup_x", "popup_y"] {
        if let Some(value) = patch.0.get(key).and_then(serde_json::Value::as_f64) { validate_popup_coordinate(value)?; }
    }
    let previous = state.settings.lock().map_err(|error| error.to_string())?.clone();
    let mut next = settings::merge_patch(&previous, patch)?;
    if !crate::shortcut::global_shortcuts_supported() { next.shortcuts = previous.shortcuts.clone(); }
    validate_shortcuts(&next)?;
    let shortcuts_changed = crate::shortcut::global_shortcuts_supported() && previous.shortcuts != next.shortcuts;
    let autostart_changed = previous.auto_start != next.auto_start;
    if shortcuts_changed {
        if let Err(error) = crate::shortcut::sync_shortcuts(&app, &next.shortcuts) {
            if let Err(restore) = crate::shortcut::sync_shortcuts(&app, &previous.shortcuts) {
                return Err(format!("{}; previous shortcuts could not be restored: {}", error, restore));
            }
            return Err(error);
        }
    }
    let persistence = (|| {
        if autostart_changed {
            autostart::apply_with_data(next.auto_start, &state.paths.root, &state.paths.data)?;
        }
        settings::save(&state.paths, &next)
    })();
    if let Err(error) = persistence {
        let mut failures = Vec::new();
        if shortcuts_changed {
            if let Err(restore) = crate::shortcut::sync_shortcuts(&app, &previous.shortcuts) { failures.push(format!("shortcut restore failed: {}", restore)); }
        }
        if autostart_changed {
            if let Err(restore) = autostart::apply_with_data(previous.auto_start, &state.paths.root, &state.paths.data) { failures.push(format!("autostart restore failed: {}", restore)); }
        }
        return Err(if failures.is_empty() { error } else { format!("{}; {}", error, failures.join("; ")) });
    }
    let mut guard = state.settings.lock().map_err(|error| error.to_string())?;
    if settings::capture_settings_changed(&previous, &next) { state.capture_epoch.fetch_add(1, Ordering::SeqCst); }
    next.settings_epoch = previous.settings_epoch.saturating_add(1);
    *guard = next.clone();
    drop(guard);
    drop(_storage);
    if previous.dock_visibility != next.dock_visibility {
        crate::window_control::apply_open_dock_policy(&app, next.dock_visibility);
    }
    emit_settings(&app, &next);
    Ok(next)
}

fn validate_popup_coordinate(value: f64) -> Result<(), String> {
    if !value.is_finite() || value < 0.0 { return Err("Invalid popup position".into()); }
    Ok(())
}

const MAX_CREDENTIAL_BYTES: usize = 4096;

#[tauri::command]
// ACL 已限制凭据命令仅主窗口可调，后端仍显式核验窗口 label 作为纵深防御；弹窗 bootstrap 必须保持脱敏视图。
// ACL restricts credential commands to the main window, and the backend re-checks the label for defense in depth; popup bootstraps stay redacted.
pub fn set_translation_credential(provider: String, value: String, window: tauri::WebviewWindow, app: AppHandle, state: State<'_, AppState>) -> Result<AppSettings, String> {
    if window.label() != "main" { return Err("credentialMainWindowOnly".into()); }
    if !matches!(provider.as_str(), "uapis" | "mymemory") { return Err("translationApiInvalid".into()); }
    if value.len() > MAX_CREDENTIAL_BYTES { return Err("credentialTooLong".into()); }
    if value.chars().any(char::is_control) { return Err("credentialInvalid".into()); }
    let _storage = state.storage_lock.lock().map_err(|_| "credentialChangeFailed")?;
    let mut guard = state.settings.lock().map_err(|_| "credentialChangeFailed")?;
    let mut next = guard.clone();
    if value.trim().is_empty() { next.translation_api_keys.remove(&provider); }
    else { next.translation_api_keys.insert(provider, value.trim().to_string()); }
    next.translation_api_key = next.translation_api_keys.get(&next.translation_api_provider).cloned().unwrap_or_default();
    // 安全存储不可用时明确保留会话凭据，不把密钥写入普通配置或错误详情。
    // When secure storage is unavailable retain an explicit session credential rather than writing secrets to settings or error details.
    next.credential_warning = match crate::secrets::save_translation_keys(&state.paths, &next.translation_api_keys) {
        Ok(()) => String::new(),
        Err(reason) => reason.into(),
    };
    settings::normalize_translation_settings(&mut next, false);
    settings::refresh_credential_metadata(&mut next);
    if next.credential_warning.is_empty() {
        // 安全存储已验证成功后再移除旧配置中的明文，迁移失败时原始凭据仍可恢复。
        // Remove plaintext from legacy settings only after secure storage verifies successfully, preserving recovery when migration fails.
        if let Err(_) = settings::save(&state.paths, &next) {
            next.credential_warning = crate::secrets::CLEANUP_FAILED.into();
        }
    }
    next.settings_epoch = guard.settings_epoch.saturating_add(1);
    *guard = next.clone();
    drop(guard);
    drop(_storage);
    emit_settings(&app, &next);
    Ok(next)
}

#[tauri::command]
pub fn set_autostart(enabled: bool, app: AppHandle, state: State<'_, AppState>) -> Result<AppSettings, String> {
    save_settings(settings::SettingsPatch(serde_json::json!({"auto_start": enabled})), app, state)
}

#[tauri::command]
pub fn get_data_usage(state: State<'_, AppState>) -> Result<DataUsagePayload, String> {
    let bytes = directory_size(&state.paths.data)?;
    Ok(DataUsagePayload { bytes, display: app_log::human_size(bytes) })
}

fn directory_size(path: &Path) -> Result<u64, String> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.to_string()),
    };
    let mut total = 0u64;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            total = total.saturating_add(directory_size(&entry.path())?);
        } else if kind.is_file() {
            total = total.saturating_add(entry.metadata().map_err(|error| error.to_string())?.len());
        }
    }
    Ok(total)
}

#[tauri::command]
pub fn get_log_status(state: State<'_, AppState>) -> Result<app_log::LogStatusPayload, String> {
    app_log::status(&state.paths)
}

#[tauri::command]
pub fn clear_logs(state: State<'_, AppState>) -> Result<app_log::LogStatusPayload, String> {
    // 清理日志后立即重建一条当前日志，是为了让维护人员能确认清理动作本身并继续记录后续问题。
    // After clearing logs, a new current log entry is created so maintainers can confirm the cleanup action and continue diagnosing later issues.
    let removed = app_log::clear(&state.paths)?;
    app_log::info(&state.paths, "log", format!("log cleanup completed from UI; removed {} file(s)", removed));
    app_log::status(&state.paths)
}

#[tauri::command]
pub fn open_log_folder(state: State<'_, AppState>) -> Result<(), String> {
    fs::create_dir_all(&state.paths.logs).map_err(|error| error.to_string())?;
    app_log::info(&state.paths, "log", "open log folder requested from UI");
    open_path_with_system(&state.paths.logs)
}

pub(super) fn open_path_with_system(path: &Path) -> Result<(), String> {
    // 日志目录用系统文件管理器打开，是为了让用户可以直接打包或删除日志，同时不把诊断文件内容塞进主界面造成卡顿。
    // The log directory opens in the system file manager so users can package or remove diagnostic files without loading them into the main UI.
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("explorer");
        command.arg(path);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(path);
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    command.spawn().map_err(|error| error.to_string())?;
    Ok(())
}
fn validate_shortcuts(settings_value: &AppSettings) -> Result<(), String> {
    crate::shortcut::validate_shortcut_settings(&settings_value.shortcuts)
}

#[cfg(test)]
mod public_settings_tests {
    use super::*;
    #[test]
    fn secrets_cannot_cross_command_or_event_serialization_boundaries() {
        let sentinel = "UNIQUE-CREDENTIAL-MUST-NEVER-LEAVE-BACKEND";
        let mut settings = AppSettings::default();
        settings.translation_api_key = sentinel.into();
        settings.translation_api_keys.insert("uapis".into(), sentinel.into());
        settings.translation_api_keys.insert("mymemory".into(), sentinel.into());
        let public = serde_json::to_value(&settings).unwrap();
        let popup = popup_settings(&settings);
        for payload in [&public, &popup] {
            assert!(!payload.to_string().contains(sentinel));
            assert!(payload.get("translation_api_key").is_none());
            assert!(payload.get("translation_api_keys").is_none());
        }
        assert!(popup.get("credential_providers").is_none());
        assert!(popup.get("translation_api_provider").is_none());
        assert_eq!(popup.get("theme"), public.get("theme"));
    }
}
