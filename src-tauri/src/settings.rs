// 应用设置加载、补丁合并、规范化、原子落盘与凭据隔离协作。
// Application settings loading, patch merging, normalization, atomic persistence, and credential isolation.
use crate::{atomic_file, models::{AppSettings, AppState}, paths::DataPaths, secrets};
use serde::Deserialize;
use std::sync::atomic::Ordering;
use std::fs;

const DEFAULT_TRANSLATION_PROVIDER: &str = "uapis";
const UAPI_TRANSLATION_ENDPOINT: &str = "https://uapis.cn/api/v1/translate/text";
const MYMEMORY_TRANSLATION_ENDPOINT: &str = "https://api.mymemory.translated.net/get";

// 优先识别明确指定的服务商，旧配置可由接口地址识别 MyMemory。
// Prefers a recognized provider name and identifies MyMemory by endpoint in older settings.
fn normalized_provider(value: &str, legacy_url: &str) -> String {
    let candidate = value.trim().to_ascii_lowercase();
    if matches!(candidate.as_str(), "uapis" | "mymemory") {
        return candidate;
    }
    if legacy_url.to_ascii_lowercase().contains("mymemory") {
        return "mymemory".into();
    }
    DEFAULT_TRANSLATION_PROVIDER.into()
}

// 使用服务商对应的内置地址，限定翻译请求的目标。
// Restricts translation requests to the built-in endpoint for the selected provider.
fn provider_endpoint(provider: &str) -> &'static str {
    if provider == "mymemory" {
        MYMEMORY_TRANSLATION_ENDPOINT
    } else {
        UAPI_TRANSLATION_ENDPOINT
    }
}

// 切换服务商时同步接口与当前密钥，返回配置是否发生变化。
// Synchronizes the endpoint and active key when switching providers and reports whether settings changed.
pub fn normalize_translation_settings(settings: &mut AppSettings, accept_active_key_edit: bool) -> bool {
    let before = (settings.translation_api_provider.clone(), settings.translation_api_url.clone(), settings.translation_api_key.clone(), settings.translation_api_keys.clone());
    let provider = normalized_provider(&settings.translation_api_provider, &settings.translation_api_url);

    // 每个服务商保存独立密钥，是为了切换服务时恢复对应凭据，并避免把 UAPI 密钥误发给无密钥的 MyMemory 接口。
    // Provider-specific key storage restores the matching credential on switch and prevents a UAPI key from being sent to keyless MyMemory requests.
    if settings.translation_api_keys.is_empty() && !settings.translation_api_key.trim().is_empty() {
        settings
            .translation_api_keys
            .insert(provider.clone(), settings.translation_api_key.trim().to_string());
    } else if accept_active_key_edit {
        let current = settings
            .translation_api_keys
            .get(&provider)
            .cloned()
            .unwrap_or_default();
        if current != settings.translation_api_key {
            settings
                .translation_api_keys
                .insert(provider.clone(), settings.translation_api_key.trim().to_string());
        }
    }

    settings.translation_api_provider = provider.clone();
    settings.translation_api_url = provider_endpoint(&provider).into();
    settings.translation_api_key = settings
        .translation_api_keys
        .get(&provider)
        .cloned()
        .unwrap_or_default();

    before != (settings.translation_api_provider.clone(), settings.translation_api_url.clone(), settings.translation_api_key.clone(), settings.translation_api_keys.clone())
}

// 统一隐私模式与开关，并将界面尺寸和保留时长限制在支持范围内。
// Aligns the privacy mode and switch and bounds UI dimensions and retention periods.
pub fn normalize_runtime_settings(settings: &mut AppSettings) {
    match settings.privacy_filter_mode.trim() {
        "off" | "light" => {}
        "smart" => settings.privacy_filter_mode = "light".into(),
        "" => {
            // 旧配置只有布尔隐私开关；空模式按该开关迁移，避免升级后过滤级别与界面不一致。
            // Older configs only had a boolean privacy switch; empty mode follows that flag so upgrades keep filter level and UI aligned.
            settings.privacy_filter_mode = if settings.privacy_mode { "light".into() } else { "off".into() };
        }
        _ => settings.privacy_filter_mode = "light".into(),
    }
    settings.privacy_mode = settings.privacy_filter_mode != "off";
    if settings.auto_destroy_seconds == 0 {
        settings.auto_destroy_seconds = 3;
    }
    if settings.animation_mode.trim().is_empty() {
        settings.animation_mode = "elegant".into();
    }
    if settings.ui_scale_percent == 0 {
        settings.ui_scale_percent = 100;
    }
    settings.popup_scale_percent = settings.popup_scale_percent.clamp(50, 200);
    settings.popup_width = settings.popup_width.clamp(280.0, 520.0);
    settings.popup_height = settings.popup_height.clamp(160.0, 360.0);
    settings.log_retention_days = settings.log_retention_days.clamp(1, 90);
    settings.light_mode_minutes = settings.light_mode_minutes.clamp(1, 180);
}

// 补丁只描述本次意图，合并时使用锁内最新设置，避免长任务携带旧快照覆盖隐私开关。
// Patches describe only this operation and merge into the latest locked settings so long tasks cannot overwrite privacy switches with stale snapshots.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct SettingsPatch(pub serde_json::Value);

pub fn merge_patch(current: &AppSettings, patch: SettingsPatch) -> Result<AppSettings, String> {
    let changes = patch.0.as_object().ok_or("Settings patch must be an object")?;
    let mut value = serde_json::to_value(current).map_err(|error| error.to_string())?;
    let object = value.as_object_mut().ok_or("Settings must be an object")?;
    for (key, value) in changes {
        if matches!(key.as_str(), "translation_api_key" | "translation_api_keys" | "credential_providers" | "credential_warning" | "settings_epoch") || !object.contains_key(key) {
            return Err(format!("Setting cannot be changed through this command: {}", key));
        }
        if key == "shortcuts" {
            let entries = value.as_object().ok_or("Shortcuts patch must be an object")?;
            let shortcuts = object.get_mut(key).and_then(|value| value.as_object_mut()).ok_or("Invalid shortcuts")?;
            for (name, binding) in entries {
                if !shortcuts.contains_key(name) { return Err("Unknown shortcut setting".into()); }
                shortcuts.insert(name.clone(), binding.clone());
            }
        } else { object.insert(key.clone(), value.clone()); }
    }
    let mut next: AppSettings = serde_json::from_value(value).map_err(|_| "Invalid setting value".to_string())?;
    if changes.contains_key("privacy_mode") && !changes.contains_key("privacy_filter_mode") {
        next.privacy_filter_mode.clear();
    }
    next.history_storage_unavailable = current.history_storage_unavailable;
    next.translation_api_key = current.translation_api_key.clone();
    next.translation_api_keys = current.translation_api_keys.clone();
    next.credential_providers = current.credential_providers.clone();
    next.credential_warning = current.credential_warning.clone();
    next.settings_epoch = current.settings_epoch;
    normalize_translation_settings(&mut next, false);
    normalize_runtime_settings(&mut next);
    Ok(next)
}

pub fn load(paths: &DataPaths) -> Result<AppSettings, String> {
    if !paths.settings.exists() {
        let default = AppSettings::default();
        save(paths, &default)?;
        return Ok(default);
    }
    let text = fs::read_to_string(&paths.settings).map_err(|_| "Settings file cannot be read".to_string())?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| "Settings file contains invalid JSON".to_string())?;
    let legacy_privacy = value.get("privacy_filter_mode").is_none();
    let mut loaded: AppSettings = serde_json::from_value(value).map_err(|_| "Settings file contains invalid values".to_string())?;
    if legacy_privacy { loaded.privacy_filter_mode.clear(); }
    normalize_translation_settings(&mut loaded, false);
    normalize_runtime_settings(&mut loaded);
    let has_legacy_keys = !loaded.translation_api_keys.is_empty();
    // 凭据保护失效不能重置暂停和过滤设置；保留原文件，仅隔离不可用的翻译凭据。
    // Credential failures must not reset pause or filtering; preserve the original file and isolate only unavailable translation credentials.
    match secrets::load_translation_keys(paths) {
        Ok(keys) => {
            if keys.is_empty() && !loaded.translation_api_keys.is_empty() {
                match secrets::save_translation_keys(paths, &loaded.translation_api_keys) {
                    Ok(()) => { save(paths, &loaded)?; }
                    Err(reason) => { loaded.credential_warning = reason.into(); }
                }
            } else {
                loaded.translation_api_keys = keys;
                if has_legacy_keys { save(paths, &loaded)?; }
            }
        }
        Err(reason) => {
            if let Ok(legacy) = secrets::load_legacy_translation_keys(paths) {
                for (provider, value) in legacy { loaded.translation_api_keys.entry(provider).or_insert(value); }
            }
            if loaded.translation_api_keys.is_empty() { loaded.translation_api_key.clear(); }
            loaded.credential_warning = reason.into();
        }
    }
    normalize_translation_settings(&mut loaded, false);
    refresh_credential_metadata(&mut loaded);
    Ok(loaded)
}

pub fn refresh_credential_metadata(settings: &mut AppSettings) {
    settings.credential_providers = settings.translation_api_keys.iter()
        .filter(|(_, value)| !value.trim().is_empty()).map(|(provider, _)| provider.clone()).collect();
    settings.credential_providers.sort();
}

pub(crate) fn save(paths: &DataPaths, settings: &AppSettings) -> Result<(), String> {
    // 普通设置不触碰独立凭据存储；损坏配置首次修复前保留原始字节以供恢复。
    // Ordinary settings never touch the credential store; preserve corrupt original bytes before the first recovery save.
    if let Ok(mut original) = fs::read(&paths.settings) {
        if serde_json::from_slice::<AppSettings>(&original).is_err() {
            match serde_json::from_slice::<serde_json::Value>(&original) {
                Ok(serde_json::Value::Object(mut fields)) => {
                    let mut credentials = serde_json::Map::new();
                    for key in ["translation_api_key", "translation_api_keys"] {
                        if let Some(value) = fields.remove(key) {
                            credentials.insert(key.into(), value);
                        }
                    }
                    if !credentials.is_empty() {
                        for key in ["translation_api_provider", "translation_api_url"] {
                            if let Some(value) = fields.get(key).filter(|value| value.is_string()) {
                                credentials.insert(key.into(), value.clone());
                            }
                        }
                        let legacy = paths.data.join(format!("settings-legacy-credentials-{}.json", uuid::Uuid::new_v4()));
                        atomic_file::write(&legacy, &serde_json::to_vec(&credentials).map_err(|error| error.to_string())?)?;
                        original = serde_json::to_vec_pretty(&fields).map_err(|error| error.to_string())?;
                    }
                }
                _ if String::from_utf8_lossy(&original).contains("translation_api_key") => {
                    return Err("Cannot safely separate credentials from corrupt settings. The original file is preserved.".into());
                }
                _ => {}
            }
            let backup = paths.data.join(format!("settings-recovery-{}.json", uuid::Uuid::new_v4()));
            atomic_file::write(&backup, &original)?;
        } else if !settings.credential_warning.is_empty() {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&original) {
                let legacy_key = value.get("translation_api_key").and_then(|value| value.as_str()).map(|value| !value.is_empty()).unwrap_or(false);
                let legacy_map = value.get("translation_api_keys").and_then(|value| value.as_object()).map(|value| !value.is_empty()).unwrap_or(false);
                if legacy_key || legacy_map {
                    // 保留现有源文件的字节后继续保存普通设置，凭据迁移故障不能阻止用户暂停监听。
                    // Preserve the existing source bytes before saving ordinary settings; credential migration failure must never block pausing capture.
                    let backup = paths.data.join(format!("settings-legacy-credentials-{}.json", uuid::Uuid::new_v4()));
                    atomic_file::write(&backup, &original)?;
                }
            }
        }
    }
    let mut disk = settings.clone();
    disk.credential_providers.clear();
    disk.credential_warning.clear();
    disk.settings_epoch = 0;
    let text = serde_json::to_vec_pretty(&disk).map_err(|error| error.to_string())?;
    atomic_file::write(&paths.settings, &text)
}

pub fn capture_settings_changed(previous: &AppSettings, next: &AppSettings) -> bool {
    previous.clipboard_paused != next.clipboard_paused
        || previous.pin_service_enabled != next.pin_service_enabled
        || previous.history_service_enabled != next.history_service_enabled
        || previous.privacy_filter_mode != next.privacy_filter_mode
        || previous.filter_text != next.filter_text || previous.filter_image != next.filter_image || previous.filter_file != next.filter_file
}

// 常规运行期设置变更经 commit 按 storage_lock -> settings 顺序原子落盘，失败时回滚内存态且不推进 epoch；带外部系统回滚或凭据清理降级语义的命令在相同锁序下直接调用 save。
// Routine settings changes go through commit, which writes atomically under storage_lock -> settings and leaves memory and the epoch unchanged on failure. Commands that roll back external changes or retain session credentials on cleanup failure call save directly under the same lock order.
pub fn commit(state: &AppState, change: impl FnOnce(&mut AppSettings)) -> Result<AppSettings, String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let mut guard = state.settings.lock().map_err(|error| error.to_string())?;
    let mut next = guard.clone();
    change(&mut next);
    normalize_runtime_settings(&mut next);
    save(&state.paths, &next)?;
    if capture_settings_changed(&guard, &next) { state.capture_epoch.fetch_add(1, Ordering::SeqCst); }
    next.settings_epoch = guard.settings_epoch.saturating_add(1);
    *guard = next.clone();
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::DataPaths;
    use std::fs;

    fn state_for(paths: DataPaths) -> AppState {
        use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI64, AtomicU64}}};
        AppState {
            paths,
            settings: Arc::new(Mutex::new(AppSettings::default())),
            temp_items: Arc::new(Mutex::new(HashMap::new())),
            monitor_stop: Arc::new(Mutex::new(None::<Arc<AtomicBool>>)),
            monitor_heartbeat: Arc::new(AtomicI64::new(0)),
            storage_lock: Arc::new(Mutex::new(())),
            capture_epoch: Arc::new(AtomicU64::new(0)),
            popup_sources: Arc::new(Mutex::new(HashMap::new())),
            startup_issues: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[test]
    fn failed_commit_preserves_runtime_and_capture_boundary() {
        let (paths, root) = temp_paths();
        fs::create_dir(&paths.settings).unwrap();
        let state = state_for(paths);
        assert!(commit(&state, |settings| settings.clipboard_paused = true).is_err());
        assert!(!state.settings.lock().unwrap().clipboard_paused);
        assert_eq!(state.capture_epoch.load(Ordering::SeqCst), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_commits_preserve_both_intents() {
        let (paths, root) = temp_paths();
        let state = state_for(paths);
        let pause_state = state.clone();
        let theme_state = state.clone();
        let pause = std::thread::spawn(move || commit(&pause_state, |settings| settings.clipboard_paused = true));
        let theme = std::thread::spawn(move || commit(&theme_state, |settings| settings.theme = "light".into()));
        pause.join().unwrap().unwrap();
        theme.join().unwrap().unwrap();
        let current = state.settings.lock().unwrap().clone();
        assert!(current.clipboard_paused);
        assert_eq!(current.theme, "light");
        assert_eq!(current.settings_epoch, 2);
        assert_eq!(state.capture_epoch.load(Ordering::SeqCst), 1);
        fs::remove_dir_all(root).unwrap();
    }

    fn temp_paths() -> (DataPaths, std::path::PathBuf) {
        let root = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join(format!(
            "clipanchor-settings-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let paths = DataPaths {
            root: root.clone(),
            data: root.clone(),
            database: root.join("clipanchor.db"),
            settings: root.join("settings.json"),
            resources: root.join("resources"),
            exports: root.join("exports"),
            locales: root.join("locales"),
            logs: root.join("logs"),
        };
        (paths, root)
    }

    #[test]
    fn patch_preserves_concurrent_pause_and_never_accepts_secrets() {
        let mut current = AppSettings::default();
        current.clipboard_paused = true;
        current.theme = "light".into();
        current.translation_api_keys.insert("uapis".into(), "sentinel-secret".into());
        let next = merge_patch(&current, SettingsPatch(serde_json::json!({"locale": "fr"}))).unwrap();
        assert!(next.clipboard_paused);
        assert_eq!(next.theme, "light");
        assert_eq!(next.locale, "fr");
        let serialized = serde_json::to_string(&next).unwrap();
        assert!(!serialized.contains("sentinel-secret"));
        assert!(!serialized.contains("translation_api_key"));
        assert!(merge_patch(&current, SettingsPatch(serde_json::json!({"translation_api_key":"bad"}))).is_err());
        assert!(merge_patch(&current, SettingsPatch(serde_json::json!({"clipboard_paused":null}))).is_err());
    }

    #[test]
    fn unavailable_credentials_do_not_block_pause_or_discard_legacy_source() {
        let (paths, root) = temp_paths();
        let original = br#"{"translation_api_key":"legacy-test-secret","clipboard_paused":false}"#;
        fs::write(&paths.settings, original).unwrap();
        let state = state_for(paths);
        {
            let mut settings = state.settings.lock().unwrap();
            settings.credential_warning = "Secure storage is unavailable".into();
            settings.translation_api_key = "legacy-test-secret".into();
            settings.translation_api_keys.insert("uapis".into(), "legacy-test-secret".into());
        }
        let saved = commit(&state, |settings| settings.clipboard_paused = true).unwrap();
        assert!(saved.clipboard_paused);
        let disk = fs::read_to_string(&state.paths.settings).unwrap();
        assert!(!disk.contains("legacy-test-secret"));
        let recovered = secrets::load_legacy_translation_keys(&state.paths).unwrap();
        assert_eq!(recovered.get("uapis").map(String::as_str), Some("legacy-test-secret"));
        let snapshot = fs::read_dir(&root).unwrap().filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().starts_with("settings-legacy-credentials-")).unwrap();
        assert_eq!(fs::read(snapshot.path()).unwrap(), original);
        #[cfg(windows)]
        {
            secrets::save_translation_keys(&state.paths, &recovered).unwrap();
            assert!(!snapshot.path().exists());
            assert_eq!(secrets::load_translation_keys(&state.paths).unwrap(), recovered);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_legacy_privacy_from_actual_missing_field() {
        let (paths, root) = temp_paths();
        fs::write(&paths.settings, br#"{"privacy_mode":true,"clipboard_paused":true}"#).unwrap();
        let loaded = load(&paths).unwrap();
        assert_eq!(loaded.privacy_filter_mode, "light");
        assert!(loaded.clipboard_paused);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_settings_are_preserved_before_recovery_save() {
        let (paths, root) = temp_paths();
        fs::write(&paths.settings, b"{broken").unwrap();
        assert!(load(&paths).is_err());
        assert_eq!(fs::read(&paths.settings).unwrap(), b"{broken");
        save(&paths, &AppSettings::default()).unwrap();
        let backup = fs::read_dir(&root).unwrap().filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().starts_with("settings-recovery-")).unwrap();
        assert_eq!(fs::read(backup.path()).unwrap(), b"{broken");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn save_strips_translation_keys_from_settings_json() {
        let (paths, root) = temp_paths();
        let mut settings = AppSettings::default();
        settings.translation_api_provider = "uapis".into();
        settings.translation_api_key = "plain-secret".into();
        settings.translation_api_keys.insert("uapis".into(), "plain-secret".into());
        save(&paths, &settings).unwrap();
        let disk = fs::read_to_string(&paths.settings).unwrap();
        assert!(!disk.contains("plain-secret"));
        // 保存普通设置不会隐式保存或删除凭据。
        // Ordinary settings saves neither persist nor delete credentials implicitly.
        assert!(load(&paths).unwrap().translation_api_key.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migrates_legacy_privacy_boolean_and_rejects_smart_mode() {
        let mut settings = AppSettings::default();
        settings.privacy_mode = true;
        settings.privacy_filter_mode.clear();
        normalize_runtime_settings(&mut settings);
        assert_eq!(settings.privacy_filter_mode, "light");
        settings.privacy_filter_mode = "smart".into();
        normalize_runtime_settings(&mut settings);
        assert_eq!(settings.privacy_filter_mode, "light");
        assert!(settings.privacy_mode);
    }
}
