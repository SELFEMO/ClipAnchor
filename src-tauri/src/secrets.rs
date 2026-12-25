use crate::paths::DataPaths;
use std::{collections::HashMap, fs};

type CredentialResult<T> = Result<T, &'static str>;

const INVALID_DATA: &str = "credentialDataInvalid";
const LEGACY_READ_FAILED: &str = "credentialLegacyReadFailed";
const VERIFY_FAILED: &str = "credentialVerificationFailed";
pub(crate) const CLEANUP_FAILED: &str = "credentialCleanupFailed";
#[cfg(not(target_os = "linux"))]
const STORAGE_UNAVAILABLE: &str = "credentialStorageUnavailable";

fn parse_keys(bytes: &[u8]) -> CredentialResult<HashMap<String, String>> {
    let keys: HashMap<String, String> = serde_json::from_slice(bytes)
        .map_err(|_| INVALID_DATA)?;
    if keys.iter().any(|(provider, value)| !matches!(provider.as_str(), "uapis" | "mymemory") || value.len() > 4096) {
        return Err(INVALID_DATA);
    }
    Ok(keys.into_iter().filter(|(_, value)| !value.trim().is_empty()).collect())
}

fn legacy_settings_files(paths: &DataPaths) -> CredentialResult<Vec<std::path::PathBuf>> {
    if !paths.data.exists() { return Ok(Vec::new()); }
    let mut files = Vec::new();
    for entry in fs::read_dir(&paths.data).map_err(|_| LEGACY_READ_FAILED)? {
        let entry = entry.map_err(|_| LEGACY_READ_FAILED)?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("settings-legacy-credentials-") && name.ends_with(".json") {
            if !entry.file_type().map_err(|_| LEGACY_READ_FAILED)?.is_file() {
                return Err(LEGACY_READ_FAILED);
            }
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

pub fn load_legacy_translation_keys(paths: &DataPaths) -> CredentialResult<HashMap<String, String>> {
    let mut keys = HashMap::new();
    // 原配置的恢复副本不是新凭据的明文存储；只用于安全服务恢复后的完整迁移。
    // Recovery copies of original settings are not plaintext storage for new credentials; they allow complete migration when secure services recover.
    for path in legacy_settings_files(paths)? {
        let bytes = fs::read(path).map_err(|_| LEGACY_READ_FAILED)?;
        let mut settings: crate::models::AppSettings = serde_json::from_slice(&bytes).map_err(|_| INVALID_DATA)?;
        crate::settings::normalize_translation_settings(&mut settings, false);
        let json = serde_json::to_vec(&settings.translation_api_keys).map_err(|_| INVALID_DATA)?;
        keys.extend(parse_keys(&json)?);
    }
    let path = paths.data.join("translation-keys.json");
    if path.exists() {
        keys.extend(parse_keys(&fs::read(path).map_err(|_| LEGACY_READ_FAILED)?)?);
    }
    Ok(keys)
}

fn read_protected(paths: &DataPaths) -> CredentialResult<Option<Vec<u8>>> {
    #[cfg(target_os = "windows")]
    {
        let path = paths.data.join("translation-keys.dpapi");
        if !path.exists() { return Ok(None); }
        let bytes = fs::read(path).map_err(|_| STORAGE_UNAVAILABLE)?;
        dpapi_unprotect(&bytes).map(Some).map_err(|_| STORAGE_UNAVAILABLE)
    }
    #[cfg(target_os = "linux")]
    { native_store::read(paths) }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { native_store::read(paths).map_err(|_| STORAGE_UNAVAILABLE) }
}

pub fn load_translation_keys(paths: &DataPaths) -> CredentialResult<HashMap<String, String>> {
    let protected = read_protected(paths)?;
    let mut keys = match protected { Some(bytes) => parse_keys(&bytes)?, None => HashMap::new() };
    let legacy = load_legacy_translation_keys(paths)?;
    if !legacy.is_empty() {
        // 安全存储的当前值优先；旧明文只有在完整迁移并读回验证后才删除，避免认证失败造成丢失。
        // Current secure values win; legacy plaintext is deleted only after a verified migration so authentication failures cannot lose credentials.
        for (provider, value) in legacy { keys.entry(provider).or_insert(value); }
        save_translation_keys(paths, &keys)?;
    }
    Ok(keys)
}

pub fn save_translation_keys(paths: &DataPaths, keys: &HashMap<String, String>) -> CredentialResult<()> {
    let filtered: HashMap<String, String> = keys.iter().filter(|(_, value)| !value.trim().is_empty())
        .map(|(key, value)| (key.clone(), value.clone())).collect();
    if filtered.iter().any(|(provider, value)| !matches!(provider.as_str(), "uapis" | "mymemory") || value.len() > 4096) { return Err(INVALID_DATA); }
    let json = serde_json::to_vec(&filtered).map_err(|_| INVALID_DATA)?;
    #[cfg(target_os = "windows")]
    {
        let path = paths.data.join("translation-keys.dpapi");
        let protected = dpapi_protect(&json).map_err(|_| STORAGE_UNAVAILABLE)?;
        crate::atomic_file::write(&path, &protected).map_err(|_| STORAGE_UNAVAILABLE)?;
    }
    #[cfg(target_os = "linux")]
    native_store::write(paths, &json)?;
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    native_store::write(paths, &json).map_err(|_| STORAGE_UNAVAILABLE)?;
    let verified = read_protected(paths).map_err(|_| VERIFY_FAILED)?.ok_or(VERIFY_FAILED)?;
    if parse_keys(&verified).map_err(|_| VERIFY_FAILED)? != filtered { return Err(VERIFY_FAILED); }
    let legacy = paths.data.join("translation-keys.json");
    if legacy.exists() { fs::remove_file(legacy).map_err(|_| CLEANUP_FAILED)?; }
    for original in legacy_settings_files(paths).map_err(|_| CLEANUP_FAILED)? {
        fs::remove_file(original).map_err(|_| CLEANUP_FAILED)?;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn profile_key(paths: &DataPaths) -> String {
    use sha2::{Digest, Sha256};
    // 按数据目录隔离凭据，避免两个便携配置互相覆盖同一用户的密钥。
    // Isolate credentials by data directory so separate portable profiles cannot overwrite each other's keys.
    let canonical = fs::canonicalize(&paths.data).unwrap_or_else(|_| paths.data.clone());
    format!("{:x}", Sha256::digest(canonical.to_string_lossy().as_bytes()))
}

#[cfg(target_os = "linux")]
mod native_store {
    use super::*;
    use gtk::{gio, glib::{self, StaticVariantType, ToVariant, variant::ObjectPath}};
    use std::{io::{Read, Write}, process::{Command, Stdio}, thread, time::{Duration, Instant}};

    const TIMEOUT: Duration = Duration::from_secs(10);
    const TIMED_OUT: &str = "credentialServiceTimeout";
    const UNAVAILABLE: &str = "credentialServiceUnavailable";
    const TOOL_FAILED: &str = "credentialToolFailed";

    fn check_lookup(profile: &str, remaining: Duration, silent: bool) -> CredentialResult<Option<Vec<u8>>> {
        // 取消解锁和没有匹配项都可能静默返回 1，只查询当前配置的锁定状态。
        // A cancelled unlock and an absent key can both produce a silent exit 1. Search only this profile's metadata.
        let attributes = HashMap::from([("application", "ClipAnchor"), ("profile", profile)]);
        let service = std::env::var("SECRET_SERVICE_BUS_NAME").unwrap_or_else(|_| "org.freedesktop.secrets".into());
        let search = async {
            let bus = gio::bus_get_future(gio::BusType::Session).await?;
            let reply_type = <(Vec<ObjectPath>, Vec<ObjectPath>)>::static_variant_type();
            bus.call_future(
                Some(&service), "/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "SearchItems",
                Some(&(attributes,).to_variant()), Some(&reply_type), gio::DBusCallFlags::NO_AUTO_START, -1,
            ).await
        };
        let result = glib::MainContext::new().block_on(glib::future_with_timeout(remaining, search))
            .map_err(|_| TIMED_OUT)?.map_err(|_| UNAVAILABLE)?;
        if result.child_value(0).n_children() > 0 { return Err("credentialReadFailed"); }
        if result.child_value(1).n_children() > 0 { return Err("credentialKeyringLocked"); }
        if !silent { return Err(UNAVAILABLE); }
        Ok(None)
    }

    fn invoke(paths: &DataPaths, operation: &str, input: Option<&[u8]>) -> CredentialResult<Option<Vec<u8>>> {
        let profile = profile_key(paths);
        let mut command = Command::new("secret-tool");
        command.arg(operation);
        if operation == "store" { command.arg("--label=ClipAnchor translation credentials"); }
        command.args(["application", "ClipAnchor", "profile", &profile])
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped()).stderr(Stdio::piped());
        // 密钥从 stdin 传入而不是命令行；超时或服务不可用只返回分类错误，不泄露进程输出。
        // Pass secrets through stdin, never arguments; timeouts and service failures return categorized errors without leaking process output.
        let mut child = command.spawn().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => "credentialToolMissing",
            _ => TOOL_FAILED,
        })?;
        let writer = if let Some(bytes) = input {
            let mut stdin = child.stdin.take().ok_or(TOOL_FAILED)?;
            let owned = bytes.to_vec();
            Some(thread::spawn(move || -> std::io::Result<()> { stdin.write_all(&owned)?; stdin.write_all(&[10]) }))
        } else { None };
        let stdout = child.stdout.take().ok_or(TOOL_FAILED)?;
        let stderr = child.stderr.take().ok_or(TOOL_FAILED)?;
        let reader = thread::spawn(move || { let mut bytes = Vec::new(); stdout.take(65536).read_to_end(&mut bytes).map(|_| bytes) });
        let diagnostics = thread::spawn(move || std::io::copy(&mut stderr.take(4096), &mut std::io::sink()));
        let started = Instant::now();
        loop {
            if child.try_wait().map_err(|_| TOOL_FAILED)?.is_some() { break; }
            if started.elapsed() > TIMEOUT {
                let _ = child.kill(); let _ = child.wait();
                return Err(TIMED_OUT);
            }
            thread::sleep(Duration::from_millis(20));
        }
        let status = child.wait().map_err(|_| TOOL_FAILED)?;
        if let Some(writer) = writer { writer.join().map_err(|_| TOOL_FAILED)?.map_err(|_| TOOL_FAILED)?; }
        let stdout = reader.join().map_err(|_| TOOL_FAILED)?.map_err(|_| TOOL_FAILED)?;
        let stderr_len = diagnostics.join().map_err(|_| TOOL_FAILED)?.map_err(|_| TOOL_FAILED)?;
        if status.success() { return Ok(Some(stdout)); }
        if operation == "lookup" && status.code() == Some(1) && stdout.is_empty() {
            if std::env::var_os("SECRET_BACKEND").is_some_and(|name| !name.is_empty() && name != "service") {
                return if stderr_len == 0 { Ok(None) } else { Err(UNAVAILABLE) };
            }
            return check_lookup(&profile, TIMEOUT.saturating_sub(started.elapsed()), stderr_len == 0);
        }
        Err(UNAVAILABLE)
    }

    pub(super) fn read(paths: &DataPaths) -> CredentialResult<Option<Vec<u8>>> { invoke(paths, "lookup", None) }
    pub(super) fn write(paths: &DataPaths, bytes: &[u8]) -> CredentialResult<()> { invoke(paths, "store", Some(bytes)).map(|_| ()) }
}

#[cfg(target_os = "macos")]
mod native_store {
    use super::*;
    use std::{ffi::c_void, ptr};
    type Ref = *const c_void;
    #[link(name = "Security", kind = "framework")]
    extern "C" {
        static kSecClass: Ref;
        static kSecClassGenericPassword: Ref;
        static kSecAttrService: Ref;
        static kSecAttrAccount: Ref;
        static kSecValueData: Ref;
        static kSecReturnData: Ref;
        fn SecItemCopyMatching(query: Ref, result: *mut Ref) -> i32;
        fn SecItemUpdate(query: Ref, attributes: Ref) -> i32;
        fn SecItemAdd(attributes: Ref, result: *mut Ref) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: Ref;
        fn CFDictionaryCreateMutable(allocator: Ref, capacity: isize, keys: Ref, values: Ref) -> *mut c_void;
        fn CFDictionarySetValue(dictionary: *mut c_void, key: Ref, value: Ref);
        fn CFStringCreateWithBytes(allocator: Ref, bytes: *const u8, length: isize, encoding: u32, external: u8) -> Ref;
        fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
        fn CFDataGetLength(data: Ref) -> isize;
        fn CFDataGetBytePtr(data: Ref) -> *const u8;
        fn CFRelease(value: Ref);
    }
    struct Owned(Ref);
    impl Drop for Owned { fn drop(&mut self) { if !self.0.is_null() { unsafe { CFRelease(self.0); } } } }
    fn dictionary() -> Result<Owned, String> {
        let value = unsafe { CFDictionaryCreateMutable(ptr::null(), 0, ptr::null(), ptr::null()) };
        if value.is_null() { Err("Keychain allocation failed".into()) } else { Ok(Owned(value)) }
    }
    fn string(value: &str) -> Result<Owned, String> {
        let value = unsafe { CFStringCreateWithBytes(ptr::null(), value.as_ptr(), value.len() as isize, 0x08000100, 0) };
        if value.is_null() { Err("Keychain allocation failed".into()) } else { Ok(Owned(value)) }
    }
    fn query(paths: &DataPaths) -> Result<(Owned, Owned, Owned), String> {
        let query = dictionary()?;
        let service = string("ClipAnchor translation credentials")?;
        let account = string(&profile_key(paths))?;
        unsafe {
            CFDictionarySetValue(query.0 as *mut _, kSecClass, kSecClassGenericPassword);
            CFDictionarySetValue(query.0 as *mut _, kSecAttrService, service.0);
            CFDictionarySetValue(query.0 as *mut _, kSecAttrAccount, account.0);
        }
        Ok((query, service, account))
    }
    pub(super) fn read(paths: &DataPaths) -> Result<Option<Vec<u8>>, String> {
        let (query, _service, _account) = query(paths)?;
        let mut result = ptr::null();
        let status = unsafe {
            CFDictionarySetValue(query.0 as *mut _, kSecReturnData, kCFBooleanTrue);
            SecItemCopyMatching(query.0, &mut result)
        };
        let result = Owned(result);
        if status == -25300 { return Ok(None); }
        if status != 0 || result.0.is_null() { return Err("Keychain is locked or unavailable; credentials are session-only".into()); }
        let length = unsafe { CFDataGetLength(result.0) };
        if length == 0 { return Ok(Some(Vec::new())); }
        if length < 0 { return Err("Keychain returned invalid data".into()); }
        Ok(Some(unsafe { std::slice::from_raw_parts(CFDataGetBytePtr(result.0), length as usize) }.to_vec()))
    }
    pub(super) fn write(paths: &DataPaths, bytes: &[u8]) -> Result<(), String> {
        let (query, _service, _account) = query(paths)?;
        let attributes = dictionary()?;
        let data = Owned(unsafe { CFDataCreate(ptr::null(), bytes.as_ptr(), bytes.len() as isize) });
        if data.0.is_null() { return Err("Keychain allocation failed".into()); }
        // 使用系统 Keychain API，密钥不会出现在 shell、子进程参数或明文替代文件中。
        // System Keychain APIs keep secrets out of shells, process arguments, and plaintext fallback files.
        let status = unsafe {
            CFDictionarySetValue(attributes.0 as *mut _, kSecValueData, data.0);
            let updated = SecItemUpdate(query.0, attributes.0);
            if updated == -25300 {
                CFDictionarySetValue(query.0 as *mut _, kSecValueData, data.0);
                SecItemAdd(query.0, ptr::null_mut())
            } else { updated }
        };
        if status == 0 { Ok(()) } else { Err("Keychain write failed; credentials are session-only".into()) }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod native_store {
    use super::*;
    pub(super) fn read(_: &DataPaths) -> Result<Option<Vec<u8>>, String> { Err("Secure credential storage is unavailable".into()) }
    pub(super) fn write(_: &DataPaths, _: &[u8]) -> Result<(), String> { Err("Secure credential storage is unavailable; credentials are session-only".into()) }
}

#[cfg(target_os = "windows")]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB},
    };

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &mut input,
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("Could not protect translation credentials".into());
    }
    let protected = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(protected)
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB},
    };

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("Could not read protected translation credentials".into());
    }
    let plain = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(plain)
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damaged_credentials_are_not_silently_replaced_with_an_empty_store() {
        assert!(parse_keys(b"broken").is_err());
        assert!(parse_keys(b"[]").is_err());
        assert!(parse_keys(br#"{"provider":42}"#).is_err());
        assert!(parse_keys(b"{}").unwrap().is_empty());
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn protected_bytes_round_trip_without_plaintext() {
        let plain = br#"{"uapis":"test-secret"}"#;
        let protected = dpapi_protect(plain).unwrap();
        assert!(!String::from_utf8_lossy(&protected).contains("test-secret"));
        assert_eq!(dpapi_unprotect(&protected).unwrap(), plain);
    }
}
