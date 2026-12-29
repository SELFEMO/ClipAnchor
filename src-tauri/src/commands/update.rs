// 暴露给前端的自动更新 Tauri IPC 命令层。
// Tauri IPC command layer exposing auto-update operations to the frontend.

use crate::{models::{AppState, UpdateStatusPayload}, update_service};
use tauri::{AppHandle, State};

#[tauri::command]
pub fn get_update_status(state: State<'_, AppState>) -> Result<UpdateStatusPayload, String> {
    // 主界面首次打开时读取后台检查结果，是为了把更新失败或发现新版本的提示延后到用户看得到的位置。
    // The main UI reads the background check result so update failures or available versions are surfaced only where users can see them.
    update_service::main_open_check(&state.paths)
}

#[tauri::command]
pub fn check_update(app: AppHandle, state: State<'_, AppState>, source: Option<String>) -> Result<UpdateStatusPayload, String> {
    // 手动检查立即进入统一更新状态流，是为了让前端先显示“正在检查”页面，再等待 GitHub Release 结果返回。
    // Manual checks use the unified update state flow so the UI can show a checking page immediately before GitHub Release results arrive.
    let requested_source = source.as_deref().unwrap_or("manual");
    if !requested_source.is_ascii() || requested_source.len() > "startup_background".len()
        || !matches!(requested_source, "manual" | "startup_background")
    {
        return Err("Invalid update source".into());
    }
    if requested_source == "startup_background" {
        let auto_update_enabled = state
            .settings
            .lock()
            .map_err(|_| "Settings lock is poisoned")?
            .auto_update_enabled;
        // 前端或托盘主动复用启动检查入口时仍尊重自动更新开关，是为了保证设置含义在所有入口一致。
        // Frontend or tray reuse of the startup-check entry still respects Auto Update so the setting means the same thing from every entry.
        return update_service::startup_background_check(
            &app,
            &state.paths,
            false,
            auto_update_enabled,
        );
    }
    update_service::manual_check(&state.paths, requested_source)
}

#[tauri::command]
pub fn install_downloaded_update(window: tauri::WebviewWindow, app: AppHandle, state: State<'_, AppState>) -> Result<UpdateStatusPayload, String> {
    if window.label() != "main" {
        return Err("Only the main window can install updates".into());
    }
    // 安装入口持有 AppHandle，以便 Windows、macOS、Linux 三端在启动独立覆盖脚本后安全退出当前进程。
    // The install entry retains AppHandle so Windows, macOS, and Linux can exit cleanly after launching their detached replacement helper.
    update_service::install_downloaded_update(&app, &state.paths)
}

#[tauri::command]
pub fn dismiss_update_prompt(state: State<'_, AppState>) -> Result<UpdateStatusPayload, String> {
    // 用户选择稍后后只收起主动提示，仍保留更新入口红点，是为了避免每次打开主界面都重复打断。
    // Dismissing later hides only the proactive prompt while keeping the update-entry dot so the main window is not interrupted every time it opens.
    update_service::dismiss_prompt(&state.paths)
}

// 仅在系统浏览器打开通过仓库白名单校验的发布页或资产链接，绝不直接执行本地安装器。
// Opens only allowlisted repository release URLs in the system browser without launching any local installer.
#[tauri::command]
pub fn open_update_download(window: tauri::WebviewWindow, state: State<'_, AppState>) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Only the main window can open update downloads".into());
    }
    update_service::open_manual_download(&state.paths)
}
