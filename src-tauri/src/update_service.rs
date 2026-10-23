use crate::{app_log, models::UpdateStatusPayload, paths::DataPaths, update_trust};
#[cfg(target_os = "windows")]
use crate::fs_guard;
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::fs::PermissionsExt;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Stdio;
use std::{
    cmp::Ordering,
    fs,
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

#[derive(Clone, Debug, Deserialize, Serialize)]
struct InstallAttempt {
    id: String,
    target_version: String,
    #[serde(default)]
    target_executable: String,
    started_at: i64,
}

#[derive(Debug, Deserialize)]
struct InstallResult {
    attempt_id: String,
    success: bool,
    message: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct VerifiedDownload {
    asset_url: String,
    sha256: String,
}

#[derive(Clone, Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    draft: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Clone, Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

#[derive(Clone, Debug)]
struct SelectedRelease {
    latest_version: String,
    release_tag: String,
    release_name: String,
    release_notes: String,
    asset: Option<GitHubAsset>,
    assets: Vec<GitHubAsset>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PlatformKind {
    Windows,
    Macos,
    Linux,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LinuxPackageKind {
    Deb,
    Rpm,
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

fn try_begin_update_check() -> Option<UpdateCheckGuard> {
    if UPDATE_INSTALL_HANDOFF_STARTED.load(AtomicOrdering::Acquire) { return None; }
    // 同一进程只允许一个检查任务写状态文件，是为了避免启动检查与手动检查互相覆盖、重复下载或重复弹出提示。
    // Only one check may write the status file per process, preventing startup and manual checks from overwriting each other, downloading twice, or reopening the same prompt.
    UPDATE_CHECK_RUNNING
        .compare_exchange(false, true, AtomicOrdering::AcqRel, AtomicOrdering::Acquire)
        .ok()
        .map(|_| UpdateCheckGuard)
}

pub fn startup_background_check(app: &AppHandle, paths: &DataPaths, started_in_lite_mode: bool, auto_update_enabled: bool) -> UpdateStatusPayload {
    // 先消费安装结果，避免启动检查覆盖失败证据并让用户误以为上一次安装成功。
    // Consume installer outcomes first so startup checks cannot erase failure evidence or imply that the previous install succeeded.
    if read_status(paths).map(|status| status.status == "installing").unwrap_or(false) {
        return main_open_check(paths);
    }
    if !auto_update_enabled {
        // 自动更新关闭时仍写入明确状态，是为了让设置页显示真实状态且启动阶段不再访问网络。
        // When auto update is disabled, an explicit status is saved so Settings shows the real state and startup never touches the network.
        let disabled = disabled_status("startup_background");
        let _ = save_status(paths, &disabled);
        app_log::info(paths, "update", "startup update check skipped because auto update is disabled");
        return disabled;
    }

    let Some(check_guard) = try_begin_update_check() else {
        // 激活已有实例时可能再次走到启动逻辑；复用正在进行的状态可以避免同一轮更新被重复触发。
        // Activating an existing instance can revisit startup logic; reusing the in-flight status prevents the same update cycle from being triggered again.
        let existing = read_status(paths).unwrap_or_else(|| checking_status("startup_background"));
        app_log::info(paths, "update", "startup update check reused an in-flight update task");
        return existing;
    };

    // 启动检查放入后台线程，是为了让自启动轻量模式和普通启动都不被 GitHub 网络延迟阻塞。
    // Startup checks run in a background thread so GitHub network latency never blocks Lite startup or normal launch.
    let checking = checking_status("startup_background");
    let _ = save_status(paths, &checking);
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
        let status = perform_update_check(&paths_for_thread, "startup_background", true, false);
        let _ = save_status(&paths_for_thread, &status);

        // 后台检查只负责准备安装包并提醒，安装必须由用户确认，是为了避免启动时反复提权或失败后循环安装。
        // Background checks only prepare the package and notify; installation requires user confirmation so startup cannot repeatedly elevate or loop after a failed install.
        if !started_in_lite_mode && status.prompt_on_main_open {
            let _ = app_for_thread.emit("clipanchor-update-status", status);
        }
    });

    checking
}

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
        .map(|latest| compare_versions(current, latest) != Ordering::Less).unwrap_or(false);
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

pub fn main_open_check(paths: &DataPaths) -> UpdateStatusPayload {
    let mut status = read_status(paths).unwrap_or_else(|| idle_status("main_open"));
    if status.status == "installing" {
        let attempt = fs::read(paths.data.join(UPDATE_DIR).join("install-attempt.json"))
            .ok().and_then(|bytes| serde_json::from_slice::<InstallAttempt>(&bytes).ok());
        let result = fs::read(paths.data.join(UPDATE_DIR).join("install-result.json"))
            .ok().and_then(|bytes| serde_json::from_slice::<InstallResult>(&bytes).ok());
        let target_process = std::env::current_exe().ok().is_some_and(|executable| attempt.as_ref().is_some_and(|attempt| attempt_targets_executable(attempt, &executable)));
        if let Some(attempt) = attempt.as_ref() {
            if target_process && !attempt.id.is_empty() && attempt.id.chars().all(|ch| ch.is_ascii_digit() || ch == '-')
                && compare_versions(&current_version(), &attempt.target_version) != Ordering::Less
            {
                // 新进程确认目标版本已经启动，避免安装助手靠进程名误认另一个旧副本。
                // The new process acknowledges its target version so helpers cannot mistake another old copy for a successful restart.
                let _ = fs::write(paths.data.join(UPDATE_DIR).join(format!("install-result.json.started-{}", attempt.id)), b"started");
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
        let reconciled = reconcile_installing_status(
            status,
            &current_version(),
            matched.as_ref(),
            timed_out,
            package_still_present,
            target_process,
        );
        if reconciled.status != "installing" {
            let _ = save_status(paths, &reconciled);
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
            let _ = save_status(paths, &status);
            app_log::info(paths, "update", format!("main window consumed one update prompt; status={}", response.status));
            return response;
        }

        // 旧状态或无兼容安装包的状态不可提示，清理残留标记可以防止无效弹窗循环。
        // Stale or package-less states are not promptable; clearing leftover flags prevents an invalid dialog loop.
        status.prompt_on_main_open = false;
        status.attention_required = false;
        let _ = save_status(paths, &status);
    }
    app_log::info(paths, "update", format!("main window update status loaded; status={}", status.status));
    status
}

pub fn dismiss_prompt(paths: &DataPaths) -> Result<UpdateStatusPayload, String> {
    let mut status = read_status(paths).unwrap_or_else(|| idle_status("dismiss"));
    // “稍后提醒”只影响主动弹窗，不清除可安装更新状态，这样检查更新按钮仍能显示红点并继续安装。
    // Later reminders affect only proactive dialogs, not the installable update state, so the update button can keep its dot and still install.
    status.prompt_on_main_open = false;
    if !is_promptable_update(&status) {
        status.attention_required = false;
    }
    save_status(paths, &status)?;
    Ok(status)
}

pub fn manual_check(paths: &DataPaths, source: &str) -> UpdateStatusPayload {
    let Some(check_guard) = try_begin_update_check() else {
        // 连续点击检查按钮时返回同一个进行中状态，是为了避免并发请求删除缓存、覆盖状态或重复下载。
        // Repeated clicks return the same in-flight state so concurrent requests cannot delete cache, overwrite status, or download twice.
        let existing = read_status(paths).unwrap_or_else(|| checking_status(source));
        app_log::info(paths, "update", format!("manual update check reused an in-flight task; source={}", source));
        return existing;
    };

    // 手动检查放入后台线程，是为了让前端立即显示更新页面，并通过轮询看到检查与下载阶段变化。
    // Manual checks run in a background thread so the frontend opens immediately and polls checking and download stages.
    let checking = checking_status(source);
    let _ = save_status(paths, &checking);
    app_log::info(paths, "update", format!("manual update check scheduled; source={}", source));

    let paths_for_thread = paths.clone();
    let source_for_thread = source.to_string();
    thread::spawn(move || {
        let _check_guard = check_guard;
        let status = perform_update_check(&paths_for_thread, &source_for_thread, true, true);
        let _ = save_status(&paths_for_thread, &status);
    });

    checking
}

pub fn open_manual_download(paths: &DataPaths) -> Result<(), String> {
    let url = read_status(paths).and_then(|status| status.asset_url).ok_or("No manual update download is available")?;
    crate::update_trust::assert_manual_release_url(&url)?;
    // 缺少可信摘要时只打开浏览器手动下载，绝不通过此入口启动安装器或提升权限。
    // Without a trusted digest, open only a browser download; this path must never launch an installer or request elevation.
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(target_os = "linux")]
    let mut command = Command::new("xdg-open");
    command.arg(url).spawn().map(|_| ()).map_err(|error| error.to_string())
}

pub fn install_downloaded_update(app: &AppHandle, paths: &DataPaths) -> Result<UpdateStatusPayload, String> {
    if UPDATE_INSTALL_HANDOFF_STARTED
        .compare_exchange(false, true, AtomicOrdering::AcqRel, AtomicOrdering::Acquire)
        .is_err()
    {
        // 安装交接一旦开始，后续双击或重复命令只返回当前状态，是为了绝不启动第二份覆盖脚本或第二次提权请求。
        // Once installer handoff starts, later double-clicks or repeated commands only reuse the current state so a second replacement script or elevation prompt can never launch.
        return read_status(paths).ok_or_else(|| "Update installation is already starting".to_string());
    }

    if UPDATE_CHECK_RUNNING.load(AtomicOrdering::Acquire) {
        UPDATE_INSTALL_HANDOFF_STARTED.store(false, AtomicOrdering::Release);
        return Err("Wait for the update check to finish before installing".into());
    }
    let result = install_downloaded_update_once(app, paths);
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

fn install_downloaded_update_once(app: &AppHandle, paths: &DataPaths) -> Result<(UpdateStatusPayload, bool), String> {
    let mut status = read_status(paths).ok_or_else(|| "No downloaded update is available".to_string())?;
    let local_path = status.downloaded_path.clone().unwrap_or_default();
    let expected_hash = status.package_sha256.clone().unwrap_or_default();
    let expected_url_fingerprint = status.asset_url_fingerprint.clone().unwrap_or_default();
    let recorded_url = status.asset_url.clone().unwrap_or_default();
    if local_path.trim().is_empty() {
        return Err("No trusted installer package is available".into());
    }
    if !recorded_url.trim().is_empty() {
        update_trust::assert_release_asset_url(&recorded_url)?;
        let actual_fingerprint = update_trust::hex_sha256(recorded_url.as_bytes());
        if expected_url_fingerprint.trim().is_empty() || actual_fingerprint != expected_url_fingerprint {
            return Err("Update URL fingerprint does not match the download record".into());
        }
    } else {
        return Err("Update download metadata is incomplete".into());
    }
    let package = update_trust::trusted_update_package_path(paths, &local_path, &expected_hash)?;
    let receipt: VerifiedDownload = fs::read(package.with_extension("verified.json"))
        .ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| "Check for updates again to verify the release checksum".to_string())?;
    if receipt.asset_url != recorded_url || receipt.sha256 != expected_hash {
        return Err("Update package has no matching published checksum receipt".into());
    }
    let expected_version = status.latest_version.clone().unwrap_or_else(current_version);
    let attempt = InstallAttempt {
        id: format!("{}-{}", Utc::now().timestamp_millis(), std::process::id()),
        target_version: expected_version.clone(),
        target_executable: installation_target_executable()?.to_string_lossy().to_string(),
        started_at: Utc::now().timestamp(),
    };
    let update_dir = paths.data.join(UPDATE_DIR);
    let _ = fs::remove_file(update_dir.join("install-result.json"));
    crate::atomic_file::write(&update_dir.join("install-attempt.json"), &serde_json::to_vec(&attempt).map_err(|error| error.to_string())?)?;
    let quit_after_launch = open_installer_path(app, paths, &package, &expected_version, &expected_hash, &attempt.id)?;

    // 只有独立覆盖脚本真正接管时才进入 installing；系统包管理器或发布页仅被打开时仍保留可安装状态，避免界面永久卡在忙碌态。
    // The state becomes installing only after a detached replacement helper takes over; opening a package manager or release page keeps the update installable instead of leaving the UI permanently busy.
    status.status = if quit_after_launch { "installing".into() } else { "downloaded".into() };
    status.prompt_on_main_open = false;
    status.attention_required = false;
    status.message = Some(installer_handoff_message(quit_after_launch).into());
    status.checked_at = now_string();
    if let Err(error) = save_status(paths, &status) {
        if quit_after_launch {
            // 覆盖脚本已经独立启动后，即使状态文件暂时写入失败也必须继续退出；此时回滚安装门闩会让用户有机会再次启动第二份安装脚本。
            // Once the detached replacement helper has launched, a transient status-file failure must not cancel shutdown; releasing the install latch here would let a second helper start.
            app_log::warn(paths, "update", format!("installer handoff started but status persistence failed: {}", error));
        } else {
            return Err(error);
        }
    }
    app_log::info(paths, "update", installer_handoff_log_message(quit_after_launch));
    Ok((status, quit_after_launch))
}

fn perform_update_check(paths: &DataPaths, source: &str, auto_download: bool, interactive: bool) -> UpdateStatusPayload {
    let current_version = current_version();
    let releases_text = match fetch_url_text(RELEASE_API_URL) {
        Ok(text) => text,
        Err(error) => {
            app_log::warn(paths, "update", format!("release check failed: {}", error));
            let mut status = failed_status(source, interactive, "release_check_failed");
            status.current_version = Some(current_version);
            return status;
        }
    };

    let releases = match serde_json::from_str::<Vec<GitHubRelease>>(&releases_text) {
        Ok(value) => value,
        Err(error) => {
            app_log::warn(paths, "update", format!("release response could not be parsed: {}", error));
            let mut status = failed_status(source, interactive, "release_metadata_invalid");
            status.current_version = Some(current_version);
            return status;
        }
    };

    let selected = select_newer_release(&releases, &current_version);
    let Some(selected) = selected else {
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
    status.current_version = Some(current_version.clone());
    status.latest_version = Some(selected.latest_version.clone());
    status.release_tag = Some(selected.release_tag.clone());
    status.release_name = Some(selected.release_name.clone());
    status.release_notes = Some(selected.release_notes.clone());

    #[cfg(target_os = "linux")]
    if !std::env::current_exe().map(|path| linux_system_package_layout(&path)).unwrap_or(false) {
        // Homebrew 和解压版保留原渠道更新，不能先下载系统安装包再提示用户混用安装方式。
        // Homebrew and unpacked copies keep their original update channel rather than downloading a system package and inviting a mixed installation.
        status.status = "manual_update".into();
        status.message = Some("manual_update_required".into());
        status.asset_url = Some("https://github.com/SELFEMO/ClipAnchor/releases".into());
        return status;
    }

    let Some(asset) = selected.asset.clone() else {
        app_log::warn(paths, "update", format!("no compatible release asset found for tag {}", selected.release_tag));
        // 新 tag 没有当前系统安装包时不能进入可安装状态，是为了防止“发现更新”后按钮没有有效更新包可打开。
        // A new tag without a package for the current system must not become installable, preventing update prompts with no valid installer to open.
        status.status = "asset_unavailable".into();
        status.update_failed = true;
        status.prompt_on_main_open = false;
        status.attention_required = false;
        status.message = Some("asset_unavailable".into());
        return status;
    };

    status.asset_name = Some(asset.name.clone());
    status.asset_url = Some(asset.browser_download_url.clone());
    status.asset_url_fingerprint = Some(update_trust::hex_sha256(asset.browser_download_url.as_bytes()));
    status.total_bytes = asset.size;

    if !auto_download {
        return status;
    }

    status.status = "downloading".into();
    status.message = Some("downloading_package".into());
    let _ = save_status(paths, &status);

    let published_hash = match published_checksum_for_asset(&selected.assets, &asset) {
        Ok(value) => value,
        Err(error) => {
            app_log::warn(paths, "update", format!("release checksum lookup failed: {}", error));
            status.status = "update_failed".into();
            status.update_failed = true;
            status.message = Some("release_checksum_unavailable".into());
            return status;
        }
    };

    match download_asset(paths, &asset, &published_hash) {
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
            app_log::warn(paths, "update", format!("update package download failed: {}", error));
            status.status = "update_failed".into();
            status.update_failed = true;
            status.install_ready = false;
            // 下载失败保持静默且不留下提示位，是为了避免离线启动时每次打开主界面都重复触发同一失败通知。
            // Download failures stay silent and leave no prompt bit so offline startup cannot retrigger the same failure notification on every main-window open.
            status.prompt_on_main_open = false;
            status.attention_required = false;
            status.message = Some("download_failed".into());
            status
        }
    }
}

fn select_newer_release(releases: &[GitHubRelease], current_version: &str) -> Option<SelectedRelease> {
    // 发布标签只按 release-v / pre-release-v 中的语义版本比较，是为了兼容当前仓库的发布命名规则且不依赖额外配置文件。
    // Release tags are compared only by the semantic value inside release-v / pre-release-v so the current repository convention works without extra manifests.
    let mut candidates = releases
        .iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let latest_version = version_from_tag(&release.tag_name)?;
            if compare_versions(&latest_version, current_version) != Ordering::Greater {
                return None;
            }
            Some((release, latest_version))
        })
        .collect::<Vec<_>>();

    candidates.sort_by(|(_, left), (_, right)| compare_versions(right, left));
    let (release, latest_version) = candidates.into_iter().next()?;
    Some(SelectedRelease {
        latest_version,
        release_tag: release.tag_name.clone(),
        release_name: release.name.clone().unwrap_or_else(|| release.tag_name.clone()),
        release_notes: release.body.clone().unwrap_or_default(),
        asset: select_asset_for_current_system(&release.assets),
        assets: release.assets.clone(),
    })
}

fn select_asset_for_current_system(assets: &[GitHubAsset]) -> Option<GitHubAsset> {
    // 资产选择集中在后端评分，是为了让 Windows、macOS、Linux 共用一套规则，前端无需维护平台分支。
    // Asset selection is scored in the backend so Windows, macOS, and Linux share one rule set and the frontend needs no platform branches.
    let platform = current_platform();
    let arch = current_arch();
    let lang = system_language();
    let linux_package = preferred_linux_package();

    let mut ranked = assets
        .iter()
        .filter_map(|asset| asset_score(asset, &platform, &arch, &lang, &linux_package).map(|score| (score, asset.clone())))
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.0.cmp(&left.0));
    ranked.into_iter().next().map(|(_, asset)| asset)
}

fn asset_score(asset: &GitHubAsset, platform: &PlatformKind, arch: &str, _lang: &str, linux_package: &LinuxPackageKind) -> Option<i32> {
    let name = asset.name.to_lowercase();
    let extension = Path::new(&asset.name).extension()?.to_string_lossy().to_lowercase();
    let mut score = 0i32;

    match platform {
        PlatformKind::Windows => {
            if extension != "exe" {
                // 应用内更新只选 NSIS EXE。静默 MSI 大升级在便携目录会因坏 SourceList 变成 1603。
                // In-app updates select NSIS EXE only. Silent MSI major upgrades hit 1603 on portable layouts via a broken SourceList.
                return None;
            }
            score += 760;
            if contains_any(&name, &["windows", "win"]) {
                score += 120;
            }
        }
        PlatformKind::Macos => {
            if extension != "dmg" {
                return None;
            }
            score += 650;
            if contains_any(&name, &["macos", "darwin", "osx", "mac"]) {
                score += 120;
            }
        }
        PlatformKind::Linux => {
            match (linux_package, extension.as_str()) {
                (LinuxPackageKind::Deb, "deb") => score += 650,
                (LinuxPackageKind::Rpm, "rpm") => score += 650,
                (_, "deb") | (_, "rpm") => score += 420,
                _ => return None,
            }
            if name.contains("linux") {
                score += 120;
            }
        }
    }

    if !asset.name.to_lowercase().contains("clipanchor") {
        score -= 30;
    }
    if !asset_arch_compatible(&name, arch) {
        return None;
    }
    if arch_matches(&name, arch) {
        score += 110;
    } else if platform == &PlatformKind::Macos && name.contains("universal") {
        score += 70;
    }
    Some(score)
}

fn prune_update_packages(paths: &DataPaths, keep: &Path) -> Result<(), String> {
    let dir = paths.data.join(UPDATE_DIR);
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(&dir).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path == keep || path.is_dir() {
            continue;
        }
        let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default().to_lowercase();
        let is_installer = matches!(extension.as_str(), "exe" | "msi" | "dmg" | "deb" | "rpm");
        let is_partial = path.file_name().and_then(|value| value.to_str()).map(|name| name.ends_with(".part")).unwrap_or(false);
        if is_installer || is_partial {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn update_asset_cache_name(asset: &GitHubAsset) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in asset.browser_download_url.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    // GitHub 不同 Release 可能复用同一个安装包文件名；把资产 URL 指纹写入缓存名可防止同名同体积旧包被下一版本误复用。
    // Different GitHub Releases may reuse one installer filename; adding the asset URL fingerprint prevents an older same-name, same-size package from being reused for a newer release.
    format!("{:016x}-{}", hash, safe_asset_name(&asset.name))
}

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

fn download_asset(paths: &DataPaths, asset: &GitHubAsset, expected_sha256: &str) -> Result<(PathBuf, String), String> {
    // 缓存按资产 URL 指纹、服务端大小和 SHA-256 共同验证，是为了复用完整包，同时避免零字节、中断文件或被替换的安装包被当成可安装更新。
    // Cache reuse validates the asset URL fingerprint, server size, and SHA-256 so complete packages are reused while empty, interrupted, or swapped files cannot be treated as installable.
    update_trust::assert_release_asset_url(&asset.browser_download_url)?;
    let dir = paths.data.join(UPDATE_DIR);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let target = dir.join(update_asset_cache_name(asset));
    if target.exists() {
        if let Ok(existing_hash) = update_trust::hex_sha256_file(&target) {
            let size_ok = target.metadata().ok().map(|metadata| metadata.len()).unwrap_or(0) > 0
                && asset.size.map(|expected| expected == target.metadata().map(|metadata| metadata.len()).unwrap_or(0)).unwrap_or(true);
            let hash_ok = expected_sha256.eq_ignore_ascii_case(&existing_hash);
            if size_ok && hash_ok {
                save_verified_download(&target, asset, &existing_hash)?;
                let _ = prune_update_packages(paths, &target);
                return Ok((target, existing_hash));
            }
        }
        let _ = fs::remove_file(&target);
    }

    let partial = target.with_file_name(format!(
        "{}.part",
        target.file_name().and_then(|value| value.to_str()).unwrap_or("clipanchor-update")
    ));
    let _ = fs::remove_file(&partial);
    download_url_to_path(&asset.browser_download_url, &partial)?;

    let downloaded_size = partial.metadata().map_err(|error| error.to_string())?.len();
    if downloaded_size == 0 {
        let _ = fs::remove_file(&partial);
        return Err("Downloaded package is empty".into());
    }
    if let Some(expected_size) = asset.size {
        if downloaded_size != expected_size {
            let _ = fs::remove_file(&partial);
            return Err(format!("Downloaded package size mismatch: expected {}, got {}", expected_size, downloaded_size));
        }
    }
    let sha256 = update_trust::hex_sha256_file(&partial)?;
        if !expected_sha256.eq_ignore_ascii_case(&sha256) {
            let _ = fs::remove_file(&partial);
            return Err("Downloaded package hash does not match the published checksum".into());
        }

    if target.exists() {
        fs::remove_file(&target).map_err(|error| error.to_string())?;
    }
    // 先下载到临时文件再同目录重命名，是为了让状态文件永远不会引用只写了一半的安装包。
    // Downloading to a sibling temporary file before rename ensures the status file never points at a half-written installer.
    fs::rename(&partial, &target).map_err(|error| error.to_string())?;
    save_verified_download(&target, asset, &sha256)?;
    prune_update_packages(paths, &target)?;
    Ok((target, sha256))
}

fn save_verified_download(target: &Path, asset: &GitHubAsset, sha256: &str) -> Result<(), String> {
    let receipt = VerifiedDownload { asset_url: asset.browser_download_url.clone(), sha256: sha256.into() };
    fs::write(target.with_extension("verified.json"), serde_json::to_vec(&receipt).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())
}

fn published_checksum_for_asset(assets: &[GitHubAsset], asset: &GitHubAsset) -> Result<String, String> {
    let Some(checksum_asset) = assets.iter().find(|candidate| update_trust::is_checksum_asset_name(&candidate.name)) else {
        return Err("Release does not include a SHA-256 checksum manifest".into());
    };
    update_trust::assert_release_asset_url(&checksum_asset.browser_download_url)?;
    let text = fetch_url_text(&checksum_asset.browser_download_url)?;
    update_trust::require_published_sha256(&text, &asset.name)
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
    response.text().map_err(|error| error.to_string())
}

fn download_url_to_path(url: &str, target: &Path) -> Result<(), String> {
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
    let mut output = fs::File::create(target).map_err(|error| error.to_string())?;
    let mut response = response;
    std::io::copy(&mut response, &mut output).map_err(|error| error.to_string())?;
    output.sync_all().map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn command_status(program: &str, args: &[&str]) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    configure_silent_child_process(&mut command);
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[cfg(target_os = "windows")]
fn spawn_silent_child_process(mut command: Command) -> Result<(), String> {
    // Windows 安装器需要通过隐藏子进程启动，限定平台编译可以避免 macOS/Linux 将该辅助函数报告为未使用。
    // Windows installers must be launched through a hidden child process, and platform-gating this helper prevents macOS/Linux from reporting it as unused.
    configure_silent_child_process(&mut command);
    command.spawn().map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn configure_silent_child_process(command: &mut Command) {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = command;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        // 安装脚本通过隐藏子进程启动，是为了避免覆盖更新时弹出控制台窗口打断用户。
        // Installer helpers launch as hidden child processes so replacement updates do not flash a console window.
        command.creation_flags(CREATE_NO_WINDOW);
    }
}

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
        let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default().to_lowercase();
        if extension == "dmg" {
            install_macos_dmg_update(app, paths, path, expected_hash, attempt_id)?;
            return Ok(true);
        }
        Command::new("open").arg(path).spawn().map_err(|error| error.to_string())?;
        return Ok(false);
    }

    #[cfg(target_os = "linux")]
    {
        let current_exe = std::env::current_exe().map_err(|error| error.to_string())?;
        // 系统包安装只能更新系统包路径，不能混装 Homebrew 或便携副本后重启旧程序。
        // System packages may update only system package paths, avoiding mixed Homebrew or portable installs that restart an old executable.
        if !linux_system_package_layout(&current_exe) {
            return Err("This installation requires a manual update through Homebrew or its original portable package. The application remains open.".into());
        }
        if command_status("/bin/sh", &["-c", "command -v pkexec >/dev/null 2>&1"]).is_err() {
            // 缺少图形提权代理时退回系统包管理器界面，是为了不在无 pkexec 的桌面环境中直接退出应用并留下未安装状态。
            // When no graphical privilege agent is available, falling back to the system package UI avoids quitting the app with an update that was never installed.
            Command::new("xdg-open").arg(path).spawn().map_err(|error| error.to_string())?;
            return Ok(false);
        }
        install_linux_package_update(paths, path, expected_hash, attempt_id)?;
        return Ok(true);
    }
}

#[cfg(any(test, target_os = "linux"))]
fn linux_system_package_layout(executable: &Path) -> bool {
    matches!(executable.to_str(), Some("/usr/bin/clipanchor" | "/usr/lib/clipanchor/clipanchor" | "/opt/clipanchor/clipanchor"))
}

#[cfg(target_os = "linux")]
fn install_linux_package_update(paths: &DataPaths, installer_path: &Path, expected_hash: &str, attempt_id: &str) -> Result<(), String> {
    let extension = installer_path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if !matches!(extension.as_str(), "deb" | "rpm") {
        return Err("Linux update package must be a DEB or RPM installer".into());
    }

    let installer_path = installer_path.canonicalize().unwrap_or_else(|_| installer_path.to_path_buf());
    let update_dir = paths.data.join(UPDATE_DIR);
    fs::create_dir_all(&update_dir).map_err(|error| error.to_string())?;
    let script_path = update_dir.join("apply_linux_update.sh");
    let log_path = paths.logs.join("linux-update.log");
    let current_exe = std::env::current_exe().map_err(|error| error.to_string())?;

    fs::write(
        &script_path,
        linux_installer_script(&installer_path, &current_exe, &log_path, std::process::id(), &extension, expected_hash, attempt_id, &update_dir.join("install-result.json")),
    )
    .map_err(|error| error.to_string())?;
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755)).map_err(|error| error.to_string())?;

    // 提权只包围包管理命令，外层脚本仍以当前桌面用户运行，是为了安装后重启的软件不会意外以 root 身份创建数据文件。
    // Privilege elevation wraps only the package-manager command while the outer script stays under the desktop user, preventing the restarted app from creating root-owned data files.
    let mut command = Command::new("/usr/bin/nohup");
    command
        .arg("/bin/sh")
        .arg(&script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn linux_installer_script(installer_path: &Path, current_exe: &Path, log_path: &Path, app_pid: u32, package_kind: &str, expected_hash: &str, attempt_id: &str, result_path: &Path) -> String {
    format!(
        r###"#!/bin/sh
set -u
PACKAGE_PATH={package}
CURRENT_EXE={current_exe}
LOG_FILE={log}
APP_PID={pid}
PACKAGE_KIND={kind}
EXPECTED_HASH={expected_hash}
ATTEMPT_ID={attempt_id}
RESULT_FILE={result_file}
INSTALL_OK=false
RESTARTED=false

# 安装失败仍重启原程序并留下本次结果，让取消提权可以恢复而不消失在后台。
# Restart the original app and persist this attempt on failure so cancelled elevation remains recoverable.
finish() {{
  outcome="update_install_failed"
  [ "$INSTALL_OK" = true ] && outcome="update_install_succeeded"
  printf '{{"attempt_id":"%s","success":%s,"message":"%s"}}' "$ATTEMPT_ID" "$INSTALL_OK" "$outcome" > "$RESULT_FILE.tmp"
  mv -f "$RESULT_FILE.tmp" "$RESULT_FILE"
  if [ "$RESTARTED" != true ] && [ -x "$CURRENT_EXE" ]; then
    /usr/bin/nohup "$CURRENT_EXE" >/dev/null 2>&1 &
  fi
}}
trap finish EXIT

log() {{
  mkdir -p "$(dirname "$LOG_FILE")" >/dev/null 2>&1 || true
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

ACTUAL_HASH="$(sha256sum "$PACKAGE_PATH" | cut -d ' ' -f 1)"
[ "$ACTUAL_HASH" = "$EXPECTED_HASH" ] || exit 1

if [ "$PACKAGE_KIND" = "deb" ]; then
  log "installing DEB package"
  pkexec /usr/bin/dpkg -i "$PACKAGE_PATH" >> "$LOG_FILE" 2>&1 || exit 1
else
  RPM_BIN="$(command -v rpm 2>/dev/null || true)"
  if [ -z "$RPM_BIN" ]; then
    log "rpm command was not found"
    exit 1
  fi
  log "installing RPM package"
  pkexec "$RPM_BIN" -U --replacepkgs "$PACKAGE_PATH" >> "$LOG_FILE" 2>&1 || exit 1
fi
# 包管理器成功退出还不足以证明新版可启动，必须收到指定路径进程的确认。
# A successful package-manager exit does not prove the new app starts; require acknowledgement from the specified executable path.
[ -x "$CURRENT_EXE" ] || exit 1
/usr/bin/nohup "$CURRENT_EXE" >/dev/null 2>&1 &
RESTARTED=true
RESTART_INDEX=0
while [ "$RESTART_INDEX" -lt 120 ]; do
  if [ -f "$RESULT_FILE.started-$ATTEMPT_ID" ]; then INSTALL_OK=true; exit 0; fi
  RESTART_INDEX=$((RESTART_INDEX + 1))
  sleep 0.5
done
RESTARTED=false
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
    let current_exe = win32_usable_path(&std::env::current_exe().map_err(|error| error.to_string())?);
    let portable_root = current_exe
        .parent()
        .filter(|_| is_portable_windows_layout(&current_exe, &paths.data))
        .map(Path::to_path_buf);

    fs::write(
        &script_path,
        windows_installer_script(
            &installer_path,
            &current_exe,
            &log_path,
            std::process::id(),
            expected_version,
            portable_root.as_deref(),
            expected_hash,
            attempt_id,
            &update_dir.join("install-result.json"),
        ),
    )
    .map_err(|error| error.to_string())?;

    let mut command = Command::new("powershell");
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
  $staging = Join-Path $env:TEMP ('ClipAnchor-update-' + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Force -Path $staging | Out-Null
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
  if ($null -eq $process) {{ return 0 }}
  $process.WaitForExit()
  return [int]$process.ExitCode
}}
try {{
  Write-UpdateLog 'Windows update apply script started'
  if ($InstallerExtension -ne 'exe') {{
    throw "Windows in-app updates require an NSIS EXE installer; silent MSI is not used. Got: $InstallerExtension"
  }}
  $InstallerPath = Copy-InstallerForWindowsInstaller $InstallerPath $InstallerPackageName
  Wait-ForClipAnchorExit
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

    // 平台分支拆到独立函数里，是为了让各平台编译器只看到当前目标的返回路径，避免 cfg 内提前 return 导致的不可达代码警告。
    // Platform branches live in separate functions so each compiler target sees only its own return path, avoiding unreachable-code warnings from cfg-gated early returns.
    platform_auto_install_started_message()
}

#[cfg(target_os = "windows")]
fn platform_auto_install_started_message() -> &'static str {
    "windows_auto_install_started"
}

#[cfg(target_os = "macos")]
fn platform_auto_install_started_message() -> &'static str {
    "macos_dmg_auto_install_started"
}

#[cfg(target_os = "linux")]
fn platform_auto_install_started_message() -> &'static str {
    "linux_auto_install_started"
}

fn installer_handoff_log_message(quit_after_launch: bool) -> &'static str {
    if !quit_after_launch {
        return "installer opened for downloaded update";
    }

    // 日志文案同样按平台函数隔离，是为了保持构建输出干净，同时不改变各平台自动安装流程。
    // Log text is isolated the same way to keep build output clean without changing each platform's automatic installation flow.
    platform_auto_install_log_message()
}

#[cfg(target_os = "windows")]
fn platform_auto_install_log_message() -> &'static str {
    "Windows automatic installer launched"
}

#[cfg(target_os = "macos")]
fn platform_auto_install_log_message() -> &'static str {
    "macOS DMG auto installer launched"
}

#[cfg(target_os = "linux")]
fn platform_auto_install_log_message() -> &'static str {
    "Linux package auto installer launched"
}

#[cfg(target_os = "macos")]
fn install_macos_dmg_update(app: &AppHandle, paths: &DataPaths, dmg_path: &Path, expected_hash: &str, attempt_id: &str) -> Result<(), String> {
    let _ = app;
    let running_app = current_macos_app_bundle().ok_or_else(|| "Cannot locate the running ClipAnchor.app bundle for automatic DMG installation".to_string())?;
    let target_app = macos_install_target_app_bundle(&running_app);
    let update_dir = paths.data.join(UPDATE_DIR);
    fs::create_dir_all(&update_dir).map_err(|error| error.to_string())?;
    let helper_path = update_dir.join("copy_macos_update.sh");
    let script_path = update_dir.join("apply_macos_update.sh");
    let log_path = paths.logs.join("macos-update.log");

    fs::write(&helper_path, macos_copy_helper_script()).map_err(|error| error.to_string())?;
    fs::set_permissions(&helper_path, fs::Permissions::from_mode(0o755)).map_err(|error| error.to_string())?;
    fs::write(
        &script_path,
        macos_dmg_installer_script(dmg_path, &target_app, &helper_path, &log_path, std::process::id(), expected_hash, attempt_id, &update_dir.join("install-result.json")),
    ).map_err(|error| error.to_string())?;
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755)).map_err(|error| error.to_string())?;

    // 更新脚本必须脱离当前进程组运行，是为了在 ClipAnchor 退出后继续完成挂载、覆盖和重启，不会被父进程退出顺带中断。
    // The updater script must run detached from the current process group so mounting, replacement, and restart continue after ClipAnchor exits.
    let mut command = Command::new("/usr/bin/nohup");
    command
        .arg("/bin/sh")
        .arg(&script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map(|_| ()).map_err(|error| error.to_string())
}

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
STAGING="$TARGET_APP.clipanchor-new-$ATTEMPT_ID"
BACKUP="$TARGET_APP.clipanchor-backup-$ATTEMPT_ID"
case "$ACTION" in
  replace)
    # 先完成同卷副本与验证，再移动旧应用；复制失败时旧应用仍保持完整。
    # Complete and validate a same-volume copy before moving the old app, preserving it if copying fails.
    [ ! -e "$STAGING" ] && [ ! -e "$BACKUP" ]
    trap 'rm -rf "$STAGING"' EXIT
    ditto "$SOURCE_APP" "$STAGING"
    IDENTIFIER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$STAGING/Contents/Info.plist")"
    [ "$IDENTIFIER" = 'com.clipanchor.desktop' ]
    EXECUTABLE="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$STAGING/Contents/Info.plist")"
    case "$EXECUTABLE" in ''|*/*) exit 1 ;; esac
    [ -x "$STAGING/Contents/MacOS/$EXECUTABLE" ]
    if [ -d "$TARGET_APP/Contents/MacOS/data" ]; then
      ditto "$TARGET_APP/Contents/MacOS/data" "$STAGING/Contents/MacOS/data"
    fi
    if [ -e "$TARGET_APP" ]; then mv "$TARGET_APP" "$BACKUP"; fi
    if ! mv "$STAGING" "$TARGET_APP"; then
      [ ! -e "$BACKUP" ] || mv "$BACKUP" "$TARGET_APP"
      exit 1
    fi
    ;;
  rollback)
    if [ -e "$BACKUP" ]; then
      # 旧备份在恢复成功前不可删除，避免一次恢复失败破坏最后的可用副本。
      # Retain the backup until restoration succeeds so a failed rollback cannot destroy the last working copy.
      if [ -e "$TARGET_APP" ]; then mv "$TARGET_APP" "$STAGING"; fi
      if mv "$BACKUP" "$TARGET_APP"; then
        rm -rf "$STAGING"
      else
        [ ! -e "$STAGING" ] || mv "$STAGING" "$TARGET_APP"
        exit 1
      fi
    fi
    ;;
  finalize) rm -rf "$BACKUP" ;;
  *) exit 1 ;;
esac
"#
}

#[cfg(any(test, target_os = "macos"))]
fn macos_dmg_installer_script(dmg_path: &Path, target_app: &Path, helper_path: &Path, log_path: &Path, app_pid: u32, expected_hash: &str, attempt_id: &str, result_path: &Path) -> String {
    format!(
        r###"#!/bin/sh
set -u
DMG_PATH={dmg}
TARGET_APP={target}
HELPER_SCRIPT={helper}
LOG_FILE={log}
APP_PID={pid}
EXPECTED_HASH={expected_hash}
ATTEMPT_ID={attempt_id}
RESULT_FILE={result_file}
MOUNT_POINT=""
APPLIED=false
INSTALL_OK=false

log() {{
  printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$1" >> "$LOG_FILE" 2>/dev/null || true
}}
shell_quote() {{
  printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}}
applescript_quote() {{
  printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
}}
run_helper() {{
  ACTION="$1"
  if "$HELPER_SCRIPT" "$ACTION" "$SOURCE_APP" "$TARGET_APP" "$ATTEMPT_ID" >> "$LOG_FILE" 2>&1; then return 0; fi
  # Application Support 自带空格，脚本路径与参数必须使用同一套 shell 引号。
  # Application Support contains spaces, so the script path needs the same shell quoting as every argument.
  HELPER_CMD="$(shell_quote "$HELPER_SCRIPT") $(shell_quote "$ACTION") $(shell_quote "$SOURCE_APP") $(shell_quote "$TARGET_APP") $(shell_quote "$ATTEMPT_ID")"
  osascript -e "do shell script \"$(applescript_quote "$HELPER_CMD")\" with administrator privileges" >> "$LOG_FILE" 2>&1
}}
finish() {{
  outcome="update_install_failed"
  if [ "$INSTALL_OK" = true ]; then
    outcome="update_install_succeeded"
  elif [ "$APPLIED" = true ]; then
    run_helper rollback || log "rollback failed; previous app backup retained beside target"
  fi
  printf '{{"attempt_id":"%s","success":%s,"message":"%s"}}' "$ATTEMPT_ID" "$INSTALL_OK" "$outcome" > "$RESULT_FILE.tmp"
  mv -f "$RESULT_FILE.tmp" "$RESULT_FILE"
  if [ "$INSTALL_OK" != true ] && [ -d "$TARGET_APP" ]; then /usr/bin/open -n "$TARGET_APP" >> "$LOG_FILE" 2>&1 || true; fi
  if [ -n "$MOUNT_POINT" ]; then
    hdiutil detach "$MOUNT_POINT" -quiet >/dev/null 2>&1 || true
    rmdir "$MOUNT_POINT" >/dev/null 2>&1 || true
  fi
}}
SOURCE_APP=""
trap finish EXIT
mkdir -p "$(dirname "$LOG_FILE")" || exit 1
WAIT_INDEX=0
while kill -0 "$APP_PID" >/dev/null 2>&1; do
  WAIT_INDEX=$((WAIT_INDEX + 1))
  [ "$WAIT_INDEX" -le 180 ] || exit 1
  sleep 0.25
done
ACTUAL_HASH="$(shasum -a 256 "$DMG_PATH" | cut -d ' ' -f 1)"
[ "$ACTUAL_HASH" = "$EXPECTED_HASH" ] || exit 1
MOUNT_POINT="$(mktemp -d /tmp/clipanchor-update.XXXXXX)" || exit 1
hdiutil attach "$DMG_PATH" -nobrowse -quiet -mountpoint "$MOUNT_POINT" || exit 1
SOURCE_APP="$(find "$MOUNT_POINT" -maxdepth 2 -name 'ClipAnchor.app' -type d | head -n 1)"
[ -n "$SOURCE_APP" ] || exit 1
run_helper replace || exit 1
APPLIED=true
EXECUTABLE_NAME="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$TARGET_APP/Contents/Info.plist")" || exit 1
EXECUTABLE_PATH="$TARGET_APP/Contents/MacOS/$EXECUTABLE_NAME"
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
  sleep 0.5
done
exit 1
"###,
        dmg = shell_quote(&dmg_path.to_string_lossy()),
        target = shell_quote(&target_app.to_string_lossy()),
        helper = shell_quote(&helper_path.to_string_lossy()),
        log = shell_quote(&log_path.to_string_lossy()),
        pid = app_pid,
        expected_hash = shell_quote(expected_hash),
        attempt_id = shell_quote(attempt_id),
        result_file = shell_quote(&result_path.to_string_lossy()),
    )
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn shell_quote(value: &str) -> String {
    let escaped = value.replace('\'', "'\\''");
    format!("'{}'", escaped)
}

fn current_platform() -> PlatformKind {
    if cfg!(target_os = "windows") {
        PlatformKind::Windows
    } else if cfg!(target_os = "macos") {
        PlatformKind::Macos
    } else {
        PlatformKind::Linux
    }
}

fn current_arch() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "x64".into(),
        "aarch64" => "arm64".into(),
        "x86" => "x86".into(),
        value => value.to_lowercase(),
    }
}

fn preferred_linux_package() -> LinuxPackageKind {
    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default().to_lowercase();
    if contains_any(&os_release, &["fedora", "rhel", "centos", "suse", "rpm"]) {
        LinuxPackageKind::Rpm
    } else {
        LinuxPackageKind::Deb
    }
}

fn system_language() -> String {
    #[cfg(target_os = "windows")]
    {
        if let Some(value) = windows_locale_name() {
            return value.to_lowercase();
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(value) = std::env::var(key) {
            if !value.trim().is_empty() {
                return value.to_lowercase();
            }
        }
    }
    "en-us".into()
}

#[cfg(target_os = "windows")]
fn windows_locale_name() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buffer = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if len <= 1 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..(len as usize - 1)]))
}

fn contains_any(value: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| value.contains(needle))
}

fn arch_matches(name: &str, arch: &str) -> bool {
    match arch {
        "x64" => contains_any(name, &["x64", "x86_64", "amd64"]),
        "arm64" => contains_any(name, &["arm64", "aarch64"]),
        "x86" => contains_any(name, &["x86", "ia32", "i386"]),
        other => name.contains(other),
    }
}

fn asset_arch_compatible(name: &str, arch: &str) -> bool {
    let has_known_arch = contains_any(name, &["arm64", "aarch64", "x64", "x86_64", "amd64", "ia32", "i386"]);
    if !has_known_arch || name.contains("universal") {
        return true;
    }
    // 带架构后缀的安装包必须严格匹配当前架构，是为了避免 Apple Silicon 误下载 Intel 包或反过来造成更新失败。
    // Installers with architecture suffixes must match the current architecture so Apple Silicon never downloads an Intel package, or vice versa.
    arch_matches(name, arch)
}

fn version_from_tag(tag: &str) -> Option<String> {
    for prefix in ["pre-release-v", "release-v", "v"] {
        if let Some(value) = tag.strip_prefix(prefix) {
            return Some(clean_version(value));
        }
    }
    tag.rsplit_once('v').map(|(_, value)| clean_version(value))
}

fn clean_version(value: &str) -> String {
    value
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
        .collect::<String>()
}

fn compare_versions(left: &str, right: &str) -> Ordering {
    let left_parts = version_parts(left);
    let right_parts = version_parts(right);
    let length = left_parts.len().max(right_parts.len()).max(3);
    for index in 0..length {
        let left_value = left_parts.get(index).copied().unwrap_or(0);
        let right_value = right_parts.get(index).copied().unwrap_or(0);
        match left_value.cmp(&right_value) {
            Ordering::Equal => continue,
            order => return order,
        }
    }
    Ordering::Equal
}

fn version_parts(value: &str) -> Vec<u64> {
    value
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

fn safe_asset_name(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') { ch } else { '_' })
        .collect()
}

#[cfg(target_os = "windows")]
fn powershell_quote(value: &str) -> String {
    value.replace('\'', "''")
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

fn failed_status(source: &str, _prompt: bool, message: &str) -> UpdateStatusPayload {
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
    status.update_available && (status.install_ready || non_empty_option(status.asset_url.as_ref()))
}

fn non_empty_option(value: Option<&String>) -> bool {
    value.map(|value| !value.trim().is_empty()).unwrap_or(false)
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

fn read_status(paths: &DataPaths) -> Option<UpdateStatusPayload> {
    let _guard = UPDATE_STATUS_LOCK.lock().ok()?;
    let text = fs::read_to_string(status_path(paths)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_status(paths: &DataPaths, status: &UpdateStatusPayload) -> Result<(), String> {
    let _guard = UPDATE_STATUS_LOCK.lock().map_err(|_| "Update status lock is poisoned".to_string())?;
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
        assert!(helper.find("ditto \"$SOURCE_APP\" \"$STAGING\"").unwrap() < helper.find("mv \"$TARGET_APP\" \"$BACKUP\"").unwrap());
        assert!(!helper.contains("rm -rf \"$TARGET_APP\""));
    }

    fn github_asset(name: &str) -> GitHubAsset {
        GitHubAsset {
            name: name.into(),
            browser_download_url: format!(
                "https://github.com/SELFEMO/ClipAnchor/releases/download/release-v0.7.5/{name}"
            ),
            size: Some(1024),
        }
    }

    fn windows_package_score(name: &str) -> Option<i32> {
        asset_score(
            &github_asset(name),
            &PlatformKind::Windows,
            "x64",
            "en-us",
            &LinuxPackageKind::Deb,
        )
    }

    #[test]
    fn windows_auto_update_ignores_msi_and_accepts_nsis_exe() {
        assert_eq!(windows_package_score("ClipAnchor_Windows_x64.msi"), None);
        assert!(windows_package_score("ClipAnchor_Windows_x64.exe").is_some());
    }

    #[cfg(windows)]
    #[test]
    fn windows_selects_nsis_exe_even_when_msi_is_published() {
        let selected = select_asset_for_current_system(&[
            github_asset("ClipAnchor_Windows_x64.msi"),
            github_asset("ClipAnchor_Windows_x64.exe"),
        ])
        .expect("NSIS EXE should be selected");
        assert_eq!(selected.name, "ClipAnchor_Windows_x64.exe");
    }

    #[cfg(windows)]
    #[test]
    fn windows_selects_nsis_exe_when_it_is_the_only_windows_package() {
        let selected = select_asset_for_current_system(&[github_asset("ClipAnchor_Windows_x64.exe")])
            .expect("NSIS EXE should be selected");
        assert_eq!(selected.name, "ClipAnchor_Windows_x64.exe");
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
