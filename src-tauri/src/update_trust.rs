// 更新源域名白名单、SHA-256 计算、发布 URL 与本地安装包信任边界校验。
// Update host allowlist, SHA-256 hashing, release URL checks, and local package trust validation.

use crate::fs_guard;
use crate::paths::DataPaths;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

// 仅允许 GitHub 官方发布与资产 CDN 域名参与自动更新请求及重定向。
// Restricts auto-update requests and redirects to official GitHub release and asset CDN hosts.
const ALLOWED_HOSTS: &[&str] = &[
    "github.com",
    "www.github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

// 计算字节切片或文件的 64 位小写十六进制 SHA-256 摘要（文件按 64 KiB 分块读取）。
// Computes a 64-char lowercase hex SHA-256 digest for bytes or a file streamed in 64 KiB chunks.
pub fn hex_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{:02x}", byte))
        .collect()
}

pub fn hex_sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{:02x}", byte))
        .collect())
}

// 仅放行无 userinfo、默认 443 端口且域名在白名单内的 HTTPS URL。
// Accepts only HTTPS URLs without userinfo, on default port 443, and matching ALLOWED_HOSTS.
pub fn is_allowed_download_url(value: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    if url.scheme() != "https" {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if let Some(port) = url.port() {
        if port != 443 {
            return false;
        }
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    ALLOWED_HOSTS.iter().any(|allowed| host.eq_ignore_ascii_case(allowed))
}

pub fn assert_allowed_download_url(value: &str) -> Result<(), String> {
    if is_allowed_download_url(value) {
        Ok(())
    } else {
        Err("Update URL host is not allowed".into())
    }
}

pub const RELEASES_URL: &str = "https://github.com/SELFEMO/ClipAnchor/releases";

// 强制资产下载地址严格匹配本仓库指定 tag 与资产名，防止跨仓库或跨资产替换。
// Enforces exact equality with this repository's release URL for the given tag and asset name.
pub fn assert_release_asset_url(value: &str, tag: &str, name: &str) -> Result<(), String> {
    if [tag, name].iter().any(|part| part.contains(['/', '\\', '?', '#']) || part.contains(".."))
        || value != format!("{RELEASES_URL}/download/{tag}/{name}") {
        return Err(format!("Unexpected release URL for {name} in {tag}"));
    }
    Ok(())
}

pub fn assert_manual_release_url(value: &str) -> Result<(), String> {
    // 手动入口也只能打开本项目发布资源，避免可变状态把用户送到无关下载站。
    // Manual actions may open only this project's releases so mutable state cannot send users to unrelated download sites.
    assert_allowed_download_url(value)?;
    let url = reqwest::Url::parse(value).map_err(|_| "Invalid manual update URL")?;
    let releases = "/SELFEMO/ClipAnchor/releases";
    if url.host_str() != Some("github.com") || !(url.path() == releases || url.path().starts_with(&format!("{}/", releases))) {
        return Err("Manual updates must open this project's release page or asset".into());
    }
    Ok(())
}

// 从 GitHub API 的 sha256:<64 hex> 字段提取摘要；缺失或非 SHA-256 一律拒绝。
// Extracts the digest from GitHub's sha256:<64 hex> field, rejecting missing or non-SHA-256 values.
pub fn release_sha256(digest: Option<&str>) -> Option<&str> {
    let sha = digest?.strip_prefix("sha256:")?;
    (sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(sha)
}

// 校验本地更新包位于 updates 目录内且实际 SHA-256 与记录一致，返回规范化路径。
// Ensures a local package resides under updates and matches the recorded SHA-256, returning its canonical path.
pub fn trusted_update_package_path(
    paths: &DataPaths,
    downloaded_path: &str,
    expected_sha256: &str,
) -> Result<PathBuf, String> {
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("Update package hash is missing or invalid".into());
    }
    let canonical = fs_guard::assert_update_file(paths, Path::new(downloaded_path))?;
    let actual = hex_sha256_file(&canonical)?;
    if actual != expected {
        return Err("Update package hash does not match the download record".into());
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::DataPaths;
    use std::fs;

    #[test]
    fn allows_only_https_github_hosts() {
        assert!(is_allowed_download_url(
            "https://api.github.com/repos/SELFEMO/ClipAnchor/releases"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/1"
        ));
        assert!(is_allowed_download_url(
            "https://github.com/SELFEMO/ClipAnchor/releases/download/v1/app.msi"
        ));
        assert!(!is_allowed_download_url("http://api.github.com/releases"));
        assert!(!is_allowed_download_url("https://evil.example/app.msi"));
        assert!(!is_allowed_download_url("https://github.com.evil.example/app.msi"));
        assert!(!is_allowed_download_url("https://user:pass@github.com/app.msi"));
        assert!(!is_allowed_download_url("https://api.github.com:8443/releases"));
    }

    #[test]
    fn manual_downloads_remain_within_the_original_release_repository() {
        assert!(assert_manual_release_url("https://github.com/SELFEMO/ClipAnchor/releases").is_ok());
        assert!(assert_manual_release_url("https://github.com/SELFEMO/ClipAnchor/releases/download/tag/app.exe").is_ok());
        assert!(assert_manual_release_url("https://github.com/other/project/releases").is_err());
        assert!(assert_manual_release_url("https://github.com/SELFEMO/ClipAnchor/releases-other").is_err());
    }

    #[test]
    fn only_complete_github_sha256_digests_are_accepted() {
        let sha = "aF".repeat(32);
        assert_eq!(release_sha256(Some(&format!("sha256:{sha}"))), Some(sha.as_str()));
        assert_eq!(release_sha256(None), None);
        assert_eq!(release_sha256(Some(&format!("sha512:{sha}"))), None);
        assert_eq!(release_sha256(Some("sha256:abcd")), None);
        assert_eq!(release_sha256(Some(&format!("sha256:{}", "g".repeat(64)))), None);
    }

    #[test]
    fn release_url_must_match_the_repository_tag_and_asset() {
        let url = "https://github.com/SELFEMO/ClipAnchor/releases/download/release-v1.0.2/app.exe";
        assert!(assert_release_asset_url(url, "release-v1.0.2", "app.exe").is_ok());
        assert!(assert_release_asset_url(url, "release-v1.0.1", "app.exe").is_err());
        assert!(assert_release_asset_url(url, "release-v1.0.2", "other.exe").is_err());
        assert!(assert_release_asset_url("https://github.com/another/project/releases/download/tag/app.exe", "tag", "app.exe").is_err());
    }

    #[test]
    fn install_path_must_live_under_updates_and_match_hash() {
        let root = std::env::temp_dir().join(format!(
            "clipanchor-update-trust-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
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
        let package = paths.data.join("updates").join("ClipAnchor.msi");
        fs::write(&package, b"installer-bytes").unwrap();
        let hash = hex_sha256(b"installer-bytes");
        assert!(trusted_update_package_path(&paths, &package.to_string_lossy(), &hash).is_ok());
        assert!(trusted_update_package_path(&paths, &package.to_string_lossy(), &hex_sha256(b"other")).is_err());

        let outsider = root.join("evil.msi");
        fs::write(&outsider, b"installer-bytes").unwrap();
        assert!(trusted_update_package_path(&paths, &outsider.to_string_lossy(), &hash).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
