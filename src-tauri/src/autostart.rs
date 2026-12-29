// 封装三端开机自启同步与核验：Windows 使用 Run + StartupApproved 注册表，macOS 使用辅助 Login Item .app，Linux 使用 XDG desktop entry。
// Encapsulates cross-platform autostart apply and reconciliation: Windows Run + StartupApproved registry, macOS Login Item helper .app, and Linux XDG desktop entry.
use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

// 使用调用方已解析的数据目录，避免便携模式下再次解析路径导致自启动配置指向不同位置。
// Use the caller's resolved data directory so resolving paths again cannot send portable-mode autostart configuration to a different location.
pub fn apply_with_data(enabled: bool, root: &Path, data: &Path) -> Result<(), String> {
    #[cfg(not(target_os = "linux"))]
    let _ = data;
    #[cfg(target_os = "windows")]
    return apply_windows(enabled, root);
    #[cfg(target_os = "macos")]
    return apply_macos(enabled, root);
    #[cfg(all(unix, not(target_os = "macos")))]
    return apply_linux(enabled, root, data);
    #[allow(unreachable_code)]
    Ok(())
}

// 当前用户的 Run、StartupApproved\\Run 键路径及 ClipAnchor 注册表值名称。
// HKCU Run and StartupApproved\\Run key paths and the ClipAnchor registry value name.
#[cfg(target_os = "windows")]
const WINDOWS_RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(target_os = "windows")]
const WINDOWS_STARTUP_APPROVED_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
#[cfg(target_os = "windows")]
const CURRENT_RUN_VALUE: &str = "ClipAnchor";

// 核验与设置变更共用同一数据目录，才能将系统实际状态同步回当前实例的设置。
// Reconciliation and settings changes share the same data directory so OS state is synchronized back to the current instance's settings.
pub fn reconcile_with_data(enabled_from_settings: bool, root: &Path, data: &Path) -> Result<bool, String> {
    #[cfg(not(target_os = "linux"))]
    let _ = data;
    #[cfg(target_os = "windows")]
    return reconcile_windows(enabled_from_settings, root);
    #[cfg(target_os = "macos")]
    return reconcile_macos(enabled_from_settings, root);
    #[cfg(all(unix, not(target_os = "macos")))]
    return reconcile_linux(enabled_from_settings, root, data);
    #[allow(unreachable_code)]
    Ok(enabled_from_settings)
}

// 表示从注册表读取的 Windows 自启条目存在性、启用状态及可执行路径是否匹配。
// Represents presence, enabled state, and executable-path match of the Windows autostart registry entry.
#[cfg(target_os = "windows")]
#[derive(Debug)]
struct WindowsAutostartState {
    present: bool,
    enabled: bool,
    command_matches_current_executable: bool,
}

// apply_windows 清理旧项并写入 Run 与 StartupApproved；reconcile_windows 仅修复漂移路径并保留用户在任务管理器的启用选择；read_* 只读采样系统状态。
// apply_windows cleans legacy values and writes Run and StartupApproved; reconcile_windows repairs drifted paths while preserving Task Manager state; read_* inspects OS state.
#[cfg(target_os = "windows")]
fn apply_windows(enabled: bool, root: &Path) -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run_key, _) = hkcu.create_subkey(WINDOWS_RUN_KEY_PATH).map_err(|error| error.to_string())?;
    let (approved_key, _) = hkcu
        .create_subkey(WINDOWS_STARTUP_APPROVED_KEY_PATH)
        .map_err(|error| error.to_string())?;
    let legacy_run_values = legacy_autostart_value_names();

    // 同时清理 Run 与 StartupApproved 中的旧名称，是为了避免任务管理器保留幽灵启动项或让旧禁用状态覆盖当前品牌项。
    // Cleaning legacy names from both Run and StartupApproved prevents ghost entries in Task Manager and stops stale disabled state from overriding the current branded entry.
    cleanup_legacy_run_values(&run_key, &approved_key, &legacy_run_values)?;

    let command = windows_startup_command(root);
    // 无论启用还是禁用都保留 Run 项，是为了让 Windows 任务管理器的“启动应用”页面始终可以继续开启或关闭该项目。
    // Keeping the Run entry for both enabled and disabled states lets Windows Task Manager continue to enable or disable the item from Startup apps.
    run_key.set_value(CURRENT_RUN_VALUE, &command).map_err(|error| error.to_string())?;
    set_windows_startup_approved(&approved_key, CURRENT_RUN_VALUE, enabled)
}

#[cfg(target_os = "windows")]
fn reconcile_windows(enabled_from_settings: bool, root: &Path) -> Result<bool, String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let state = read_windows_autostart_state(&hkcu, root)?;
    if !state.present {
        // 首次安装且设置为关闭时不创建任何启动项，是为了让“默认关闭”在系统层面也真实生效，而不是留下一个禁用占位项。
        // On a first install with the setting off, no startup entry is created so the default-off choice is real at the OS level instead of leaving a disabled placeholder.
        if enabled_from_settings {
            apply_windows(true, root)?;
        }
        return Ok(enabled_from_settings);
    }

    if !state.command_matches_current_executable {
        let (run_key, _) = hkcu.create_subkey(WINDOWS_RUN_KEY_PATH).map_err(|error| error.to_string())?;
        // 只修复可执行文件路径而不改变 StartupApproved 状态，是为了尊重用户在任务管理器中做出的启用或禁用选择。
        // Repairing only the executable path while preserving StartupApproved respects the user's enabled or disabled choice in Task Manager.
        run_key
            .set_value(CURRENT_RUN_VALUE, &windows_startup_command(root))
            .map_err(|error| error.to_string())?;
    }

    Ok(state.enabled)
}

#[cfg(target_os = "windows")]
fn read_windows_autostart_state(hkcu: &winreg::RegKey, root: &Path) -> Result<WindowsAutostartState, String> {
    use std::io::ErrorKind;

    let run_key = match hkcu.open_subkey(WINDOWS_RUN_KEY_PATH) {
        Ok(key) => key,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(WindowsAutostartState {
                present: false,
                enabled: false,
                command_matches_current_executable: false,
            });
        }
        Err(error) => return Err(error.to_string()),
    };
    let command: String = match run_key.get_value(CURRENT_RUN_VALUE) {
        Ok(value) => value,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(WindowsAutostartState {
                present: false,
                enabled: false,
                command_matches_current_executable: false,
            });
        }
        Err(error) => return Err(error.to_string()),
    };
    let enabled = match hkcu.open_subkey(WINDOWS_STARTUP_APPROVED_KEY_PATH) {
        Ok(key) => windows_startup_approved_enabled(&key, CURRENT_RUN_VALUE)?,
        Err(error) if error.kind() == ErrorKind::NotFound => true,
        Err(error) => return Err(error.to_string()),
    };
    let expected_exe = std::env::current_exe().unwrap_or_else(|_| root.join("ClipAnchor.exe"));

    Ok(WindowsAutostartState {
        present: true,
        enabled,
        command_matches_current_executable: startup_command_executable(&command)
            .map(|configured| windows_paths_equal(&configured, &expected_exe))
            .unwrap_or(false),
    })
}

// 构造带引号的 Windows 自启命令（仅传 --clipanchor-startup）、提取可执行文件路径，并按规范化小写反斜杠比较路径。
// Builds the quoted Windows startup command (--clipanchor-startup only), parses its executable path, and compares normalized lowercase backslash paths.
#[cfg(target_os = "windows")]
fn windows_startup_command(root: &Path) -> String {
    let exe = std::env::current_exe().unwrap_or_else(|_| root.join("ClipAnchor.exe"));
    format!("\"{}\" --clipanchor-startup", exe.to_string_lossy())
}

#[cfg(target_os = "windows")]
fn startup_command_executable(command: &str) -> Option<std::path::PathBuf> {
    let value = command.trim();
    if let Some(rest) = value.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(std::path::PathBuf::from(&rest[..end]));
    }
    value.split_whitespace().next().map(std::path::PathBuf::from)
}

#[cfg(target_os = "windows")]
fn windows_paths_equal(left: &Path, right: &Path) -> bool {
    fn normalized(path: &Path) -> String {
        path.canonicalize()
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    normalized(left) == normalized(right)
}

// 读写 StartupApproved\\Run 二进制状态字节（0x02/0x06 为启用，0x03 为禁用），更新时保留第 4.. 字节的附加元数据。
// Reads and updates StartupApproved\\Run binary state bytes (0x02/0x06 enabled, 0x03 disabled), preserving trailing metadata bytes.
#[cfg(target_os = "windows")]
fn set_windows_startup_approved(approved_key: &winreg::RegKey, name: &str, enabled: bool) -> Result<(), String> {
    use std::io::ErrorKind;
    use winreg::{enums::REG_BINARY, RegValue};

    let mut bytes = match approved_key.get_raw_value(name) {
        Ok(value) => {
            // winreg 的 RegValue 已经直接拥有 Vec<u8>，这里移动所有权可避免调用仅适用于 Cow 的 into_owned，并且不会产生无意义的克隆。
            // winreg's RegValue already owns a Vec<u8>; moving it directly avoids the Cow-only into_owned API and prevents an unnecessary clone.
            value.bytes
        }
        Err(error) if error.kind() == ErrorKind::NotFound => vec![0u8; 12],
        Err(error) => return Err(error.to_string()),
    };
    if bytes.len() < 12 {
        bytes.resize(12, 0);
    }
    bytes[0] = if enabled { 0x02 } else { 0x03 };
    bytes[1..4].fill(0);
    // 保留 Windows 已写入的其余 StartupApproved 字节，是为了只改变启用标志，不破坏任务管理器用于维护该启动项的附加状态。
    // Preserving the remaining StartupApproved bytes changes only the enabled flag without discarding auxiliary state maintained by Task Manager.
    approved_key
        .set_raw_value(name, &RegValue { bytes: bytes.into(), vtype: REG_BINARY })
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
fn windows_startup_approved_enabled(approved_key: &winreg::RegKey, name: &str) -> Result<bool, String> {
    use std::io::ErrorKind;

    match approved_key.get_raw_value(name) {
        Ok(value) => Ok(matches!(value.bytes.first().copied(), Some(0x02) | Some(0x06))),
        // 没有 StartupApproved 值时 Windows 默认执行 Run 项，因此这里必须视为启用。
        // When no StartupApproved value exists Windows executes the Run entry by default, so the state must be treated as enabled.
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.to_string()),
    }
}

// 解码历史品牌注册表值名并幂等清理 Run 与 StartupApproved 中的残留项。
// Decodes legacy brand registry value names and idempotently removes stale entries from Run and StartupApproved.
#[cfg(target_os = "windows")]
fn legacy_autostart_value_names() -> Vec<String> {
    const LEGACY_VALUE_BYTES: &[&[u8]] = &[&[67, 108, 105, 112, 105, 110], &[67, 104, 105, 112, 105, 110]];
    // 迁移清理仍需要识别旧注册表值，但旧名称不应作为普通文本散落在项目中，避免改名后继续被误认为当前品牌。
    // Migration cleanup still needs old registry value names, but they should not appear as ordinary project text after the rename.
    LEGACY_VALUE_BYTES
        .iter()
        .filter_map(|bytes| std::str::from_utf8(bytes).ok().map(ToOwned::to_owned))
        .collect()
}

#[cfg(target_os = "windows")]
fn cleanup_legacy_run_values(run_key: &winreg::RegKey, approved_key: &winreg::RegKey, names: &[String]) -> Result<(), String> {
    for name in names {
        // 旧名称只作为迁移清理对象处理，是为了保留当前 ClipAnchor 自启动项的单一来源，避免重复写入多个 Run 值。
        // Legacy names are migration cleanup targets only, keeping the current ClipAnchor autostart entry as the single source of truth.
        delete_registry_value(run_key, name)?;
        delete_registry_value(approved_key, name)?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn delete_registry_value(key: &winreg::RegKey, name: &str) -> Result<(), String> {
    match key.delete_value(name) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

// 定义 macOS 登录项显示名、辅助 .app 包路径、可执行名、图标名，以及待清理的旧 LaunchAgent / Login Item 标识。
// Defines macOS login item display names, helper .app paths, executable/icon names, and legacy LaunchAgent / Login Item identifiers for cleanup.
#[cfg(target_os = "macos")]
const MACOS_LOGIN_ITEM_NAME: &str = "ClipAnchor";
#[cfg(target_os = "macos")]
const MACOS_LAUNCH_AGENT_LABEL: &str = "com.clipanchor.desktop";
#[cfg(target_os = "macos")]
const MACOS_LAUNCH_AGENT_FILE: &str = "com.clipanchor.desktop.plist";
#[cfg(target_os = "macos")]
const MACOS_LOGIN_HELPER_APP_RELATIVE: &str = "Library/Application Support/ClipAnchor/LoginItems/ClipAnchor.app";
#[cfg(target_os = "macos")]
const MACOS_LEGACY_LOGIN_HELPER_APP_RELATIVE: &str = "Library/Application Support/ClipAnchor/LoginItems/ClipAnchor Login Item.app";
#[cfg(target_os = "macos")]
const MACOS_LEGACY_LOGIN_ITEM_NAME: &str = "ClipAnchor Login Item";
#[cfg(target_os = "macos")]
const MACOS_LOGIN_HELPER_EXECUTABLE: &str = "clipanchor-login-item";
#[cfg(target_os = "macos")]
const MACOS_LOGIN_HELPER_ICON: &str = "icon.icns";

// 描述辅助登录项实际要拉起的目标：优先正式 .app 包，退化为裸可执行文件。
// Describes the target launched by the login helper: prefers a real .app bundle and falls back to a bare executable.
#[cfg(target_os = "macos")]
#[derive(Debug)]
enum MacosLaunchTarget {
    AppBundle(PathBuf),
    Executable(PathBuf),
}

// 核验并同步 macOS 登录项状态：开启时原子重建辅助 .app 并注册可见 Login Item，关闭时清理登录项、辅助包与旧 LaunchAgent。
// Reconciles and applies macOS login items: enabling atomically rebuilds the helper .app and registers a visible Login Item; disabling removes the item, helper, and legacy LaunchAgent.
#[cfg(target_os = "macos")]
fn reconcile_macos(enabled_from_settings: bool, root: &Path) -> Result<bool, String> {
    let home = std::env::var("HOME").map_err(|error| error.to_string())?;
    let helper_app = macos_login_helper_app_path(&home);
    let legacy_helper = macos_legacy_login_helper_app_path(&home);
    let legacy_agent = Path::new(&home)
        .join("Library/LaunchAgents")
        .join(MACOS_LAUNCH_AGENT_FILE);

    if !enabled_from_settings {
        // 没有任何自启动痕迹时直接返回关闭，避免首次启动为了检查一个不存在的 Login Item 而触发系统自动化权限请求。
        // When no autostart artifacts exist, return disabled immediately so a first launch does not request automation permission merely to inspect a nonexistent Login Item.
        if !macos_helper_exists(&home, &helper_app)? && !macos_helper_exists(&home, &legacy_helper)? && !legacy_agent.exists() {
            return Ok(false);
        }
        apply_macos(false, root)?;
        return Ok(false);
    }

    let login_item_exists = macos_login_item_exists()?;
    let helper_ready = macos_helper_exists(&home, &helper_app)? && macos_login_helper_matches_source(&helper_app, root);
    if !login_item_exists || !helper_ready {
        // 用户开启后每次启动都修复缺失的辅助 app、图标或 Login Item，是为了防止系统清理、移动安装目录后设置仍显示已开启但实际不执行。
        // After the user enables autostart, every launch repairs a missing helper app, icon, or Login Item so system cleanup or app relocation cannot leave a stale enabled switch.
        apply_macos(true, root)?;
    }
    Ok(macos_login_item_exists()? && macos_login_helper_matches_source(&helper_app, root))
}

#[cfg(target_os = "macos")]
fn macos_login_item_exists() -> Result<bool, String> {
    let script = format!(
        r#"tell application "System Events"
  return exists login item "{}"
end tell"#,
        escape_applescript(MACOS_LOGIN_ITEM_NAME)
    );
    let output = run_macos_osascript_output(&script)?;
    Ok(output.trim().eq_ignore_ascii_case("true"))
}

#[cfg(target_os = "macos")]
fn apply_macos(enabled: bool, root: &Path) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|error| error.to_string())?;
    let agent_dir = Path::new(&home).join("Library/LaunchAgents");
    std::fs::create_dir_all(&agent_dir).map_err(|error| error.to_string())?;
    let plist = agent_dir.join(MACOS_LAUNCH_AGENT_FILE);
    let helper_app = macos_login_helper_app_path(&home);
    let legacy_helper = macos_legacy_login_helper_app_path(&home);
    let has_legacy_helper = macos_helper_exists(&home, &legacy_helper)?;

    if !enabled {
        // 关闭时同时清理可见 Login Item、登录辅助 app 和旧 LaunchAgent，是为了让系统设置与真实登录启动行为完全一致。
        // Turning the switch off removes the visible Login Item, the helper app, and the legacy LaunchAgent so System Settings and actual sign-in behavior stay in sync.
        let has_helper = macos_helper_exists(&home, &helper_app)?;
        remove_macos_login_item_by_name(MACOS_LOGIN_ITEM_NAME)?;
        remove_macos_login_item_by_name(MACOS_LEGACY_LOGIN_ITEM_NAME)?;
        unload_macos_launch_agent(&plist);
        let _ = std::fs::remove_file(plist);
        if has_helper {
            std::fs::remove_dir_all(helper_app).map_err(|error| error.to_string())?;
        }
        if has_legacy_helper {
            std::fs::remove_dir_all(legacy_helper).map_err(|error| error.to_string())?;
        }
        return Ok(());
    }

    let target = resolve_macos_launch_target(root);
    let helper_app = create_macos_login_helper_app(&home, &target)?;

    // 新版使用可见 Login Item 辅助 app，先移除历史 LaunchAgent，避免登录时一个可见项和一个隐藏项同时拉起两个实例。
    // The new flow uses a visible Login Item helper app; legacy LaunchAgent entries are removed first to avoid launching duplicate instances at sign-in.
    unload_macos_launch_agent(&plist);
    let _ = std::fs::remove_file(&plist);

    create_macos_login_item(&helper_app)?;
    if has_legacy_helper {
        std::fs::remove_dir_all(legacy_helper).map_err(|error| error.to_string())?;
    }
    Ok(())
}

// 解析当前运行实例对应的 macOS 启动目标，并校验候选目录是否为包含 Info.plist 与 MacOS 的有效 .app 包。
// Resolves the macOS launch target for the current instance and verifies whether a directory is a valid .app bundle with Info.plist and MacOS.
#[cfg(target_os = "macos")]
fn resolve_macos_launch_target(root: &Path) -> MacosLaunchTarget {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bundle) = find_containing_app_bundle(&exe) {
            return MacosLaunchTarget::AppBundle(bundle);
        }
        if let Some(bundle) = find_installed_macos_app_bundle(root) {
            // dev 模式运行的是 target/debug/clipanchor，不是 .app；如果能找到真实 .app，就优先让辅助登录项打开 .app。
            // In dev mode the process is target/debug/clipanchor rather than an .app; if a real .app can be found, the helper Login Item should launch that app first.
            return MacosLaunchTarget::AppBundle(bundle);
        }
        // 没有可用 .app 时仍创建“可见的辅助 .app”作为登录项，辅助 app 再启动当前可执行文件，避免退回到系统设置不可见的 LaunchAgent。
        // When no real .app is available, a visible helper .app is still created as the Login Item and it launches the current executable, avoiding an invisible LaunchAgent fallback.
        return MacosLaunchTarget::Executable(exe);
    }

    if let Some(bundle) = find_installed_macos_app_bundle(root) {
        return MacosLaunchTarget::AppBundle(bundle);
    }

    let bundled_from_root = root
        .ancestors()
        .find(|path| path.extension().and_then(|value| value.to_str()) == Some("app"))
        .map(Path::to_path_buf);
    if let Some(bundle) = bundled_from_root {
        return MacosLaunchTarget::AppBundle(bundle);
    }

    let lowercase = root.join("ClipAnchor.app/Contents/MacOS/clipanchor");
    if lowercase.exists() {
        return MacosLaunchTarget::Executable(lowercase);
    }

    // Tauri 打包名可能随 productName 或二进制名大小写变化，按实际存在路径回退是为了让 Apple Silicon .app 自启动不绑死单一文件名。
    // Tauri bundle names may vary with productName or binary-name casing, so falling back by real paths keeps Apple Silicon .app autostart from depending on one filename.
    MacosLaunchTarget::Executable(root.join("ClipAnchor.app/Contents/MacOS/ClipAnchor"))
}

#[cfg(target_os = "macos")]
fn find_containing_app_bundle(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|ancestor| ancestor.extension().and_then(|value| value.to_str()) == Some("app"))
        .filter(|bundle| is_valid_macos_app_bundle(bundle))
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn find_installed_macos_app_bundle(root: &Path) -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("/Applications/ClipAnchor.app")];
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(Path::new(&home).join("Applications/ClipAnchor.app"));
    }
    for ancestor in root.ancestors() {
        candidates.push(ancestor.join("target/release/bundle/macos/ClipAnchor.app"));
        candidates.push(ancestor.join("target/debug/bundle/macos/ClipAnchor.app"));
        candidates.push(ancestor.join("release/bundle/macos/ClipAnchor.app"));
        candidates.push(ancestor.join("debug/bundle/macos/ClipAnchor.app"));
        candidates.push(ancestor.join("bundle/macos/ClipAnchor.app"));
    }
    candidates.into_iter().find(|path| is_valid_macos_app_bundle(path))
}

#[cfg(target_os = "macos")]
fn is_valid_macos_app_bundle(path: &Path) -> bool {
    path.is_dir() && path.join("Contents/Info.plist").is_file() && path.join("Contents/MacOS").is_dir()
}

// 计算当前/旧版辅助包与图标路径，并校验辅助包的可执行脚本内容及正式应用图标是否与当前目标一致。
// Computes current/legacy helper and icon paths, and checks whether the helper launcher script and app icon match the current target.
#[cfg(target_os = "macos")]
fn macos_login_helper_app_path(home: &str) -> PathBuf {
    Path::new(home).join(MACOS_LOGIN_HELPER_APP_RELATIVE)
}

#[cfg(target_os = "macos")]
fn macos_legacy_login_helper_app_path(home: &str) -> PathBuf {
    Path::new(home).join(MACOS_LEGACY_LOGIN_HELPER_APP_RELATIVE)
}

#[cfg(target_os = "macos")]
fn macos_helper_exists(home: &str, helper: &Path) -> Result<bool, String> {
    let mut path = PathBuf::from(home);
    for component in helper.strip_prefix(home).unwrap().components() {
        path.push(component);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_symlink() => return Err(format!("Refusing symlink: {}", path.display())),
            Ok(metadata) if !metadata.is_dir() => return Err(format!("Not a directory: {}", path.display())),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(true)
}

#[cfg(target_os = "macos")]
fn macos_bundle_icon_path(bundle: &Path) -> PathBuf {
    bundle.join("Contents/Resources").join(MACOS_LOGIN_HELPER_ICON)
}

#[cfg(target_os = "macos")]
fn macos_login_helper_icon_source(target: &MacosLaunchTarget) -> Option<PathBuf> {
    let bundle = match target {
        MacosLaunchTarget::AppBundle(bundle) => bundle.clone(),
        MacosLaunchTarget::Executable(executable) => find_containing_app_bundle(executable)?,
    };
    let icon = macos_bundle_icon_path(&bundle);
    icon.is_file().then_some(icon)
}

#[cfg(target_os = "macos")]
fn macos_login_helper_has_icon(helper_app: &Path) -> bool {
    helper_app.join("Contents/Resources").join(MACOS_LOGIN_HELPER_ICON).is_file()
}

#[cfg(target_os = "macos")]
fn macos_login_helper_matches_source(helper_app: &Path, root: &Path) -> bool {
    let target = resolve_macos_launch_target(root);
    let executable = helper_app
        .join("Contents/MacOS")
        .join(MACOS_LOGIN_HELPER_EXECUTABLE);
    if std::fs::read_to_string(executable).ok() != Some(macos_login_helper_script(&target)) {
        return false;
    }
    let source_has_icon = macos_login_helper_icon_source(&target).is_some();
    // 正式应用有图标而辅助包没有时，视为登录项过期，下次启动会重建，避免系统设置继续显示空白图标。
    // A real app icon with a helper that lacks one marks the login item stale so the next launch rebuilds it instead of leaving a blank tile.
    !source_has_icon || macos_login_helper_has_icon(helper_app)
}

// 在 Application Support 下先拒收符号链接再经临时目录原子生成带图标与 Info.plist 的辅助 .app 及启动脚本。
// Rejects symlinks and atomically builds the helper .app with icon, Info.plist, and launcher script under Application Support.
#[cfg(target_os = "macos")]
fn create_macos_login_helper_app(home: &str, target: &MacosLaunchTarget) -> Result<PathBuf, String> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
    }
    const RENAME_SWAP: u32 = 0x00000002;

    let helper_app = macos_login_helper_app_path(home);
    let existing = macos_helper_exists(home, &helper_app)?;
    let parent = helper_app.parent().unwrap();
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = parent.join(format!(".ClipAnchor-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&temporary).map_err(|error| error.to_string())?;
    let result = write_macos_login_helper_app(&temporary, target).and_then(|_| {
        if !existing {
            return std::fs::rename(&temporary, &helper_app).map_err(|error| error.to_string());
        }
        let from = CString::new(temporary.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        let to = CString::new(helper_app.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        // SAFETY: 两个以 NUL 结尾的路径缓冲区在原子交换目录期间均保持有效。
        // SAFETY: Both NUL-terminated path buffers live through the atomic directory exchange.
        if unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_SWAP) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    });
    if existing || result.is_err() {
        let cleanup = std::fs::remove_dir_all(&temporary);
        result?;
        cleanup.map_err(|error| error.to_string())?;
    }
    Ok(helper_app)
}

#[cfg(target_os = "macos")]
fn write_macos_login_helper_app(helper_app: &Path, target: &MacosLaunchTarget) -> Result<(), String> {
    let contents_dir = helper_app.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let resources_dir = contents_dir.join("Resources");
    let executable_path = macos_dir.join(MACOS_LOGIN_HELPER_EXECUTABLE);

    std::fs::create_dir_all(&macos_dir).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&resources_dir).map_err(|error| error.to_string())?;

    let copied_icon = if let Some(source) = macos_login_helper_icon_source(target) {
        // 系统设置显示的是登录项自己的 .app 图标；把正式应用的 icns 放进辅助包，空白方块才会变成 ClipAnchor 图标。
        // System Settings shows the login item's own .app icon; copying the real app icns into the helper replaces the blank tile.
        std::fs::copy(&source, resources_dir.join(MACOS_LOGIN_HELPER_ICON)).map_err(|error| error.to_string())?;
        true
    } else {
        false
    };
    let icon_plist = if copied_icon {
        format!(
            "  <key>CFBundleIconFile</key>\n  <string>{}</string>\n",
            escape_xml(MACOS_LOGIN_HELPER_ICON)
        )
    } else {
        String::new()
    };

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>{}</string>
  <key>CFBundleExecutable</key>
  <string>{}</string>
{icon_plist}  <key>CFBundleIdentifier</key>
  <string>com.clipanchor.desktop.loginitem</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>{}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSBackgroundOnly</key>
  <true/>
  <key>LSUIElement</key>
  <true/>
</dict>
</plist>
"#,
        escape_xml(MACOS_LOGIN_ITEM_NAME),
        escape_xml(MACOS_LOGIN_HELPER_EXECUTABLE),
        escape_xml(MACOS_LOGIN_ITEM_NAME),
        icon_plist = icon_plist,
    );
    std::fs::write(contents_dir.join("Info.plist"), plist).map_err(|error| error.to_string())?;

    let script = macos_login_helper_script(target);
    std::fs::write(&executable_path, script).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable_path, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| error.to_string())?;
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn macos_login_helper_script(target: &MacosLaunchTarget) -> String {
    match target {
        MacosLaunchTarget::AppBundle(bundle) => {
            let bundle_text = bundle.to_string_lossy().into_owned();
            let bundle_path = shell_quote(&bundle_text);
            format!(
                r#"#!/bin/sh
APP_BUNDLE={}
if [ -d "$APP_BUNDLE" ]; then
  /usr/bin/open -g -j "$APP_BUNDLE" --args --clipanchor-startup
  exit 0
fi
for CANDIDATE in "/Applications/ClipAnchor.app" "$HOME/Applications/ClipAnchor.app"; do
  if [ -d "$CANDIDATE" ]; then
    /usr/bin/open -g -j "$CANDIDATE" --args --clipanchor-startup
    exit 0
  fi
done
exit 1
"#,
                bundle_path
            )
        }
        MacosLaunchTarget::Executable(executable) => {
            let executable_text = executable.to_string_lossy().into_owned();
            let exe_path = shell_quote(&executable_text);
            format!(
                r#"#!/bin/sh
TARGET_EXE={}
if [ -x "$TARGET_EXE" ]; then
  /usr/bin/nohup "$TARGET_EXE" --clipanchor-startup >/dev/null 2>&1 &
  exit 0
fi
for CANDIDATE in "/Applications/ClipAnchor.app" "$HOME/Applications/ClipAnchor.app"; do
  if [ -d "$CANDIDATE" ]; then
    /usr/bin/open -g -j "$CANDIDATE" --args --clipanchor-startup
    exit 0
  fi
done
exit 1
"#,
                exe_path
            )
        }
    }
}

// 通过 System Events 创建或按名称幂等删除 Login Item；创建失败时附带 MACOS_LOGIN_ITEM_FAILED: 前缀供前端识别（save_settings 不再立即二次 reconcile）。
// Creates or idempotently removes a Login Item via System Events; prefixes creation errors with MACOS_LOGIN_ITEM_FAILED: for frontend matching (save_settings no longer runs immediate reconcile).
#[cfg(target_os = "macos")]
fn create_macos_login_item(helper_app: &Path) -> Result<(), String> {
    let item_path = helper_app.to_string_lossy().into_owned();
    let script = format!(
        r#"tell application "System Events"
  set targetPathText to "{}"
  if exists login item "{}" then delete login item "{}"
  if exists login item "{}" then delete login item "{}"
  delay 0.1
  make new login item at end with properties {{path:targetPathText, hidden:false}}
end tell"#,
        escape_applescript(&item_path),
        escape_applescript(MACOS_LOGIN_ITEM_NAME),
        escape_applescript(MACOS_LOGIN_ITEM_NAME),
        escape_applescript(MACOS_LEGACY_LOGIN_ITEM_NAME),
        escape_applescript(MACOS_LEGACY_LOGIN_ITEM_NAME)
    );

    run_macos_osascript(&script).map_err(|error| format!("MACOS_LOGIN_ITEM_FAILED:{}", error))
}

#[cfg(target_os = "macos")]
fn remove_macos_login_item_by_name(name: &str) -> Result<(), String> {
    let script = format!(
        r#"tell application "System Events"
  if exists login item "{}" then delete login item "{}"
end tell"#,
        escape_applescript(name),
        escape_applescript(name)
    );
    // 删除只按名称处理，是为了让关闭自启动在存在损坏登录项时仍保持幂等，不被其他应用的登录项状态拖累。
    // Removal works by name only so disabling autostart remains idempotent even when another app has a broken login item.
    run_macos_osascript(&script)
}

// 封装 /usr/bin/osascript 与 /bin/launchctl 调用，并按当前用户 UID 卸载历史 LaunchAgent。
// Wraps /usr/bin/osascript and /bin/launchctl invocations and boots out legacy LaunchAgents for the current UID.
#[cfg(target_os = "macos")]
fn run_macos_osascript(script: &str) -> Result<(), String> {
    run_macos_osascript_output(script).map(|_| ())
}

#[cfg(target_os = "macos")]
fn run_macos_osascript_output(script: &str) -> Result<String, String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if stderr.is_empty() { stdout } else { stderr };
        Err(if detail.is_empty() {
            format!("osascript failed with status {}", output.status)
        } else {
            detail
        })
    }
}

#[cfg(target_os = "macos")]
fn unload_macos_launch_agent(plist: &Path) {
    if let Ok(service) = macos_launchctl_service() {
        let _ = run_macos_launchctl(&["bootout", &service]);
    }
    if let Ok(domain) = macos_launchctl_domain() {
        let plist_path = plist.to_string_lossy().into_owned();
        let _ = run_macos_launchctl(&["bootout", &domain, &plist_path]);
    }
}

#[cfg(target_os = "macos")]
fn macos_launchctl_domain() -> Result<String, String> {
    Ok(format!("gui/{}", macos_current_uid()?))
}

#[cfg(target_os = "macos")]
fn macos_launchctl_service() -> Result<String, String> {
    Ok(format!("{}/{}", macos_launchctl_domain()?, MACOS_LAUNCH_AGENT_LABEL))
}

#[cfg(target_os = "macos")]
fn macos_current_uid() -> Result<String, String> {
    let output = std::process::Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[cfg(target_os = "macos")]
fn run_macos_launchctl(args: &[&str]) -> Result<(), String> {
    let output = std::process::Command::new("/bin/launchctl")
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if stderr.is_empty() { stdout } else { stderr };
        Err(if detail.is_empty() {
            format!("launchctl {:?} failed with status {}", args, output.status)
        } else {
            detail
        })
    }
}

// 分别用于 Info.plist XML 文本、AppleScript 双引号字符串与 POSIX /bin/sh 单引号参数的转义。
// Escapes values for Info.plist XML text, AppleScript double-quoted strings, and POSIX /bin/sh single-quoted arguments.
#[cfg(target_os = "macos")]
fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(target_os = "macos")]
fn escape_applescript(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

// 表示 XDG autostart 条目的启用状态与命令匹配结果，并在升级或路径变更后修复 Exec。
// Tracks enabled state and command match for the XDG autostart entry, repairing Exec after upgrades or path changes.
#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Debug)]
struct LinuxAutostartState {
    enabled: bool,
    command_matches_current_executable: bool,
}

#[cfg(all(unix, not(target_os = "macos")))]
fn reconcile_linux(enabled_from_settings: bool, root: &Path, data: &Path) -> Result<bool, String> {
    let existing = linux_autostart_candidates()?
        .into_iter()
        .find(|path| path.is_file());

    let Some(desktop) = existing else {
        if enabled_from_settings {
            apply_linux(true, root, data)?;
            return Ok(true);
        }
        return Ok(false);
    };

    let state = read_linux_autostart_state(&desktop, root, data)?;
    if state.enabled && !state.command_matches_current_executable {
        // 启动项存在但仍指向旧二进制或携带旧的 portable 参数时，仅修复命令而保持启用状态，避免升级后出现“开关已开但无法启动”。
        // If an existing entry points to an old binary or still carries the obsolete portable flag, only its command is repaired while preserving the enabled state so upgrades cannot leave an apparently enabled but broken item.
        let primary = linux_autostart_path()?;
        write_linux_autostart_file(&primary, root, data)?;
        if desktop != primary {
            let _ = std::fs::remove_file(desktop);
        }
    }
    Ok(state.enabled)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_home() -> Result<String, String> {
    let home = std::env::var("HOME").map_err(|error| error.to_string())?;
    if home.trim().is_empty() {
        return Err("HOME must not be empty".into());
    }
    Ok(home)
}

// 解析绝对路径 XDG_CONFIG_HOME 或 ~/.config 下的自启文件路径、迁移候选列表及规范化可执行路径。
// Resolves the autostart desktop file under an absolute XDG_CONFIG_HOME or ~/.config, migration candidates, and the canonical executable path.
#[cfg(all(unix, not(target_os = "macos")))]
fn linux_autostart_path() -> Result<std::path::PathBuf, String> {
    if let Ok(value) = std::env::var("XDG_CONFIG_HOME") {
        let trimmed = value.trim();
        if Path::new(trimmed).is_absolute() {
            return Ok(Path::new(trimmed)
                .join("autostart")
                .join("clipanchor.desktop"));
        }
    }
    let home = linux_home()?;
    Ok(Path::new(&home)
        .join(".config")
        .join("autostart")
        .join("clipanchor.desktop"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_autostart_candidates() -> Result<Vec<std::path::PathBuf>, String> {
    let primary = linux_autostart_path()?;
    let mut candidates = vec![primary.clone()];
    if let Ok(home) = linux_home() {
        let legacy = Path::new(&home)
            .join(".config")
            .join("autostart")
            .join("clipanchor.desktop");
        if legacy != primary {
            candidates.push(legacy);
        }
    }
    Ok(candidates)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_executable(root: &Path) -> std::path::PathBuf {
    std::env::current_exe()
        .or_else(|_| {
            let candidate = root.join("clipanchor");
            if candidate.is_file() {
                Ok(candidate)
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "clipanchor executable is unavailable",
                ))
            }
        })
        .map(|path| path.canonicalize().unwrap_or(path))
        .unwrap_or_else(|_| root.join("clipanchor"))
}

// 按 XDG 双层转义规范处理 Exec 引号、将 Homebrew Cellar 路径折叠为稳定 opt 链接，并生成完整 .desktop 文件内容。
// Applies two-layer XDG Exec quoting, maps Homebrew Cellar paths to the stable opt symlink, and builds the complete .desktop entry content.
#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_exec_quote(path: &Path) -> String {
    format!(
        "\"{}\"",
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('\"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
            .replace('%', "%%")
            .replace('\\', "\\\\")
            .replace('\t', "\\t")
    )
}

#[cfg(any(test, target_os = "linux"))]
fn stable_linux_launcher(executable: &Path) -> std::path::PathBuf {
    for ancestor in executable.ancestors() {
        if ancestor.file_name().and_then(|name| name.to_str()) != Some("Cellar") { continue; }
        let relative = executable.strip_prefix(ancestor).unwrap_or(executable);
        if relative.components().next().map(|part| part.as_os_str().to_str()) == Some(Some("clipanchor")) {
            if let Some(prefix) = ancestor.parent() {
                // opt 链接跨 Homebrew 升级保持稳定；不可再 canonicalize 到带版本的 Cellar 路径。
                // The opt link survives Homebrew upgrades; do not canonicalize it back to a versioned Cellar path.
                return prefix.join("opt/clipanchor/bin/clipanchor");
            }
        }
    }
    executable.to_path_buf()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_autostart_exec(root: &Path, data: &Path) -> String {
    let executable = stable_linux_launcher(&linux_executable(root));
    // 显式保存活动数据目录，登录环境无需继承手动启动 wrapper 的临时环境变量。
    // Persist the active data directory explicitly so login does not depend on temporary environment exported by a manual-launch wrapper.
    let assignment = format!("CLIPANCHOR_DATA_DIR={}", data.to_string_lossy());
    format!("/usr/bin/env {} {} --clipanchor-startup", desktop_exec_quote(Path::new(&assignment)), desktop_exec_quote(&executable))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_autostart_content(exec_line: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=ClipAnchor\nComment=Start ClipAnchor quietly in Lite mode\nExec={}\nTerminal=false\nHidden=false\nNoDisplay=false\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\n",
        exec_line
    )
}

// 校验最终 Exec 无换行/NUL 后原子写入 XDG autostart 文件（0644），并解析启用状态与规范化命令比对结果。
// Validates the final Exec against newlines/NUL before atomically writing the XDG autostart file (0644) and parses enabled state and canonical Exec match.
#[cfg(all(unix, not(target_os = "macos")))]
fn apply_linux(enabled: bool, root: &Path, data: &Path) -> Result<(), String> {
    let candidates = linux_autostart_candidates()?;
    if !enabled {
        for desktop in candidates {
            match std::fs::remove_file(&desktop) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "cannot remove Linux autostart entry {}: {}",
                        desktop.display(),
                        error
                    ))
                }
            }
        }
        return Ok(());
    }

    let desktop = linux_autostart_path()?;
    write_linux_autostart_file(&desktop, root, data)?;
    for legacy in candidates {
        if legacy != desktop {
            let _ = std::fs::remove_file(legacy);
        }
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn write_linux_autostart_file(desktop: &Path, root: &Path, data: &Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let exec_line = linux_autostart_exec(root, data);
    if exec_line.contains(['\n', '\r', '\0'])
        || [root, data].iter().any(|path| path.to_string_lossy().contains(['\n', '\r', '\0']))
    {
        return Err("Autostart paths must not contain line breaks or NUL".into());
    }
    let directory = desktop
        .parent()
        .ok_or_else(|| "Linux autostart directory is unavailable".to_string())?;
    std::fs::create_dir_all(directory).map_err(|error| {
        format!(
            "cannot create Linux autostart directory {}: {}",
            directory.display(),
            error
        )
    })?;

    let temporary = directory.join(format!(".clipanchor.desktop.{}.tmp", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .map_err(|error| format!("cannot create Linux autostart entry {}: {}", temporary.display(), error))?;
    file.write_all(linux_autostart_content(&exec_line).as_bytes())
        .and_then(|_| file.set_permissions(std::fs::Permissions::from_mode(0o644)))
        .map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            format!("cannot write Linux autostart entry {}: {}", temporary.display(), error)
        })?;
    drop(file);
    // 临时文件完成后再原子替换，可避免桌面环境恰好扫描到半写入的 desktop 文件并把它判定为无效启动项。
    // Replacing the entry atomically after the temporary file is complete prevents the desktop environment from scanning a partially written desktop file and marking it invalid.
    std::fs::rename(&temporary, desktop).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!(
            "cannot install Linux autostart entry {}: {}",
            desktop.display(),
            error
        )
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_linux_autostart_state(
    desktop: &Path,
    root: &Path,
    data: &Path,
) -> Result<LinuxAutostartState, String> {
    let content = std::fs::read_to_string(desktop).map_err(|error| {
        format!(
            "cannot read Linux autostart entry {}: {}",
            desktop.display(),
            error
        )
    })?;
    let hidden = desktop_boolean(&content, "Hidden").unwrap_or(false);
    let gnome_enabled =
        desktop_boolean(&content, "X-GNOME-Autostart-enabled").unwrap_or(true);
    let exec = desktop_value(&content, "Exec").unwrap_or_default();
    // 比较完整规范命令，既检测旧 Cellar 路径，也检测遗漏或错误的数据目录。
    // Compare the full canonical command to detect both stale Cellar paths and missing or incorrect data directories.
    let command_matches_current_executable = exec == linux_autostart_exec(root, data);

    Ok(LinuxAutostartState {
        enabled: !hidden && gnome_enabled,
        command_matches_current_executable,
    })
}

// 仅在 [Desktop Entry] 节内解析 .desktop 键值与布尔值。
// Parses .desktop key/value and boolean fields scoped strictly to the [Desktop Entry] section.
#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    content.lines().map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| Some(line.strip_prefix(key)?.strip_prefix('=')?.trim()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_boolean(content: &str, key: &str) -> Option<bool> {
    match desktop_value(content, key)?.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

// macOS 登录项辅助包图标来源、复制与 Info.plist 声明的单元测试。
// Unit tests for macOS login helper icon discovery, copying, and Info.plist declaration.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{
        create_macos_login_helper_app, macos_login_helper_icon_source, MacosLaunchTarget,
    };
    use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

    fn temp_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("clipanchor-login-icon-{label}-{nanos}"));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_app_bundle(root: &std::path::Path, with_icon: bool) -> PathBuf {
        let bundle = root.join("ClipAnchor.app");
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(bundle.join("Contents/Resources")).unwrap();
        fs::write(bundle.join("Contents/Info.plist"), b"plist").unwrap();
        fs::write(bundle.join("Contents/MacOS/clipanchor"), b"bin").unwrap();
        if with_icon {
            fs::write(bundle.join("Contents/Resources/icon.icns"), b"icns").unwrap();
        }
        bundle
    }

    #[test]
    fn login_helper_icon_comes_from_the_real_app_bundle() {
        let root = temp_root("source");
        let bundle = write_app_bundle(&root, true);
        let icon = bundle.join("Contents/Resources/icon.icns");

        let from_bundle = macos_login_helper_icon_source(&MacosLaunchTarget::AppBundle(bundle.clone()));
        assert_eq!(from_bundle.as_deref(), Some(icon.as_path()));

        let from_executable = macos_login_helper_icon_source(&MacosLaunchTarget::Executable(
            bundle.join("Contents/MacOS/clipanchor"),
        ));
        assert_eq!(from_executable.as_deref(), Some(icon.as_path()));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn login_helper_copies_icon_and_declares_it() {
        let root = temp_root("copy");
        let bundle = write_app_bundle(&root, true);
        let home = root.join("home");
        let helper = create_macos_login_helper_app(
            home.to_str().unwrap(),
            &MacosLaunchTarget::AppBundle(bundle),
        )
        .unwrap();

        assert_eq!(
            fs::read(helper.join("Contents/Resources/icon.icns")).unwrap(),
            b"icns"
        );
        let plist = fs::read_to_string(helper.join("Contents/Info.plist")).unwrap();
        assert!(plist.contains("<key>CFBundleIconFile</key>"));
        assert!(plist.contains("<string>icon.icns</string>"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn login_helper_without_a_real_icon_is_still_created() {
        let root = temp_root("missing");
        let bundle = write_app_bundle(&root, false);
        assert!(macos_login_helper_icon_source(&MacosLaunchTarget::AppBundle(bundle.clone())).is_none());

        let home = root.join("home");
        let helper = create_macos_login_helper_app(
            home.to_str().unwrap(),
            &MacosLaunchTarget::AppBundle(bundle),
        )
        .unwrap();
        let plist = fs::read_to_string(helper.join("Contents/Info.plist")).unwrap();
        assert!(!plist.contains("CFBundleIconFile"));
        assert!(helper.join("Contents/MacOS/clipanchor-login-item").is_file());
        let _ = fs::remove_dir_all(root);
    }
}


// 校验 Homebrew Cellar 到 opt 稳定路径映射以及 Linux 登录命令保留 CLIPANCHOR_DATA_DIR。
// Verifies Homebrew Cellar-to-opt mapping and that Linux login commands persist CLIPANCHOR_DATA_DIR.
#[cfg(test)]
mod launcher_tests {
    use super::*;

    #[test]
    fn homebrew_launcher_uses_stable_opt_path() {
        assert_eq!(
            stable_linux_launcher(Path::new("/home/linuxbrew/.linuxbrew/Cellar/clipanchor/old/libexec/clipanchor")),
            std::path::PathBuf::from("/home/linuxbrew/.linuxbrew/opt/clipanchor/bin/clipanchor")
        );
        assert_eq!(stable_linux_launcher(Path::new("/usr/bin/clipanchor")), std::path::PathBuf::from("/usr/bin/clipanchor"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn login_command_persists_active_data_directory() {
        let command = linux_autostart_exec(Path::new("/usr/bin"), Path::new("/home/user/My Data"));
        assert!(command.contains("CLIPANCHOR_DATA_DIR=/home/user/My Data"));
        assert!(command.starts_with("/usr/bin/env "));
        assert!(command.ends_with("--clipanchor-startup"));
    }
}
