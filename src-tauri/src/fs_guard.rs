// 路径规范化、目录逃逸防护以及历史导入/导出边界校验。
// Path canonicalization, directory-escape guards, and history import/export boundary checks.

use crate::paths::DataPaths;
use std::{
    fs,
    path::{Path, PathBuf},
};

// 限制单次历史导入的文件字节数（50 MiB）与最大记录数（20,000 条）。
// Caps single history imports at 50 MiB and 20,000 records.
pub const MAX_HISTORY_IMPORT_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_HISTORY_IMPORT_RECORDS: usize = 20_000;

pub(crate) fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    // Windows canonicalize 会加上 \\?\ 或 \\?\UNC\ 前缀；NSIS 安装器与路径包含判断都需要普通 Win32 路径。
    // Windows canonicalize adds \\?\ or \\?\UNC\ prefixes; NSIS and containment checks require plain Win32 paths.
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

// 规范化现有路径并按组件前缀校验是否落在允许目录内；assert_update_file 同时拒收符号链接并确保 updates 目录存在。
// Canonicalizes existing paths and enforces component-wise containment; assert_update_file also rejects symlinks and ensures updates exists.
pub fn canonicalize_existing(paths: &DataPaths, path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|error| {
        crate::app_log::warn(paths, "fs_guard", format!("Cannot resolve path {}: {}", path.display(), error));
        "Cannot resolve path".to_string()
    })
}

pub fn path_is_within(path: &Path, root: &Path) -> bool {
    let path = strip_verbatim_prefix(path);
    let root = strip_verbatim_prefix(root);
    path.starts_with(&root)
}

pub fn assert_path_within(paths: &DataPaths, path: &Path, root: &Path, label: &str) -> Result<PathBuf, String> {
    let canonical = canonicalize_existing(paths, path)?;
    let root = canonicalize_existing(paths, root)?;
    if !path_is_within(&canonical, &root) {
        return Err(format!("{} is outside the allowed directory", label));
    }
    Ok(canonical)
}

pub fn assert_resource_file(paths: &DataPaths, candidate: &Path) -> Result<PathBuf, String> {
    assert_path_within(paths, candidate, &paths.resources, "Image path")
}

pub(crate) fn update_directory(paths: &DataPaths) -> Result<PathBuf, String> {
    let updates = paths.data.join("updates");
    fs::create_dir_all(&updates).map_err(|error| error.to_string())?;
    if !fs::symlink_metadata(&updates).map_err(|error| error.to_string())?.is_dir() {
        return Err("Invalid update directory".into());
    }
    canonicalize_existing(paths, &updates)
}

pub fn assert_update_file(paths: &DataPaths, candidate: &Path) -> Result<PathBuf, String> {
    let updates = update_directory(paths)?;
    if !fs::symlink_metadata(candidate).map_err(|error| error.to_string())?.is_file() {
        return Err("Update package must be a regular file".into());
    }
    let canonical = canonicalize_existing(paths, candidate)?;
    if canonical.parent() != Some(updates.as_path()) {
        return Err("Update package is outside the allowed directory".into());
    }
    Ok(canonical)
}

// 校验历史导入/导出扩展名、文件大小上限与记录条数上限。
// Validates history import/export extensions, file size limits, and record count caps.
fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn assert_history_file_extension(path: &Path, format: &str) -> Result<(), String> {
    let expected = match format.trim().to_ascii_lowercase().as_str() {
        "csv" => "csv",
        "json" => "json",
        _ => return Err("Unsupported history format".into()),
    };
    let actual = extension_of(path);
    if actual != expected {
        return Err(format!("History file must use .{} extension", expected));
    }
    Ok(())
}

pub fn assert_history_import_file(path: &Path, format: &str) -> Result<PathBuf, String> {
    if !path.is_file() {
        return Err("Selected history file does not exist".into());
    }
    assert_history_file_extension(path, format)?;
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_HISTORY_IMPORT_BYTES {
        return Err(format!(
            "History file is larger than {} MB",
            MAX_HISTORY_IMPORT_BYTES / (1024 * 1024)
        ));
    }
    Ok(path.to_path_buf())
}

pub fn assert_history_export_path(path: &Path, format: &str) -> Result<(), String> {
    assert_history_file_extension(path, format)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub fn assert_import_record_count(count: usize) -> Result<(), String> {
    if count > MAX_HISTORY_IMPORT_RECORDS {
        return Err(format!(
            "History import exceeds {} records",
            MAX_HISTORY_IMPORT_RECORDS
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::DataPaths;
    use std::fs;

    fn temp_paths() -> (DataPaths, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "clipanchor-fs-guard-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("resources")).unwrap();
        fs::create_dir_all(root.join("updates")).unwrap();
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
    fn accepts_files_inside_resources() {
        let (paths, root) = temp_paths();
        let file = paths.resources.join("shot.png");
        fs::write(&file, b"png").unwrap();
        let allowed = assert_resource_file(&paths, &file).unwrap();
        assert!(path_is_within(&allowed, &fs::canonicalize(&paths.resources).unwrap()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_files_outside_resources() {
        let (paths, root) = temp_paths();
        let outsider = root.join("secret.txt");
        fs::write(&outsider, b"nope").unwrap();
        assert!(assert_resource_file(&paths, &outsider).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_parent_directory_escape() {
        let (paths, root) = temp_paths();
        let escaped = paths.resources.join("..").join("secret.txt");
        fs::write(root.join("secret.txt"), b"nope").unwrap();
        assert!(assert_resource_file(&paths, &escaped).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn history_import_requires_matching_extension_and_size() {
        let dir = std::env::temp_dir().join(format!(
            "clipanchor-history-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let json = dir.join("backup.json");
        fs::write(&json, b"{}").unwrap();
        assert!(assert_history_import_file(&json, "json").is_ok());
        assert!(assert_history_import_file(&json, "csv").is_err());
        let csv = dir.join("backup.csv");
        fs::write(&csv, b"id\n").unwrap();
        assert!(assert_history_import_file(&csv, "csv").is_ok());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn import_record_count_is_capped() {
        assert!(assert_import_record_count(1).is_ok());
        assert!(assert_import_record_count(MAX_HISTORY_IMPORT_RECORDS).is_ok());
        assert!(assert_import_record_count(MAX_HISTORY_IMPORT_RECORDS + 1).is_err());
    }

    #[test]
    fn strip_verbatim_prefix_removes_extended_length_prefix() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\D:\updates\ClipAnchor.msi")),
            PathBuf::from(r"D:\updates\ClipAnchor.msi")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"D:\updates\ClipAnchor.msi")),
            PathBuf::from(r"D:\updates\ClipAnchor.msi")
        );
    }

    #[test]
    fn strip_verbatim_prefix_rewrites_unc_extended_paths() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\ClipAnchor.msi")),
            PathBuf::from(r"\\server\share\ClipAnchor.msi")
        );
    }
}
