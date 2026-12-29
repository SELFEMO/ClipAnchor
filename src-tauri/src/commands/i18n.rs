use crate::{app_log, models::{AppState, LanguageMessageStatus, LanguagePackPayload}};
use chrono::Utc;
use std::{collections::HashMap, fs, io::{self, Read}, sync::OnceLock, time::Duration};
use tauri::{AppHandle, Emitter, State};

fn canonical_language_part(part: &str, index: usize) -> String {
    let cleaned: String = part.chars().filter(|ch| ch.is_ascii_alphanumeric()).collect();
    if cleaned.is_empty() {
        return String::new();
    }
    if index == 0 {
        return cleaned.to_ascii_lowercase();
    }
    if cleaned.len() == 4 && cleaned.chars().all(|ch| ch.is_ascii_alphabetic()) {
        let mut chars = cleaned.chars();
        let first = chars.next().map(|ch| ch.to_ascii_uppercase()).unwrap_or_default();
        let rest: String = chars.map(|ch| ch.to_ascii_lowercase()).collect();
        return format!("{}{}", first, rest);
    }
    if (cleaned.len() == 2 && cleaned.chars().all(|ch| ch.is_ascii_alphabetic()))
        || (cleaned.len() == 3 && cleaned.chars().all(|ch| ch.is_ascii_digit()))
    {
        return cleaned.to_ascii_uppercase();
    }
    cleaned.to_ascii_lowercase()
}

fn normalize_language_code(value: &str) -> String {
    // 后端保存语言包时也保持 BCP-47 标准大小写，是为了让 zh-Hant/zh-TW 不再被当作内置简体中文处理。
    // The backend also preserves BCP-47 casing when saving packs so zh-Hant/zh-TW are not collapsed into the built-in Simplified Chinese locale.
    value
        .trim()
        .replace('_', "-")
        .split('-')
        .enumerate()
        .map(|(index, part)| canonical_language_part(part, index))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn is_core_language_code(code: &str) -> bool {
    code == "en"
        || code.starts_with("en-")
        || code == "zh"
        || code == "zh-CN"
        || code == "zh-Hans"
        || code.starts_with("zh-Hans-")
}

fn language_pack_dir(state: &AppState) -> std::path::PathBuf {
    state.paths.locales.clone()
}

fn language_pack_reference_messages(value: serde_json::Value) -> HashMap<String, String> {
    match value {
        serde_json::Value::Object(messages) => messages
            .into_iter()
            .filter_map(|(key, value)| {
                let key = key.trim().to_string();
                if key.is_empty() {
                    return None;
                }
                Some((key, value.as_str().unwrap_or_default().to_string()))
            })
            .collect(),
        // 混用版本的前端可能仍只发送键名数组；此类包仍可被发现，但变更检测依赖当前英文基准词典。
        // Mixed-version frontends may still send only a key array. Those packs remain discoverable, but source-change detection needs the current English dictionary.
        serde_json::Value::Array(values) => values
            .into_iter()
            .filter_map(|value| value.as_str().map(str::trim).filter(|key| !key.is_empty()).map(|key| (key.to_string(), String::new())))
            .collect(),
        _ => HashMap::new(),
    }
}

fn language_text_hash(value: &str) -> String {
    // 此处刻意使用 FNV-1a 作为轻量变更指纹以兼容旧语言包元数据，不作安全哈希用途。
    // FNV-1a is intentionally used as a lightweight change fingerprint. It matches the existing legacy language-pack metadata and is not intended as a security hash.
    let mut hash: u32 = 0x811c9dc5;
    for byte in value.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x01000193);
    }
    format!("{hash:08x}")
}

fn language_pack_for_disk(pack: &LanguagePackPayload) -> LanguagePackPayload {
    let mut disk = pack.clone();
    // 以下字段仅反映本次扫描的运行时比对结果，每次加载时重算，落盘前须清空。
    // These fields describe the current runtime comparison and are recalculated on scan.
    disk.file_name.clear();
    disk.file_hash.clear();
    disk.integrity.clear();
    disk.missing_keys.clear();
    disk.outdated_keys.clear();
    disk.removed_keys.clear();
    disk.modified_keys.clear();
    disk.integrity_error.clear();
    disk
}

#[tauri::command]
pub fn list_language_packs(required_keys: serde_json::Value, state: State<'_, AppState>) -> Result<Vec<LanguagePackPayload>, String> {
    scan_language_packs(required_keys, &state)
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn quick_entry_language_pack(state: &AppState, locale: &str) -> Option<(String, HashMap<String, String>)> {
    let keys = [
        "quickEntryTitle", "quickEntryRecent", "quickEntryBlank", "quickEntryLines", "quickEntryKeys",
        "quickEntryEmpty", "quickEntryPermissionRequired", "quickEntryNoTarget", "quickEntryTargetLost",
        "quickEntryWriteFailed", "quickEntryCopied",
    ];
    window_language_pack(state, locale, |key| keys.contains(&key))
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn window_language_pack(
    state: &AppState,
    locale: &str,
    include: impl Fn(&str) -> bool,
) -> Option<(String, HashMap<String, String>)> {
    let code = normalize_language_code(locale);
    if code.is_empty() || code == "auto" || is_core_language_code(&code) { return None; }
    let packs = scan_language_packs(serde_json::Value::Null, state).ok()?;
    let base = code.split('-').next()?;
    let pack = packs.iter().find(|pack| pack.code == code && pack.integrity != "corrupt")
        .or_else(|| packs.iter().find(|pack| pack.code == base && pack.integrity != "corrupt"))?;
    let messages = pack.messages.iter()
        .filter(|(key, _)| include(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Some((pack.code.clone(), messages))
}

fn read_language_file(path: &std::path::Path) -> io::Result<String> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    let mut text = String::new();
    fs::File::open(path)?.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Language file exceeds 2 MiB"));
    }
    Ok(text)
}

fn scan_language_packs(required_keys: serde_json::Value, state: &AppState) -> Result<Vec<LanguagePackPayload>, String> {
    let reference_messages = language_pack_reference_messages(required_keys);
    let mut required_keys = reference_messages.keys().cloned().collect::<Vec<_>>();
    required_keys.sort();
    let directory = language_pack_dir(state);
    let files = match fs::read_dir(&directory) {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    app_log::info(&state.paths, "i18n", format!("checking language pack directory {}", directory.to_string_lossy()));

    let mut entries = Vec::new();
    for entry in files {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(error) => {
                // Linux 目录可能含有暂时失效的挂载或符号链接；跳过单个坏条目可避免整个扩展语言列表因此消失。
                // A Linux directory may contain a transient mount or broken link; skipping one bad entry prevents the entire extension-language list from disappearing.
                app_log::warn(&state.paths, "i18n", format!("language directory entry skipped: {}", error));
            }
        }
    }
    entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase());

    let mut packs = Vec::new();
    let mut seen_codes = HashMap::new();
    for entry in entries {
        let path = entry.path();
        if !entry.file_type().map(|kind| kind.is_file()).unwrap_or(false) { continue; }
        let is_json = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.eq_ignore_ascii_case("json"))
            .unwrap_or(false);
        if !is_json {
            continue;
        }

        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_string();
        let file_code = normalize_language_code(
            path.file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or_default(),
        );
        let diagnostic_code = if file_code.is_empty() { "unknown" } else { file_code.as_str() };

        let text = match read_language_file(&path) {
            Ok(value) => value,
            Err(error) => {
                packs.push(damaged_language_pack(diagnostic_code, &file_name, error.to_string()));
                continue;
            }
        };

        // 部分 Linux 编辑器会保存 UTF-8 BOM；解析前移除它可避免内容有效但扩展语言选项被误判为损坏。
        // Some Linux editors save a UTF-8 BOM; removing it before parsing prevents valid language files from being marked corrupt and hidden from selection.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let mut pack = match serde_json::from_str::<LanguagePackPayload>(text) {
            Ok(value) => value,
            Err(error) => {
                packs.push(damaged_language_pack(diagnostic_code, &file_name, error.to_string()));
                continue;
            }
        };
        let declared_code = normalize_language_code(&pack.code);
        // Linux 文件名可能包含非 UTF-8 字节或仅作为用户备注；有效 JSON 内声明的语言代码应优先决定选项，而不是强制依赖文件名。
        // Linux filenames may contain non-UTF-8 bytes or serve only as user notes; a valid JSON-declared language code should define the option instead of requiring the filename.
        pack.code = if declared_code.is_empty() { file_code.clone() } else { declared_code };
        if pack.code.is_empty() || pack.code == "auto" || is_core_language_code(&pack.code) {
            continue;
        }
        claim_language_code(&mut seen_codes, &pack.code, &file_name)?;
        pack.file_hash = crate::update_trust::hex_sha256(text.as_bytes());
        if pack.label.trim().is_empty() {
            pack.label = pack.code.to_uppercase();
        }
        if pack.native_name.trim().is_empty() {
            pack.native_name = pack.label.clone();
        }
        if pack.format.trim().is_empty() {
            pack.format = "clipanchor-language-pack".into();
        }
        if pack.source_locale.trim().is_empty() {
            pack.source_locale = "en".into();
        }
        pack.file_name = file_name;
        pack.integrity_error.clear();
        pack.missing_keys.clear();
        pack.outdated_keys.clear();
        pack.removed_keys.clear();
        pack.modified_keys.clear();

        for key in &required_keys {
            let Some(translation) = pack.messages.get(key) else {
                pack.missing_keys.push(key.clone());
                continue;
            };

            let current_translation_hash = language_text_hash(translation);
            let current_source = reference_messages.get(key).cloned().unwrap_or_default();
            let current_source_hash = if current_source.is_empty() { String::new() } else { language_text_hash(&current_source) };
            let status = pack.message_status.entry(key.clone()).or_insert_with(|| LanguageMessageStatus {
                source_hash: current_source_hash.clone(),
                translation_hash: current_translation_hash.clone(),
                modified: false,
            });

            if status.translation_hash.is_empty() {
                status.translation_hash = current_translation_hash.clone();
            } else if status.translation_hash != current_translation_hash {
                // 翻译在生成器之外被修改时更新基线并标记为人工编辑，增量更新不得自动覆盖。
                // A translation changed outside the generator. Record the new baseline and protect the human edit from automatic overwrite during incremental updates.
                status.translation_hash = current_translation_hash.clone();
                if !status.modified {
                    status.modified = true;
                }
            }

            if !current_source_hash.is_empty() {
                if status.source_hash.is_empty() {
                    // 缺失元数据的旧语言包就地补齐源基准哈希，无需额外消耗翻译 API。
                    // Metadata-free legacy packs are migrated without spending API calls.
                    status.source_hash = current_source_hash.clone();
                } else if status.source_hash != current_source_hash {
                    pack.outdated_keys.push(key.clone());
                }
            }

            if status.modified {
                pack.modified_keys.push(key.clone());
            }
        }

        if !required_keys.is_empty() {
            pack.removed_keys = pack
                .messages
                .keys()
                .filter(|key| !reference_messages.contains_key(*key))
                .cloned()
                .collect();
            pack.removed_keys.sort();
        }
        pack.missing_keys.sort();
        pack.outdated_keys.sort();
        pack.modified_keys.sort();

        if pack.messages.is_empty() {
            pack.integrity = "corrupt".into();
            pack.integrity_error = "language pack does not contain any usable messages".into();
        } else if !pack.missing_keys.is_empty() || !pack.outdated_keys.is_empty() || !pack.removed_keys.is_empty() {
            pack.integrity = "update_available".into();
        } else {
            pack.integrity = "complete".into();
        }

        // 扫描只计算状态；元数据随显式保存落盘，避免弹窗读取语言时修改用户文件。
        // Scanning only computes status; metadata is persisted by explicit saves so popup reads cannot rewrite user files.
        packs.push(pack);
    }

    packs.sort_by(|left, right| left.label.to_lowercase().cmp(&right.label.to_lowercase()));
    let warning_count = packs.iter().filter(|pack| pack.integrity != "complete").count();
    app_log::info(
        &state.paths,
        "i18n",
        format!("checked language packs: {} pack(s), {} warning(s)", packs.len(), warning_count),
    );
    Ok(packs)
}

fn damaged_language_pack(code: &str, file_name: &str, error: String) -> LanguagePackPayload {
    LanguagePackPayload {
        code: code.to_string(),
        label: code.to_uppercase(),
        native_name: code.to_uppercase(),
        source: "local-file".into(),
        file_name: file_name.to_string(),
        integrity: "corrupt".into(),
        integrity_error: error.chars().take(180).collect(),
        ..LanguagePackPayload::default()
    }
}

fn claim_language_code(seen: &mut HashMap<String, String>, code: &str, file_name: &str) -> Result<(), String> {
    // 冲突必须交给界面处理，静默选择一个文件会让保存、删除和显示使用不同身份。
    // Surface conflicts to the UI because silently choosing one file lets saving, deletion, and display use different identities.
    if let Some(previous) = seen.insert(code.to_string(), file_name.to_string()) {
        return Err(format!("Duplicate language code {} in {} and {}. Rename the code or remove one file.", code, previous, file_name));
    }
    Ok(())
}

fn assert_language_file_unchanged(path: &std::path::Path, expected: &str) -> Result<(), String> {
    // 生成任务可能持续数分钟；保存前比较扫描快照，避免覆盖这期间尚未重新扫描的人工修改或删除。
    // Generation can take minutes; compare the scanned snapshot before saving so intervening manual edits or deletions cannot be overwritten.
    let text = match read_language_file(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if expected.is_empty() { return Ok(()); }
            return Err("Language file was deleted after scanning; it has not been recreated.".into());
        }
        Err(error) => return Err(error.to_string()),
    };
    let text = text.trim_start_matches('\u{feff}');
    if expected.is_empty() || crate::update_trust::hex_sha256(text.as_bytes()) != expected {
        return Err("Language file changed after scanning. Refresh it before generating again; the current file was preserved.".into());
    }
    Ok(())
}

fn assert_language_code_unused(directory: &std::path::Path, identity: &str, code: &str) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry.file_name() == std::ffi::OsStr::new(identity) || !entry.file_type().map_err(|error| error.to_string())?.is_file() { continue; }
        let path = entry.path();
        if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("json")) { continue; }
        if let Ok(text) = read_language_file(&path) {
            if let Ok(existing) = serde_json::from_str::<LanguagePackPayload>(text.trim_start_matches('\u{feff}')) {
                let declared = normalize_language_code(&existing.code);
                let declared = if declared.is_empty() { normalize_language_code(path.file_stem().and_then(|value| value.to_str()).unwrap_or("")) } else { declared };
                if declared == code { return Err(format!("Language code {} already belongs to {}. Refresh before saving.", code, entry.file_name().to_string_lossy())); }
            }
        }
    }
    Ok(())
}

pub fn start_language_pack_watcher(app: AppHandle, state: AppState) {
    std::thread::spawn(move || {
        let fingerprint = || -> Result<Vec<(std::ffi::OsString, u64, Option<std::time::SystemTime>)>, std::io::Error> {
            let mut entries = Vec::new();
            for entry in fs::read_dir(&state.paths.locales)? {
                let entry = entry?;
                if !entry.file_type()?.is_file() || !entry.path().extension().is_some_and(|value| value.eq_ignore_ascii_case("json")) { continue; }
                let metadata = entry.metadata()?;
                entries.push((entry.file_name(), metadata.len(), metadata.modified().ok()));
            }
            entries.sort();
            Ok(entries)
        };
        let mut previous = fingerprint().ok();
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if let Ok(current) = fingerprint() {
                if previous.as_ref() != Some(&current) {
                    // 外部编辑器不经过保存命令；目录变更通知让所有窗口重新读取相同词典。
                    // External editors bypass save commands; directory-change events make every window reload the same dictionaries.
                    let _ = app.emit("language-packs-changed", ());
                }
                previous = Some(current);
            }
        }
    });
}

#[tauri::command]
pub fn save_language_pack(mut pack: LanguagePackPayload, app: AppHandle, state: State<'_, AppState>) -> Result<LanguagePackPayload, String> {
    pack.code = normalize_language_code(&pack.code);
    if pack.code.is_empty() || pack.code == "auto" || is_core_language_code(&pack.code) {
        return Err("Invalid language code".into());
    }
    if pack.messages.is_empty() {
        return Err("Language pack has no messages".into());
    }
    if pack.label.trim().is_empty() {
        pack.label = pack.code.to_uppercase();
    }
    if pack.native_name.trim().is_empty() {
        pack.native_name = pack.label.clone();
    }
    if pack.generated_at.trim().is_empty() {
        pack.generated_at = Utc::now().to_rfc3339();
    }
    if pack.source.trim().is_empty() {
        pack.source = "generated".into();
    }
    if pack.format.trim().is_empty() {
        pack.format = "clipanchor-language-pack".into();
    }
    if pack.source_locale.trim().is_empty() {
        pack.source_locale = "en".into();
    }
    // 确保每条已保存翻译都具备状态基线；增量更新通常已携带，该兜底兼容手工或直调保存。
    // Ensure every saved translation has a status record. Frontend incremental updates normally provide these values, while this fallback keeps direct/manual callers valid.
    for (key, translation) in &pack.messages {
        let status = pack.message_status.entry(key.clone()).or_default();
        if status.translation_hash.is_empty() {
            status.translation_hash = language_text_hash(translation);
        }
    }
    if pack.file_name.is_empty() { pack.file_name = format!("{}.json", pack.code); }
    pack.integrity = "complete".into();
    pack.missing_keys.clear();
    pack.outdated_keys.clear();
    pack.removed_keys.clear();
    pack.modified_keys.clear();
    pack.integrity_error.clear();
    let directory = language_pack_dir(&state);
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let output = resolve_language_file(&directory, &pack.file_name)?;
    let disk = language_pack_for_disk(&pack);
    let text = serde_json::to_string_pretty(&disk).map_err(|error| error.to_string())?;
    assert_language_code_unused(&directory, &pack.file_name, &pack.code)?;
    assert_language_file_unchanged(&output, &pack.file_hash)?;
    // 生成语言包写入 data/locales，是为了让用户可备份、可编辑，同时避免把机器翻译结果混入内置语言源码。
    // Generated language packs are stored in data/locales so users can back them up or edit them without mixing machine translations into built-in source files.
    crate::atomic_file::write(&output, text.as_bytes())?;
    pack.file_hash = crate::update_trust::hex_sha256(text.as_bytes());
    crate::paths::clear_language_pack_deleted(&state.paths, &pack.file_name, &pack.code)?;
    let _ = app.emit("language-packs-changed", ());
    app_log::info(&state.paths, "i18n", format!("saved generated language pack {} with {} message(s)", pack.code, pack.messages.len()));
    Ok(pack)
}


fn resolve_language_file(directory: &std::path::Path, file_name: &str) -> Result<std::path::PathBuf, String> {
    use std::path::{Component, Path};
    let name = Path::new(file_name);
    let mut components = name.components();
    if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some()
        || !name.extension().and_then(|value| value.to_str()).map(|value| value.eq_ignore_ascii_case("json")).unwrap_or(false)
        || file_name.contains(['/', '\\', ':'])
    { return Err("Invalid language file identity".into()); }
    let target = directory.join(name);
    let metadata = match fs::symlink_metadata(&target) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(target),
        Err(error) => return Err(error.to_string()),
    };
    if !metadata.is_file() { return Err("Language file must be a regular local file".into()); }
    let parent = fs::canonicalize(directory).map_err(|error| error.to_string())?;
    if fs::canonicalize(&target).map_err(|error| error.to_string())?.parent() != Some(parent.as_path()) {
        return Err("Language file is outside the active directory".into());
    }
    Ok(target)
}

#[tauri::command]
pub fn delete_language_pack(code: String, file_name: Option<String>, app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    let normalized = normalize_language_code(&code);
    if normalized.is_empty() || normalized == "auto" || is_core_language_code(&normalized) {
        return Err("Invalid language code".into());
    }
    let identity = file_name.filter(|name| !name.is_empty()).unwrap_or_else(|| format!("{}.json", normalized));
    let target = resolve_language_file(&language_pack_dir(&state), &identity)?;
    // 使用扫描返回的真实文件名，而不是语言代码猜测路径；持久删除标记防止旧安装资源重新复制回来。
    // Use the scanned filename rather than guessing from the locale; durable tombstones prevent legacy resources from restoring deleted packs.
    match fs::remove_file(target) {
        Ok(()) => crate::paths::mark_language_pack_deleted(&state.paths, &identity, &normalized)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.to_string()),
    }
    let _ = app.emit("language-packs-changed", ());
    app_log::info(&state.paths, "i18n", format!("deleted language pack {}", normalized));
    Ok(true)
}


#[tauri::command]
pub fn log_language_pack_event(
    event: String,
    code: String,
    provider: Option<String>,
    success: Option<bool>,
    detail: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let normalized_code = normalize_language_code(&code);
    let safe_event = event.chars().filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.')).take(60).collect::<String>();
    let safe_provider = provider.unwrap_or_default().chars().filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ' ')).take(80).collect::<String>();
    // 错误正文可能回显密钥，只记录成功阶段的数字统计或稳定错误类别。
    // Error bodies may echo credentials; log only numeric success counters or stable failure categories.
    let safe_detail = if success == Some(false) { "operation-failed".to_string() } else {
        detail.unwrap_or_default().chars().filter(|ch| ch.is_ascii_digit() || matches!(ch, ' ' | '%' | '(' | ')' | ',' | '-')).take(100).collect::<String>()
    };
    let outcome = success.map(|value| if value { "ok" } else { "failed" }).unwrap_or("noted");
    let message = format!(
        "language event={} code={} provider={} outcome={} detail={}",
        if safe_event.is_empty() { "unknown" } else { safe_event.as_str() },
        if normalized_code.is_empty() { "none" } else { normalized_code.as_str() },
        if safe_provider.is_empty() { "none" } else { safe_provider.as_str() },
        outcome,
        if safe_detail.is_empty() { "none" } else { safe_detail.as_str() }
    );
    // 语言包生成涉及第三方翻译接口，只记录语言代号和阶段结果，避免把具体界面文案或用户数据写入日志。
    // Language pack generation touches third-party translation APIs, so only locale codes and stage outcomes are logged instead of UI strings or user data.
    if success == Some(false) {
        app_log::warn(&state.paths, "i18n", message);
    } else {
        app_log::info(&state.paths, "i18n", message);
    }
    Ok(())
}


#[tauri::command]
pub async fn translate_ui_text(
    provider: String,
    target_code: String,
    text: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let app_state = state.inner().clone();
    // 阻塞 HTTP 放到 worker 线程，避免同步命令占住主线程，设置页滚动和其它 IPC 在生成语言包时仍能响应。
    // Blocking HTTP runs on a worker thread so a sync command cannot occupy the main thread, keeping settings scroll and other IPC responsive while a language pack is generated.
    tauri::async_runtime::spawn_blocking(move || {
        translate_ui_text_blocking(provider, target_code, text, &app_state)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn translate_ui_text_blocking(
    provider: String,
    target_code: String,
    text: String,
    state: &AppState,
) -> Result<String, String> {
    let normalized_provider = provider.trim().to_ascii_lowercase();
    let normalized_target = normalize_language_code(&target_code);
    if text.trim().is_empty() {
        return Ok(text);
    }
    if normalized_target.is_empty() {
        return Err("Invalid target language".into());
    }
    if !matches!(normalized_provider.as_str(), "uapis" | "mymemory") { return Err("Unsupported translation provider".into()); }
    // 只在后端读取所选服务商的凭据，避免前端复制密钥或误投递给另一服务商。
    // Resolve the selected provider's credential in the backend so the frontend cannot copy it or send it to another provider.
    let api_key = state.settings.lock().map_err(|_| "Settings are unavailable".to_string())?
        .translation_api_keys.get(&normalized_provider).cloned().unwrap_or_default();
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(24))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("ClipAnchor-i18n/desktop")
            .build()
            .map_err(|_| "TRANSLATION_NETWORK_ERROR".to_string())
    }).as_ref().map_err(Clone::clone)?;
    match normalized_provider.as_str() {
        "uapis" => translate_with_uapis(client, &normalized_target, &text, &api_key, state),
        _ => translate_with_mymemory(client, &normalized_target, &text, &api_key, state),
    }
}

fn translation_response(request: reqwest::blocking::RequestBuilder) -> Result<serde_json::Value, String> {
    const LIMIT: u64 = 1024 * 1024;
    let response = request.send().map_err(|_| "TRANSLATION_NETWORK_ERROR")?;
    let status = response.status();
    if status.as_u16() == 429 { return Err("TRANSLATION_RATE_LIMITED".into()); }
    if !status.is_success() { return Err(format!("TRANSLATION_HTTP_ERROR:{}", status.as_u16())); }
    let mut payload = Vec::new();
    response.take(LIMIT + 1).read_to_end(&mut payload).map_err(|_| "TRANSLATION_RESPONSE_ERROR")?;
    if payload.len() as u64 > LIMIT { return Err("TRANSLATION_RESPONSE_ERROR".into()); }
    serde_json::from_slice(&payload).map_err(|_| "TRANSLATION_INVALID_RESPONSE".into())
}

fn translate_with_mymemory(client: &reqwest::blocking::Client, target_code: &str, text: &str, api_key: &str, state: &AppState) -> Result<String, String> {
    let langpair = format!("en|{}", target_code);
    // 这里不用 RequestBuilder::query，是因为当前 reqwest 版本的 blocking builder 没有暴露该方法；提前构造 URL 可以保持相同请求语义并避免编译失败。
    // RequestBuilder::query is intentionally avoided because the current reqwest blocking builder does not expose it; pre-building the URL keeps the same request semantics and prevents compilation failure.
    let api_key = api_key.trim();
    let mut params = vec![("q", text), ("langpair", langpair.as_str())];
    if !api_key.is_empty() {
        // MyMemory 没有稳定的 header 认证；email 走 de，其它凭据走 key，且绝不把带密钥的完整 URL 写入日志。
        // MyMemory has no stable header auth; emails use de and other credentials use key, and the key-bearing URL is never written to logs.
        if api_key.contains('@') {
            params.push(("de", api_key));
        } else {
            params.push(("key", api_key));
        }
    }
    let url = reqwest::Url::parse_with_params(
        "https://api.mymemory.translated.net/get",
        &params,
    )
    .map_err(|_| "TRANSLATION_NETWORK_ERROR")?;
    let mut request = client.get(url);
    if !api_key.is_empty() && !api_key.contains('@') {
        request = request.header("X-Mymemory-Key", api_key);
    }
    let value = translation_response(request)?;
    extract_json_text(&value, &[&["responseData", "translatedText"], &["translatedText"], &["matches", "0", "translation"]])
        .filter(|translated| !translated.trim().is_empty())
        .ok_or_else(|| {
            app_log::warn(&state.paths, "i18n", "MyMemory response did not contain translated text");
            "TRANSLATION_MISSING_TEXT".to_string()
        })
}

fn translate_with_uapis(client: &reqwest::blocking::Client, target_code: &str, text: &str, api_key: &str, state: &AppState) -> Result<String, String> {
    let api_key = api_key.trim();
    // UAPI 把目标语言定义为 URL 查询参数，正文只接收 text；严格按该契约发送，避免服务端计数成功但实际没有返回翻译结果。
    // UAPI defines the target locale as a URL query parameter and accepts only text in the JSON body; following that contract prevents counted requests that return no usable translation.
    let url = reqwest::Url::parse_with_params(
        "https://uapis.cn/api/v1/translate/text",
        &[("to_lang", target_code)],
    )
    .map_err(|_| "TRANSLATION_NETWORK_ERROR")?;
    let mut request = client
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&serde_json::json!({ "text": text }));
    if !api_key.is_empty() {
        // UAPI 的标准鉴权使用 Bearer 令牌；只发送官方头部，是为了避免密钥被重复投递到未定义的自定义头。
        // UAPI uses standard Bearer authentication; sending only the documented header avoids duplicating a secret into an undefined custom header.
        request = request.header(reqwest::header::AUTHORIZATION, format!("Bearer {}", api_key));
    }
    let value = translation_response(request)?;
    extract_json_text(&value, &[
        &["data", "translated_text"],
        &["data", "translatedText"],
        &["data", "translation"],
        &["data", "translate"],
        &["data", "result"],
        &["data", "text"],
        &["result", "translated_text"],
        &["result", "translatedText"],
        &["result", "translation"],
        &["result", "text"],
        &["result"],
        &["translated_text"],
        &["translatedText"],
        &["translation"],
        &["translate"],
    ])
    .or_else(|| find_translation_string(&value))
    .filter(|translated| !translated.trim().is_empty())
    .ok_or_else(|| {
        app_log::warn(&state.paths, "i18n", "UAPI response did not contain translated text");
        "TRANSLATION_MISSING_TEXT".to_string()
    })
}


fn extract_json_text(value: &serde_json::Value, paths: &[&[&str]]) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_string());
    }
    for path in paths {
        let mut current = Some(value);
        for segment in *path {
            current = current.and_then(|node| {
                if let Ok(index) = segment.parse::<usize>() {
                    node.get(index)
                } else {
                    node.get(*segment)
                }
            });
            if current.is_none() {
                break;
            }
        }
        if let Some(text) = current.and_then(serde_json::Value::as_str) {
            return Some(text.to_string());
        }
    }
    None
}

fn find_translation_string(value: &serde_json::Value) -> Option<String> {
    const TRANSLATION_KEYS: &[&str] = &[
        "translated_text",
        "translatedText",
        "translation",
        "translate",
    ];
    match value {
        serde_json::Value::Object(object) => {
            for key in TRANSLATION_KEYS {
                if let Some(text) = object.get(*key).and_then(serde_json::Value::as_str) {
                    return Some(text.to_string());
                }
            }
            for key in ["data", "result"] {
                if let Some(found) = object.get(key).and_then(find_translation_string) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Array(values) => values.iter().find_map(find_translation_string),
        _ => None,
    }
}


#[tauri::command]
pub fn read_clipboard_text_for_input(state: State<'_, AppState>) -> Result<String, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    let text = clipboard.get_text().map_err(|error| error.to_string())?;
    if text.len() > super::MAX_CREDENTIAL_BYTES { return Err("credentialTooLong".into()); }
    // API Key 读取只记录字符数量，不记录内容，既能诊断 macOS 粘贴问题，也不会把密钥写入日志。
    // API-key reads log only character count, never content, so macOS paste issues remain diagnosable without leaking credentials.
    app_log::info(&state.paths, "i18n", format!("clipboard text read for settings input: {} character(s)", text.chars().count()));
    Ok(text)
}

#[tauri::command]
pub fn open_language_pack_folder(state: State<'_, AppState>) -> Result<(), String> {
    fs::create_dir_all(&state.paths.locales).map_err(|error| error.to_string())?;
    app_log::info(&state.paths, "i18n", "open language pack folder requested from UI");
    super::open_path_with_system(&state.paths.locales)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_pack_cannot_overwrite_an_unscanned_edit_or_deleted_file() {
        let store = crate::resource_store::TestStore::new();
        let file = store.state.paths.data.join("language.json");
        fs::write(&file, b"original").unwrap();
        let expected = crate::update_trust::hex_sha256(b"original");
        assert!(assert_language_file_unchanged(&file, &expected).is_ok());
        fs::write(&file, b"modified").unwrap();
        assert!(assert_language_file_unchanged(&file, &expected).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"modified");
        assert!(assert_language_file_unchanged(&file, "").is_err());
        fs::remove_file(&file).unwrap();
        assert!(assert_language_file_unchanged(&file, &expected).is_err());
        assert!(assert_language_file_unchanged(&file, "").is_ok());
        let mut identities = HashMap::new();
        claim_language_code(&mut identities, "fr", "Français.json").unwrap();
        let error = claim_language_code(&mut identities, "fr", "fr-copy.json").unwrap_err();
        assert!(error.contains("Français.json") && error.contains("fr-copy.json"));
        fs::write(&file, br#"{"code":"fr","messages":{"hello":"Bonjour"}}"#).unwrap();
        assert!(assert_language_code_unused(&store.state.paths.data, "new-fr.json", "fr").is_err());
        assert!(assert_language_code_unused(&store.state.paths.data, "language.json", "fr").is_ok());
    }

    #[test]
    fn actual_unicode_filename_is_preserved_and_traversal_is_rejected() {
        let root = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join(format!("clipanchor-language-identity-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let actual = root.join("Français-personnel.json");
        fs::write(&actual, br#"{"code":"fr","messages":{"hello":"Bonjour"}}"#).unwrap();
        assert_eq!(resolve_language_file(&root, "Français-personnel.json").unwrap(), actual);
        for invalid in ["../settings.json", "sub/pack.json", "sub\\pack.json", "C:pack.json", "pack.txt"] {
            assert!(resolve_language_file(&root, invalid).is_err(), "{}", invalid);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_language_symlink_cannot_edit_an_outside_file() {
        let root = std::env::var_os("CLIPANCHOR_TEST_TMP_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join(format!("clipanchor-language-link-{}", uuid::Uuid::new_v4()));
        let active = root.join("locales");
        fs::create_dir_all(&active).unwrap();
        fs::write(root.join("outside.json"), b"{}").unwrap();
        std::os::unix::fs::symlink(root.join("outside.json"), active.join("fr.json")).unwrap();
        assert!(resolve_language_file(&active, "fr.json").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
