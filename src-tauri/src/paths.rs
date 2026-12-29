// 跨平台运行数据目录解析、旧数据迁移、WebView2 缓存重定向与语言包来源同步。
// Cross-platform data directory resolution, legacy migration, WebView2 storage routing, and language pack source sync.
use std::{collections::HashSet, env, fs, path::{Path, PathBuf}};

// 将程序所在目录与可写数据目录分开，供各服务共用解析结果。
// Separates the executable directory from writable data paths shared across services.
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

// 以可执行文件位置为起点，按平台选定数据根目录并派生各存储路径。
// Resolves the platform data root from the executable location and derives storage paths from it.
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

// macOS 将数据保存在用户的 Application Support 中，使其独立于应用包。
// macOS keeps data in the user’s Application Support directory outside the app bundle.
#[cfg(target_os = "macos")]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    let home = env::var_os("HOME").map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "HOME must be an absolute path".to_string())?;
    let data = home.join("Library/Application Support/ClipAnchor");
    migrate_macos_bundle_data(root, &data)?;
    Ok(data)
}

// Windows 通过程序同级标记文件识别便携包。
// Windows recognizes a portable package by a marker beside the executable.
#[cfg(target_os = "windows")]
pub(crate) fn is_windows_portable(root: &Path) -> bool {
    root.join("ClipAnchor.portable").is_file()
}

// Windows 便携包使用同级 data，安装版使用当前用户的本地应用数据目录。
// Portable Windows builds use sibling data storage while installed builds use the user’s local app data directory.
#[cfg(target_os = "windows")]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    if is_windows_portable(root) {
        return Ok(root.join("data"));
    }
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "LOCALAPPDATA must be an absolute path".to_string())?;
    Ok(local.join("ClipAnchor").join("data"))
}

// 其余平台将数据保存在程序同级的 data 目录。
// Other platforms keep data in a sibling data directory.
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    Ok(root.join("data"))
}

// Linux 先处理用户明确指定的存储位置，再根据写入权限选择默认目录。
// Linux honors explicit storage choices before probing for a writable default.
#[cfg(target_os = "linux")]
fn resolve_data_dir(root: &Path) -> Result<PathBuf, String> {
    let sibling = root.join("data");
    let portable = portable_mode_requested();
    let custom = env::var("CLIPANCHOR_DATA_DIR").ok();
    if portable || explicit_linux_data_dir(custom.as_deref()).is_some() {
        // 便携模式和显式数据目录都不探测同级目录是否可写，避免 Homebrew Cellar 里被提前创建出会被升级删除的 data。
        // Portable mode and an explicit data directory skip the sibling writability probe so Homebrew does not create a Cellar data folder that upgrades delete.
        let data = select_linux_data_dir(portable, custom.as_deref(), &sibling, false, PathBuf::new());
        if !data.is_absolute() {
            return Err("CLIPANCHOR_DATA_DIR must be an absolute path".to_string());
        }
        return Ok(data);
    }

    if directory_is_writable(&sibling) {
        // 开发环境和解压式 Linux 包通常位于用户可写目录；优先使用同级 data 才能保留真正的便携体验。
        // Development and unpacked Linux builds usually live in writable user folders, so the sibling data directory remains the first choice for portability.
        return Ok(select_linux_data_dir(false, None, &sibling, true, PathBuf::new()));
    }

    // deb/rpm 安装后的可执行文件通常位于 /usr/bin 或 /usr/lib，普通用户无法写入同级 data；回退到用户数据目录可避免 SQLite/settings 初始化失败。
    // After deb/rpm installation the executable usually lives under /usr/bin or /usr/lib, where normal users cannot write sibling data; falling back prevents SQLite/settings startup failures.
    Ok(select_linux_data_dir(false, None, &sibling, false, linux_user_data_dir()?))
}

// 空白环境变量不构成显式目录选择。
// A blank environment value leaves the data directory unspecified.
#[cfg(any(target_os = "linux", test))]
fn explicit_linux_data_dir(value: Option<&str>) -> Option<PathBuf> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

// 目录优先级依次为便携模式、自定义目录、可写同级目录和用户目录。
// Priority runs from portable mode to a custom path, a writable sibling, then user storage.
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

// 命令行和环境变量均可显式请求便携模式。
// Either a command-line flag or an environment variable can request portable mode.
#[cfg(target_os = "linux")]
pub(crate) fn portable_mode_requested() -> bool {
    env::args().any(|arg| arg == "--portable")
        || env::var("CLIPANCHOR_PORTABLE").map(|value| matches!(value.as_str(), "1" | "true" | "TRUE" | "yes" | "YES")).unwrap_or(false)
}

// 实际创建临时文件来判断当前用户能否写入候选目录。
// Probes the current user’s write access by creating a temporary file in the candidate directory.
#[cfg(target_os = "linux")]
fn directory_is_writable(path: &Path) -> bool {
    if fs::create_dir_all(path).is_err() {
        return false;
    }
    let probe = path.join(format!(".clipanchor-write-test-{}", uuid::Uuid::new_v4()));
    match fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

// 优先采用绝对路径形式的 XDG_DATA_HOME，否则使用用户目录下的 .local/share。
// Uses an absolute XDG_DATA_HOME when available and otherwise selects .local/share under the user’s home.
#[cfg(target_os = "linux")]
fn linux_user_data_dir() -> Result<PathBuf, String> {
    if let Ok(value) = env::var("XDG_DATA_HOME") {
        let trimmed = value.trim();
        if Path::new(trimmed).is_absolute() {
            return Ok(Path::new(trimmed).join("ClipAnchor").join("data"));
        }
    }
    let home = env::var("HOME").map_err(|error| error.to_string())?;
    Ok(Path::new(&home).join(".local/share/ClipAnchor/data"))
}

// 仅在旧数据复制完成后写入迁移标记，允许下次启动继续未完成的迁移。
// Marks migration complete only after copying legacy data so an interrupted migration can resume on launch.
#[cfg(target_os = "macos")]
fn migrate_macos_bundle_data(root: &Path, persistent_data: &Path) -> Result<(), String> {
    let legacy_data = root.join("data");
    let marker = persistent_data.join(".bundle-data-migrated");
    if !legacy_data.exists() || legacy_data == persistent_data || marker.is_file() {
        return Ok(());
    }

    // macOS 更新会整体替换 .app；首次启动新版时把旧包内 data 迁移到 Application Support，才能从根源上避免设置随应用覆盖而丢失。
    // macOS updates replace the whole .app bundle; migrating legacy in-bundle data to Application Support on first launch prevents settings from being lost during replacement.
    copy_dir_contents(&legacy_data, persistent_data).map_err(|error| error.to_string())?;
    crate::atomic_file::write(&marker, b"")
}

// 迁移时保留已有目标文件，先复制数据库和资源，最后复制设置。
// Preserves existing files during migration and copies the database and resources before settings.
#[cfg(target_os = "macos")]
fn copy_dir_contents(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    fs::DirBuilder::new().recursive(true).mode(0o700).create(to)?;
    let mut entries = fs::read_dir(from)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| match entry.file_name().to_str() {
        Some("clipanchor.db" | "resources") => 0,
        Some("settings.json") => 2,
        _ => 1,
    });
    for entry in entries {
        if entry.file_name() == ".bundle-data-migrated" { continue; }
        let source = entry.path();
        let target = to.join(entry.file_name());
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            copy_dir_contents(&source, &target)?;
        } else if metadata.is_file() && !target.try_exists()? {
            let temporary = to.join(format!(".clipanchor-{}.tmp", uuid::Uuid::new_v4()));
            let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
            let result = (|| {
                std::io::copy(&mut fs::File::open(source)?, &mut file)?;
                file.sync_all()?;
                fs::hard_link(&temporary, &target)
            })();
            fs::remove_file(&temporary)?;
            result?;
        }
    }
    Ok(())
}



// 管理语言包删除/迁移标记文件、将随包语言模板同步至可写目录，并确保运行目录与安全权限就绪。
// Manages language-pack deletion/migration markers, syncs bundled templates to writable storage, and ensures runtime directories and permissions.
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
    deleted.insert(format!("code:{}", code.replace('_', "-").to_ascii_lowercase()));
    save_language_markers(&path, &deleted)
}

pub fn clear_language_pack_deleted(paths: &DataPaths, file_name: &str, code: &str) -> Result<(), String> {
    let _guard = LANGUAGE_MARKER_LOCK.lock().map_err(|_| "Language metadata is unavailable".to_string())?;
    let path = paths.data.join("language-pack-deletions.json");
    let mut deleted = read_language_markers(&path)?;
    deleted.remove(&format!("file:{}", file_name.to_lowercase()));
    deleted.remove(&format!("code:{}", code.replace('_', "-").to_ascii_lowercase()));
    save_language_markers(&path, &deleted)
}

pub fn sync_language_pack_sources(paths: &DataPaths, resource_dir: Option<&Path>) -> Result<usize, String> {
    use std::io::Read;
    const MAX_PACK_BYTES: usize = 2 * 1024 * 1024;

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
    #[cfg(not(target_os = "windows"))]
    candidates.push((paths.root.join("data/locales"), true));
    #[cfg(debug_assertions)]
    if let Ok(current) = env::current_dir() {
        candidates.push((current.join("extension-locales"), false));
        #[cfg(not(target_os = "windows"))]
        candidates.push((current.join("data/locales"), true));
        if current.file_name().and_then(|name| name.to_str()) == Some("src-tauri") {
            if let Some(parent) = current.parent() {
                candidates.push((parent.join("extension-locales"), false));
                #[cfg(not(target_os = "windows"))]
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
            let mut bytes = Vec::new();
            fs::File::open(&file).map_err(|error| error.to_string())?
                .take(MAX_PACK_BYTES as u64 + 1)
                .read_to_end(&mut bytes).map_err(|error| error.to_string())?;
            if bytes.len() > MAX_PACK_BYTES { continue; }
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|error| error.to_string())?;
        }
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
