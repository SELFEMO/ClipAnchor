// 自动更新状态机、GitHub Release 检查下载与三端安装交接服务。
// Auto-update state machine, GitHub Release discovery/download, and cross-platform installer handoff.

use crate::{app_log, models::UpdateStatusPayload, paths::DataPaths, update_trust};
use crate::fs_guard;
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
#[cfg(target_os = "macos")]
use std::os::unix::fs::PermissionsExt;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Stdio;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::{AtomicBool, Ordering as AtomicOrdering}, Mutex},
    thread,
    time::Duration,
};

const UPDATE_STATUS_FILE: &str = "update-status.json";
const UPDATE_DIR: &str = "updates";
const RELEASE_API_URL: &str = "https://api.github.com/repos/SELFEMO/ClipAnchor/releases";
const DOWNLOAD_USER_AGENT: &str = "ClipAnchor-Updater";

// 记录单次安装尝试的目标版本与可执行路径，防止旧副本或历史结果误确认。
// Records the target version and executable path for one install attempt to reject stale acknowledgements.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct InstallAttempt {
    id: String,
    target_version: String,
    #[serde(default)]
    target_executable: String,
    started_at: i64,
}

// 独立安装助手回写的尝试结果，通过 attempt_id 与当前安装绑定。
// Outcome written back by the detached installer helper, bound to the current attempt via attempt_id.
#[derive(Debug, Deserialize)]
struct InstallResult {
    attempt_id: String,
    success: bool,
    message: String,
}

// 下载完成后与安装包配套落盘的校验收据，供安装交接阶段二次核对。
// Verification receipt saved beside a downloaded package and re-checked during install handoff.
#[derive(Debug, Deserialize, Serialize)]
struct VerifiedDownload {
    asset_url: String,
    sha256: String,
}

// GitHub Releases API 响应子集，仅保留版本筛选与展示所需字段。
// Subset of the GitHub Releases API response retaining only fields needed for selection and display.
#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

// GitHub Release 资产元数据，含上传状态与官方 SHA-256 digest。
// GitHub Release asset metadata including upload state and published SHA-256 digest.
#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
    state: String,
    digest: Option<String>,
}

static UPDATE_CHECK_RUNNING: AtomicBool = AtomicBool::new(false);
static UPDATE_INSTALL_HANDOFF_STARTED: AtomicBool = AtomicBool::new(false);
static UPDATE_STATUS_LOCK: Mutex<()> = Mutex::new(());

struct UpdateCheckGuard;

impl Drop for UpdateCheckGuard {
    fn drop(&mut self) {
        UPDATE_CHECK_RUNNING.store(false, AtomicOrdering::Release);
    }
}

// 尝试获取进程级更新检查单飞门闩；安装交接开始后拒绝新检查。
// Acquires the process-wide single-flight check latch; rejects new checks once install handoff starts.
fn try_begin_update_check() -> Option<UpdateCheckGuard> {
    if UPDATE_INSTALL_HANDOFF_STARTED.load(AtomicOrdering::Acquire) { return None; }
    // 同一进程只允许一个检查任务写状态文件，是为了避免启动检查与手动检查互相覆盖、重复下载或重复弹出提示。
    // Only one check may write the status file per process, preventing startup and manual checks from overwriting each other, downloading twice, or reopening the same prompt.
    UPDATE_CHECK_RUNNING
        .compare_exchange(false, true, AtomicOrdering::AcqRel, AtomicOrdering::Acquire)
        .ok()
        .map(|_| UpdateCheckGuard)
}

pub fn startup_background_check(app: &AppHandle, paths: &DataPaths, started_in_lite_mode: bool, auto_update_enabled: bool) -> Result<UpdateStatusPayload, String> {
    let Some(check_guard) = try_begin_update_check() else {
        // 激活已有实例时可能再次走到启动逻辑；复用正在进行的状态可以避免同一轮更新被重复触发。
        // Activating an existing instance can revisit startup logic; reusing the in-flight status prevents the same update cycle from being triggered again.
        let existing = read_status(paths)?.unwrap_or_else(|| checking_status("startup_background"));
        app_log::info(paths, "update", "startup update check reused an in-flight update task");
        return Ok(existing);
    };
    // 先消费安装结果，避免启动检查覆盖失败证据并让用户误以为上一次安装成功。
    // Consume installer outcomes first so startup checks cannot erase failure evidence or imply that the previous install succeeded.
    let checking = mutate_status(paths, |stored| {
        if let Some(installing) = stored.filter(|status| status.status == "installing") {
            return main_open_check_unlocked(paths, installing);
        }
        // 自动更新关闭时仍写入明确状态，是为了让设置页显示真实状态且启动阶段不再访问网络。
        // When auto update is disabled, an explicit status is saved so Settings shows the real state and startup never touches the network.
        let status = if auto_update_enabled {
            checking_status("startup_background")
        } else {
            app_log::info(paths, "update", "startup update check skipped because auto update is disabled");
            disabled_status("startup_background")
        };
        save_status_unlocked(paths, &status)?;
        Ok(status)
    })?;
    if checking.status != "checking" {
        return Ok(checking);
    }

    // 启动检查放入后台线程，是为了让自启动轻量模式和普通启动都不被 GitHub 网络延迟阻塞。
    // Startup checks run in a background thread so GitHub network latency never blocks Lite startup or normal launch.
    app_log::info(
        paths,
        "update",
        format!(
            "startup update check scheduled silently; lite_mode={}",
            started_in_lite_mode
        ),
    );

    let app_for_thread = app.clone();
    let paths_for_thread = paths.clone();
    thread::spawn(move || {
        let _check_guard = check_guard;
        let status = perform_update_check(&paths_for_thread, "startup_background", false);
        // 后台检查只负责准备安装包并提醒，安装必须由用户确认，是为了避免启动时反复提权或失败后循环安装。
        // Background checks only prepare the package and notify; installation requires user confirmation so startup cannot repeatedly elevate or loop after a failed install.
        let published = UPDATE_STATUS_LOCK.lock().map_err(|_| "Update status lock is poisoned".to_string()).and_then(|_guard| {
            save_status_unlocked(&paths_for_thread, &status)?;
            app_for_thread.emit("clipanchor-update-status", status).map_err(|error| error.to_string())
        });
        if let Err(error) = published {
            app_log::warn(&paths_for_thread, "update", format!("Cannot publish startup update status: {error}"));
        }
    });

    Ok(checking)
}

// 依据当前版本、目标进程匹配、回写结果与超时状态收敛 installing。
// Reconciles installing status using current version, target-process match, helper result, and timeout.
fn reconcile_installing_status(
    mut status: UpdateStatusPayload,
    current: &str,
    result: Option<&InstallResult>,
    timed_out: bool,
    package_still_present: bool,
    target_process: bool,
) -> UpdateStatusPayload {
    if status.status != "installing" { return status; }
    status.current_version = Some(current.to_string());
    let replaced = target_process && status.latest_version.as_deref()
        .is_some_and(|latest| reached_version(current, latest));
    if replaced && result.map(|result| result.success).unwrap_or(true) {
        status.status = "idle".into();
        status.update_available = false;
        status.update_failed = false;
        status.install_ready = false;
        status.attention_required = false;
        status.prompt_on_main_open = false;
        status.message = Some("update_install_succeeded".into());
    } else if result.is_some() || timed_out {
        status.status = "update_failed".into();
        status.update_failed = true;
        status.attention_required = true;
        status.prompt_on_main_open = false;
        status.update_available = !replaced;
        status.install_ready = package_still_present && !replaced;
        status.message = Some(result.filter(|result| !result.success).map(|result| result.message.clone()).unwrap_or_else(|| "update_install_failed".into()));
    }
    status
}

// 主界面打开时收敛残留 installing 并按一次性语义消费 prompt_on_main_open。
// Reconciles stale installing state on main-window open and consumes prompt_on_main_open once.
pub fn main_open_check(paths: &DataPaths) -> Result<UpdateStatusPayload, String> {
    mutate_status(paths, |stored| {
        main_open_check_unlocked(paths, stored.unwrap_or_else(|| idle_status("main_open")))
    })
}

fn main_open_check_unlocked(paths: &DataPaths, mut status: UpdateStatusPayload) -> Result<UpdateStatusPayload, String> {
    if status.status == "installing" {
        let attempt = fs::read(paths.data.join(UPDATE_DIR).join("install-attempt.json"))
            .ok().and_then(|bytes| serde_json::from_slice::<InstallAttempt>(&bytes).ok());
        let result = fs::read(paths.data.join(UPDATE_DIR).join("install-result.json"))
            .ok().and_then(|bytes| serde_json::from_slice::<InstallResult>(&bytes).ok());
        #[cfg(target_os = "linux")]
        let process_matches = attempt.as_ref().is_some_and(|attempt| {
            status.latest_version.as_deref() == Some(attempt.target_version.as_str())
                && LinuxInstaller::current().is_ok_and(|installer| {
                    status.asset_name.as_deref() == Some(installer.asset)
                        && attempt_targets_executable(attempt, &installer.executable)
                })
        });
        #[cfg(not(target_os = "linux"))]
        let process_matches = std::env::current_exe().ok().is_some_and(|executable| attempt.as_ref().is_some_and(|attempt| attempt_targets_executable(attempt, &executable)));
        if let Some(attempt) = attempt.as_ref() {
            if process_matches && !attempt.id.is_empty() && attempt.id.chars().all(|ch| ch.is_ascii_digit() || ch == '-')
                && reached_version(&current_version(), &attempt.target_version)
            {
                // 新进程确认目标版本已经启动，避免安装助手靠进程名误认另一个旧副本。
                // The new process acknowledges its target version so helpers cannot mistake another old copy for a successful restart.
                let started = paths.data.join(UPDATE_DIR).join(format!("install-result.json.started-{}", attempt.id));
                if let Err(error) = crate::atomic_file::write(&started, b"started") {
                    app_log::warn(paths, "update", format!("Cannot acknowledge update restart: {error}"));
                }
            }
        }
        let matched = result.filter(|result| attempt.as_ref().map(|attempt| attempt.id == result.attempt_id).unwrap_or(false));
        let timed_out = attempt.as_ref().map(|attempt| Utc::now().timestamp() - attempt.started_at > 600).unwrap_or(true);
        // 结果必须绑定本次尝试，历史日志中的失败文字不能污染后续安装。
        // Outcomes must match this attempt so failure text in historical logs cannot contaminate later installs.
        let package_still_present = status
            .downloaded_path
            .as_deref()
            .map(|path| Path::new(path).is_file())
            .unwrap_or(false);
        #[cfg(target_os = "linux")]
        let package_still_present = package_still_present && process_matches
            && status.latest_version.as_deref().is_some_and(|version| !reached_version(&current_version(), version));
        #[cfg(target_os = "linux")]
        let target_confirmed = process_matches && matched.is_some();
        #[cfg(not(target_os = "linux"))]
        let target_confirmed = process_matches;
        let reconciled = reconcile_installing_status(
            status,
            &current_version(),
            matched.as_ref(),
            timed_out,
            package_still_present,
            target_confirmed,
        );
        if reconciled.status != "installing" {
            save_status_unlocked(paths, &reconciled)?;
            app_log::info(
                paths,
                "update",
                format!("stale installing status reconciled to {}", reconciled.status),
            );
        }
        status = reconciled;
    }
    if status.prompt_on_main_open {
        if is_promptable_update(&status) {
            // 返回给当前主窗口的副本保留提示位，但磁盘状态立即消费该标记，从根源上避免每次激活主窗口都再次弹出同一更新。
            // The copy returned to the current window keeps the prompt bit, while the persisted state consumes it immediately so every activation cannot reopen the same update.
            let response = status.clone();
            status.prompt_on_main_open = false;
            save_status_unlocked(paths, &status)?;
            app_log::info(paths, "update", format!("main window consumed one update prompt; status={}", response.status));
            return Ok(response);
        }

        // 旧状态或无兼容安装包的状态不可提示，清理残留标记可以防止无效弹窗循环。
        // Stale or package-less states are not promptable; clearing leftover flags prevents an invalid dialog loop.
        status.prompt_on_main_open = false;
        status.attention_required = false;
        save_status_unlocked(paths, &status)?;
    }
    app_log::info(paths, "update", format!("main window update status loaded; status={}", status.status));
    Ok(status)
}

pub fn dismiss_prompt(paths: &DataPaths) -> Result<UpdateStatusPayload, String> {
    mutate_status(paths, |stored| {
        let mut status = stored.unwrap_or_else(|| idle_status("dismiss"));
        // “稍后提醒”只影响主动弹窗，不清除可安装更新状态，这样检查更新按钮仍能显示红点并继续安装。
        // Later reminders affect only proactive dialogs, not the installable update state, so the update button can keep its dot and still install.
        status.prompt_on_main_open = false;
        if !is_promptable_update(&status) {
            status.attention_required = false;
        }
        save_status_unlocked(paths, &status)?;
        Ok(status)
    })
}

pub fn manual_check(paths: &DataPaths, source: &str) -> Result<UpdateStatusPayload, String> {
    let Some(check_guard) = try_begin_update_check() else {
        // 连续点击检查按钮时返回同一个进行中状态，是为了避免并发请求删除缓存、覆盖状态或重复下载。
        // Repeated clicks return the same in-flight state so concurrent requests cannot delete cache, overwrite status, or download twice.
        let existing = read_status(paths)?.unwrap_or_else(|| checking_status(source));
        app_log::info(paths, "update", format!("manual update check reused an in-flight task; source={}", source));
        return Ok(existing);
    };

    // 手动检查放入后台线程，是为了让前端立即显示更新页面，并通过轮询看到检查与下载阶段变化。
    // Manual checks run in a background thread so the frontend opens immediately and polls checking and download stages.
    let checking = checking_status(source);
    save_status(paths, &checking)?;
    app_log::info(paths, "update", format!("manual update check scheduled; source={}", source));

    let paths_for_thread = paths.clone();
    let source_for_thread = source.to_string();
    thread::spawn(move || {
        let _check_guard = check_guard;
        let status = perform_update_check(&paths_for_thread, &source_for_thread, true);
        let _ = save_status(&paths_for_thread, &status);
    });

    Ok(checking)
}

pub fn open_manual_download(paths: &DataPaths) -> Result<(), String> {
    let url = read_status(paths)?.and_then(|status| status.asset_url).ok_or("No manual update download is available")?;
    crate::update_trust::assert_manual_release_url(&url)?;
    // 缺少可信摘要时只打开浏览器手动下载，绝不通过此入口启动安装器或提升权限。
    // Without a trusted digest, open only a browser download; this path must never launch an installer or request elevation.
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/open");
    #[cfg(target_os = "linux")]
    let mut command = Command::new("/usr/bin/xdg-open");
    command.arg(url).spawn().map(|_| ()).map_err(|error| error.to_string())
}

pub fn install_downloaded_update(app: &AppHandle, paths: &DataPaths) -> Result<UpdateStatusPayload, String> {
    if UPDATE_INSTALL_HANDOFF_STARTED
        .compare_exchange(false, true, AtomicOrdering::AcqRel, AtomicOrdering::Acquire)
        .is_err()
    {
        // 安装交接一旦开始，后续双击或重复命令只返回当前状态，是为了绝不启动第二份覆盖脚本或第二次提权请求。
        // Once installer handoff starts, later double-clicks or repeated commands only reuse the current state so a second replacement script or elevation prompt can never launch.
        return read_status(paths)?.ok_or_else(|| "Update installation is already starting".to_string());
    }

    if UPDATE_CHECK_RUNNING.load(AtomicOrdering::Acquire) {
        UPDATE_INSTALL_HANDOFF_STARTED.store(false, AtomicOrdering::Release);
        return Err("Wait for the update check to finish before installing".into());
    }
    let result = mutate_status(paths, |stored| {
        let status = stored.ok_or("No downloaded update is available")?;
        let release = status.release_tag.as_deref().and_then(|tag| {
            let version = tag.strip_prefix("release-v")?;
            (status.latest_version.as_deref() == Some(version)
                && version_parts(version)? > version_parts(&current_version())?)
                .then(|| (tag.to_owned(), version.to_owned()))
        });
        install_downloaded_update_once(app, paths, status, release.as_ref())
    });
    match result {
        Ok((status, quit_after_launch)) => {
            if quit_after_launch {
                // 自动覆盖脚本已接管后保持门闩关闭直到进程退出，是为了堵住“脚本已启动但退出事件尚未完成”这一极短的重复点击窗口。
                // After the replacement helper takes over, the latch stays closed until process exit, covering the brief window between helper launch and final shutdown.
                app.exit(0);
            } else {
                UPDATE_INSTALL_HANDOFF_STARTED.store(false, AtomicOrdering::Release);
            }
            Ok(status)
        }
        Err(error) => {
            UPDATE_INSTALL_HANDOFF_STARTED.store(false, AtomicOrdering::Release);
            Err(error)
        }
    }
}

// 规范化可执行路径（Windows 去 verbatim 前缀并转小写），并将 DMG 卷运行目标映射到 /Applications。
// Normalizes executable paths (stripping Windows verbatim prefix and lowercasing) and maps DMG-volume runs to /Applications.
fn normalized_executable_path(path: &Path) -> PathBuf {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(target_os = "windows")]
    { return PathBuf::from(fs_guard::strip_verbatim_prefix(&resolved).to_string_lossy().to_ascii_lowercase()); }
    #[cfg(not(target_os = "windows"))]
    { resolved }
}

fn attempt_targets_executable(attempt: &InstallAttempt, executable: &Path) -> bool {
    // 版本相同的另一个副本不能确认本次安装成功；启动确认必须绑定实际替换的可执行路径。
    // Another copy with the same version cannot acknowledge this installation; startup confirmation must match the executable path actually being replaced.
    !attempt.target_executable.is_empty() && normalized_executable_path(Path::new(&attempt.target_executable)) == normalized_executable_path(executable)
}

#[cfg(not(target_os = "linux"))]
fn installation_target_executable() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    {
        let running = current_macos_app_bundle().ok_or("Cannot locate the running application bundle")?;
        let name = executable.file_name().ok_or("Cannot locate the running executable")?;
        return Ok(macos_install_target_app_bundle(&running).join("Contents/MacOS").join(name));
    }
    #[cfg(not(target_os = "macos"))]
    { Ok(executable) }
}

// 复核下载记录、URL 指纹、缓存路径、SHA-256 与收据后写入 attempt 并启动安装交接。
// Re-validates metadata, URL fingerprint, cache path, SHA-256, and receipt before recording the attempt and launching install handoff.
fn install_downloaded_update_once(app: &AppHandle, paths: &DataPaths, mut status: UpdateStatusPayload, release: Option<&(String, String)>) -> Result<(UpdateStatusPayload, bool), String> {
    if !status.install_ready || !matches!(status.status.as_str(), "downloaded" | "update_failed") {
        return Err("Update package is not ready for installation".into());
    }
    let (tag, expected_version) = release.ok_or("Update does not identify a newer stable release")?;
    #[cfg(target_os = "linux")]
    let installer = LinuxInstaller::current()?;
    #[cfg(target_os = "linux")]
    let expected_name = installer.asset;
    #[cfg(not(target_os = "linux"))]
    let expected_name = installer_name(std::env::consts::OS, std::env::consts::ARCH)
        .ok_or("Unsupported application architecture")?;
    if status.asset_name.as_deref() != Some(expected_name) {
        return Err("Update installer does not match the application architecture and installation channel".into());
    }
    let local_path = status.downloaded_path.clone().unwrap_or_default();
    let expected_hash = status.package_sha256.clone().unwrap_or_default();
    let expected_url_fingerprint = status.asset_url_fingerprint.clone().unwrap_or_default();
    let recorded_url = status.asset_url.clone().unwrap_or_default();
    if local_path.trim().is_empty() {
        return Err("No trusted installer package is available".into());
    }
    if !recorded_url.trim().is_empty() {
        update_trust::assert_release_asset_url(&recorded_url, tag, expected_name)?;
        let actual_fingerprint = update_trust::hex_sha256(recorded_url.as_bytes());
        if expected_url_fingerprint.trim().is_empty() || actual_fingerprint != expected_url_fingerprint {
            return Err("Update URL fingerprint does not match the download record".into());
        }
    } else {
        return Err("Update download metadata is incomplete".into());
    }
    let package = update_trust::trusted_update_package_path(paths, &local_path, &expected_hash)?;
    let cache_name = update_asset_cache_name(&recorded_url, expected_name);
    if package.file_name().and_then(|name| name.to_str()) != Some(cache_name.as_str()) {
        return Err("Update package name does not match the download record".into());
    }
    let receipt_path = package.with_extension("verified.json");
    if !fs::symlink_metadata(&receipt_path).is_ok_and(|meta| meta.is_file()) {
        return Err("Missing or unsafe update download receipt".into());
    }
    let receipt: VerifiedDownload = fs::read(receipt_path)
        .ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| "Check for updates again to verify the release checksum".to_string())?;
    if receipt.asset_url != recorded_url || receipt.sha256 != expected_hash {
        return Err("Update package has no matching published checksum receipt".into());
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        installer.verify_cache(&status, &package, expected_version)?;
    }
    let attempt = InstallAttempt {
        id: format!("{}-{}", Utc::now().timestamp_millis(), std::process::id()),
        target_version: expected_version.clone(),
        #[cfg(target_os = "linux")]
        target_executable: installer.executable.to_string_lossy().into_owned(),
        #[cfg(not(target_os = "linux"))]
        target_executable: installation_target_executable()?.to_string_lossy().to_string(),
        started_at: Utc::now().timestamp(),
    };
    #[cfg(target_os = "linux")]
    let package_ui = !Path::new("/usr/bin/pkexec").try_exists().map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "linux"))]
    let package_ui = false;
    let previous = status.clone();
    let quit_after_launch = !package_ui;
    status.status = if quit_after_launch { "installing".into() } else { "downloaded".into() };
    status.prompt_on_main_open = false;
    status.attention_required = false;
    status.message = Some(installer_handoff_message(quit_after_launch).into());
    status.checked_at = now_string();
    if quit_after_launch {
        let update_dir = paths.data.join(UPDATE_DIR);
        let attempt_path = update_dir.join("install-attempt.json");
        let _ = fs::remove_file(update_dir.join("install-result.json"));
        crate::atomic_file::write(&attempt_path, &serde_json::to_vec(&attempt).map_err(|error| error.to_string())?)?;
        if let Err(error) = save_status_unlocked(paths, &status) {
            let _ = fs::remove_file(&attempt_path);
            return Err(error);
        }
        #[cfg(target_os = "linux")]
        let launch = install_linux_package_update(paths, &installer, &package, &expected_hash, &attempt.id);
        #[cfg(not(target_os = "linux"))]
        let launch = open_installer_path(app, paths, &package, expected_version, &expected_hash, &attempt.id);
        if let Err(error) = launch {
            save_status_unlocked(paths, &previous)?;
            let _ = fs::remove_file(&attempt_path);
            return Err(error);
        }
    } else {
        #[cfg(target_os = "linux")]
        Command::new("/usr/bin/xdg-open").arg(&package).spawn().map_err(|error| error.to_string())?;
        save_status_unlocked(paths, &status)?;
    }
    app_log::info(paths, "update", installer_handoff_log_message(quit_after_launch));
    Ok((status, quit_after_launch))
}

// 拉取 GitHub Releases、筛选最新稳定版与匹配通道资产，流式下载校验并生成状态快照。
// Fetches GitHub Releases, selects the newest stable release and channel asset, streams and verifies it, and returns the status snapshot.
fn perform_update_check(paths: &DataPaths, source: &str, interactive: bool) -> UpdateStatusPayload {
    let current_version = current_version();
    let releases_text = match fetch_url_text(RELEASE_API_URL) {
        Ok(text) => text,
        Err(error) => {
            app_log::warn(paths, "update", format!("release check failed: {}", error));
            let mut status = failed_status(source, "release_check_failed");
            status.current_version = Some(current_version);
            return status;
        }
    };

    let releases = match serde_json::from_str::<Vec<GitHubRelease>>(&releases_text) {
        Ok(value) => value,
        Err(error) => {
            app_log::warn(paths, "update", format!("release response could not be parsed: {}", error));
            let mut status = failed_status(source, "release_metadata_invalid");
            status.current_version = Some(current_version);
            return status;
        }
    };

    let Some((release, version)) = select_newer_release(&releases, &current_version) else {
        app_log::info(paths, "update", format!("no update found; current={}", current_version));
        let mut status = base_status("no_update", source);
        status.service_enabled = true;
        status.current_version = Some(current_version);
        status.prompt_on_main_open = false;
        status.message = Some("up_to_date".into());
        return status;
    };

    let mut status = base_status("update_available", source);
    status.service_enabled = true;
    status.update_available = true;
    status.prompt_on_main_open = false;
    status.attention_required = false;
    status.current_version = Some(current_version);
    status.latest_version = Some(version.into());
    status.release_tag = Some(release.tag_name.clone());
    status.release_name = Some(release.name.clone().unwrap_or_else(|| release.tag_name.clone()));
    status.release_notes = release.body.clone();

    #[cfg(target_os = "macos")]
    if current_macos_app_bundle().is_some_and(|app| macos_homebrew_managed(&macos_install_target_app_bundle(&app))) {
        status.status = "manual_update".into();
        status.message = Some("homebrew_cask_update".into());
        return status;
    }

    let release_page = format!("{}/tag/{}", update_trust::RELEASES_URL, release.tag_name);
    #[cfg(target_os = "linux")]
    let installer = match LinuxInstaller::current() {
        Ok(installer) => installer,
        Err(reason) => {
            status.message = Some(reason.into());
            if reason == "asset_unavailable" {
                status.status = "asset_unavailable".into();
                status.update_failed = true;
            } else {
                status.status = "manual_update".into();
                if reason == "manual_update_required" {
                    status.asset_url = Some(release_page);
                }
            }
            return status;
        }
    };
    #[cfg(target_os = "linux")]
    let name = installer.asset;
    #[cfg(not(target_os = "linux"))]
    let Some(name) = installer_name(std::env::consts::OS, std::env::consts::ARCH) else {
        status.status = "asset_unavailable".into();
        status.update_failed = true;
        status.message = Some("asset_unavailable".into());
        return status;
    };
    status.asset_name = Some(name.into());
    let (asset, published_hash) = match select_installer(release, name) {
        Ok(package) => package,
        Err(reason) => {
            app_log::warn(paths, "update", format!("{} / {name}: {reason}", release.tag_name));
            status.status = if reason == "asset_unavailable" { "asset_unavailable" } else { "update_failed" }.into();
            status.update_failed = true;
            status.message = Some(reason.into());
            status.asset_url = Some(release_page);
            return status;
        }
    };
    status.asset_url = Some(asset.browser_download_url.clone());
    status.asset_url_fingerprint = Some(update_trust::hex_sha256(asset.browser_download_url.as_bytes()));
    status.total_bytes = asset.size;
    status.status = "downloading".into();
    status.message = Some("downloading_package".into());
    let _ = save_status(paths, &status);

    let download = download_asset(paths, asset, published_hash).and_then(|(path, sha256, newly_downloaded)| {
        #[cfg(target_os = "linux")]
        installer.verify_package(&path, version)?;
        save_verified_download(&path, asset, &sha256)?;
        if newly_downloaded {
            if let Err(error) = prune_update_packages(&path) {
                app_log::warn(paths, "update", format!("Cannot remove old update packages: {error}"));
            }
        }
        Ok((path, sha256))
    });
    match download {
        Ok((path, sha256)) => {
            app_log::info(paths, "update", format!("update package downloaded: {}", path.to_string_lossy()));
            status.status = "downloaded".into();
            status.install_ready = true;
            status.prompt_on_main_open = should_prompt_after_background_check(source, interactive);
            status.attention_required = true;
            status.downloaded_path = Some(path.to_string_lossy().to_string());
            status.downloaded_bytes = path.metadata().ok().map(|metadata| metadata.len());
            status.package_sha256 = Some(sha256);
            status.message = Some("package_ready".into());
            status
        }
        Err(error) => {
            app_log::warn(paths, "update", format!("download failed for {name}: {error}"));
            status.asset_url = Some(release_page);
            status.status = "update_failed".into();
            status.update_failed = true;
            status.install_ready = false;
            // 下载失败保持静默且不留下提示位，是为了避免离线启动时每次打开主界面都重复触发同一失败通知。
            // Download failures stay silent and leave no prompt bit so offline startup cannot retrigger the same failure notification on every main-window open.
            status.prompt_on_main_open = false;
            status.attention_required = false;
            status.message = Some(if error == "download_digest_mismatch" { error } else { "download_failed".into() });
            status
        }
    }
}

// 仅选择大于当前版本的非草稿/非预发布 release-vX.Y.Z 及唯一已上传且带 SHA-256 的匹配安装包。
// Selects only non-draft, non-prerelease release-vX.Y.Z newer than current and a single uploaded matching asset with SHA-256.
fn select_newer_release<'a>(releases: &'a [GitHubRelease], current: &str) -> Option<(&'a GitHubRelease, &'a str)> {
    let installed = version_parts(current)?;
    releases.iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = release.tag_name.strip_prefix("release-v")?;
            let parts = version_parts(version)?;
            (parts > installed).then_some((release, version, parts))
        })
        .max_by_key(|(_, _, parts)| *parts)
        .map(|(release, version, _)| (release, version))
}

#[cfg(any(test, not(target_os = "linux")))]
fn installer_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("ClipAnchor_Windows_x64.exe"),
        ("windows", "x86") => Some("ClipAnchor_Windows_x86.exe"),
        ("windows", "aarch64") => Some("ClipAnchor_Windows_arm64.exe"),
        ("macos", "aarch64") => Some("ClipAnchor_macOS_arm64.dmg"),
        ("macos", "x86_64") => Some("ClipAnchor_macOS_x64.dmg"),
        _ => None,
    }
}

fn select_installer<'a>(release: &'a GitHubRelease, name: &str) -> Result<(&'a GitHubAsset, &'a str), &'static str> {
    let mut matches = release.assets.iter().filter(|asset| asset.name == name);
    let asset = matches.next().ok_or("asset_unavailable")?;
    if matches.next().is_some() {
        return Err("asset_ambiguous");
    }
    if asset.state != "uploaded" {
        return Err("asset_not_uploaded");
    }
    update_trust::assert_release_asset_url(&asset.browser_download_url, &release.tag_name, name)
        .map_err(|_| "asset_url_invalid")?;
    let sha = update_trust::release_sha256(asset.digest.as_deref()).ok_or("release_checksum_unavailable")?;
    Ok((asset, sha))
}

// 保留当前安装包并删除 updates 目录下其余旧安装包、收据与 .part 残片。
// Keeps the active package and removes older installers, receipts, and .part leftovers from the updates directory.
fn prune_update_packages(keep: &Path) -> Result<(), String> {
    let dir = keep.parent().ok_or("Missing update directory")?;
    let receipt = keep.with_extension("verified.json");
    let expired_before = Utc::now().timestamp_millis() - 600_000;
    for entry in fs::read_dir(&dir).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path == keep || path == receipt || path.is_dir() {
            continue;
        }
        let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default().to_lowercase();
        let is_installer = matches!(extension.as_str(), "exe" | "msi" | "dmg" | "deb" | "rpm");
        let name = path.file_name().and_then(|value| value.to_str()).unwrap_or_default();
        let expired_ack = name.strip_prefix("install-result.json.started-")
            .and_then(|id| id.split_once('-'))
            .and_then(|(timestamp, _)| timestamp.parse::<i64>().ok())
            .is_some_and(|timestamp| timestamp < expired_before);
        if is_installer || name.ends_with(".part") || name.ends_with(".verified.json") || expired_ack {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn update_asset_cache_name(asset_url: &str, name: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in asset_url.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    // GitHub 不同 Release 可能复用同一个安装包文件名；把资产 URL 指纹写入缓存名可防止同名同体积旧包被下一版本误复用。
    // Different GitHub Releases may reuse one installer filename; adding the asset URL fingerprint prevents an older same-name, same-size package from being reused for a newer release.
    format!("{:016x}-{}", hash, name)
}

// 判定 Windows 便携布局，并剥离缓存文件名的 16 位十六进制 URL 指纹前缀。
// Detects the Windows portable layout and strips the 16-hex URL fingerprint prefix from cached installer names.
#[cfg(any(test, target_os = "windows"))]
fn is_portable_windows_layout(exe: &Path, data_dir: &Path) -> bool {
    let Some(parent) = exe.parent() else {
        return false;
    };
    parent.join("data") == data_dir
}

#[cfg(any(test, target_os = "windows"))]
fn published_installer_file_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ClipAnchor.exe".into());
    const PREFIX_LEN: usize = 16;
    if name.len() > PREFIX_LEN + 1
        && name.as_bytes()[PREFIX_LEN] == b'-'
        && name[..PREFIX_LEN].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        name[PREFIX_LEN + 1..].to_string()
    } else {
        name
    }
}

fn download_asset(paths: &DataPaths, asset: &GitHubAsset, expected_sha256: &str) -> Result<(PathBuf, String, bool), String> {
    // 缓存按资产 URL 指纹、服务端大小和 SHA-256 共同验证，是为了复用完整包，同时避免零字节、中断文件或被替换的安装包被当成可安装更新。
    // Cache reuse validates the asset URL fingerprint, server size, and SHA-256 so complete packages are reused while empty, interrupted, or swapped files cannot be treated as installable.
    let expected_size = asset.size.filter(|size| *size > 0).ok_or("Missing or invalid update package size")?;
    let dir = fs_guard::update_directory(paths)?;
    let target = dir.join(update_asset_cache_name(&asset.browser_download_url, &asset.name));
    if fs::symlink_metadata(&target).is_ok_and(|meta| !meta.is_file()) {
        return Err("Update cache entry is not a regular file".into());
    }
    if target.exists() {
        if let Ok(existing_hash) = update_trust::hex_sha256_file(&target) {
            let size_ok = target.metadata().is_ok_and(|metadata| metadata.len() == expected_size);
            let hash_ok = expected_sha256.eq_ignore_ascii_case(&existing_hash);
            if size_ok && hash_ok {
                return Ok((target, existing_hash, false));
            }
        }
        let _ = fs::remove_file(&target);
    }

    let partial = target.with_file_name(format!(
        "{}.part",
        target.file_name().and_then(|value| value.to_str()).unwrap_or("clipanchor-update")
    ));
    let _ = fs::remove_file(&partial);
    let result = download_url_to_path(&asset.browser_download_url, &partial, expected_size).and_then(|()| {
        let sha256 = update_trust::hex_sha256_file(&partial)?;
        if !expected_sha256.eq_ignore_ascii_case(&sha256) {
            return Err("download_digest_mismatch".into());
        }
        // 先下载到临时文件再同目录重命名，是为了让状态文件永远不会引用只写了一半的安装包。
        // Downloading to a sibling temporary file before rename ensures the status file never points at a half-written installer.
        fs::rename(&partial, &target).map_err(|error| error.to_string())?;
        Ok((target, sha256, true))
    });
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

// 写入校验收据，并构造仅允许白名单 HTTPS 重定向（最多 5 跳）的同步 HTTP 客户端。
// Writes the verification receipt and builds a blocking HTTP client restricted to allowlisted HTTPS redirects (max 5 hops).
fn save_verified_download(target: &Path, asset: &GitHubAsset, sha256: &str) -> Result<(), String> {
    let receipt = VerifiedDownload { asset_url: asset.browser_download_url.clone(), sha256: sha256.into() };
    crate::atomic_file::write(&target.with_extension("verified.json"), &serde_json::to_vec(&receipt).map_err(|error| error.to_string())?)
}

fn http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if !update_trust::is_allowed_download_url(attempt.url().as_str()) {
                return attempt.error("redirect host is not allowed");
            }
            if attempt.previous().len() >= 5 {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        }))
        .user_agent(DOWNLOAD_USER_AGENT)
        .build()
        .map_err(|error| error.to_string())
}

fn fetch_url_text(url: &str) -> Result<String, String> {
    update_trust::assert_allowed_download_url(url)?;
    let client = http_client()?;
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|error| error.to_string())?;
    update_trust::assert_allowed_download_url(response.url().as_str())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut text = String::new();
    let size = response.take(LIMIT + 1).read_to_string(&mut text).map_err(|error| error.to_string())?;
    if size as u64 > LIMIT {
        return Err("Release metadata exceeds 8 MiB".into());
    }
    Ok(text)
}

fn download_url_to_path(url: &str, target: &Path, limit: u64) -> Result<(), String> {
    update_trust::assert_allowed_download_url(url)?;
    let client = http_client()?;
    let response = client.get(url).send().map_err(|error| error.to_string())?;
    update_trust::assert_allowed_download_url(response.url().as_str())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    // 直接流式落盘，避免整个安装包同时驻留内存导致大包更新耗尽应用内存。
    // Stream directly to disk so a large installer cannot exhaust application memory by buffering the whole package.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(target).map_err(|error| error.to_string())?;
    let size = std::io::copy(&mut response.take(limit.saturating_add(1)), &mut output).map_err(|error| error.to_string())?;
    if size != limit {
        return Err(format!("Downloaded package size mismatch: expected {limit}, got {size}"));
    }
    output.sync_all().map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum LinuxPackage {
    Deb,
    Rpm,
}

// 通过 /etc/os-release、包类型与 dpkg/rpm 归属查询确认当前进程对应的 Linux 安装通道并校验缓存包元数据。
// Detects the Linux installation channel via /etc/os-release, bundle type, and dpkg/rpm ownership and verifies cached package metadata.
#[cfg(target_os = "linux")]
fn linux_distribution_package() -> Option<LinuxPackage> {
    let release = match fs::read_to_string("/etc/os-release") {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::read_to_string("/usr/lib/os-release").ok()?,
        Err(_) => return None,
    };
    let mut id = "";
    let mut like = "";
    for line in release.lines() {
        let Some((key, value)) = line.trim().split_once('=') else { continue };
        let value = value.trim();
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)).unwrap_or(""),
            _ => value,
        };
        match key.trim() {
            "ID" => id = value,
            "ID_LIKE" => like = value,
            _ => {}
        }
    }
    let family = |value: &str| match value {
        "debian" | "ubuntu" => Some(LinuxPackage::Deb),
        "fedora" | "rhel" | "centos" | "suse" | "sles" | "sled" | "opensuse" |
        "opensuse-leap" | "opensuse-tumbleweed" => Some(LinuxPackage::Rpm),
        _ => None,
    };
    let mut package = family(id);
    for candidate in like.split_ascii_whitespace().filter_map(family) {
        if package.is_some_and(|kind| kind != candidate) { return None; }
        package = Some(candidate);
    }
    package
}

#[cfg(target_os = "linux")]
struct LinuxInstaller {
    kind: LinuxPackage,
    arch: &'static str,
    asset: &'static str,
    executable: PathBuf,
}

#[cfg(target_os = "linux")]
impl LinuxInstaller {
    const DEB_FIELDS: &'static str = "--showformat=${Package}\t${Version}\t${Architecture}\n";
    const RPM_FIELDS: &'static str = "%{NAME}\t%{EPOCHNUM}\t%{VERSION}\t%{RELEASE}\t%{ARCH}\n";

    fn current() -> Result<Self, &'static str> {
        use tauri::utils::config::BundleType;

        let manual = "manual_update_required";
        let executable = std::env::current_exe().and_then(fs::canonicalize).map_err(|_| manual)?;
        if executable.ends_with("libexec/clipanchor")
            && executable.ancestors().nth(3).is_some_and(|root| root.ends_with("Cellar/clipanchor")) {
            return Err("homebrew_formula_update");
        }
        if crate::paths::portable_mode_requested() || !linux_system_package_layout(&executable) {
            return Err(manual);
        }
        let kind = match tauri::utils::platform::bundle_type() {
            Some(BundleType::Deb) => LinuxPackage::Deb,
            Some(BundleType::Rpm) => LinuxPackage::Rpm,
            _ => return Err(manual),
        };
        let (arch, asset) = match (std::env::consts::ARCH, kind) {
            ("x86_64", LinuxPackage::Deb) => ("amd64", "ClipAnchor_Linux_x64.deb"),
            ("x86_64", LinuxPackage::Rpm) => ("x86_64", "ClipAnchor_Linux_x64.rpm"),
            ("aarch64", LinuxPackage::Deb) => ("arm64", "ClipAnchor_Linux_arm64.deb"),
            ("aarch64", LinuxPackage::Rpm) => ("aarch64", "ClipAnchor_Linux_arm64.rpm"),
            _ => return Err("asset_unavailable"),
        };
        let target = Self { kind, arch, asset, executable };
        if linux_distribution_package() != Some(kind)
            || target.deb_owner() != Some(kind == LinuxPackage::Deb)
            || target.rpm_owner() != Some(kind == LinuxPackage::Rpm) {
            return Err(manual);
        }
        Ok(target)
    }

    fn identity(&self, version: &str) -> String {
        match self.kind {
            LinuxPackage::Deb => format!("clip-anchor\t{version}\t{}\n", self.arch),
            LinuxPackage::Rpm => format!("clip-anchor\t0\t{version}\t1\t{}\n", self.arch),
        }
    }

    fn verify_cache(&self, status: &UpdateStatusPayload, package: &Path, version: &str) -> Result<(), String> {
        if status.downloaded_path.as_deref().map(Path::new) != Some(package) {
            return Err("Linux update path does not match the download record".into());
        }
        let size = fs::metadata(package).map_err(|error| error.to_string())?.len();
        if size == 0 || status.downloaded_bytes != Some(size) || status.total_bytes.is_some_and(|total| total != size) {
            return Err("Linux update size does not match the download record".into());
        }
        self.verify_package(package, version)
    }

    fn verify_package(&self, path: &Path, version: &str) -> Result<(), String> {
        let output = match self.kind {
            LinuxPackage::Deb => linux_query("/usr/bin/dpkg-deb")
                .args(["--show", Self::DEB_FIELDS]).arg(path).output(),
            LinuxPackage::Rpm => linux_query("/usr/bin/rpm")
                .current_dir(path.parent().ok_or("Missing RPM cache directory")?)
                .args(["-qp", "--nomanifest", "--noglob", "--qf", Self::RPM_FIELDS])
                .arg(Path::new(".").join(path.file_name().ok_or("Missing RPM file name")?)).output(),
        }.map_err(|error| format!("Cannot read Linux package metadata: {error}"))?;
        if !output.status.success() || !output.stderr.is_empty() {
            return Err(format!("Linux package query failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr).trim()));
        }
        if output.stdout != self.identity(version).as_bytes() {
            return Err("Linux package name, version or architecture does not match the release".into());
        }
        Ok(())
    }

    fn deb_owner(&self) -> Option<bool> {
        let program = "/usr/bin/dpkg-query";
        if !Path::new(program).try_exists().ok()? { return Some(false); }
        let path = self.executable.to_str()?;
        let output = linux_query(program).args(["-S", path]).output().ok()?;
        if output.status.code() == Some(1) && output.stdout.is_empty()
            && output.stderr == format!("dpkg-query: no path found matching pattern {path}\n").as_bytes() {
            return Some(false);
        }
        if !output.status.success() || !output.stderr.is_empty() { return None; }
        let owners = std::str::from_utf8(&output.stdout).ok()?;
        let owner = owners.strip_suffix(&format!(": {path}\n"))?;
        if owner != "clip-anchor" && owner != format!("clip-anchor:{}", self.arch) { return None; }
        let query = Self::DEB_FIELDS.to_owned() + "${Status}\n";
        let installed = linux_query(program).args(["-W", &query, owner]).output().ok()?;
        (installed.status.success() && installed.stderr.is_empty()
            && installed.stdout == (self.identity(&current_version()) + "install ok installed\n").as_bytes()).then_some(true)
    }

    fn rpm_owner(&self) -> Option<bool> {
        let program = "/usr/bin/rpm";
        if !Path::new(program).try_exists().ok()? { return Some(false); }
        let db = linux_query(program).args(["--eval", "%{_dbpath}"]).output().ok()?;
        if !db.status.success() || !db.stderr.is_empty() { return None; }
        let db = Path::new(std::str::from_utf8(&db.stdout).ok()?.trim());
        if !db.is_absolute() { return None; }
        if !db.try_exists().ok()? || fs::read_dir(db).ok()?.next().is_none() { return Some(false); }
        let path = self.executable.to_str()?;
        let query = format!("{}[%{{INSTFILENAMES}}\n]", Self::RPM_FIELDS);
        let output = linux_query(program).args(["-qf", "--qf", &query, path]).output().ok()?;
        if !output.stderr.is_empty() { return None; }
        if output.status.code() == Some(1) && output.stdout == format!("file {path} is not owned by any package\n").as_bytes() {
            return Some(false);
        }
        if !output.status.success() { return None; }
        let files = std::str::from_utf8(&output.stdout).ok()?.strip_prefix(&self.identity(&current_version()))?;
        (files.lines().all(|line| line.starts_with('/')) && files.lines().any(|line| line == path)).then_some(true)
    }
}

// 验证 Linux updates 目录非符号链接，并以受控最小环境变量调用 dpkg/rpm 查询工具。
// Ensures the Linux updates directory is not a symlink and runs dpkg/rpm queries with a minimal cleared environment.
#[cfg(target_os = "linux")]
fn linux_query(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_clear().env("PATH", "/usr/bin:/bin").env("LC_ALL", "C").env("HOME", "/");
    command
}

#[cfg(target_os = "windows")]
fn spawn_silent_child_process(mut command: Command) -> Result<(), String> {
    // Windows 安装器需要通过隐藏子进程启动，限定平台编译可以避免 macOS/Linux 将该辅助函数报告为未使用。
    // Windows installers must be launched through a hidden child process, and platform-gating this helper prevents macOS/Linux from reporting it as unused.
    configure_silent_child_process(&mut command);
    command.spawn().map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
fn configure_silent_child_process(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    // 安装脚本通过隐藏子进程启动，是为了避免覆盖更新时弹出控制台窗口打断用户。
    // Installer helpers launch as hidden child processes so replacement updates do not flash a console window.
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "linux"))]
fn open_installer_path(app: &AppHandle, paths: &DataPaths, path: &Path, expected_version: &str, expected_hash: &str, attempt_id: &str) -> Result<bool, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = expected_version;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
    #[cfg(target_os = "windows")]
    {
        install_windows_package_update(paths, path, expected_version, expected_hash, attempt_id)?;
        return Ok(true);
    }

    #[cfg(target_os = "macos")]
    {
        install_macos_dmg_update(app, paths, path, expected_hash, attempt_id)?;
        return Ok(true);
    }
}

#[cfg(any(test, target_os = "linux"))]
fn linux_system_package_layout(executable: &Path) -> bool {
    matches!(executable.to_str(), Some("/usr/bin/clipanchor" | "/usr/lib/clipanchor/clipanchor" | "/opt/clipanchor/clipanchor"))
}

#[cfg(target_os = "linux")]
fn install_linux_package_update(paths: &DataPaths, installer: &LinuxInstaller, installer_path: &Path, expected_hash: &str, attempt_id: &str) -> Result<(), String> {
    let package_kind = match installer.kind {
        LinuxPackage::Deb => "deb",
        LinuxPackage::Rpm => "rpm",
    };
    let script = linux_installer_script(
        installer_path, &installer.executable, &paths.logs.join("linux-update.log"),
        std::process::id(), package_kind, expected_hash, attempt_id,
        &paths.data.join(UPDATE_DIR).join("install-result.json"),
    );

    // 提权只包围包管理命令，外层脚本仍以当前桌面用户运行，是为了安装后重启的软件不会意外以 root 身份创建数据文件。
    // Privilege elevation wraps only the package-manager command while the outer script stays under the desktop user, preventing the restarted app from creating root-owned data files.
    Command::new("nohup")
        .env("PATH", "/usr/bin:/bin")
        .args(["/bin/sh", "-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn().map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn linux_installer_script(installer_path: &Path, current_exe: &Path, log_path: &Path, app_pid: u32, package_kind: &str, expected_hash: &str, attempt_id: &str, result_path: &Path) -> String {
    format!(
        r###"#!/bin/sh
set -u
export PATH=/usr/bin:/bin
PACKAGE_PATH={package}
CURRENT_EXE={current_exe}
LOG_FILE={log}
APP_PID={pid}
PACKAGE_KIND={kind}
STAGE_DIR=
EXPECTED_HASH={expected_hash}
ATTEMPT_ID={attempt_id}
RESULT_FILE={result_file}
INSTALL_OK=false
RESTARTED=false

# 安装失败仍重启原程序并留下本次结果，让取消提权可以恢复而不消失在后台。
# Restart the original app and persist this attempt on failure so cancelled elevation remains recoverable.
finish() {{
  if [ -n "$STAGE_DIR" ]; then
    unlink "$STAGE_DIR/clipanchor.$PACKAGE_KIND"
    rmdir "$STAGE_DIR"
  fi
  outcome="update_install_failed"
  [ "$INSTALL_OK" = true ] && outcome="update_install_succeeded"
  if tmp=$(mktemp "$RESULT_FILE.XXXXXXXX"); then
    printf '{{"attempt_id":"%s","success":%s,"message":"%s"}}' "$ATTEMPT_ID" "$INSTALL_OK" "$outcome" > "$tmp" &&
      mv -f -- "$tmp" "$RESULT_FILE"
  fi
  if [ "$RESTARTED" != true ] && ! kill -0 "$APP_PID" 2>/dev/null && [ -x "$CURRENT_EXE" ]; then
    nohup "$CURRENT_EXE" >/dev/null 2>&1 &
  fi
}}
trap finish EXIT

log() {{
  mkdir -p "${{LOG_FILE%/*}}" >/dev/null 2>&1 || true
  printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$1" >> "$LOG_FILE" 2>/dev/null || true
}}

log "waiting for ClipAnchor to quit"
WAIT_INDEX=0
while kill -0 "$APP_PID" >/dev/null 2>&1; do
  WAIT_INDEX=$((WAIT_INDEX + 1))
  if [ "$WAIT_INDEX" -gt 180 ]; then
    log "ClipAnchor process did not exit in time"
    exit 1
  fi
  sleep 0.25
done

[ -f "$PACKAGE_PATH" ] && [ ! -L "$PACKAGE_PATH" ] || exit 1
STAGE_DIR="$(mktemp -d "${{PACKAGE_PATH%/*}}/.install-XXXXXXXX")" || exit 1
STAGED="$STAGE_DIR/clipanchor.$PACKAGE_KIND"
cp -- "$PACKAGE_PATH" "$STAGED" || exit 1
ACTUAL_HASH="$(sha256sum < "$STAGED")" || exit 1
if [ "${{ACTUAL_HASH%% *}}" != "$EXPECTED_HASH" ]; then
  log "Linux update package digest mismatch"
  exit 1
fi

if [ "$PACKAGE_KIND" = "deb" ]; then
  log "installing DEB package"
  pkexec "$(command -v dpkg)" --refuse-downgrade -i "$STAGED" >> "$LOG_FILE" 2>&1 || exit 1
elif [ "$PACKAGE_KIND" = "rpm" ]; then
  log "installing RPM package"
  pkexec "$(command -v rpm)" -U --noglob --nomanifest "$STAGED" >> "$LOG_FILE" 2>&1 || exit 1
else
  log "unsupported Linux package type"
  exit 1
fi
# 包管理器成功退出还不足以证明新版可启动，必须收到指定路径进程的确认。
# A successful package-manager exit does not prove the new app starts; require acknowledgement from the specified executable path.
[ -x "$CURRENT_EXE" ] || exit 1
nohup "$CURRENT_EXE" >/dev/null 2>&1 &
RESTARTED=true
RESTART_INDEX=0
while [ "$RESTART_INDEX" -lt 120 ]; do
  if [ -f "$RESULT_FILE.started-$ATTEMPT_ID" ] && [ ! -L "$RESULT_FILE.started-$ATTEMPT_ID" ]; then INSTALL_OK=true; exit 0; fi
  RESTART_INDEX=$((RESTART_INDEX + 1))
  sleep 0.5
done
exit 1
"###,
        package = shell_quote(&installer_path.to_string_lossy()),
        current_exe = shell_quote(&current_exe.to_string_lossy()),
        log = shell_quote(&log_path.to_string_lossy()),
        pid = app_pid,
        kind = shell_quote(package_kind),
        expected_hash = shell_quote(expected_hash),
        attempt_id = shell_quote(attempt_id),
        result_file = shell_quote(&result_path.to_string_lossy()),
    )
}

// 规范化为普通 Win32 路径并生成 PowerShell 单引号字符串字面量。
// Converts to a plain Win32 path and formats a single-quoted PowerShell string literal.
#[cfg(target_os = "windows")]
fn win32_usable_path(path: &Path) -> PathBuf {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    fs_guard::strip_verbatim_prefix(&canonical)
}

#[cfg(target_os = "windows")]
fn install_windows_package_update(paths: &DataPaths, installer_path: &Path, expected_version: &str, expected_hash: &str, attempt_id: &str) -> Result<(), String> {
    let extension = installer_path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if extension != "exe" {
        return Err("Windows update package must be an NSIS EXE installer".into());
    }

    let installer_path = win32_usable_path(installer_path);
    let update_dir = paths.data.join(UPDATE_DIR);
    fs::create_dir_all(&update_dir).map_err(|error| error.to_string())?;
    let script_path = update_dir.join("apply_windows_update.ps1");
    let log_path = win32_usable_path(&paths.logs.join("windows-update.log"));
    let current_exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let portable = crate::paths::is_windows_portable(&paths.root)
        && is_portable_windows_layout(&current_exe, &paths.data);
    let current_exe = win32_usable_path(&current_exe);
    let portable_root = current_exe
        .parent()
        .filter(|_| portable)
        .map(Path::to_path_buf);

    let script = windows_installer_script(
        &installer_path,
        &current_exe,
        &log_path,
        std::process::id(),
        expected_version,
        portable_root.as_deref(),
        expected_hash,
        attempt_id,
        &update_dir.join("install-result.json"),
    );
    crate::atomic_file::write(&script_path, format!("\u{FEFF}{script}").as_bytes())?;

    let system_root = std::env::var_os("SystemRoot").map(PathBuf::from)
        .filter(|path| path.is_absolute()).ok_or("Missing or invalid Windows system root")?;
    let mut command = Command::new(system_root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    command
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-WindowStyle")
        .arg("Hidden")
        .arg("-File")
        .arg(&script_path);
    // Windows 覆盖更新必须由独立 PowerShell 接管，是为了让主进程退出后再静默安装并重新启动，避免运行中的 exe 被锁定或生成多个副本。  
    // Windows replacement updates are delegated to an independent PowerShell script so installation happens after the main process exits, avoiding locked executables or duplicate copies.
    spawn_silent_child_process(command)
}

#[cfg(target_os = "windows")]
fn windows_installer_script(
    installer_path: &Path,
    current_exe: &Path,
    log_path: &Path,
    app_pid: u32,
    expected_version: &str,
    portable_root: Option<&Path>,
    expected_hash: &str,
    attempt_id: &str,
    result_path: &Path,
) -> String {
    let portable_root_literal = portable_root
        .map(|path| powershell_literal(&fs_guard::strip_verbatim_prefix(path).to_string_lossy()))
        .unwrap_or_else(|| "$null".into());
    // /D= 必须在参数末尾且不能加引号；便携布局才写入这段，避免非便携脚本里出现 /D=。
    // /D= must be last and unquoted; emit it only for portable layouts so non-portable scripts contain no /D=.
    let nsis_arguments = if portable_root.is_some() {
        r#"  $dest = (Resolve-Win32Path ([string]$InstallDir)).TrimEnd('\')
  $psi.Arguments = "/S /NS /D=$dest""#
    } else {
        r#"  $psi.Arguments = '/S'"#
    };
    format!(
        r###"
$ErrorActionPreference = 'Stop'
$InstallerPath = {installer}
$InstallerPackageName = {installer_name}
$CurrentExe = {current_exe}
$PortableRoot = {portable_root}
$LogFile = {log_file}
$ExpectedVersion = {expected_version}
$AppPid = {pid}
$ExpectedHash = {expected_hash}
$AttemptId = {attempt_id}
$ResultFile = {result_file}
function Write-InstallResult([bool]$Success, [string]$Message) {{
  $json = @{{ attempt_id = $AttemptId; success = $Success; message = $Message }} | ConvertTo-Json -Compress
  [System.IO.File]::WriteAllText("$ResultFile.tmp", $json, (New-Object System.Text.UTF8Encoding $false))
  Move-Item -LiteralPath "$ResultFile.tmp" -Destination $ResultFile -Force
}}
$InstallerExtension = [System.IO.Path]::GetExtension($InstallerPath).TrimStart('.').ToLowerInvariant()
$ProcessName = [System.IO.Path]::GetFileNameWithoutExtension($CurrentExe)
function Write-UpdateLog([string]$Message) {{
  $directory = Split-Path -Parent $LogFile
  if ($directory -and -not (Test-Path -LiteralPath $directory)) {{ New-Item -ItemType Directory -Force -Path $directory | Out-Null }}
  Add-Content -LiteralPath $LogFile -Encoding UTF8 -Value "$(Get-Date -Format o) $Message"
}}
function Normalize-Version([string]$Value) {{
  if (-not $Value) {{ return '' }}
  $parts = [System.Collections.Generic.List[string]]::new()
  foreach ($part in ($Value.TrimStart('v','V') -split '[^\d]+')) {{
    if ($part -ne '') {{ $parts.Add($part) }}
  }}
  while ($parts.Count -gt 1 -and $parts[$parts.Count - 1] -eq '0') {{
    $parts.RemoveAt($parts.Count - 1)
  }}
  return ($parts -join '.')
}}
function Get-ExeVersion([string]$Path) {{
  try {{
    $info = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($Path)
    $raw = $info.ProductVersion
    if (-not $raw) {{ $raw = $info.FileVersion }}
    return Normalize-Version $raw
  }} catch {{
    return ''
  }}
}}
function Find-RestartExe {{
  # 只重启本次替换的路径，避免选中另一目录里恰好具有相同版本的副本。
  # Restart only the replaced path, never another directory's copy that happens to have the same version.
  $expected = Normalize-Version $ExpectedVersion
  if ($CurrentExe -and (Test-Path -LiteralPath $CurrentExe) -and ((Get-ExeVersion $CurrentExe) -eq $expected)) {{ return $CurrentExe }}
  return $null
}}
function Wait-ForClipAnchorExit {{
  if ($AppPid -gt 0) {{
    try {{
      Write-UpdateLog "waiting for ClipAnchor pid $AppPid to exit"
      Wait-Process -Id $AppPid -Timeout 45 -ErrorAction SilentlyContinue
    }} catch {{
      Write-UpdateLog "pid wait warning: $($_.Exception.Message)"
    }}
  }}
  $deadline = (Get-Date).AddSeconds(45)
  while ((Get-Date) -lt $deadline) {{
    $running = @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue | Where-Object {{ $_.Id -ne $PID -and $_.Path -eq $CurrentExe }})
    if ($running.Count -eq 0) {{ return }}
    Start-Sleep -Milliseconds 500
  }}
  throw "ClipAnchor did not exit before installer timeout"
}}
function Resolve-Win32Path([string]$Path) {{
  if ($Path.StartsWith('\\?\UNC\')) {{ return '\\' + $Path.Substring(8) }}
  if ($Path.StartsWith('\\?\')) {{ return $Path.Substring(4) }}
  return $Path
}}
function Copy-InstallerForWindowsInstaller([string]$Source, [string]$PackageName) {{
  $source = Resolve-Win32Path $Source
  if (-not (Test-Path -LiteralPath $source)) {{ throw "installer not found: $source" }}
  $name = if ($PackageName) {{ $PackageName }} else {{ [System.IO.Path]::GetFileName($source) }}
  New-Item -ItemType Directory -Path $staging | Out-Null
  $dest = Join-Path $staging $name
  Copy-Item -LiteralPath $source -Destination $dest -Force
  if ((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ne $ExpectedHash) {{ throw 'Staged installer checksum mismatch' }}
  Write-UpdateLog "staged installer at $dest"
  return $dest
}}
function Start-NsisSilentInstall([string]$Installer, $InstallDir) {{
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = (Resolve-Win32Path $Installer)
  $psi.UseShellExecute = $true
  $psi.Verb = 'runas'
  $psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden
{nsis_arguments}
  Write-UpdateLog ("starting installer: " + $psi.FileName + " " + $psi.Arguments)
  # 取消授权必须直接进入恢复流程，不能通过重试再次向用户弹出同一授权请求。
  # Cancelled elevation must enter recovery directly rather than prompting for the same authorization again.
  $process = [System.Diagnostics.Process]::Start($psi)
  if ($null -eq $process) {{ return 1 }}
  $process.WaitForExit()
  return [int]$process.ExitCode
}}
try {{
  Write-UpdateLog 'Windows update apply script started'
  if ($InstallerExtension -ne 'exe') {{
    throw "Windows in-app updates require an NSIS EXE installer; silent MSI is not used. Got: $InstallerExtension"
  }}
  Wait-ForClipAnchorExit
  $staging = Join-Path $env:TEMP ('ClipAnchor-update-' + [guid]::NewGuid().ToString('N'))
  $InstallerPath = Copy-InstallerForWindowsInstaller $InstallerPath $InstallerPackageName
  $exitCode = Start-NsisSilentInstall $InstallerPath $PortableRoot
  Write-UpdateLog "installer finished with exit code $exitCode"
  if (@(0, 3010, 1641) -notcontains $exitCode) {{ throw "installer failed with exit code $exitCode" }}
  Start-Sleep -Seconds 2
  $restartExe = Find-RestartExe
  if (-not $restartExe -or -not (Test-Path -LiteralPath $restartExe)) {{ throw "cannot locate ClipAnchor $ExpectedVersion executable to restart" }}
  Write-UpdateLog "restarting ClipAnchor from $restartExe"
  Start-Process -FilePath $restartExe | Out-Null
  $deadline = (Get-Date).AddSeconds(60)
  while (-not (Test-Path -LiteralPath "$ResultFile.started-$AttemptId")) {{
    if ((Get-Date) -ge $deadline) {{ throw 'Updated executable did not acknowledge startup' }}
    Start-Sleep -Milliseconds 500
  }}
  Write-InstallResult $true 'update_install_succeeded'
  Write-UpdateLog 'Windows update apply script finished'
}} catch {{
  Write-UpdateLog "Windows update apply failed: $($_.Exception.Message)"
  # 失败必须先落盘再恢复原进程，避免启动检查覆盖此次失败原因。
  # Persist failure before restoring the original process so startup cannot erase this attempt's outcome.
  try {{ Write-InstallResult $false 'update_install_failed' }} catch {{ }}
  if (Test-Path -LiteralPath $CurrentExe) {{ Start-Process -FilePath $CurrentExe | Out-Null }}
  exit 1
}} finally {{
  if ($staging -and (Test-Path -LiteralPath $staging)) {{ Remove-Item -LiteralPath $staging -Recurse -Force }}
}}
"###,
        installer = powershell_literal(&fs_guard::strip_verbatim_prefix(installer_path).to_string_lossy()),
        installer_name = powershell_literal(&published_installer_file_name(installer_path)),
        current_exe = powershell_literal(&fs_guard::strip_verbatim_prefix(current_exe).to_string_lossy()),
        portable_root = portable_root_literal,
        log_file = powershell_literal(&fs_guard::strip_verbatim_prefix(log_path).to_string_lossy()),
        expected_version = powershell_literal(expected_version),
        pid = app_pid,
        nsis_arguments = nsis_arguments,
        expected_hash = powershell_literal(expected_hash),
        attempt_id = powershell_literal(attempt_id),
        result_file = powershell_literal(&fs_guard::strip_verbatim_prefix(result_path).to_string_lossy()),
    )
}

#[cfg(target_os = "windows")]
fn powershell_literal(value: &str) -> String {
    format!("'{}'", powershell_quote(value))
}

fn installer_handoff_message(quit_after_launch: bool) -> &'static str {
    if !quit_after_launch {
        return "installer_opened";
    }

    #[cfg(target_os = "windows")]
    { "windows_auto_install_started" }
    #[cfg(target_os = "macos")]
    { "macos_dmg_auto_install_started" }
    #[cfg(target_os = "linux")]
    { "linux_auto_install_started" }
}

fn installer_handoff_log_message(quit_after_launch: bool) -> &'static str {
    if !quit_after_launch {
        return "installer opened for downloaded update";
    }

    #[cfg(target_os = "windows")]
    { "Windows automatic installer launched" }
    #[cfg(target_os = "macos")]
    { "macOS DMG auto installer launched" }
    #[cfg(target_os = "linux")]
    { "Linux package auto installer launched" }
}

#[cfg(target_os = "macos")]
fn install_macos_dmg_update(app: &AppHandle, paths: &DataPaths, dmg_path: &Path, expected_hash: &str, attempt_id: &str) -> Result<(), String> {
    let _ = app;
    let running_app = current_macos_app_bundle().ok_or_else(|| "Cannot locate the running ClipAnchor.app bundle for automatic DMG installation".to_string())?;
    let target_app = macos_install_target_app_bundle(&running_app);
    if macos_homebrew_managed(&target_app) {
        return Err("Use brew upgrade --cask selfemo/tap/clipanchor to update this installation".into());
    }
    let update_dir = paths.data.join(UPDATE_DIR);
    fs::create_dir_all(&update_dir).map_err(|error| error.to_string())?;
    let helper_path = update_dir.join("copy_macos_update.sh");
    let script_path = update_dir.join("apply_macos_update.sh");
    let log_path = paths.logs.join("macos-update.log");

    let script = macos_dmg_installer_script(dmg_path, &target_app, &helper_path, &log_path, std::process::id(), expected_hash, attempt_id, &update_dir.join("install-result.json"));
    for (path, content) in [(&helper_path, macos_copy_helper_script()), (&script_path, script.as_str())] {
        crate::atomic_file::write(path, content.as_bytes())?;
        if !fs::symlink_metadata(path).map_err(|error| error.to_string())?.is_file() {
            return Err("Invalid macOS update script".into());
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|error| error.to_string())?;
    }
    if update_trust::hex_sha256_file(&script_path)? != update_trust::hex_sha256(script.as_bytes()) {
        return Err("macOS update script checksum mismatch".into());
    }

    // 更新脚本必须脱离当前进程组运行，是为了在 ClipAnchor 退出后继续完成挂载、覆盖和重启，不会被父进程退出顺带中断。
    // The updater script must run detached from the current process group so mounting, replacement, and restart continue after ClipAnchor exits.
    let mut command = Command::new("/usr/bin/nohup");
    command
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg(&script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map(|_| ()).map_err(|error| error.to_string())
}

// 定位当前运行的 .app 包，并检查是否由 Homebrew Caskroom 符号链接管理。
// Locates the running .app bundle and checks whether Homebrew manages it via a Caskroom symlink.
#[cfg(target_os = "macos")]
fn current_macos_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .find(|path| path.extension().and_then(|value| value.to_str()).map(|value| value.eq_ignore_ascii_case("app")).unwrap_or(false))
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn macos_install_target_app_bundle(running_app: &Path) -> PathBuf {
    if running_app.starts_with("/Volumes/") {
        // 从 DMG 只读卷直接运行时不能覆盖自身；改为覆盖 /Applications 中同名应用，避免在挂载卷里复制失败或留下多个测试副本。
        // When running directly from a read-only DMG volume, replacing itself is impossible; targeting /Applications avoids copy failures and duplicate test bundles.
        if let Some(name) = running_app.file_name() {
            return PathBuf::from("/Applications").join(name);
        }
    }
    running_app.to_path_buf()
}

#[cfg(target_os = "macos")]
fn macos_homebrew_managed(target: &Path) -> bool {
    let Ok(target) = target.canonicalize() else { return false };
    let prefixes = std::env::var_os("HOMEBREW_PREFIX").map(PathBuf::from).into_iter()
        .chain([PathBuf::from("/opt/homebrew"), PathBuf::from("/usr/local")]);
    // Homebrew 在每个 cask 的版本目录中保留指向已安装应用的符号链接。
    // Homebrew leaves a symlink to the installed app in each cask's version directory.
    for prefix in prefixes {
        let Ok(versions) = fs::read_dir(prefix.join("Caskroom/clipanchor")) else { continue };
        for version in versions.flatten() {
            let link = version.path().join("ClipAnchor.app");
            if link.is_symlink() && link.canonicalize().is_ok_and(|app| app == target) {
                return true;
            }
        }
    }
    false
}

#[cfg(any(test, target_os = "macos"))]
fn macos_copy_helper_script() -> &'static str {
    r#"#!/bin/sh
set -eu
ACTION="$1"
SOURCE_APP="$2"
TARGET_APP="$3"
ATTEMPT_ID="$4"
case "$TARGET_APP" in /*.app) ;; *) exit 1 ;; esac
case "$ATTEMPT_ID" in ''|*[!0-9-]*) exit 1 ;; esac
[ ! -L "$TARGET_APP" ] || exit 65
STAGING="$TARGET_APP.clipanchor-new-$ATTEMPT_ID.app"
BACKUP="$TARGET_APP.clipanchor-backup-$ATTEMPT_ID"
case "$ACTION" in
  replace)
    # 先完成同卷副本与验证，再移动旧应用；复制失败时旧应用仍保持完整。
    # Complete and validate a same-volume copy before moving the old app, preserving it if copying fails.
    [ ! -e "$STAGING" ] && [ ! -L "$STAGING" ] || exit 65
    [ ! -e "$BACKUP" ] && [ ! -L "$BACKUP" ] || exit 65
    trap '/bin/rm -rf "$STAGING"' EXIT
    /usr/bin/ditto "$SOURCE_APP" "$STAGING"
    IDENTIFIER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$STAGING/Contents/Info.plist")"
    [ "$IDENTIFIER" = 'com.clipanchor.desktop' ]
    EXECUTABLE="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$STAGING/Contents/Info.plist")"
    case "$EXECUTABLE" in ''|*/*) exit 1 ;; esac
    [ -x "$STAGING/Contents/MacOS/$EXECUTABLE" ]
    # 官方 macOS 包采用 Ad-hoc 封签，故以 GitHub Release SHA-256 + Bundle ID + codesign 结构校验作为信任锚。
    # Official macOS builds use Ad-hoc sealing, so trust anchors on the GitHub Release SHA-256, Bundle ID, and codesign integrity.
    /usr/bin/codesign --verify --deep --strict --verbose=2 "$STAGING" || exit 65
    if [ -e "$TARGET_APP" ]; then /bin/mv "$TARGET_APP" "$BACKUP"; fi
    if ! /bin/mv "$STAGING" "$TARGET_APP"; then
      [ ! -L "$BACKUP" ] || exit 65
      [ ! -e "$BACKUP" ] || /bin/mv "$BACKUP" "$TARGET_APP"
      exit 1
    fi
    ;;
  rollback)
    [ ! -L "$BACKUP" ] || exit 65
    [ ! -e "$STAGING" ] && [ ! -L "$STAGING" ] || exit 65
    if [ -e "$BACKUP" ]; then
      # 旧备份在恢复成功前不可删除，避免一次恢复失败破坏最后的可用副本。
      # Retain the backup until restoration succeeds so a failed rollback cannot destroy the last working copy.
      if [ -e "$TARGET_APP" ]; then /bin/mv "$TARGET_APP" "$STAGING"; fi
      if /bin/mv "$BACKUP" "$TARGET_APP"; then
        /bin/rm -rf "$STAGING"
      else
        [ ! -L "$STAGING" ] || exit 65
        [ ! -e "$STAGING" ] || /bin/mv "$STAGING" "$TARGET_APP"
        exit 1
      fi
    fi
    ;;
  finalize)
    [ ! -L "$BACKUP" ] || exit 65
    /bin/rm -rf "$BACKUP"
    ;;
  *) exit 1 ;;
esac
"#
}

#[cfg(any(test, target_os = "macos"))]
fn macos_dmg_installer_script(dmg_path: &Path, target_app: &Path, helper_path: &Path, log_path: &Path, app_pid: u32, expected_hash: &str, attempt_id: &str, result_path: &Path) -> String {
    format!(
        r###"#!/bin/sh
set -u
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
DMG_PATH={dmg}
TARGET_APP={target}
HELPER_SCRIPT={helper}
HELPER_HASH={helper_hash}
LOG_FILE={log}
APP_PID={pid}
EXPECTED_HASH={expected_hash}
ATTEMPT_ID={attempt_id}
RESULT_FILE={result_file}
STAGE_DIR=""
MOUNT_POINT=""
MOUNT_TOOL=""
APPLIED=false
INSTALL_OK=false

log() {{
  printf '%s %s\n' "$(/bin/date '+%Y-%m-%d %H:%M:%S')" "$1" >> "$LOG_FILE" 2>/dev/null || true
}}
shell_quote() {{
  printf "'%s'" "$(printf '%s' "$1" | /usr/bin/sed "s/'/'\\\\''/g")"
}}
run_helper() {{
  ACTION="$1"
  [ -f "$HELPER_SCRIPT" ] && [ ! -L "$HELPER_SCRIPT" ] || return 1
  HELPER_SOURCE="$(/bin/cat "$HELPER_SCRIPT" && printf .)" || return 1
  HELPER_SOURCE="${{HELPER_SOURCE%.}}"
  DIGEST="$(printf '%s' "$HELPER_SOURCE" | /usr/bin/shasum -a 256)" || return 1
  [ "${{DIGEST%% *}}" = "$HELPER_HASH" ] || return 1
  if /bin/sh -c "$HELPER_SOURCE" "$HELPER_SCRIPT" "$ACTION" "$SOURCE_APP" "$TARGET_APP" "$ATTEMPT_ID" >> "$LOG_FILE" 2>&1; then
    return 0
  elif [ "$?" -eq 65 ]; then
    return 1
  fi
  # Application Support 自带空格，脚本路径与参数必须使用同一套 shell 引号。
  # Application Support contains spaces, so the script path needs the same shell quoting as every argument.
  HELPER_CMD="$(shell_quote "$HELPER_SCRIPT") $(shell_quote "$ACTION") $(shell_quote "$SOURCE_APP") $(shell_quote "$TARGET_APP") $(shell_quote "$ATTEMPT_ID")"
  /usr/bin/osascript -e 'on run argv' \
    -e 'do shell script ("export PATH=/usr/bin:/bin:/usr/sbin:/sbin; /bin/sh -c " & quoted form of (item 1 of argv) & " " & (item 2 of argv)) with administrator privileges' \
    -e 'end run' "$HELPER_SOURCE" "$HELPER_CMD" >> "$LOG_FILE" 2>&1
}}
finish() {{
  outcome="update_install_failed"
  if [ "$INSTALL_OK" = true ]; then
    outcome="update_install_succeeded"
  elif [ "$APPLIED" = true ]; then
    run_helper rollback || log "rollback failed; previous app backup retained beside target"
  fi
  if RESULT_TMP="$(/usr/bin/mktemp "$RESULT_FILE.XXXXXX")"; then
    printf '{{"attempt_id":"%s","success":%s,"message":"%s"}}' "$ATTEMPT_ID" "$INSTALL_OK" "$outcome" > "$RESULT_TMP" &&
      /bin/mv -f -- "$RESULT_TMP" "$RESULT_FILE" || /bin/rm -f "$RESULT_TMP"
  fi
  if [ "$INSTALL_OK" != true ] && [ -d "$TARGET_APP" ]; then /usr/bin/open -n "$TARGET_APP" >> "$LOG_FILE" 2>&1 || true; fi
  if [ -n "$MOUNT_POINT" ]; then
    case "$MOUNT_TOOL" in
      diskutil) /usr/sbin/diskutil eject "$MOUNT_POINT" >/dev/null 2>&1 || true ;;
      hdiutil) /usr/bin/hdiutil detach "$MOUNT_POINT" -quiet >/dev/null 2>&1 || true ;;
    esac
    /bin/rmdir "$MOUNT_POINT" >/dev/null 2>&1 || true
  fi
  if [ -n "$STAGE_DIR" ]; then
    /bin/rm -f "$STAGE_DIR/update.dmg"
    /bin/rmdir "$STAGE_DIR"
  fi
}}
SOURCE_APP=""
trap finish EXIT
/bin/mkdir -p "$(/usr/bin/dirname "$LOG_FILE")" || exit 1
WAIT_INDEX=0
while kill -0 "$APP_PID" >/dev/null 2>&1; do
  WAIT_INDEX=$((WAIT_INDEX + 1))
  [ "$WAIT_INDEX" -le 180 ] || exit 1
  /bin/sleep 0.25
done
[ -f "$DMG_PATH" ] && [ ! -L "$DMG_PATH" ] || exit 1
STAGE_DIR="$(/usr/bin/mktemp -d /tmp/clipanchor-update.XXXXXX)" || exit 1
/bin/chmod 700 "$STAGE_DIR" || exit 1
/bin/cp "$DMG_PATH" "$STAGE_DIR/update.dmg" || exit 1
ACTUAL_HASH="$(/usr/bin/shasum -a 256 < "$STAGE_DIR/update.dmg")" || exit 1
[ "${{ACTUAL_HASH%% *}}" = "$EXPECTED_HASH" ] || exit 1
MOUNT_POINT="$STAGE_DIR/mount"
/bin/mkdir "$MOUNT_POINT" || exit 1
if ATTACH_HELP="$(/usr/sbin/diskutil image attach --help 2>&1)"; then
  [ -n "$ATTACH_HELP" ] || exit 1
  USE_DISKUTIL=true
  for option in --readOnly --mountOptions --mountPoint; do
    case "$ATTACH_HELP" in
      *"$option"*) ;;
      *) USE_DISKUTIL=false; break ;;
    esac
  done
elif [ "$?" -eq 127 ] || printf '%s\n' "$ATTACH_HELP" | /usr/bin/grep -Eiq \
    "(did not recognize|unknown|unrecognized|unsupported) (verb|command|subcommand) ['\"]?(image|attach)([^[:alnum:]_]|$)"; then
  USE_DISKUTIL=false
else
  exit 1
fi
if [ "$USE_DISKUTIL" = true ]; then
  /usr/sbin/diskutil image attach --readOnly --mountOptions nobrowse --mountPoint "$MOUNT_POINT" "$STAGE_DIR/update.dmg" >/dev/null 2>&1 || exit 1
  MOUNT_TOOL=diskutil
else
  /usr/bin/hdiutil attach "$STAGE_DIR/update.dmg" -readonly -nobrowse -quiet -mountpoint "$MOUNT_POINT" || exit 1
  MOUNT_TOOL=hdiutil
fi
SOURCE_APP="$MOUNT_POINT/ClipAnchor.app"
[ -d "$SOURCE_APP" ] || exit 1
# 以当前用户身份将遗留包内数据备份到签名应用外部。
# Back up legacy in-bundle data outside the signed app as the current user.
if [ -d "$TARGET_APP/Contents/MacOS/data" ]; then
  LEGACY_BACKUP="$(/usr/bin/dirname "$HELPER_SCRIPT")/../legacy-bundle-data-$ATTEMPT_ID"
  /usr/bin/ditto "$TARGET_APP/Contents/MacOS/data" "$LEGACY_BACKUP" >> "$LOG_FILE" 2>&1 || exit 1
fi
run_helper replace || exit 1
APPLIED=true
# 必须由新版进程确认启动，避免同名旧副本或仅成功提交 open 命令被当成安装完成。
# Require acknowledgement from the new process so an old namesake or merely submitting open cannot count as success.
/usr/bin/open -n "$TARGET_APP" >> "$LOG_FILE" 2>&1 || exit 1
RESTART_INDEX=0
while [ "$RESTART_INDEX" -lt 120 ]; do
  if [ -f "$RESULT_FILE.started-$ATTEMPT_ID" ]; then
    INSTALL_OK=true
    run_helper finalize || log "updated app started; backup retained because cleanup failed"
    exit 0
  fi
  RESTART_INDEX=$((RESTART_INDEX + 1))
  /bin/sleep 0.5
done
exit 1
"###,
        dmg = shell_quote(&dmg_path.to_string_lossy()),
        target = shell_quote(&target_app.to_string_lossy()),
        helper = shell_quote(&helper_path.to_string_lossy()),
        helper_hash = shell_quote(&update_trust::hex_sha256(macos_copy_helper_script().as_bytes())),
        log = shell_quote(&log_path.to_string_lossy()),
        pid = app_pid,
        expected_hash = shell_quote(expected_hash),
        attempt_id = shell_quote(attempt_id),
        result_file = shell_quote(&result_path.to_string_lossy()),
    )
}

// 提供 POSIX shell 单引号转义与严格三段数字版本号（禁前导零）比较。
// Provides POSIX single-quote escaping and strict three-part numeric version comparison without leading zeros.
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn shell_quote(value: &str) -> String {
    let escaped = value.replace('\'', "'\\''");
    format!("'{}'", escaped)
}

fn version_parts(value: &str) -> Option<[u64; 3]> {
    let mut parts = value.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn reached_version(current: &str, target: &str) -> bool {
    version_parts(current).zip(version_parts(target)).is_some_and(|(installed, expected)| installed >= expected)
}

#[cfg(target_os = "windows")]
fn powershell_quote(value: &str) -> String {
    value.replace('\'', "''").replace('‘', "‘‘").replace('’', "’’").replace('‚', "‚‚").replace('‛', "‛‛")
}

fn current_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

fn checking_status(source: &str) -> UpdateStatusPayload {
    let mut status = base_status("checking", source);
    status.service_enabled = true;
    status.current_version = Some(current_version());
    status.message = Some("checking".into());
    status
}

fn failed_status(source: &str, message: &str) -> UpdateStatusPayload {
    let mut status = base_status("update_failed", source);
    status.service_enabled = true;
    status.update_failed = true;
    // 普通网络失败不弹窗，是为了让启动检查真正静默；手动检查的错误会通过当前已打开的检查窗口展示。
    // Plain network failures do not prompt so startup checks stay silent; manual-check errors are shown in the already-open check window.
    status.prompt_on_main_open = false;
    status.attention_required = false;
    status.message = Some(message.into());
    status
}

fn should_prompt_after_background_check(source: &str, interactive: bool) -> bool {
    source == "startup_background" && !interactive
}

fn is_promptable_update(status: &UpdateStatusPayload) -> bool {
    if status.status == "asset_unavailable" {
        return false;
    }
    status.update_available && (status.install_ready || status.asset_url.as_deref().is_some_and(|url| !url.trim().is_empty()))
}

fn idle_status(source: &str) -> UpdateStatusPayload {
    base_status("idle", source)
}

fn disabled_status(source: &str) -> UpdateStatusPayload {
    let mut status = base_status("disabled", source);
    status.message = Some("auto_update_disabled".into());
    status.current_version = Some(current_version());
    status
}

fn base_status(status: &str, source: &str) -> UpdateStatusPayload {
    UpdateStatusPayload {
        status: status.into(),
        service_enabled: false,
        update_available: false,
        update_failed: false,
        prompt_on_main_open: false,
        attention_required: false,
        checked_at: now_string(),
        source: source.into(),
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

fn now_string() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn mutate_status<T>(paths: &DataPaths, f: impl FnOnce(Option<UpdateStatusPayload>) -> Result<T, String>) -> Result<T, String> {
    let _guard = UPDATE_STATUS_LOCK.lock().map_err(|_| "Update status lock is poisoned")?;
    let stored = fs::read_to_string(status_path(paths)).ok().and_then(|text| serde_json::from_str(&text).ok());
    f(stored)
}

fn read_status(paths: &DataPaths) -> Result<Option<UpdateStatusPayload>, String> {
    mutate_status(paths, Ok)
}

fn save_status(paths: &DataPaths, status: &UpdateStatusPayload) -> Result<(), String> {
    let _guard = UPDATE_STATUS_LOCK.lock().map_err(|_| "Update status lock is poisoned".to_string())?;
    save_status_unlocked(paths, status)
}

fn save_status_unlocked(paths: &DataPaths, status: &UpdateStatusPayload) -> Result<(), String> {
    fs::create_dir_all(&paths.data).map_err(|error| error.to_string())?;
    let text = serde_json::to_string_pretty(status).map_err(|error| error.to_string())?;
    // 状态失败不能先删掉旧文件；复用原子替换，保留安装交接和恢复证据。
    // A state-write failure must not delete the old file; atomic replacement preserves handoff and recovery evidence.
    crate::atomic_file::write(&status_path(paths), text.as_bytes())
}

fn status_path(paths: &DataPaths) -> PathBuf {
    paths.data.join(UPDATE_STATUS_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::UpdateStatusPayload;

    fn installing_status(latest: &str) -> UpdateStatusPayload {
        let mut status = UpdateStatusPayload::default();
        status.status = "installing".into();
        status.latest_version = Some(latest.into());
        status.install_ready = true;
        status.update_available = true;
        status
    }

    #[test]
    fn reconcile_requires_target_process_or_reports_failure() {
        let current = current_version();
        let mut status = installing_status(&current);
        status.status = "downloaded".into();
        assert_eq!(reconcile_installing_status(status, &current, None, true, true, true).status, "downloaded");
        assert_eq!(reconcile_installing_status(installing_status(&current), &current, None, false, true, true).status, "idle");
        let failed = InstallResult { attempt_id: "1-1".into(), success: false, message: "update_install_failed".into() };
        assert_eq!(reconcile_installing_status(installing_status(&current), &current, Some(&failed), false, true, true).status, "update_failed");
        let future = format!("{}.1", current);
        assert_eq!(reconcile_installing_status(installing_status(&future), &current, None, false, true, true).status, "installing");
        let timeout = reconcile_installing_status(installing_status(&future), &current, None, true, true, true);
        assert_eq!(timeout.status, "update_failed");
        assert!(timeout.install_ready);
        let other_copy = reconcile_installing_status(installing_status(&current), &current, None, false, true, false);
        assert_eq!(other_copy.status, "installing");
        let success = InstallResult { attempt_id: "1-1".into(), success: true, message: "update_install_succeeded".into() };
        let wrong_version = reconcile_installing_status(installing_status(&future), &current, Some(&success), false, true, true);
        assert_eq!(wrong_version.status, "update_failed");
        assert_eq!(wrong_version.message.as_deref(), Some("update_install_failed"));
    }

    #[test]
    fn install_acknowledgement_rejects_another_copy_and_missing_legacy_identity() {
        let path = std::env::current_exe().unwrap();
        let mut attempt = InstallAttempt { id: "1-1".into(), target_version: current_version(), target_executable: path.to_string_lossy().to_string(), started_at: 0 };
        assert!(attempt_targets_executable(&attempt, &path));
        assert!(!attempt_targets_executable(&attempt, &path.with_file_name("another-copy.exe")));
        attempt.target_executable.clear();
        assert!(!attempt_targets_executable(&attempt, &path));
    }

    #[test]
    fn linux_updates_do_not_mix_installation_channels() {
        assert!(linux_system_package_layout(Path::new("/usr/bin/clipanchor")));
        assert!(!linux_system_package_layout(Path::new("/home/user/apps/clipanchor")));
        assert!(!linux_system_package_layout(Path::new("/home/linuxbrew/.linuxbrew/Cellar/clipanchor/current/libexec/clipanchor")));
    }

    #[test]
    fn macos_handoff_quotes_helper_and_waits_for_target_acknowledgement() {
        let script = macos_dmg_installer_script(Path::new("/tmp/app.dmg"), Path::new("/Applications/ClipAnchor.app"), Path::new("/Users/test/Library/Application Support/copy.sh"), Path::new("/tmp/update.log"), 12, &"a".repeat(64), "1-1", Path::new("/tmp/install-result.json"));
        assert!(script.contains(r#"HELPER_CMD="$(shell_quote "$HELPER_SCRIPT")"#));
        assert!(script.contains("$RESULT_FILE.started-$ATTEMPT_ID"));
        let helper = macos_copy_helper_script();
        assert!(script.find("legacy-bundle-data-$ATTEMPT_ID").unwrap() < script.find("run_helper replace").unwrap());
        assert!(!helper.contains("$STAGING/Contents/MacOS/data"));
        assert!(helper.find("ditto \"$SOURCE_APP\" \"$STAGING\"").unwrap() < helper.find("mv \"$TARGET_APP\" \"$BACKUP\"").unwrap());
        assert!(!helper.contains("rm -rf \"$TARGET_APP\""));
    }

    #[test]
    fn updates_select_only_newer_stable_versions_in_numeric_order() {
        let releases = ["release-v1.0.9", "release-v1.0.10", "pre-release-v2.0.0", "release-v3.0.0-rebuild", "release-v4.0.0"]
            .map(|tag| GitHubRelease {
                tag_name: tag.into(), name: None, body: None, draft: false,
                prerelease: tag == "release-v4.0.0", assets: vec![],
            });
        assert_eq!(select_newer_release(&releases, "1.0.8").unwrap().1, "1.0.10");
        assert!(select_newer_release(&releases, "1.0.10").is_none());
    }

    #[test]
    fn windows_auto_update_requires_one_uploaded_nsis_exe_and_its_own_digest() {
        let name = installer_name("windows", "x86_64").unwrap();
        assert_eq!(name, "ClipAnchor_Windows_x64.exe");
        let mut release = GitHubRelease {
            tag_name: "release-v1.0.2".into(), name: None, body: None, draft: false, prerelease: false,
            assets: vec![],
        };
        let asset = |name: &str| GitHubAsset {
            name: name.into(),
            browser_download_url: format!("https://github.com/SELFEMO/ClipAnchor/releases/download/release-v1.0.2/{name}"),
            size: Some(1024), state: "uploaded".into(), digest: Some(format!("sha256:{}", "a".repeat(64))),
        };
        release.assets.push(asset("ClipAnchor_Windows_x64_en-US.msi"));
        assert!(select_installer(&release, name).is_err());
        release.assets.push(asset(name));
        assert_eq!(select_installer(&release, name).unwrap().0.name, name);
        release.assets[1].digest = None;
        assert_eq!(select_installer(&release, name).unwrap_err(), "release_checksum_unavailable");
        release.assets[1].state = "new".into();
        assert_eq!(select_installer(&release, name).unwrap_err(), "asset_not_uploaded");
        release.assets.push(asset(name));
        assert_eq!(select_installer(&release, name).unwrap_err(), "asset_ambiguous");
    }

    #[cfg(windows)]
    #[test]
    fn published_installer_file_name_strips_update_cache_prefix() {
        assert_eq!(
            published_installer_file_name(Path::new(
                r"D:\ClipAnchor\data\updates\00ec86e14365294b-ClipAnchor_Windows_x64.exe"
            )),
            "ClipAnchor_Windows_x64.exe"
        );
        assert_eq!(
            published_installer_file_name(Path::new(r"D:\ClipAnchor\data\updates\ClipAnchor.exe")),
            "ClipAnchor.exe"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_installer_script_uses_nsis_silent_args_for_portable_layout() {
        let installer = Path::new(
            r"\\?\D:\ClipAnchor\data\updates\00ec86e14365294b-ClipAnchor_Windows_x64.exe",
        );
        let current_exe = Path::new(r"\\?\D:\portable\clipanchor.exe");
        let log_path = Path::new(r"\\?\D:\ClipAnchor\data\logs\windows-update.log");
        let script = windows_installer_script(
            installer,
            current_exe,
            log_path,
            4242,
            "0.7.5",
            Some(Path::new(r"D:\portable")),
            &"a".repeat(64), "1-1", Path::new("D:/result.json"),
        );
        assert!(script.contains(
            r"D:\ClipAnchor\data\updates\00ec86e14365294b-ClipAnchor_Windows_x64.exe"
        ));
        assert!(script.contains("$InstallerPackageName = 'ClipAnchor_Windows_x64.exe'"));
        assert!(script.contains("$PortableRoot = 'D:\\portable'"));
        assert!(script.contains("/S"));
        assert!(script.contains("/NS"));
        assert!(script.contains("/D="));
        assert!(script.contains("if ($CurrentExe -and (Test-Path -LiteralPath $CurrentExe)"));
        assert!(!script.contains("$roots ="));
        assert!(script.contains("0.7.5"));
        assert!(!script.contains("--portable"));
        assert!(!script.contains("-ElevatedMsiInstall"));
        assert!(!script.contains("MSINODISABLEMEDIA"));
        assert!(!script.contains("msiexec"));
        assert!(!script.contains("SourceList"));
        assert!(script.contains("Get-ExeVersion"));
        assert!(script.contains("Copy-InstallerForWindowsInstaller"));
        assert!(script.contains("$env:TEMP"));
        let installer_line = script
            .lines()
            .find(|line| line.trim_start().starts_with("$InstallerPath = '"))
            .unwrap();
        let current_line = script.lines().find(|line| line.contains("$CurrentExe =")).unwrap();
        assert!(!installer_line.contains("\\\\?\\"));
        assert!(!current_line.contains("\\\\?\\"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_installer_script_omits_installdir_without_portable_root() {
        let installer = Path::new(r"D:\ClipAnchor\data\updates\ClipAnchor_Windows_x64.exe");
        let current_exe = Path::new(r"C:\Program Files\ClipAnchor\clipanchor.exe");
        let log_path = Path::new(r"C:\Program Files\ClipAnchor\data\logs\windows-update.log");
        let script = windows_installer_script(installer, current_exe, log_path, 1, "0.7.5", None, &"a".repeat(64), "1-1", Path::new("D:/result.json"));
        assert!(script.contains("$PortableRoot = $null"));
        assert!(script.contains("/S"));
        assert!(!script.contains("/D="));
        assert!(!script.contains("-ElevatedMsiInstall"));
        assert!(!script.contains("MSINODISABLEMEDIA"));
        assert!(!script.contains("msiexec"));
        assert!(!script.contains("SourceList"));
    }

    #[cfg(windows)]
    #[test]
    fn is_portable_windows_layout_when_data_is_beside_exe() {
        assert!(is_portable_windows_layout(
            Path::new(r"D:\MyApp\ClipAnchor\clipanchor.exe"),
            Path::new(r"D:\MyApp\ClipAnchor\data")
        ));
        assert!(!is_portable_windows_layout(
            Path::new(r"C:\Program Files\ClipAnchor\clipanchor.exe"),
            Path::new(r"C:\Users\me\AppData\Roaming\ClipAnchor")
        ));
    }

    #[cfg(windows)]
    #[test]
    fn win32_usable_path_strips_verbatim_prefix_without_existing_file() {
        let stripped = win32_usable_path(Path::new(r"\\?\D:\missing\ClipAnchor.msi"));
        assert_eq!(stripped, PathBuf::from(r"D:\missing\ClipAnchor.msi"));
    }
}
