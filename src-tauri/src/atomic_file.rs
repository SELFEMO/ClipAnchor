// 原子文件写入工具：先写同目录临时文件并刷盘，再以原子替换覆盖目标路径。
// Atomic file writer: writes and fsyncs a sibling temp file before atomically replacing the target path.
use std::{fs::{self, OpenOptions}, io::Write, path::Path};

// 同目录临时文件先完整同步再替换，避免断电或写入失败把仍可恢复的配置截断。
// Syncing a complete sibling temporary file before replacement keeps interrupted writes from truncating recoverable settings.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("File has no parent directory")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = parent.join(format!(".clipanchor-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary).map_err(|error| error.to_string())?;
        file.write_all(bytes).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        replace(&temporary, path)?;
        #[cfg(unix)]
        if let Ok(directory) = fs::File::open(parent) { let _ = directory.sync_all(); }
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(&temporary); }
    result
}

#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> Result<(), String> {
    fs::rename(from, to).map_err(|error| error.to_string())
}

#[cfg(windows)]
fn replace(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    // 使用 MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH 确保 Windows 原子替换并落盘。
    // Uses MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH for durable atomic replacement on Windows.
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    #[link(name = "kernel32")]
    extern "system" { fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32; }
    let from = from.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let to = to.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    // SAFETY: 源路径和目标路径均为以零结尾的 UTF-16 数组，调用返回前由本函数持有。
    // SAFETY: Both paths are NUL-terminated UTF-16 buffers owned by this function until the call returns.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn replaces_existing_file_and_preserves_it_on_failure() {
        let root = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join(format!("clipanchor-atomic-{}", uuid::Uuid::new_v4()));
        let file = root.join("settings.json");
        super::write(&file, b"first").unwrap();
        super::write(&file, b"second").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"second");
        let directory = root.join("directory");
        std::fs::create_dir(&directory).unwrap();
        assert!(super::write(&directory, b"bad").is_err());
        assert!(directory.is_dir());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }
}
