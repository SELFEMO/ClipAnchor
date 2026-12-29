// 跨模块共享的数据模型、IPC 载荷、配置结构与全局运行时状态定义（注：ClipItem.is_pinned 在 DB 中表示“收藏”，在弹窗 temp_items 中表示“窗口置顶”）。
// Shared domain models, IPC payloads, settings schemas, and global runtime state (note: ClipItem.is_pinned means "favorited" in DB and "window pinned" in popup temp_items).
use crate::{paths, settings};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::{atomic::{AtomicBool, AtomicI64, AtomicU64}, Arc, Mutex}};

// 区分剪贴板内容类型，供存储与界面选择对应的处理方式。
// Identifies the clipboard content type for storage and display.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Text,
    Image,
    File,
    Mixed,
}

// 历史记录与临时弹窗共享同一份内容结构。
// History records and temporary popups share the same content schema.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipItem {
    pub id: String,
    pub kind: ClipKind,
    pub summary: String,
    pub text_content: Option<String>,
    pub image_path: Option<String>,
    pub file_paths: Vec<String>,
    pub bytes: i64,
    pub created_at: String,
    pub content_hash: String,
    pub is_pinned: bool,
}

pub type ClipRecord = ClipItem;
pub type HistoryRecord = ClipRecord;

// 将各项全局操作映射到用户配置的组合键。
// Maps each global action to its configured key combination.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutSettings {
    pub toggle_pin_service: String,
    pub toggle_history_service: String,
    pub toggle_main_window: String,
    pub enter_light_mode: String,
    pub toggle_theme_mode: String,
    pub toggle_clipboard_pause: String,
    pub quick_entry: String,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            toggle_pin_service: "Ctrl+Shift+P".into(),
            toggle_history_service: "Ctrl+Shift+H".into(),
            toggle_main_window: "Ctrl+Shift+X".into(),
            enter_light_mode: "Ctrl+Shift+L".into(),
            toggle_theme_mode: "Ctrl+Shift+T".into(),
            toggle_clipboard_pause: "Ctrl+Shift+S".into(),
            quick_entry: if cfg!(target_os = "macos") { "Control+Option+J" } else { "Ctrl+Alt+J" }.into(),
        }
    }
}

// 向界面报告冲突的快捷键、冲突类型及来源。
// Reports the conflicting shortcut, conflict type, and source to the UI.
#[derive(Clone, Debug, Serialize)]
pub struct ShortcutConflictPayload {
    pub shortcut_key: String,
    pub shortcut: String,
    pub kind: String,
    pub source: String,
}

// 指定 macOS 在何种情况下显示 Dock 图标。
// Controls when macOS displays the Dock icon.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockVisibility {
    Always,
    WhenOpen,
    Never,
}

// 指定复制后主窗口的保留或隐藏策略。
// Controls whether the main window stays open or hides after a copy.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterCopyBehavior {
    Smart,
    KeepOpen,
    Hide,
}

// 应用设置总结构，包含持久化偏好、运行期元信息与仅驻留内存的翻译凭据。
// Application settings combining persisted preferences, runtime metadata, and memory-only translation credentials.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(skip_deserializing)]
    pub settings_epoch: u64,
    #[serde(skip)]
    pub settings_recovered: bool,
    #[serde(skip)]
    pub history_storage_unavailable: bool,
    pub pin_service_enabled: bool,
    pub history_service_enabled: bool,
    pub clipboard_paused: bool,
    pub privacy_mode: bool,
    pub privacy_filter_mode: String,
    pub auto_start: bool,
    pub locale: String,
    pub theme: String,
    pub ui_scale_percent: u32,
    pub dock_visibility: DockVisibility,
    pub after_copy_behavior: AfterCopyBehavior,
    #[serde(deserialize_with = "deserialize_quick_entry_selection")]
    pub quick_entry_default_selection: u8,
    pub auto_light_mode_enabled: bool,
    pub light_mode_minutes: u64,
    pub auto_hide_actions: bool,
    pub auto_destroy_seconds: u64,
    pub animation_mode: String,
    pub popup_x: f64,
    pub popup_y: f64,
    pub popup_width: f64,
    pub popup_height: f64,
    pub popup_scale_percent: u32,
    pub history_limit: u32,
    pub log_retention_days: u32,
    pub filter_text: bool,
    pub filter_image: bool,
    pub filter_file: bool,
    pub auto_update_enabled: bool,
    pub translation_api_provider: String,
    pub translation_api_url: String,
    /// 凭据只驻留后端内存；旧字段可导入，但所有普通设置序列化都必须排除秘密。
    /// Credentials stay in backend memory; legacy fields may be imported but ordinary settings serialization must exclude all secrets.
    #[serde(skip_serializing)]
    pub translation_api_key: String,
    #[serde(skip_serializing)]
    pub translation_api_keys: HashMap<String, String>,
    #[serde(skip_deserializing)]
    pub credential_providers: Vec<String>,
    #[serde(skip_deserializing)]
    pub credential_warning: String,
    pub shortcuts: ShortcutSettings,
}

// 在反序列化边界校验快捷输入默认选中项位于 0..=10 范围内。
// Validates at the deserialization boundary that Quick Entry default selection stays within 0..=10.
fn deserialize_quick_entry_selection<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    match u8::deserialize(deserializer)? {
        selection @ 0..=10 => Ok(selection),
        _ => Err(serde::de::Error::custom("Quick Entry selection must be between 0 and 10")),
    }
}

impl AppSettings {
    pub fn history_capture_enabled(&self) -> bool {
        self.history_service_enabled && !self.history_storage_unavailable
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            settings_epoch: 0,
            settings_recovered: false,
            history_storage_unavailable: false,
            pin_service_enabled: true,
            history_service_enabled: true,
            clipboard_paused: false,
            privacy_mode: false,
            privacy_filter_mode: "off".into(),
            auto_start: false,
            locale: "auto".into(),
            theme: "system".into(),
            ui_scale_percent: 100,
            dock_visibility: DockVisibility::Always,
            after_copy_behavior: AfterCopyBehavior::Smart,
            quick_entry_default_selection: 1,
            auto_light_mode_enabled: false,
            light_mode_minutes: 5,
            auto_hide_actions: true,
            auto_destroy_seconds: 3,
            animation_mode: "elegant".into(),
            popup_x: 24.0,
            popup_y: 24.0,
            popup_width: 340.0,
            popup_height: 220.0,
            popup_scale_percent: 100,
            history_limit: 0,
            log_retention_days: 7,
            filter_text: true,
            filter_image: true,
            filter_file: true,
            auto_update_enabled: true,
            translation_api_provider: "uapis".into(),
            translation_api_url: "https://uapis.cn/api/v1/translate/text".into(),
            translation_api_key: String::new(),
            translation_api_keys: HashMap::new(),
            credential_providers: Vec::new(),
            credential_warning: String::new(),
            shortcuts: ShortcutSettings::default(),
        }
    }
}


// 向界面提供更新检查、下载与安装的进度和结果。
// Reports progress and outcomes for update checks, downloads, and installation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateStatusPayload {
    pub status: String,
    pub service_enabled: bool,
    pub update_available: bool,
    pub update_failed: bool,
    pub prompt_on_main_open: bool,
    pub attention_required: bool,
    pub checked_at: String,
    pub source: String,
    pub current_version: Option<String>,
    pub latest_version: Option<String>,
    pub release_tag: Option<String>,
    pub release_name: Option<String>,
    pub release_notes: Option<String>,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub downloaded_path: Option<String>,
    pub package_sha256: Option<String>,
    pub asset_url_fingerprint: Option<String>,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: Option<u64>,
    pub install_ready: bool,
    pub message: Option<String>,
}

impl Default for UpdateStatusPayload {
    fn default() -> Self {
        Self {
            status: "idle".into(),
            service_enabled: false,
            update_available: false,
            update_failed: false,
            prompt_on_main_open: false,
            attention_required: false,
            checked_at: String::new(),
            source: "unknown".into(),
            current_version: None,
            latest_version: None,
            release_tag: None,
            release_name: None,
            release_notes: None,
            asset_name: None,
            asset_url: None,
            downloaded_path: None,
            package_sha256: None,
            asset_url_fingerprint: None,
            total_bytes: None,
            downloaded_bytes: None,
            install_ready: false,
            message: None,
        }
    }
}


// 用原文与译文的哈希跟踪单条翻译的修改状态。
// Tracks edits to each translation using source and translation hashes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguageMessageStatus {
    pub source_hash: String,
    pub translation_hash: String,
    pub modified: bool,
}

// 在语言包读写时一并传递语言元数据、译文与逐条修改状态。
// Carries locale metadata, translations, and per-message edit status when reading or writing a language pack.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguagePackPayload {
    pub code: String,
    pub label: String,
    pub native_name: String,
    pub source: String,
    pub generated_at: String,
    pub format: String,
    pub source_locale: String,
    pub messages: HashMap<String, String>,
    pub message_status: HashMap<String, LanguageMessageStatus>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_hash: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub integrity: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing_keys: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outdated_keys: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_keys: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modified_keys: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub integrity_error: String,
}

impl Default for LanguagePackPayload {
    fn default() -> Self {
        Self {
            code: String::new(),
            label: String::new(),
            native_name: String::new(),
            source: String::new(),
            generated_at: String::new(),
            format: "clipanchor-language-pack".into(),
            source_locale: "en".into(),
            messages: HashMap::new(),
            message_status: HashMap::new(),
            file_name: String::new(),
            file_hash: String::new(),
            integrity: String::new(),
            missing_keys: Vec::new(),
            outdated_keys: Vec::new(),
            removed_keys: Vec::new(),
            modified_keys: Vec::new(),
            integrity_error: String::new(),
        }
    }
}

// 告诉前端当前平台是否支持弹窗定位和全局快捷键。
// Tells the UI whether the platform supports popup positioning and global shortcuts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlatformCapabilities {
    pub platform: String,
    pub popup_position_supported: bool,
    pub global_shortcuts_supported: bool,
}

// 向前端一次提供初始化所需的设置、路径、平台能力、版本与启动问题。
// Supplies settings, paths, capabilities, version, and startup issues together for UI initialization.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub settings: AppSettings,
    pub paths: PathPayload,
    pub capabilities: PlatformCapabilities,
    pub app_version: String,
    pub startup_issues: Vec<String>,
}

// 将运行目录与数据库路径以字符串形式提供给前端。
// Exposes runtime directories and the database path to the UI as strings.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PathPayload {
    pub data: String,
    pub database: String,
    pub resources: String,
    pub locales: String,
    pub logs: String,
}

// 全局共享运行时状态；加锁顺序须严格遵守 storage_lock -> settings / (temp_items -> popup_sources)。
// Global shared runtime state; lock acquisition must follow storage_lock -> settings / (temp_items -> popup_sources).
#[derive(Clone)]
pub struct AppState {
    pub paths: paths::DataPaths,
    pub settings: Arc<Mutex<AppSettings>>,
    pub temp_items: Arc<Mutex<HashMap<String, ClipItem>>>,
    pub monitor_stop: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    pub monitor_heartbeat: Arc<AtomicI64>,
    pub storage_lock: Arc<Mutex<()>>,
    pub capture_epoch: Arc<AtomicU64>,
    pub popup_sources: Arc<Mutex<HashMap<String, String>>>,
    pub startup_issues: Arc<Mutex<Vec<String>>>,
}

impl AppState {
    // 先准备运行目录并加载设置，再为各服务建立共享状态。
    // Prepares runtime directories and loads settings before creating shared service state.
    pub fn new() -> Result<Self, String> {
        let paths = paths::resolve()?;
        paths::ensure(&paths)?;
        // 恢复错误配置时先暂停捕获，防止凭据或 JSON 故障悄悄放宽用户的隐私选择。
        // Pause capture during settings recovery so credential or JSON failures cannot silently relax the user's privacy choices.
        let (loaded, issues) = match settings::load(&paths) {
            Ok(loaded) => (loaded, Vec::new()),
            Err(error) => {
                let mut safe = AppSettings::default();
                safe.settings_recovered = true;
                safe.clipboard_paused = true;
                safe.privacy_filter_mode = "light".into();
                safe.privacy_mode = true;
                (safe, vec![format!("Settings could not be loaded. Capture is paused; the original file is preserved. {}", error)])
            }
        };
        Ok(Self {
            paths,
            settings: Arc::new(Mutex::new(loaded)),
            temp_items: Arc::new(Mutex::new(HashMap::new())),
            monitor_stop: Arc::new(Mutex::new(None)),
            monitor_heartbeat: Arc::new(AtomicI64::new(0)),
            storage_lock: Arc::new(Mutex::new(())),
            capture_epoch: Arc::new(AtomicU64::new(0)),
            popup_sources: Arc::new(Mutex::new(HashMap::new())),
            startup_issues: Arc::new(Mutex::new(issues)),
        })
    }
}
