// 托管图像资源及缩略图的引用计数核对、安全回收与弹窗缓存同步。
// Reference-checked reclamation of managed image resources/thumbnails and popup cache synchronization.
use crate::{app_log, database, fs_guard, models::{AppState, HistoryRecord}};
use std::{collections::HashSet, fs, path::{Path, PathBuf}};

pub fn preview_path(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}-thumb.png", path.file_stem().and_then(|value| value.to_str()).unwrap_or("preview")))
}

fn referenced_paths(state: &AppState) -> Result<HashSet<PathBuf>, String> {
    let mut paths = database::image_paths(&state.paths)?;
    paths.extend(state.temp_items.lock().map_err(|error| error.to_string())?.values().filter_map(|item| item.image_path.clone()));
    let root = fs::canonicalize(&state.paths.resources).map_err(|error| error.to_string())?;
    let mut referenced = HashSet::new();
    for path in paths {
        let source = Path::new(&path);
        let resolved = fs_guard::assert_resource_file(&state.paths, source).ok().or_else(|| {
            // 原图已缺失时仍按受限父目录保留组身份，避免把尚被引用的缩略图误当孤儿。
            // Preserve group identity through its confined parent when the original is missing, so referenced previews are not mistaken for orphans.
            if source.exists() || !owned_name(source) { return None; }
            let parent = fs::canonicalize(source.parent()?).ok()?;
            if !fs_guard::path_is_within(&parent, &root) { return None; }
            Some(parent.join(source.file_name()?))
        });
        if let Some(path) = resolved { referenced.insert(preview_path(&path)); referenced.insert(path); }
    }
    Ok(referenced)
}

fn owned_name(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or("");
    uuid::Uuid::parse_str(stem.strip_suffix("-thumb").unwrap_or(stem)).is_ok()
}

// 调用者持有 storage_lock，数据库与弹窗引用才能在检查和删除之间保持稳定。
// Callers hold storage_lock so database and popup references remain stable between checking and removing files.
pub fn cleanup_candidates_locked(state: &AppState, records: &[HistoryRecord]) -> Result<(), String> {
    let referenced = referenced_paths(state)?;
    let candidates = records.iter().filter_map(|record| record.image_path.as_ref()).flat_map(|path| {
        let path = PathBuf::from(path);
        [path.clone(), preview_path(&path)]
    });
    remove_unreferenced(state, candidates, &referenced)
}

fn remove_unreferenced(state: &AppState, candidates: impl IntoIterator<Item = PathBuf>, referenced: &HashSet<PathBuf>) -> Result<(), String> {
    let remove = |path: &Path| -> Result<(), String> {
        if !owned_name(path) { return Ok(()); }
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
        // 回收只处理真实托管文件，符号链接不能把 UUID 文件名映射到用户的其他文件。
        // Reclaim only real managed files; symlinks must not map UUID names onto unrelated user files.
        if !metadata.is_file() || metadata.file_type().is_symlink() { return Ok(()); }
        let allowed = fs_guard::assert_resource_file(&state.paths, path)?;
        if referenced.contains(&allowed) || !owned_name(&allowed) { return Ok(()); }
        fs::remove_file(allowed).map_err(|error| error.to_string())
    };
    let mut failed = false;
    for path in candidates {
        if let Err(error) = remove(&path) {
            failed = true;
            app_log::warn(&state.paths, "resources", format!("Failed to remove {}: {error}", path.display()));
        }
    }
    if failed { Err("Some unused image resources could not be removed; cleanup will retry".into()) } else { Ok(()) }
}

pub fn cleanup_unreferenced_locked(state: &AppState) -> Result<(), String> {
    let referenced = referenced_paths(state)?;
    let candidates = fs::read_dir(&state.paths.resources).map_err(|error| error.to_string())?
        .map(|entry| entry.map(|entry| entry.path())).collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
    for path in &candidates {
        let name = path.file_name().and_then(|value| value.to_str()).unwrap_or("");
        let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        if metadata.is_dir() && !metadata.file_type().is_symlink() && name.strip_prefix(".import-").is_some_and(|value| uuid::Uuid::parse_str(value).is_ok()) {
            let allowed = fs_guard::assert_resource_file(&state.paths, path)?;
            let root = fs::canonicalize(&state.paths.resources).map_err(|error| error.to_string())?;
            // 暂存清理仅能命中资源根目录的直接子目录，绝不能递归删除根目录本身或链接目标。
            // Staging cleanup may remove only a direct child of the resource root, never the root itself or a linked target.
            if allowed.parent() != Some(root.as_path()) || allowed.file_name() != path.file_name() { continue; }
            fs::remove_dir_all(allowed).map_err(|error| error.to_string())?;
        }
    }
    // 启动和维护时按实际引用重试回收，崩溃遗留文件或上次删除失败不再永久堆积。
    // Startup and maintenance retry reclamation from live references so crash leftovers and failed deletions do not accumulate forever.
    remove_unreferenced(state, candidates, &referenced)
}

pub fn cleanup_unreferenced(state: &AppState) -> Result<(), String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    cleanup_unreferenced_locked(state)
}

pub fn start_cleanup_worker(state: AppState) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
        // 独立维护重试会回收临时占用导致删除失败的文件，无需用户重启或再次执行清空。
        // Independent maintenance retries reclaim files whose deletion failed temporarily without requiring a restart or another clear action.
        if let Err(error) = cleanup_unreferenced(&state) { app_log::warn(&state.paths, "resources", error); }
    });
}

pub fn release_popup(state: &AppState, id: &str) -> Result<(), String> {
    let _storage = state.storage_lock.lock().map_err(|error| error.to_string())?;
    let item = state.temp_items.lock().map_err(|error| error.to_string())?.remove(id);
    state.popup_sources.lock().map_err(|error| error.to_string())?.remove(id);
    if let Some(item) = item {
        if let Err(error) = cleanup_candidates_locked(state, &[item]) { app_log::warn(&state.paths, "resources", error); }
    }
    Ok(())
}

pub fn cleanup_after_commit(state: &AppState, records: &[HistoryRecord]) {
    // 数据库已提交后，清理失败不能伪装成保存失败，否则前端重试会造成第二次修改。
    // Once the database commits, cleanup failure must not masquerade as save failure and cause a second mutation on retry.
    if let Err(error) = cleanup_candidates_locked(state, records) { app_log::warn(&state.paths, "resources", error); }
}

#[derive(Clone, serde::Serialize)]
pub struct RecordUpdated { pub source_record_id: String, pub merged_ids: Vec<String>, pub deleted_ids: Vec<String> }

// 刷新弹窗缓存记录内容时必须保留原 item.is_pinned（窗口置顶态），不可用数据库收藏态覆盖。
// When refreshing cached popup records, preserve the existing item.is_pinned (window pin state) instead of overwriting it with the DB favorite flag.
pub fn refresh_cached_record_locked(state: &AppState, record: &HistoryRecord, merged_ids: &[String]) -> Result<(), String> {
    let mut items = state.temp_items.lock().map_err(|error| error.to_string())?;
    let mut sources = state.popup_sources.lock().map_err(|error| error.to_string())?;
    // 合并后先重绑定来源并同步内容，所有窗口才能继续引用保留下来的真实记录。
    // Merges rebind sources before syncing content so every window continues to reference the surviving record.
    for (id, item) in items.iter_mut() {
        let source = sources.get(id).cloned().unwrap_or_else(|| id.clone());
        if source == record.id || merged_ids.contains(&source) {
            let pinned = item.is_pinned;
            *item = record.clone();
            item.id = id.clone();
            item.is_pinned = pinned;
            sources.insert(id.clone(), record.id.clone());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_names_include_both_resource_group_members() {
        let id = uuid::Uuid::new_v4().to_string();
        let original = PathBuf::from(format!("{id}.clipanchorrgba"));
        assert!(owned_name(&original));
        assert!(owned_name(&preview_path(&original)));
        assert!(!owned_name(Path::new("user-document.png")));
    }
    #[test]
    fn resource_group_survives_live_popup_and_is_deleted_on_last_release() {
        let store = TestStore::new();
        let original = store.state.paths.resources.join(format!("{}.png", uuid::Uuid::new_v4()));
        let thumbnail = preview_path(&original);
        fs::write(&original, b"image fixture").unwrap(); fs::write(&thumbnail, b"thumbnail fixture").unwrap();
        let item = HistoryRecord { id: "record".into(), kind: crate::models::ClipKind::Image, summary: "image".into(), text_content: None, image_path: Some(original.to_string_lossy().to_string()), file_paths: Vec::new(), bytes: 13, created_at: chrono::Utc::now().to_rfc3339(), content_hash: "image-fixture".into(), is_pinned: false };
        database::insert_or_refresh(&store.state.paths, &item).unwrap();
        let mut popup = item.clone(); popup.id = "popup".into();
        store.state.temp_items.lock().unwrap().insert(popup.id.clone(), popup);
        {
            let _storage = store.state.storage_lock.lock().unwrap();
            let deleted = database::delete_force(&store.state.paths, &[item.id]).unwrap();
            cleanup_candidates_locked(&store.state, &deleted).unwrap();
            assert!(original.exists()); assert!(thumbnail.exists());
        }
        release_popup(&store.state, "popup").unwrap();
        assert!(!original.exists()); assert!(!thumbnail.exists());
    }
    #[test]
    fn missing_original_keeps_referenced_preview_until_last_release() {
        let store = TestStore::new();
        let original = store.state.paths.resources.join(format!("{}.png", uuid::Uuid::new_v4()));
        let thumbnail = preview_path(&original);
        fs::write(&thumbnail, b"recoverable preview").unwrap();
        let item = HistoryRecord { id: "missing-image".into(), kind: crate::models::ClipKind::Image, summary: "image".into(), text_content: None, image_path: Some(original.to_string_lossy().to_string()), file_paths: Vec::new(), bytes: 0, created_at: chrono::Utc::now().to_rfc3339(), content_hash: "missing-fixture".into(), is_pinned: false };
        database::insert_or_refresh(&store.state.paths, &item).unwrap();
        cleanup_unreferenced(&store.state).unwrap();
        assert!(thumbnail.exists());
        {
            let _storage = store.state.storage_lock.lock().unwrap();
            let removed = database::delete_force(&store.state.paths, &[item.id]).unwrap();
            cleanup_candidates_locked(&store.state, &removed).unwrap();
        }
        assert!(!thumbnail.exists());
    }

    #[test]
    fn maintenance_reclaims_crash_orphans_but_preserves_unmanaged_files() {
        let store = TestStore::new();
        let orphan = store.state.paths.resources.join(format!("{}.png", uuid::Uuid::new_v4()));
        let user_file = store.state.paths.resources.join("user-file.png");
        fs::write(&orphan, b"orphan").unwrap(); fs::write(preview_path(&orphan), b"thumb").unwrap(); fs::write(&user_file, b"keep").unwrap();
        let staging = store.state.paths.resources.join(format!(".import-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&staging).unwrap(); fs::write(staging.join("incomplete"), b"pending").unwrap();
        cleanup_unreferenced(&store.state).unwrap();
        assert!(!orphan.exists()); assert!(!preview_path(&orphan).exists()); assert!(!staging.exists()); assert!(user_file.exists());
    }

}

#[cfg(test)]
pub(crate) struct TestStore { pub state: AppState }
#[cfg(test)]
impl TestStore {
    pub fn new() -> Self {
        use crate::{models::AppSettings, paths::DataPaths};
        use std::sync::{Arc, Mutex, atomic::{AtomicI64, AtomicU64}};
        let base = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let root = base.join(format!("clipanchor-storage-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("resources")).unwrap();
        let paths = DataPaths { root: root.clone(), data: root.clone(), database: root.join("history.db"), settings: root.join("settings.json"), resources: root.join("resources"), exports: root.join("exports"), locales: root.join("locales"), logs: root.join("logs") };
        let state = AppState { paths, settings: Arc::new(Mutex::new(AppSettings::default())), temp_items: Arc::new(Mutex::new(Default::default())), monitor_stop: Arc::new(Mutex::new(None)), monitor_heartbeat: Arc::new(AtomicI64::new(0)), storage_lock: Arc::new(Mutex::new(())), capture_epoch: Arc::new(AtomicU64::new(0)), popup_sources: Arc::new(Mutex::new(Default::default())), startup_issues: Arc::new(Mutex::new(Vec::new())) };
        database::init(&state.paths).unwrap();
        Self { state }
    }
}
#[cfg(test)]
impl Drop for TestStore { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.state.paths.root); } }
