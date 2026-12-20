use crate::{app_log, clipboard_service, database, fs_guard, models::{AppState, ClipItem, ClipKind, HistoryRecord}, popup, resource_store};
use base64::{engine::general_purpose, Engine as _};
use chrono::Utc;
use std::{collections::HashMap, fs, io::{Read, Write}, path::{Path, PathBuf}, thread, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

#[tauri::command]
pub fn list_history(query: String, kind: String, state: State<'_, AppState>) -> Result<Vec<HistoryRecord>, String> {
    let limit = state.settings.lock().map_err(|error| error.to_string())?.history_limit;
    database::list(&state.paths, &query, &kind, limit)
}

#[tauri::command]
pub fn delete_records(ids: Vec<String>, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app_log::info(&state.paths, "history", format!("delete requested for {} record(s), preserve favorites", ids.len()));
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let deleted = database::delete(&state.paths, &ids)?;
    cleanup_record_resources(&state, &deleted)?;
    notify_deleted_records(&app, &deleted);
    emit_history_updated(&app);
    Ok(())
}

#[tauri::command]
pub fn delete_records_force(ids: Vec<String>, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app_log::warn(&state.paths, "history", format!("force delete requested for {} record(s)", ids.len()));
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let deleted = database::delete_force(&state.paths, &ids)?;
    cleanup_record_resources(&state, &deleted)?;
    notify_deleted_records(&app, &deleted);
    emit_history_updated(&app);
    Ok(())
}

#[tauri::command]
pub fn clear_all_data(preserve_pinned: bool, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app_log::warn(&state.paths, "history", format!("clear all requested; preserve favorites: {}", preserve_pinned));
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let deleted = database::clear(&state.paths, preserve_pinned)?;
    cleanup_record_resources(&state, &deleted)?;
    notify_deleted_records(&app, &deleted);
    if !preserve_pinned {
        if let Err(error) = resource_store::cleanup_unreferenced_locked(&state) { app_log::warn(&state.paths, "resources", error); }
    }
    emit_history_updated(&app);
    Ok(())
}

#[tauri::command]
pub fn delete_history_before_days(days: u32, preserve_pinned: bool, app: AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    app_log::warn(&state.paths, "history", format!("delete older than {} day(s); preserve favorites: {}", days, preserve_pinned));
    if days == 0 {
        return Err("Days must be greater than zero".into());
    }
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let deleted = database::delete_older_than(&state.paths, days, preserve_pinned)?;
    let count = deleted.len();
    // 先取回即将删除的记录再清理资源，是为了只删除 ClipAnchor 自己缓存的图片，绝不碰用户原始文件路径。
    // Records are collected before resource cleanup so only ClipAnchor-owned cached images are removed and original user files are never touched.
    cleanup_record_resources(&state, &deleted)?;
    notify_deleted_records(&app, &deleted);
    emit_history_updated(&app);
    Ok(count)
}

fn emit_history_updated(app: &AppHandle) {
    let _ = app.emit("history-updated", ());
}

fn cleanup_record_resources(state: &State<'_, AppState>, records: &[HistoryRecord]) -> Result<(), String> {
    let deleted_ids: std::collections::HashSet<_> = records.iter().map(|record| record.id.as_str()).collect();
    // 已打开的卡片保留为临时内容，解除持久来源后避免继续访问已删除记录。
    // Open cards retain temporary content; detaching persistence prevents them from addressing deleted records.
    state.popup_sources.lock().map_err(|error| error.to_string())?.retain(|_, source| !deleted_ids.contains(source.as_str()));
    resource_store::cleanup_after_commit(state, records);
    Ok(())
}

fn notify_deleted_records(app: &AppHandle, records: &[HistoryRecord]) {
    for record in records {
        let _ = app.emit("record-updated", resource_store::RecordUpdated { source_record_id: record.id.clone(), merged_ids: Vec::new(), deleted_ids: vec![record.id.clone()] });
    }
}

fn notify_record(app: &AppHandle, record: &HistoryRecord, merged_ids: Vec<String>) {
    let _ = app.emit("record-updated", resource_store::RecordUpdated { source_record_id: record.id.clone(), merged_ids, deleted_ids: Vec::new() });
    emit_history_updated(app);
}

#[tauri::command]
pub fn toggle_record_pin(id: String, pinned: bool, app: AppHandle, state: State<'_, AppState>) -> Result<HistoryRecord, String> {
    app_log::info(&state.paths, "history", format!("record favorite changed: {} -> {}", id, pinned));
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let record = database::set_pinned(&state.paths, &id, pinned)?;
    resource_store::refresh_cached_record_locked(&state, &record, &[])?;
    notify_record(&app, &record, Vec::new());
    Ok(record)
}

#[tauri::command]
pub fn create_text_record(text: String, pinned: bool, app: AppHandle, state: State<'_, AppState>) -> Result<HistoryRecord, String> {
    app_log::info(&state.paths, "history", format!("manual text record requested; favorite: {}", pinned));
    if text.trim().is_empty() {
        return Err("Text cannot be empty".into());
    }
    // 判空使用去除首尾空白的视图，存储和去重使用原文。
    // Check the trimmed view for blank input and use the original text for storage and deduplication.
    let item = ClipItem {
        id: Uuid::new_v4().to_string(),
        kind: ClipKind::Text,
        summary: text.chars().take(200).collect(),
        bytes: text.len() as i64,
        content_hash: clipboard_service::content_hash_for_bytes("text", text.as_bytes()),
        text_content: Some(text),
        image_path: None,
        file_paths: Vec::new(),
        created_at: Utc::now().to_rfc3339(),
        is_pinned: pinned,
    };
    // 新增文本是否收藏由前端工作区决定，是为了让收藏夹内创建的内容立即拥有收藏保护状态。
    // Whether new text is favorited is decided by the active workspace so Favorites-created content is protected immediately.
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let outcome = database::insert_or_refresh(&state.paths, &item)?;
    resource_store::refresh_cached_record_locked(&state, &outcome.record, &outcome.merged_ids)?;
    resource_store::cleanup_after_commit(&state, &outcome.retired);
    notify_record(&app, &outcome.record, outcome.merged_ids);
    Ok(outcome.record)
}

#[tauri::command]
pub fn update_text_record(id: String, text: String, app: AppHandle, state: State<'_, AppState>) -> Result<HistoryRecord, String> {
    app_log::info(&state.paths, "history", format!("text record update requested: {}", id));
    if text.trim().is_empty() {
        return Err("Text cannot be empty".into());
    }
    // 将原始草稿传到数据库，使更新后的正文、字节数和内容哈希保持一致。
    // Pass the original draft to the database so the body, byte count and content hash stay consistent.
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let outcome = database::update_text_with_merge(&state.paths, &id, &text)?;
    resource_store::refresh_cached_record_locked(&state, &outcome.record, &outcome.merged_ids)?;
    resource_store::cleanup_after_commit(&state, &outcome.retired);
    notify_record(&app, &outcome.record, outcome.merged_ids);
    Ok(outcome.record)
}

#[tauri::command]
pub fn pin_history_item(id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app_log::info(&state.paths, "popup", format!("pin history item requested: {}", id));
    let storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let record = database::get(&state.paths, &id)?.ok_or_else(|| "Record not found".to_string())?;
    let item = ClipItem {
        id: format!("{}-pinned-{}", record.id, chrono::Utc::now().timestamp_millis()),
        kind: record.kind.clone(),
        summary: record.summary.clone(),
        text_content: record.text_content.clone(),
        image_path: record.image_path.clone(),
        file_paths: record.file_paths.clone(),
        bytes: record.bytes,
        created_at: record.created_at.clone(),
        content_hash: record.content_hash.clone(),
        is_pinned: true,
    };
    // 历史记录置顶先返回前端，再延迟创建新 WebView，是为了避免 invoke 过程和弹窗 WebView 初始化抢同一事件循环导致白屏。
    // History pinning returns to the frontend before creating the WebView so invoke handling and popup initialization do not contend for the same event loop and produce a white window.
    state.temp_items.lock().map_err(|error| error.to_string())?.insert(item.id.clone(), item.clone());
    state.popup_sources.lock().map_err(|error| error.to_string())?.insert(item.id.clone(), record.id.clone());
    let settings_snapshot = state.settings.lock().map_err(|error| error.to_string())?.clone();
    let state_snapshot = state.inner().clone();
    drop(storage);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(180));
        let _ = popup::create_pinned_popup(&app, &state_snapshot, &item, &settings_snapshot);
    });
    Ok(())
}

#[derive(serde::Serialize)]
pub struct ValidationPayload {
    pub valid: bool,
    pub reason: String,
}

#[tauri::command]
pub fn validate_record(id: String, state: State<'_, AppState>) -> Result<ValidationPayload, String> {
    let Some(record) = database::get(&state.paths, &id)? else {
        return Ok(ValidationPayload { valid: false, reason: "missing".into() });
    };
    if let Some(reason) = invalid_record_reason(&record) { return Ok(ValidationPayload { valid: false, reason }); }
    Ok(ValidationPayload { valid: true, reason: "ok".into() })
}

#[tauri::command]
pub fn validate_favorites(state: State<'_, AppState>) -> Result<Vec<HistoryRecord>, String> {
    app_log::info(&state.paths, "history", "favorite validity refresh requested");
    let records = database::list(&state.paths, "", "favorite", 0)?;
    let mut invalid = Vec::new();
    for record in records {
        if invalid_record_reason(&record).is_some() {
            invalid.push(record);
        }
    }
    Ok(invalid)
}

fn invalid_record_reason(record: &HistoryRecord) -> Option<String> {
    match record.kind {
        ClipKind::Image => {
            let Some(path) = record.image_path.as_deref() else { return Some("image".into()); };
            if clipboard_service::image_content_hash(path).is_err() { return Some("image".into()); }
        }
        ClipKind::File | ClipKind::Mixed if record.file_paths.is_empty() => return Some("file".into()),
        ClipKind::Text if record.text_content.as_ref().is_none_or(|text| text.is_empty()) => return Some("text".into()),
        _ => {}
    }
    if record.file_paths.iter().any(|path| !Path::new(path).exists()) { return Some("file".into()); }
    None
}

fn popup_source(state: &AppState, id: &str) -> Result<Option<String>, String> {
    let mapped = state.popup_sources.lock().map_err(|error| error.to_string())?.get(id).cloned();
    if let Some(source) = mapped {
        return Ok(database::get(&state.paths, &source)?.map(|_| source));
    }
    Ok(database::get(&state.paths, id)?.map(|record| record.id))
}

fn favorite_popup_locked(state: &AppState, id: &str, pinned: bool) -> Result<HistoryRecord, String> {
    let record = if let Some(source) = popup_source(state, id)? {
        database::set_pinned(&state.paths, &source, pinned)?
    } else {
        let mut item = state.temp_items.lock().map_err(|error| error.to_string())?.get(id).cloned().ok_or_else(|| "Popup item not found".to_string())?;
        if !pinned { item.is_pinned = false; return Ok(item); }
        // 临时卡片只有显式收藏才落库，关闭历史服务时编辑或置顶本身不产生持久化副作用。
        // A temporary card persists only on explicit favorite; editing or pinning it while history is disabled has no persistence side effect.
        item.id = Uuid::new_v4().to_string();
        item.is_pinned = true;
        let outcome = database::insert_or_refresh(&state.paths, &item)?;
        state.popup_sources.lock().map_err(|error| error.to_string())?.insert(id.to_string(), outcome.record.id.clone());
        resource_store::refresh_cached_record_locked(state, &outcome.record, &outcome.merged_ids)?;
        resource_store::cleanup_after_commit(state, &outcome.retired);
        outcome.record
    };
    resource_store::refresh_cached_record_locked(state, &record, &[])?;
    Ok(record)
}

#[tauri::command]
pub fn toggle_popup_favorite(id: String, pinned: bool, app: AppHandle, state: State<'_, AppState>) -> Result<HistoryRecord, String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let record = favorite_popup_locked(&state, &id, pinned)?;
    notify_record(&app, &record, Vec::new());
    Ok(record)
}

#[tauri::command]
pub fn copy_item(id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let item = state.temp_items.lock().map_err(|error| error.to_string())?.get(&id).cloned();
    let record = match item { Some(item) => item, None => database::get(&state.paths, &id)?.ok_or_else(|| "Record not found".to_string())? };
    if let Some(path) = record.image_path.as_ref() { fs_guard::assert_resource_file(&state.paths, Path::new(path))?; }
    // 平台剪贴板实现通过应用句柄调度系统调用。
    // The platform clipboard uses the application handle to schedule native calls.
    clipboard_service::copy_to_clipboard(&app, &record)
}

#[derive(serde::Serialize)]
pub struct PopupItemPayload {
    #[serde(flatten)]
    pub item: ClipItem,
    pub is_favorited: bool,
    pub source_record_id: Option<String>,
    pub persisted: bool,
}

fn popup_payload(state: &AppState, id: &str) -> Result<PopupItemPayload, String> {
    let item = state.temp_items.lock().map_err(|error| error.to_string())?.get(id).cloned().ok_or_else(|| "Popup item not found".to_string())?;
    let source_record_id = popup_source(state, id)?;
    let is_favorited = match source_record_id.as_deref() { Some(source) => database::get(&state.paths, source)?.is_some_and(|record| record.is_pinned), None => false };
    Ok(PopupItemPayload { item, is_favorited, persisted: source_record_id.is_some(), source_record_id })
}

#[tauri::command]
pub fn get_popup_item(id: String, state: State<'_, AppState>) -> Result<PopupItemPayload, String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    popup_payload(&state, &id)
}

fn edit_popup_text_locked(state: &AppState, id: &str, text: &str) -> Result<(PopupItemPayload, resource_store::RecordUpdated), String> {
    // 置顶编辑保留草稿的首尾空白，使临时和持久条目复制出相同原文。
    // Preserve surrounding whitespace so both temporary and persisted popup items copy the same draft.
    if text.trim().is_empty() { return Err("Text cannot be empty".into()); }
    let event = if let Some(source) = popup_source(state, id)? {
        let outcome = database::update_text_with_merge(&state.paths, &source, text)?;
        resource_store::refresh_cached_record_locked(state, &outcome.record, &outcome.merged_ids)?;
        resource_store::cleanup_after_commit(state, &outcome.retired);
        resource_store::RecordUpdated { source_record_id: outcome.record.id, merged_ids: outcome.merged_ids, deleted_ids: Vec::new() }
    } else {
        let mut items = state.temp_items.lock().map_err(|error| error.to_string())?;
        let item = items.get_mut(id).ok_or_else(|| "Popup item not found".to_string())?;
        if item.kind != ClipKind::Text { return Err("Only text records can be edited".into()); }
        // 临时编辑只更新弹窗拥有的内容，收藏动作才是用户明确授权持久化的边界。
        // Temporary edits change only popup-owned content; favoriting is the explicit authorization boundary for persistence.
        item.text_content = Some(text.to_string());
        item.summary = text.chars().take(200).collect();
        item.bytes = text.len() as i64;
        item.content_hash = clipboard_service::content_hash_for_bytes("text", text.as_bytes());
        item.created_at = Utc::now().to_rfc3339();
        resource_store::RecordUpdated { source_record_id: id.to_string(), merged_ids: Vec::new(), deleted_ids: Vec::new() }
    };
    Ok((popup_payload(state, id)?, event))
}

#[tauri::command]
pub fn update_popup_text(id: String, text: String, app: AppHandle, state: State<'_, AppState>) -> Result<PopupItemPayload, String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let (payload, event) = edit_popup_text_locked(&state, &id, &text)?;
    let _ = app.emit("record-updated", event);
    if payload.persisted { emit_history_updated(&app); }
    Ok(payload)
}

#[tauri::command]
pub fn read_image_data_url(id: String, state: State<'_, AppState>) -> Result<Option<String>, String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let image_path = if let Some(item) = state.temp_items.lock().map_err(|error| error.to_string())?.get(&id).cloned() {
        item.image_path
    } else {
        database::get(&state.paths, &id)?.and_then(|record| record.image_path)
    };

    let Some(path) = image_path else {
        return Ok(None);
    };
    let source = Path::new(&path);
    let allowed = fs_guard::assert_resource_file(&state.paths, source)?;
    let preview_path = cached_preview_path(&allowed.to_string_lossy());
    let bytes = if preview_path.exists() {
        let preview = fs_guard::assert_resource_file(&state.paths, &preview_path)?;
        fs::read(&preview).map_err(|error| error.to_string())?
    } else {
        clipboard_service::thumbnail_bytes_for_path(&allowed.to_string_lossy(), 420, 260)?
    };
    // 弹窗与历史缩略图只返回小尺寸预览，是为了避免大图首次复制时通过 WebView 传输完整 base64 导致界面卡死。
    // Popup and history thumbnails return only a small preview so first-time large-image copies do not freeze the UI with full base64 transfer.
    Ok(Some(format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(bytes))))
}

fn cached_preview_path(path: &str) -> std::path::PathBuf {
    let source = Path::new(path);
    let parent = source.parent().unwrap_or_else(|| Path::new(""));
    let stem = source.file_stem().and_then(|value| value.to_str()).unwrap_or("preview");
    parent.join(format!("{}-thumb.png", stem))
}

#[derive(serde::Serialize)]
pub struct FilePreviewPayload {
    pub name: String,
    pub path: String,
    pub is_image: bool,
    pub thumbnail_data_url: Option<String>,
}

#[tauri::command]
pub fn read_file_previews(id: String, state: State<'_, AppState>) -> Result<Vec<FilePreviewPayload>, String> {
    let file_paths = if let Some(item) = state.temp_items.lock().map_err(|error| error.to_string())?.get(&id).cloned() {
        item.file_paths
    } else {
        database::get(&state.paths, &id)?.map(|record| record.file_paths).unwrap_or_default()
    };
    let mut previews = Vec::new();
    for path in file_paths.iter() {
        // 文件复制不应有人为展示上限；前端用滚动区域承载完整列表，避免用户复制大量文件时误以为内容丢失。
        // File copies should not have an artificial preview limit; the frontend uses a scrollable area so large selections never look truncated.
        let name = Path::new(path).file_name().and_then(|value| value.to_str()).unwrap_or(path).to_string();
        let is_image = clipboard_service::is_image_path(path);
        // 文件类弹窗只返回文件名和类型，不即时解码图片缩略图，避免复制照片文件时阻塞弹窗加载。
        // File popups return only names and type flags without decoding thumbnails, preventing photo-file copies from blocking popup loading.
        previews.push(FilePreviewPayload { name, path: path.clone(), is_image, thumbnail_data_url: None });
    }
    // 文件预览只返回文件名和缩略图，是为了让弹窗像剪贴板对象而不是路径文本列表。
    // File previews return names and thumbnails only so popups feel like clipboard objects rather than path text lists.
    Ok(previews)
}


#[tauri::command]
pub fn close_popup(id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app_log::info(&state.paths, "popup", format!("close popup requested: {}", id));
    resource_store::release_popup(&state, &id)?;
    popup::close_popup(&app, &id)
}

#[tauri::command]
pub fn pin_popup(id: String, app: AppHandle) -> Result<(), String> {
    if let Some(state) = app.try_state::<AppState>() {
        app_log::info(&state.paths, "popup", format!("pin popup requested: {}", id));
        if let Ok(mut items) = state.temp_items.lock() {
            if let Some(item) = items.get_mut(&id) {
                // 后端也记录弹窗置顶状态，是为了重复复制时能保留已 Pin 窗口，而不是把它误当成普通临时弹窗关闭。
                // The backend also records popup pin state so duplicate copies keep an already pinned window instead of treating it as a disposable transient popup.
                item.is_pinned = true;
            }
        }
    }
    popup::pin_popup(&app, &id)
}

#[tauri::command]
pub fn resize_popup(id: String, width: f64, height: f64, app: AppHandle) -> Result<(), String> {
    if let Some(state) = app.try_state::<AppState>() { app_log::info(&state.paths, "popup", format!("resize popup requested: {} -> {:.0}x{:.0}", id, width, height)); }
    popup::resize_popup(&app, &id, width, height)
}

#[tauri::command]
pub fn refresh_popup_shape(id: String, app: AppHandle) -> Result<(), String> {
    popup::refresh_popup_shape(&app, &id)
}

#[tauri::command]
pub fn save_popup_position(x: f64, y: f64, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app_log::info(&state.paths, "settings", format!("popup default position saved: {:.0},{:.0}", x, y));
    // 保存的是默认弹出锚点，不写入每个已钉住窗口的位置，避免用户拖动历史弹窗时污染默认位置。
    // Only the default popup anchor is saved, so dragging pinned popups will not pollute the preferred spawn point.
    popup::save_position(&app, &state, x, y)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct HistoryExportPayload {
    schema: String,
    exported_at: String,
    records: Vec<HistoryRecord>,
}

const HISTORY_CSV_HEADERS: [&str; 10] = [
    "id",
    "kind",
    "summary",
    "text_content",
    "image_path",
    "file_paths",
    "bytes",
    "created_at",
    "content_hash",
    "is_pinned",
];

fn history_format_kind(format: &str) -> &'static str {
    if format.trim().eq_ignore_ascii_case("csv") {
        "csv"
    } else {
        "json"
    }
}

fn picked_dialog_path(picked: Option<tauri_plugin_dialog::FilePath>) -> Result<Option<PathBuf>, String> {
    match picked {
        Some(file) => file.into_path().map(Some).map_err(|error| error.to_string()),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn export_history(format: String, app: AppHandle, state: State<'_, AppState>) -> Result<Option<String>, String> {
    let kind = history_format_kind(&format);
    let filter_name = if kind == "csv" {
        "ClipAnchor CSV history"
    } else {
        "ClipAnchor JSON history"
    };
    // 导出路径只来自系统保存对话框，是为了禁止前端传入任意磁盘路径并覆盖用户文件。
    // Export paths come only from the native save dialog so the frontend cannot pass an arbitrary disk path and overwrite user files.
    let picked = app
        .dialog()
        .file()
        .set_title(filter_name)
        .set_file_name(&format!("clipanchor-history.{}", kind))
        .add_filter(filter_name, &[kind])
        .blocking_save_file();
    let Some(path) = picked_dialog_path(picked)? else {
        return Ok(None);
    };
    Ok(Some(write_history_export(kind, &path, &state)?))
}

#[tauri::command]
pub async fn import_history(format: String, app: AppHandle, state: State<'_, AppState>) -> Result<Option<ImportSummary>, String> {
    let kind = history_format_kind(&format);
    let filter_name = if kind == "csv" {
        "ClipAnchor CSV history"
    } else {
        "ClipAnchor JSON history"
    };
    // 导入同样只接受对话框选中的文件，避免任意路径被当成历史备份读取。
    // Import likewise accepts only a dialog-chosen file so arbitrary paths cannot be read as history backups.
    let picked = app
        .dialog()
        .file()
        .set_title(filter_name)
        .add_filter(filter_name, &[kind])
        .blocking_pick_file();
    let Some(path) = picked_dialog_path(picked)? else {
        return Ok(None);
    };
    Ok(Some({
        let imported = import_history_from_file(kind, &path, &state)?;
        emit_history_updated(&app);
        imported
    }))
}

fn write_history_export(format: &str, path: &Path, state: &State<'_, AppState>) -> Result<String, String> {
    app_log::info(&state.paths, "data", format!("history export requested: {} -> {}", format, path.display()));
    fs_guard::assert_history_export_path(path, format)?;
    let records = database::list(&state.paths, "", "all", 0)?;
    match format {
        "csv" => export_csv_history(path, &records)?,
        _ => {
            let payload = HistoryExportPayload {
                schema: "clipanchor.history".into(),
                exported_at: Utc::now().to_rfc3339(),
                records,
            };
            let json = serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
            crate::atomic_file::write(path, json.as_bytes())?;
        }
    }
    Ok(path.to_string_lossy().to_string())
}

fn export_csv_history(path: &Path, records: &[HistoryRecord]) -> Result<(), String> {
    let mut file = Vec::new();
    write_csv_row(&mut file, &HISTORY_CSV_HEADERS.iter().map(|value| value.to_string()).collect::<Vec<_>>())?;
    for record in records {
        // CSV 导出使用与 JSON 对等的字段，是为了让表格软件可读的同时不丢失收藏、类型、时间和资源路径等属性。
        // CSV export uses fields equivalent to JSON so spreadsheet-friendly files do not lose favorites, types, timestamps, or resource paths.
        let file_paths = serde_json::to_string(&record.file_paths).map_err(|error| error.to_string())?;
        write_csv_row(&mut file, &[
            record.id.clone(),
            kind_to_export_value(&record.kind).to_string(),
            record.summary.clone(),
            record.text_content.clone().unwrap_or_default(),
            record.image_path.clone().unwrap_or_default(),
            file_paths,
            record.bytes.to_string(),
            record.created_at.clone(),
            record.content_hash.clone(),
            record.is_pinned.to_string(),
        ])?;
    }
    crate::atomic_file::write(path, &file)
}

fn write_csv_row(file: &mut impl Write, values: &[String]) -> Result<(), String> {
    let line = values.iter().map(|value| csv_escape(value)).collect::<Vec<_>>().join(",");
    file.write_all(line.as_bytes()).map_err(|error| error.to_string())?;
    file.write_all(b"\n").map_err(|error| error.to_string())
}

#[derive(Clone, serde::Serialize, Debug)]
pub struct ImportSummary { pub total: usize, pub added: usize, pub merged: usize }

const MAX_IMPORT_RESOURCE_BYTES: u64 = 256 * 1024 * 1024;

fn read_history_text(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    fs::File::open(path).map_err(|error| error.to_string())?.take(fs_guard::MAX_HISTORY_IMPORT_BYTES + 1).read_to_string(&mut text).map_err(|error| error.to_string())?;
    if text.len() as u64 > fs_guard::MAX_HISTORY_IMPORT_BYTES { return Err("History file exceeds the supported limit".into()); }
    Ok(text)
}

fn parse_import_records(format: &str, raw: &str) -> Result<Vec<HistoryRecord>, String> {
    if format != "csv" {
        let value: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|error| error.to_string())?;
        if let Some(schema) = value.get("schema") {
            if schema.as_str() != Some("clipanchor.history") { return Err("Unsupported history schema".into()); }
        }
        let records = value.get("records").cloned().unwrap_or(value);
        return serde_json::from_value(records).map_err(|error| error.to_string());
    }
    let rows = parse_csv_rows(raw.trim_start_matches('\u{feff}'))?;
    if rows.is_empty() { return Ok(Vec::new()); }
    let headers = &rows[0];
    if is_full_history_csv(headers) {
        let map = csv_header_map(headers);
        if map.len() != headers.len() { return Err("Duplicate CSV column names".into()); }
        let mut records = Vec::new();
        for row in rows.iter().skip(1) {
            if row.len() != headers.len() { return Err("CSV row has an unexpected number of columns".into()); }
            let kind_raw = csv_cell(row, &map, "kind");
            if !matches!(kind_raw.trim(), "text" | "image" | "file" | "mixed") { return Err("Unsupported history kind".into()); }
            let paths_raw = csv_cell(row, &map, "file_paths");
            let file_paths = if paths_raw.trim().is_empty() { Vec::new() } else { serde_json::from_str(&paths_raw).map_err(|_| "Invalid CSV file_paths JSON".to_string())? };
            let pinned_raw = csv_cell(row, &map, "is_pinned");
            if !matches!(pinned_raw.trim(), "true" | "false" | "1" | "0") { return Err("Invalid CSV favorite flag".into()); }
            records.push(HistoryRecord {
                id: csv_cell(row, &map, "id"), kind: export_value_to_kind(&kind_raw), summary: csv_cell(row, &map, "summary"),
                text_content: none_if_blank(csv_cell(row, &map, "text_content")), image_path: none_if_blank(csv_cell(row, &map, "image_path")), file_paths,
                bytes: csv_cell(row, &map, "bytes").parse().map_err(|_| "Invalid CSV byte count".to_string())?,
                created_at: csv_cell(row, &map, "created_at"), content_hash: String::new(), is_pinned: csv_bool(&pinned_raw),
            });
        }
        return Ok(records);
    }
    if rows.iter().any(|row| row.len() != 1) { return Err("Unsupported CSV columns".into()); }
    Ok(rows.into_iter().enumerate().filter_map(|(index, row)| {
        let text = row.into_iter().next().unwrap_or_default();
        if text.trim().is_empty() || (index == 0 && text.eq_ignore_ascii_case("text")) { return None; }
        Some(HistoryRecord { id: Uuid::new_v4().to_string(), kind: ClipKind::Text, summary: String::new(), text_content: Some(text), image_path: None, file_paths: Vec::new(), bytes: 0, created_at: Utc::now().to_rfc3339(), content_hash: String::new(), is_pinned: false })
    }).collect())
}

fn normalize_import_record(record: &mut HistoryRecord) -> Result<(), String> {
    // 外部身份和派生哈希都不可信；重新分配身份并从有效载荷计算摘要，避免覆盖无关本地记录。
    // External identities and derived hashes are untrusted; fresh identities and payload-derived metadata prevent unrelated local records from being overwritten.
    record.id = Uuid::new_v4().to_string();
    record.created_at = chrono::DateTime::parse_from_rfc3339(&record.created_at).map_err(|_| "Invalid history timestamp".to_string())?.with_timezone(&Utc).to_rfc3339();
    if record.bytes < 0 { return Err("History byte count cannot be negative".into()); }
    match record.kind {
        ClipKind::Text => {
            let text = record.text_content.as_deref().filter(|text| !text.trim().is_empty()).ok_or_else(|| "Text history payload is missing".to_string())?;
            if record.image_path.is_some() || !record.file_paths.is_empty() { return Err("Text history contains incompatible resource fields".into()); }
            record.summary = text.chars().take(200).collect(); record.bytes = text.len() as i64;
            record.content_hash = clipboard_service::content_hash_for_bytes("text", text.as_bytes());
        }
        ClipKind::Image => {
            if record.text_content.is_some() || !record.file_paths.is_empty() { return Err("Image history contains incompatible payload fields".into()); }
            let source = record.image_path.as_deref().ok_or_else(|| "Image history payload is missing".to_string())?;
            if !Path::new(source).is_file() { return Err("An imported image resource is missing".into()); }
            let size = fs::metadata(source).map_err(|error| error.to_string())?.len();
            let limit = if clipboard_service::is_raw_clipanchor_image(source) { clipboard_service::MAX_IMAGE_DECODED_BYTES as u64 + 16 } else { clipboard_service::MAX_IMAGE_FILE_BYTES };
            if size > limit { return Err("Imported image resource exceeds the supported limit".into()); }
        }
        ClipKind::File | ClipKind::Mixed => {
            if record.file_paths.is_empty() || record.file_paths.iter().any(|path| path.trim().is_empty() || path.contains('\0')) { return Err("File history paths are missing or invalid".into()); }
            if record.image_path.is_some() || record.text_content.is_some() { return Err("File history contains incompatible payload fields".into()); }
            record.content_hash = clipboard_service::content_hash_for_paths(&record.file_paths);
            record.summary = format!("{} file(s)", record.file_paths.len());
            record.bytes = record.file_paths.iter().filter_map(|path| fs::metadata(path).ok()).map(|metadata| metadata.len().min(i64::MAX as u64) as i64).fold(0i64, |sum, value| sum.saturating_add(value));
        }
    }
    Ok(())
}

struct ImportFiles { directory: PathBuf, published: Vec<PathBuf>, committed: bool }
impl Drop for ImportFiles {
    fn drop(&mut self) {
        // 暂存文件和提交前已发布文件由同一作用域拥有，任何中途错误都会撤销本次资源写入。
        // One scope owns staged and pre-commit published files, so every intermediate failure removes this import's resource writes.
        if !self.committed { for path in &self.published { let _ = fs::remove_file(path); } }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn import_history_from_file(format: &str, path: &Path, state: &AppState) -> Result<ImportSummary, String> {
    fs_guard::assert_history_import_file(path, format)?;
    let mut records = parse_import_records(format, &read_history_text(path)?)?;
    fs_guard::assert_import_record_count(records.len())?;
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let mut declared_bytes = 0u64;
    let mut sources = std::collections::HashSet::new();
    for (index, record) in records.iter_mut().enumerate() {
        // 整批预检必须指出失败记录，用户才能修复清单而不必猜测哪一条触发回滚。
        // Full-batch preflight identifies the failing record so users can repair the manifest without guessing which entry caused rollback.
        normalize_import_record(record).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
        if let Some(source) = &record.image_path {
            let source = fs::canonicalize(source).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
            if sources.insert(source.clone()) { declared_bytes = declared_bytes.checked_add(fs::metadata(source).map_err(|error| format!("Import record {}: {}", index + 1, error))?.len()).ok_or_else(|| format!("Import record {}: imported resource budget exceeded", index + 1))?; }
        }
    }
    if declared_bytes > MAX_IMPORT_RESOURCE_BYTES { return Err("Imported resources exceed the total byte limit".into()); }
    let directory = state.paths.resources.join(format!(".import-{}", Uuid::new_v4()));
    fs::create_dir(&directory).map_err(|error| error.to_string())?;
    let mut files = ImportFiles { directory, published: Vec::new(), committed: false };
    let mut prepared = HashMap::<PathBuf, (String, String, i64, String)>::new();
    let mut by_content = HashMap::<String, String>::new();
    let mut copied_bytes = 0u64;
    for (index, record) in records.iter_mut().enumerate() {
        let Some(source) = record.image_path.clone() else { continue; };
        let source = fs::canonicalize(source).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
        if let Some((target, hash, bytes, summary)) = prepared.get(&source) {
            record.image_path = Some(target.clone()); record.content_hash = hash.clone(); record.bytes = *bytes; record.summary = summary.clone(); continue;
        }
        let extension = if clipboard_service::is_raw_clipanchor_image(&source.to_string_lossy()) { "clipanchorrgba".to_string() } else { source.extension().and_then(|value| value.to_str()).unwrap_or("image").to_ascii_lowercase() };
        let name = format!("{}.{}", Uuid::new_v4(), extension);
        let staged = files.directory.join(&name);
        let remaining = MAX_IMPORT_RESOURCE_BYTES.saturating_sub(copied_bytes);
        let mut input = fs::File::open(&source).map_err(|error| format!("Import record {}: {}", index + 1, error))?.take(remaining + 1);
        let mut output = fs::OpenOptions::new().create_new(true).write(true).open(&staged).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
        let copied = std::io::copy(&mut input, &mut output).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
        output.sync_all().map_err(|error| format!("Import record {}: {}", index + 1, error))?;
        drop(output);
        copied_bytes = copied_bytes.checked_add(copied).ok_or_else(|| "Imported resource budget exceeded".to_string())?;
        if copied_bytes > MAX_IMPORT_RESOURCE_BYTES { return Err("Imported resources exceed the total byte limit".into()); }
        let (width, height, bytes) = clipboard_service::read_image_rgba_for_clipboard(&staged.to_string_lossy()).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
        let hash = clipboard_service::content_hash_for_image(width as usize, height as usize, &bytes);
        let byte_count = bytes.len() as i64;
        let summary = format!("Image · {} × {}", width, height);
        let target = if let Some(existing) = by_content.get(&hash) { existing.clone() } else {
            let destination = state.paths.resources.join(&name);
            fs::rename(&staged, &destination).map_err(|error| format!("Import record {}: {}", index + 1, error))?;
            files.published.push(destination.clone());
            let target = destination.to_string_lossy().to_string();
            by_content.insert(hash.clone(), target.clone()); target
        };
        record.image_path = Some(target.clone()); record.content_hash = hash.clone(); record.bytes = byte_count; record.summary = summary.clone();
        prepared.insert(source, (target, hash, byte_count, summary));
    }
    // 全部内容校验通过后才开始单一数据库事务，任何一行失败都不能留下前半批已提交记录。
    // A single database transaction starts only after every payload validates, so a failed row cannot leave earlier rows committed.
    let outcomes = database::import_batch(&state.paths, &records)?;
    files.committed = true;
    let mut inserted = 0usize;
    for outcome in outcomes {
        if !outcome.was_duplicate { inserted += 1; }
        resource_store::refresh_cached_record_locked(state, &outcome.record, &outcome.merged_ids)?;
    }
    if let Err(error) = resource_store::cleanup_unreferenced_locked(state) { app_log::warn(&state.paths, "resources", error); }
    Ok(ImportSummary { total: records.len(), added: inserted, merged: records.len() - inserted })
}

fn kind_to_export_value(kind: &ClipKind) -> &'static str {
    match kind {
        ClipKind::Text => "text",
        ClipKind::Image => "image",
        ClipKind::File => "file",
        ClipKind::Mixed => "mixed",
    }
}

fn export_value_to_kind(value: &str) -> ClipKind {
    match value.trim().to_lowercase().as_str() {
        "image" => ClipKind::Image,
        "file" => ClipKind::File,
        "mixed" => ClipKind::Mixed,
        _ => ClipKind::Text,
    }
}

fn is_full_history_csv(headers: &[String]) -> bool {
    let normalized = headers.iter().map(|value| value.trim().to_lowercase()).collect::<Vec<_>>();
    HISTORY_CSV_HEADERS.iter().all(|header| normalized.iter().any(|value| value == header))
}

fn csv_header_map(headers: &[String]) -> HashMap<String, usize> {
    headers
        .iter()
        .enumerate()
        .map(|(index, value)| (value.trim().to_lowercase(), index))
        .collect()
}

fn csv_cell(row: &[String], header_map: &HashMap<String, usize>, key: &str) -> String {
    header_map.get(key).and_then(|index| row.get(*index)).cloned().unwrap_or_default()
}

fn none_if_blank(value: String) -> Option<String> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() { None } else { Some(value) }
}

fn csv_bool(value: &str) -> bool {
    matches!(value.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "y")
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn parse_csv_rows(raw: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut closed = false;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') { chars.next(); field.push('"'); } else { quoted = false; closed = true; }
            } else { field.push(ch); }
            continue;
        }
        match ch {
            '"' if field.is_empty() && !closed => quoted = true,
            '"' => return Err("Malformed CSV quoting".into()),
            ',' => { row.push(std::mem::take(&mut field)); closed = false; }
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') { chars.next(); }
                row.push(std::mem::take(&mut field));
                if row.len() != 1 || !row[0].is_empty() { rows.push(std::mem::take(&mut row)); } else { row.clear(); }
                closed = false;
                fs_guard::assert_import_record_count(rows.len().saturating_sub(1))?;
            }
            _ if closed => return Err("Unexpected data after a quoted CSV field".into()),
            _ => field.push(ch),
        }
    }
    if quoted { return Err("Unterminated CSV quoted field".into()); }
    if !field.is_empty() || !row.is_empty() || closed { row.push(field); rows.push(row); }
    Ok(rows)
}

#[derive(serde::Serialize)]
pub struct DataUsagePayload {
    pub bytes: u64,
    pub display: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_store::TestStore;
    fn text_record(value: &str) -> HistoryRecord {
        HistoryRecord { id: "external-pinned-identity".into(), kind: ClipKind::Text, summary: "untrusted summary".into(), text_content: Some(value.into()), image_path: None, file_paths: Vec::new(), bytes: 0, created_at: "2026-10-24T00:00:00+00:00".into(), content_hash: "forged".into(), is_pinned: false }
    }
    #[test]
    fn importer_rebuilds_identity_and_content_metadata() {
        let mut record = text_record("actual content");
        normalize_import_record(&mut record).unwrap();
        assert!(Uuid::parse_str(&record.id).is_ok());
        assert_eq!(record.summary, "actual content");
        assert_eq!(record.content_hash, clipboard_service::content_hash_for_bytes("text", b"actual content"));
    }
    #[test]
    fn missing_image_is_invalid_before_import_and_copy() {
        let mut record = text_record("unused"); record.kind = ClipKind::Image; record.text_content = None;
        assert!(normalize_import_record(&mut record).is_err());
        assert_eq!(invalid_record_reason(&record).as_deref(), Some("image"));
    }
    #[test]
    fn csv_rejects_malformed_quotes_and_preserves_quoted_newlines() {
        assert!(parse_csv_rows("a,\"unfinished").is_err());
        assert!(parse_csv_rows("\"a\"oops,b").is_err());
        assert_eq!(parse_csv_rows("\"line\r\nend\",x\r\n").unwrap(), vec![vec!["line\r\nend", "x"]]);
    }
    #[test]
    fn failed_import_rolls_back_published_images_and_all_rows() {
        let store = TestStore::new();
        let source = store.state.paths.root.join("source.png");
        image::RgbaImage::from_pixel(1, 1, image::Rgba([12, 34, 56, 255])).save(&source).unwrap();
        let mut image_record = text_record("unused"); image_record.kind = ClipKind::Image; image_record.text_content = None; image_record.image_path = Some(source.to_string_lossy().to_string());
        let input = store.state.paths.root.join("history.json");
        fs::write(&input, serde_json::to_vec(&vec![image_record, text_record("reject")]).unwrap()).unwrap();
        rusqlite::Connection::open(&store.state.paths.database).unwrap().execute_batch("CREATE TRIGGER reject_import BEFORE INSERT ON records WHEN NEW.text_content = 'reject' BEGIN SELECT RAISE(ABORT, 'injected failure'); END;").unwrap();
        assert!(import_history_from_file("json", &input, &store.state).is_err());
        assert!(database::list(&store.state.paths, "", "all", 0).unwrap().is_empty());
        assert_eq!(fs::read_dir(&store.state.paths.resources).unwrap().count(), 0);
    }
    #[test]
    fn invalid_import_reports_its_record_and_leaves_existing_data_untouched() {
        let store = TestStore::new();
        let input = store.state.paths.root.join("history.json");
        let mut invalid = text_record("unused"); invalid.kind = ClipKind::Image; invalid.text_content = None;
        fs::write(&input, serde_json::to_vec(&vec![text_record("valid first row"), invalid]).unwrap()).unwrap();
        let error = import_history_from_file("json", &input, &store.state).err().unwrap();
        assert!(error.starts_with("Import record 2:"), "{}", error);
        assert!(database::list(&store.state.paths, "", "all", 0).unwrap().is_empty());
        assert_eq!(fs::read_dir(&store.state.paths.resources).unwrap().count(), 0);
    }
    #[test]
    fn repeated_import_reports_added_and_merged_counts() {
        let store = TestStore::new();
        let input = store.state.paths.root.join("history.json");
        fs::write(&input, serde_json::to_vec(&vec![text_record("same")]).unwrap()).unwrap();
        let first = import_history_from_file("json", &input, &store.state).unwrap();
        let second = import_history_from_file("json", &input, &store.state).unwrap();
        assert_eq!((first.total, first.added, first.merged), (1, 1, 0));
        assert_eq!((second.total, second.added, second.merged), (1, 0, 1));
    }
    #[test]
    fn temporary_popup_edits_persist_only_after_explicit_favorite() {
        let store = TestStore::new();
        store.state.settings.lock().unwrap().history_service_enabled = false;
        let mut item = text_record("initial"); item.id = "popup".into(); item.is_pinned = true;
        store.state.temp_items.lock().unwrap().insert(item.id.clone(), item);
        let _storage = store.state.storage_lock.lock().unwrap();
        let (edited, _) = edit_popup_text_locked(&store.state, "popup", "edited temporary content").unwrap();
        assert!(!edited.persisted); assert!(edited.item.is_pinned); assert!(!edited.is_favorited);
        assert!(database::list(&store.state.paths, "", "all", 0).unwrap().is_empty());
        let saved = favorite_popup_locked(&store.state, "popup", true).unwrap();
        let payload = popup_payload(&store.state, "popup").unwrap();
        assert!(payload.persisted); assert!(payload.is_favorited); assert!(payload.item.is_pinned);
        assert_eq!(payload.source_record_id.as_deref(), Some(saved.id.as_str()));
        assert_eq!(saved.text_content.as_deref(), Some("edited temporary content"));
        assert_eq!(database::list(&store.state.paths, "", "all", 0).unwrap().len(), 1);
    }
    #[test]
    fn editing_one_popup_rebinds_and_updates_other_popups_after_merge() {
        let store = TestStore::new();
        let mut first = text_record("alpha"); normalize_import_record(&mut first).unwrap();
        let mut second = text_record("beta"); normalize_import_record(&mut second).unwrap(); second.is_pinned = true;
        database::insert_or_refresh(&store.state.paths, &first).unwrap();
        database::insert_or_refresh(&store.state.paths, &second).unwrap();
        let first_id = first.id.clone(); let second_id = second.id.clone();
        first.id = "popup-a".into(); first.is_pinned = true;
        second.id = "popup-b".into(); second.is_pinned = false;
        store.state.temp_items.lock().unwrap().extend([(first.id.clone(), first), (second.id.clone(), second)]);
        store.state.popup_sources.lock().unwrap().extend([("popup-a".into(), first_id.clone()), ("popup-b".into(), second_id.clone())]);
        let _storage = store.state.storage_lock.lock().unwrap();
        let (_, event) = edit_popup_text_locked(&store.state, "popup-a", "beta").unwrap();
        let other = popup_payload(&store.state, "popup-b").unwrap();
        assert_eq!(event.merged_ids, vec![second_id]);
        assert_eq!(other.source_record_id.as_deref(), Some(first_id.as_str()));
        assert_eq!(other.item.text_content.as_deref(), Some("beta"));
        assert!(!other.item.is_pinned); assert!(other.is_favorited);
        assert_eq!(database::list(&store.state.paths, "", "all", 0).unwrap().len(), 1);
    }

}
