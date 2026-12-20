use std::{collections::HashSet, env, fs, path::{Path, PathBuf}};

#[derive(Clone, Debug)]
pub struct DataPaths {
    pub root: PathBuf,
    pub data: PathBuf,
    pub database: PathBuf,
    pub settings: PathBuf,
    pub resources: PathBuf,
    pub exports: PathBuf,
    pub locales: PathBuf,
    pub logs: PathBuf,
}

pub fn resolve() -> Result<DataPaths, String> {
    let exe = env::current_exe().map_err(|error| error.to_string())?;
    let root = exe.parent().ok_or_else(|| "Cannot resolve executable directory".to_string())?.to_path_buf();
    let data = resolve_data_dir(&root)?;

    Ok(DataPaths {
        root,
        database: data.join("clipanchor.db"),
        settings: data.join("settings.json"),
        resources: data.join("resources"),
        exports: data.join("exports"),
        locales: data.join("locales"),
        logs: data.join("logs"),
        data,
    })
}

#[cfg(target_os = "macos")]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    let home = env::var("HOME").map_err(|error| error.to_string())?;
    let data = Path::new(&home).join("Library/Application Support/ClipAnchor");
    migrate_macos_bundle_data(root, &data)?;
    Ok(data)
}

#[cfg(all(not(target_os = "macos"), not(target_os = "linux")))]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    if let Some(data) = development_data_dir() {
        return Ok(data);
    }
    // 非 macOS/Linux 平台继续使用可执行文件同级 data 目录，保持便携包的既有行为。
    // Non-macOS/Linux platforms keep using the data directory beside the executable to preserve portable-package behavior.
    Ok(root.join("data"))
}

#[cfg(target_os = "linux")]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    if let Some(data) = development_data_dir() {
        return Ok(data);
    }
    let sibling = root.join("data");
    let portable = portable_mode_requested();
    let custom = env::var("CLIPANCHOR_DATA_DIR").ok();
    if portable || explicit_linux_data_dir(custom.as_deref()).is_some() {
        // 便携模式和显式数据目录都不探测同级目录是否可写，避免 Homebrew Cellar 里被提前创建出会被升级删除的 data。
        // Portable mode and an explicit data directory skip the sibling writability probe so Homebrew does not create a Cellar data folder that upgrades delete.
        return Ok(select_linux_data_dir(portable, custom.as_deref(), &sibling, false, PathBuf::new()));
    }

    if directory_is_writable(&sibling) {
        // 解压式 Linux 包可在用户可写目录使用同级 data，以便随应用目录迁移。
        // Unpacked Linux builds use writable sibling data so it can move along with the application directory.
        return Ok(select_linux_data_dir(false, None, &sibling, true, PathBuf::new()));
    }

    // deb/rpm 安装后的可执行文件通常位于 /usr/bin 或 /usr/lib，普通用户无法写入同级 data；回退到用户数据目录可避免 SQLite/settings 初始化失败。
    // After deb/rpm installation the executable usually lives under /usr/bin or /usr/lib, where normal users cannot write sibling data; falling back prevents SQLite/settings startup failures.
    Ok(select_linux_data_dir(false, None, &sibling, false, linux_user_data_dir()?))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn development_data_dir() -> Option<PathBuf> {
    // 只在 Tauri 开发模式接受启动器指定的绝对路径，安装包沿用各平台的存储规则。
    // Accept the launcher's absolute path only in Tauri development mode so packages retain platform storage rules.
    if !tauri::is_dev() { return None; }
    env::var_os("CLIPANCHOR_DEV_DATA_DIR").map(PathBuf::from).filter(|path| path.is_absolute())
}

#[cfg(any(target_os = "linux", test))]
fn explicit_linux_data_dir(value: Option<&str>) -> Option<PathBuf> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

#[cfg(any(target_os = "linux", test))]
fn select_linux_data_dir(portable: bool, custom_dir: Option<&str>, sibling: &Path, sibling_writable: bool, user_data: PathBuf) -> PathBuf {
    if portable {
        // 用户明确要求便携模式时必须坚持软件同级 data 目录，即使系统包安装目录不可写也应暴露真实错误。
        // An explicit portable request must keep data beside the app, even if a system package directory is not writable, so the real permission issue is visible.
        return sibling.to_path_buf();
    }
    if let Some(path) = explicit_linux_data_dir(custom_dir) {
        // Homebrew 启动脚本会设置 CLIPANCHOR_DATA_DIR。Cellar 对安装用户可写，必须让这个目录压过同级 data，升级才不会丢掉数据库。
        // The Homebrew launcher sets CLIPANCHOR_DATA_DIR. The Cellar is writable for the installing user, so this directory must win over sibling data or upgrades delete the database.
        return path;
    }
    if sibling_writable {
        return sibling.to_path_buf();
    }
    user_data
}

#[cfg(target_os = "linux")]
fn portable_mode_requested() -> bool {
    env::args().any(|arg| arg == "--portable")
        || env::var("CLIPANCHOR_PORTABLE").map(|value| matches!(value.as_str(), "1" | "true" | "TRUE" | "yes" | "YES")).unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn directory_is_writable(path: &Path) -> bool {
    if fs::create_dir_all(path).is_err() {
        return false;
    }
    let probe = path.join(".clipanchor-write-test");
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "linux")]
fn linux_user_data_dir() -> Result<PathBuf, String> {
    if let Ok(value) = env::var("XDG_DATA_HOME") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Ok(Path::new(trimmed).join("ClipAnchor").join("data"));
        }
    }
    let home = env::var("HOME").map_err(|error| error.to_string())?;
    Ok(Path::new(&home).join(".local/share/ClipAnchor/data"))
}

#[cfg(target_os = "macos")]
fn migrate_macos_bundle_data(root: &Path, persistent_data: &Path) -> Result<(), String> {
    let legacy_data = root.join("data");
    if !legacy_data.exists() || legacy_data == persistent_data {
        return Ok(());
    }

    fs::create_dir_all(persistent_data).map_err(|error| error.to_string())?;
    let persistent_has_settings = persistent_data.join("settings.json").exists();
    let persistent_has_database = persistent_data.join("clipanchor.db").exists();
    if !persistent_has_settings && !persistent_has_database {
        // macOS 更新会整体替换 .app；首次启动新版时把旧包内 data 迁移到 Application Support，才能从根源上避免设置随应用覆盖而丢失。
        // macOS updates replace the whole .app bundle; migrating legacy in-bundle data to Application Support on first launch prevents settings from being lost during replacement.
        copy_dir_contents(&legacy_data, persistent_data)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn copy_dir_contents(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(from).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        let metadata = entry.metadata().map_err(|error| error.to_string())?;
        if metadata.is_dir() {
            copy_dir_contents(&source, &target)?;
        } else if metadata.is_file() && !target.exists() {
            fs::copy(&source, &target).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}



static LANGUAGE_MARKER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn read_language_markers(path: &Path) -> Result<HashSet<String>, String> {
    if !path.exists() { return Ok(HashSet::new()); }
    serde_json::from_slice(&fs::read(path).map_err(|error| error.to_string())?)
        .map_err(|_| "Language migration metadata is damaged".to_string())
}

fn save_language_markers(path: &Path, markers: &HashSet<String>) -> Result<(), String> {
    let mut ordered: Vec<_> = markers.iter().collect();
    ordered.sort();
    crate::atomic_file::write(path, &serde_json::to_vec(&ordered).map_err(|error| error.to_string())?)
}

pub fn mark_language_pack_deleted(paths: &DataPaths, file_name: &str, code: &str) -> Result<(), String> {
    let _guard = LANGUAGE_MARKER_LOCK.lock().map_err(|_| "Language metadata is unavailable".to_string())?;
    let path = paths.data.join("language-pack-deletions.json");
    let mut deleted = read_language_markers(&path)?;
    deleted.insert(format!("file:{}", file_name.to_lowercase()));
    deleted.insert(format!("code:{}", code.to_ascii_lowercase()));
    save_language_markers(&path, &deleted)
}

pub fn clear_language_pack_deleted(paths: &DataPaths, file_name: &str, code: &str) -> Result<(), String> {
    let _guard = LANGUAGE_MARKER_LOCK.lock().map_err(|_| "Language metadata is unavailable".to_string())?;
    let path = paths.data.join("language-pack-deletions.json");
    let mut deleted = read_language_markers(&path)?;
    deleted.remove(&format!("file:{}", file_name.to_lowercase()));
    deleted.remove(&format!("code:{}", code.to_ascii_lowercase()));
    save_language_markers(&path, &deleted)
}

pub fn sync_language_pack_sources(paths: &DataPaths, resource_dir: Option<&Path>) -> Result<usize, String> {
    let _guard = LANGUAGE_MARKER_LOCK.lock().map_err(|_| "Language metadata is unavailable".to_string())?;
    fs::create_dir_all(&paths.locales).map_err(|error| error.to_string())?;
    let manifest = paths.data.join("language-source-migrations.json");
    let mut migrated = read_language_markers(&manifest)?;
    let deleted = read_language_markers(&paths.data.join("language-pack-deletions.json"))?;
    let mut candidates = Vec::new();
    if let Some(resources) = resource_dir {
        candidates.push((resources.join("extension-locales"), false));
        candidates.push((resources.join("_up_").join("extension-locales"), false));
    }
    candidates.push((paths.root.join("extension-locales"), false));
    candidates.push((paths.root.join("data/locales"), true));
    if let Ok(current) = env::current_dir() {
        candidates.push((current.join("extension-locales"), false));
        candidates.push((current.join("data/locales"), true));
        if current.file_name().and_then(|name| name.to_str()) == Some("src-tauri") {
            if let Some(parent) = current.parent() {
                candidates.push((parent.join("extension-locales"), false));
                candidates.push((parent.join("data/locales"), true));
            }
        }
    }
    let destination = normalized_existing_path(&paths.locales);
    let mut copied = 0;
    for (source, migrate_once) in candidates {
        if !source.is_dir() { continue; }
        let identity = normalized_existing_path(&source);
        if identity == destination || (migrate_once && migrated.contains(&identity)) { continue; }
        // 旧数据目录只迁移一次，安装资源仅补缺失；二者都不覆盖活动副本，也不能恢复用户已删除的语言。
        // Legacy data migrates once and bundles only fill missing files; neither replaces active copies nor restores deleted languages.
        for file in collect_language_json_files(&source, 3) {
            let Some(name) = file.file_name().and_then(|name| name.to_str()) else { continue; };
            let target = paths.locales.join(name);
            if target.exists() || deleted.contains(&format!("file:{}", name.to_lowercase())) { continue; }
            let bytes = fs::read(&file).map_err(|error| error.to_string())?;
            let declared = serde_json::from_slice::<serde_json::Value>(&bytes).ok()
                .and_then(|value| value.get("code").and_then(|code| code.as_str()).map(str::to_owned))
                .unwrap_or_else(|| file.file_stem().unwrap_or_default().to_string_lossy().to_string());
            if deleted.contains(&format!("code:{}", declared.replace('_', "-").to_ascii_lowercase())) { continue; }
            crate::atomic_file::write(&target, &bytes)?;
            copied += 1;
        }
        if migrate_once {
            migrated.insert(identity);
            save_language_markers(&manifest, &migrated)?;
        }
    }
    Ok(copied)
}

fn collect_language_json_files(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0usize)];
    while let Some((directory, depth)) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => continue,
            };
            if file_type.is_dir() && depth < max_depth {
                pending.push((path, depth + 1));
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let is_json = path
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| value.eq_ignore_ascii_case("json"))
                .unwrap_or(false);
            if is_json {
                files.push(path);
            }
        }
    }
    files.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
    files
}

fn normalized_existing_path(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

pub fn configure_webview_storage(paths: &DataPaths) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let webview_data = paths.data.join("webview2");
        fs::create_dir_all(&webview_data).map_err(|error| error.to_string())?;
        // WebView2 默认把 HTTP 缓存写入 LocalAppData；在创建任何 WebView 之前覆盖 UDF，是为了把 f_* 缓存块与其他运行数据统一收敛到 data/。
        // WebView2 writes its HTTP cache under LocalAppData by default; overriding the UDF before any WebView is created keeps f_* cache blocks together with the other runtime data under data/.
        env::set_var("WEBVIEW2_USER_DATA_FOLDER", &webview_data);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = paths;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn webview_storage_path(paths: &DataPaths) -> PathBuf {
    paths.data.join("webview2")
}

pub fn ensure(paths: &DataPaths) -> Result<(), String> {
    for path in [&paths.data, &paths.resources, &paths.exports, &paths.locales, &paths.logs] {
        fs::create_dir_all(path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn language_paths(root: &Path) -> DataPaths {
        let data = root.join("active");
        DataPaths {
            root: root.join("bundle"), settings: data.join("settings.json"), database: data.join("clipanchor.db"),
            resources: data.join("resources"), exports: data.join("exports"), locales: data.join("locales"),
            logs: data.join("logs"), data,
        }
    }

    #[test]
    fn migration_preserves_edits_and_deleted_packs_across_new_sources() {
        let root = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(format!("clipanchor-language-{}", uuid::Uuid::new_v4()));
        let paths = language_paths(&root);
        let first = root.join("first-package");
        let second = root.join("second-package");
        fs::create_dir_all(first.join("extension-locales")).unwrap();
        fs::create_dir_all(second.join("extension-locales")).unwrap();
        fs::create_dir_all(&paths.locales).unwrap();
        let file_name = "custom-audit-language.json";
        let source = br#"{"code":"zz-AUDIT","messages":{"hello":"source"}}"#;
        let edited = br#"{"code":"zz-AUDIT","messages":{"hello":"manual edit"}}"#;
        fs::write(first.join("extension-locales").join(file_name), source).unwrap();
        fs::write(second.join("extension-locales").join(file_name), source).unwrap();
        let target = paths.locales.join(file_name);
        fs::write(&target, edited).unwrap();
        sync_language_pack_sources(&paths, Some(&first)).unwrap();
        assert_eq!(fs::read(&target).unwrap(), edited);
        mark_language_pack_deleted(&paths, file_name, "zz-AUDIT").unwrap();
        fs::remove_file(&target).unwrap();
        sync_language_pack_sources(&paths, Some(&first)).unwrap();
        sync_language_pack_sources(&paths, Some(&second)).unwrap();
        assert!(!target.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn damaged_migration_manifest_is_not_silently_reset() {
        let root = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(format!("clipanchor-language-{}", uuid::Uuid::new_v4()));
        let paths = language_paths(&root);
        fs::create_dir_all(&paths.data).unwrap();
        let manifest = paths.data.join("language-source-migrations.json");
        fs::write(&manifest, b"broken").unwrap();
        assert!(sync_language_pack_sources(&paths, None).is_err());
        assert_eq!(fs::read(manifest).unwrap(), b"broken");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn linux_portable_mode_keeps_sibling_data_dir() {
        let chosen = select_linux_data_dir(true, Some("/custom"), Path::new("/app/data"), true, PathBuf::from("/home/data"));
        assert_eq!(chosen, PathBuf::from("/app/data"));
    }

    #[test]
    fn linux_custom_data_dir_precedes_writable_sibling() {
        let chosen = select_linux_data_dir(false, Some("  /custom/clip  "), Path::new("/app/data"), true, PathBuf::from("/home/data"));
        assert_eq!(chosen, PathBuf::from("/custom/clip"));
    }

    #[test]
    fn linux_blank_custom_data_dir_uses_writable_sibling() {
        let chosen = select_linux_data_dir(false, Some("   "), Path::new("/app/data"), true, PathBuf::from("/home/data"));
        assert_eq!(chosen, PathBuf::from("/app/data"));
    }

    #[test]
    fn linux_unwritable_sibling_uses_user_data_dir() {
        let chosen = select_linux_data_dir(
            false,
            None,
            Path::new("/usr/bin/data"),
            false,
            PathBuf::from("/home/.local/share/ClipAnchor/data"),
        );
        assert_eq!(chosen, PathBuf::from("/home/.local/share/ClipAnchor/data"));
    }
}
