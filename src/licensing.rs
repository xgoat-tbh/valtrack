use crate::models::app_data_dir;
use crate::updater::{CURRENT_VERSION, sha256_bytes, sha256_hex};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_API_URL: &str = match option_env!("VALTRACK_API_URL") {
    Some(u) => u,
    None => "",
};

pub const DEFAULT_WEB_URL: &str = match option_env!("VALTRACK_WEB_URL") {
    Some(u) => u,
    None => "https://valtrack.gg",
};

/// 64-byte NIST P-256 ECDSA public key (X || Y, 128 hex chars).
/// Private signing key NEVER leaves the owner server / `secrets/`.
pub const EMBEDDED_PUBKEY_HEX: &str = match option_env!("VALTRACK_LICENSE_PUBKEY_HEX") {
    Some(h) => h,
    None => "21458408f0bfba78441c676303bea3211c5f1c5cd4bf83835cdb99d83bc5187f84b4733ac3a57047d36866282c66d3d728152468b8f3665ab6955428b11f183c",
};

const BCRYPT_ECCKEY_BLOB_HEADER_LEN: usize = 8;
const P256_COORD_LEN: usize = 32;
const P256_PUB_LEN: usize = 64;
const P256_SIG_LEN: usize = 64;
const HEARTBEAT_OFFLINE_GRACE_SECS: u64 = 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LicensePayload {
    pub ver: u8,
    pub token_id: String,
    pub email: String,
    pub plan: String, // "monthly" | "lifetime"
    pub exp_unix: u64,
    pub issued_unix: u64,
    pub bound_device_id: Option<String>,
    pub bound_ip_hash: Option<String>,
    pub ip_hint: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredLicenseSession {
    pub api_url: String,
    pub raw_token: String,
    pub ip_hint: Option<String>,
    pub last_verified_unix: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AuthStateView {
    pub authenticated: bool,
    pub checking: bool,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub days_remaining: Option<i64>,
    pub device_id: String,
    pub ip_hint: Option<String>,
    pub api_url: String,
    pub checkout_url: String,
    pub has_server_api: bool,
    pub status_text: String,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn decode_hex(raw: &str) -> Result<Vec<u8>, String> {
    let clean = raw.trim();
    if clean.len() % 2 != 0 {
        return Err("Hex length must be even".into());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for chunk in clean.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(chunk).map_err(|_| "Invalid UTF-8 in hex")?;
        let byte = u8::from_str_radix(s, 16).map_err(|_| "Invalid hex digit")?;
        out.push(byte);
    }
    Ok(out)
}

#[allow(dead_code)]
pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn embedded_pubkey_bytes() -> Result<[u8; P256_PUB_LEN], String> {
    let bytes = decode_hex(EMBEDDED_PUBKEY_HEX)?;
    if bytes.len() != P256_PUB_LEN || bytes.iter().all(|b| *b == 0) {
        return Err("License public key is not initialized".into());
    }
    let mut arr = [0u8; P256_PUB_LEN];
    arr.copy_from_slice(&bytes);
    Ok(arr)
}

#[cfg(target_os = "windows")]
mod win_crypto {
    use super::*;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_ECCKEY_BLOB, BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECCPUBLIC_BLOB,
        BCRYPT_ECDSA_P256_ALGORITHM, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_KEY_HANDLE,
        BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptExportKey, BCryptFinalizeKeyPair,
        BCryptGenerateKeyPair, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptSignHash,
        BCryptVerifySignature, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
        CryptUnprotectData,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn p256_verify(
        public_xy: &[u8; P256_PUB_LEN],
        message: &[u8],
        signature: &[u8; P256_SIG_LEN],
    ) -> Result<bool, String> {
        let digest = sha256_bytes(message);
        let header = BCRYPT_ECCKEY_BLOB {
            dwMagic: BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
            cbKey: P256_COORD_LEN as u32,
        };
        let mut blob = [0u8; BCRYPT_ECCKEY_BLOB_HEADER_LEN + P256_PUB_LEN];
        blob[0..4].copy_from_slice(&header.dwMagic.to_le_bytes());
        blob[4..8].copy_from_slice(&header.cbKey.to_le_bytes());
        blob[8..].copy_from_slice(public_xy);

        unsafe {
            let mut alg: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
            let st = BCryptOpenAlgorithmProvider(
                &mut alg,
                BCRYPT_ECDSA_P256_ALGORITHM,
                std::ptr::null(),
                0,
            );
            if st != 0 || alg.is_null() {
                return Err(format!("BCryptOpenAlgorithmProvider failed: 0x{st:08x}"));
            }
            let mut key: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
            let st_imp = BCryptImportKeyPair(
                alg,
                std::ptr::null_mut(),
                BCRYPT_ECCPUBLIC_BLOB,
                &mut key,
                blob.as_ptr(),
                blob.len() as u32,
                0,
            );
            if st_imp != 0 || key.is_null() {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err(format!("BCryptImportKeyPair failed: 0x{st_imp:08x}"));
            }
            let ver = BCryptVerifySignature(
                key,
                std::ptr::null(),
                digest.as_ptr(),
                digest.len() as u32,
                signature.as_ptr(),
                signature.len() as u32,
                0,
            );
            let _ = BCryptDestroyKey(key);
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            Ok(ver == 0)
        }
    }

    #[allow(dead_code)]
    pub fn p256_generate_keypair() -> Result<(Vec<u8>, [u8; P256_PUB_LEN]), String> {
        unsafe {
            let mut alg: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
            let st = BCryptOpenAlgorithmProvider(
                &mut alg,
                BCRYPT_ECDSA_P256_ALGORITHM,
                std::ptr::null(),
                0,
            );
            if st != 0 || alg.is_null() {
                return Err(format!("BCryptOpenAlgorithmProvider failed: 0x{st:08x}"));
            }
            let mut key: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
            if BCryptGenerateKeyPair(alg, &mut key, 256, 0) != 0 || key.is_null() {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err("BCryptGenerateKeyPair failed".into());
            }
            if BCryptFinalizeKeyPair(key, 0) != 0 {
                let _ = BCryptDestroyKey(key);
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err("BCryptFinalizeKeyPair failed".into());
            }

            let mut pub_len = 0u32;
            let _ = BCryptExportKey(
                key,
                std::ptr::null_mut(),
                BCRYPT_ECCPUBLIC_BLOB,
                std::ptr::null_mut(),
                0,
                &mut pub_len,
                0,
            );
            let mut pub_blob = vec![0u8; pub_len as usize];
            if BCryptExportKey(
                key,
                std::ptr::null_mut(),
                BCRYPT_ECCPUBLIC_BLOB,
                pub_blob.as_mut_ptr(),
                pub_len,
                &mut pub_len,
                0,
            ) != 0
                || pub_blob.len() < BCRYPT_ECCKEY_BLOB_HEADER_LEN + P256_PUB_LEN
            {
                let _ = BCryptDestroyKey(key);
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err("BCryptExportKey public failed".into());
            }
            let mut pub_xy = [0u8; P256_PUB_LEN];
            pub_xy.copy_from_slice(&pub_blob[8..8 + P256_PUB_LEN]);

            let mut priv_len = 0u32;
            let _ = BCryptExportKey(
                key,
                std::ptr::null_mut(),
                BCRYPT_ECCPRIVATE_BLOB,
                std::ptr::null_mut(),
                0,
                &mut priv_len,
                0,
            );
            let mut priv_blob = vec![0u8; priv_len as usize];
            if BCryptExportKey(
                key,
                std::ptr::null_mut(),
                BCRYPT_ECCPRIVATE_BLOB,
                priv_blob.as_mut_ptr(),
                priv_len,
                &mut priv_len,
                0,
            ) != 0
            {
                let _ = BCryptDestroyKey(key);
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err("BCryptExportKey private failed".into());
            }

            let _ = BCryptDestroyKey(key);
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            Ok((priv_blob, pub_xy))
        }
    }

    #[allow(dead_code)]
    pub fn p256_sign(priv_blob: &[u8], message: &[u8]) -> Result<[u8; P256_SIG_LEN], String> {
        let digest = sha256_bytes(message);
        unsafe {
            let mut alg: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
            let st = BCryptOpenAlgorithmProvider(
                &mut alg,
                BCRYPT_ECDSA_P256_ALGORITHM,
                std::ptr::null(),
                0,
            );
            if st != 0 || alg.is_null() {
                return Err(format!("BCryptOpenAlgorithmProvider failed: 0x{st:08x}"));
            }
            let mut key: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
            let st_imp = BCryptImportKeyPair(
                alg,
                std::ptr::null_mut(),
                BCRYPT_ECCPRIVATE_BLOB,
                &mut key,
                priv_blob.as_ptr(),
                priv_blob.len() as u32,
                0,
            );
            if st_imp != 0 || key.is_null() {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err(format!("BCryptImportKeyPair private failed: 0x{st_imp:08x}"));
            }
            let mut sig = [0u8; P256_SIG_LEN];
            let mut out_len = 0u32;
            let st_sig = BCryptSignHash(
                key,
                std::ptr::null(),
                digest.as_ptr(),
                digest.len() as u32,
                sig.as_mut_ptr(),
                sig.len() as u32,
                &mut out_len,
                0,
            );
            let _ = BCryptDestroyKey(key);
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            if st_sig != 0 || out_len as usize != P256_SIG_LEN {
                return Err(format!("BCryptSignHash failed: 0x{st_sig:08x}"));
            }
            Ok(sig)
        }
    }

    pub fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let entropy_bytes = b"ValTrack-DPAPI-v1";
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: plain.len() as u32,
            pbData: plain.as_ptr() as *mut u8,
        };
        let ent_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy_bytes.len() as u32,
            pbData: entropy_bytes.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            let ok = CryptProtectData(
                &in_blob,
                std::ptr::null(),
                &ent_blob,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            );
            if ok == 0 || out_blob.pbData.is_null() {
                return Err("DPAPI CryptProtectData failed".into());
            }
            let bytes =
                std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
            let _ = LocalFree(out_blob.pbData as *mut c_void);
            Ok(bytes)
        }
    }

    pub fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
        let entropy_bytes = b"ValTrack-DPAPI-v1";
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: cipher.len() as u32,
            pbData: cipher.as_ptr() as *mut u8,
        };
        let ent_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy_bytes.len() as u32,
            pbData: entropy_bytes.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            let ok = CryptUnprotectData(
                &in_blob,
                std::ptr::null_mut(),
                &ent_blob,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            );
            if ok == 0 || out_blob.pbData.is_null() {
                return Err("DPAPI CryptUnprotectData failed".into());
            }
            let bytes =
                std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
            let _ = LocalFree(out_blob.pbData as *mut c_void);
            Ok(bytes)
        }
    }

    fn read_registry_string(root: HKEY, subkey_str: &str, name_str: &str) -> Option<String> {
        let subkey = wide(subkey_str);
        let valname = wide(name_str);
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let rc = RegOpenKeyExW(
                root,
                subkey.as_ptr(),
                0,
                KEY_READ | KEY_WOW64_64KEY,
                &mut hkey,
            );
            if rc != 0 || hkey.is_null() {
                return None;
            }
            let mut buf = [0u16; 512];
            let mut cb = (buf.len() * 2) as u32;
            let qrc = RegQueryValueExW(
                hkey,
                valname.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut cb,
            );
            let _ = RegCloseKey(hkey);
            if qrc != 0 || cb < 2 {
                return None;
            }
            let words = (cb as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..words])
                .trim_end_matches('\0')
                .trim()
                .to_string();
            if s.is_empty() { None } else { Some(s) }
        }
    }

    pub fn read_machine_guid() -> Option<String> {
        read_registry_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Cryptography",
            "MachineGuid",
        )
    }

    #[allow(dead_code)]
    pub fn read_user_env_var(name: &str) -> Option<String> {
        read_registry_string(HKEY_CURRENT_USER, "Environment", name)
    }

    pub fn open_external_url(url: &str) {
        let trimmed = url.trim();
        if !crate::licensing::is_safe_external_url(trimmed) {
            return;
        }
        let op = wide("open");
        let target = wide(trimmed);
        unsafe {
            let _ = ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }
}

pub fn is_safe_external_url(raw: &str) -> bool {
    if raw.is_empty()
        || raw.len() > 2048
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    if raw.starts_with("https://") {
        return !raw[8..].is_empty() && !raw[8..].starts_with('/');
    }
    raw.starts_with("http://localhost:")
        || raw.starts_with("http://localhost/")
        || raw.starts_with("http://127.0.0.1:")
        || raw.starts_with("http://127.0.0.1/")
}

#[cfg(not(target_os = "windows"))]
mod win_crypto {
    use super::*;
    pub fn p256_verify(_: &[u8; P256_PUB_LEN], _: &[u8], _: &[u8; P256_SIG_LEN]) -> Result<bool, String> {
        Err("Windows only".into())
    }
    pub fn p256_generate_keypair() -> Result<(Vec<u8>, [u8; P256_PUB_LEN]), String> {
        Err("Windows only".into())
    }
    pub fn p256_sign(_: &[u8], _: &[u8]) -> Result<[u8; P256_SIG_LEN], String> {
        Err("Windows only".into())
    }
    pub fn dpapi_protect(p: &[u8]) -> Result<Vec<u8>, String> { Ok(p.to_vec()) }
    pub fn dpapi_unprotect(c: &[u8]) -> Result<Vec<u8>, String> { Ok(c.to_vec()) }
    pub fn read_machine_guid() -> Option<String> { None }
    #[allow(dead_code)]
    pub fn read_user_env_var(_: &str) -> Option<String> { None }
    pub fn open_external_url(_: &str) {}
}

#[allow(unused_imports)]
pub use win_crypto::{
    open_external_url, p256_generate_keypair, p256_sign, read_user_env_var,
};

pub fn get_device_id() -> String {
    let guid = win_crypto::read_machine_guid().unwrap_or_else(|| "no-guid".into());
    let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown-pc".into());
    let digest = sha256_hex(format!("valtrack-hwid-v1|{guid}|{host}").as_bytes());
    digest[..32].to_ascii_uppercase()
}

#[allow(dead_code)]
pub fn create_signed_token(priv_blob: &[u8], payload: &LicensePayload) -> Result<String, String> {
    let payload_json =
        serde_json::to_vec(payload).map_err(|e| format!("Failed serializing payload: {e}"))?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(payload_json);
    let signing_input = format!("VT1.{payload_b64}");
    let sig = p256_sign(priv_blob, signing_input.as_bytes())?;
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig);
    Ok(format!("{signing_input}.{sig_b64}"))
}

pub fn verify_token_with_pubkey(
    raw_token: &str,
    device_id: &str,
    max_seen_unix: u64,
    now_unix: u64,
    pubkey: &[u8; P256_PUB_LEN],
) -> Result<LicensePayload, String> {
    let clean = raw_token.trim();
    let mut parts = clean.split('.');
    let prefix = parts.next().unwrap_or("");
    let payload_b64 = parts.next().unwrap_or("");
    let sig_b64 = parts.next().unwrap_or("");
    if prefix != "VT1" || payload_b64.is_empty() || sig_b64.is_empty() || parts.next().is_some() {
        return Err("Malformed ValTrack license token (expected VT1.<payload>.<sig>)".into());
    }

    let sig_vec = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "Invalid license signature encoding".to_string())?;
    if sig_vec.len() != P256_SIG_LEN {
        return Err("Invalid license signature length".into());
    }
    let mut sig = [0u8; P256_SIG_LEN];
    sig.copy_from_slice(&sig_vec);

    let signed_msg = format!("VT1.{payload_b64}");
    let ok = win_crypto::p256_verify(pubkey, signed_msg.as_bytes(), &sig)?;
    if !ok {
        return Err("Invalid license signature — forged or mismatched key".into());
    }

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| "Invalid license payload encoding".to_string())?;
    let payload: LicensePayload = serde_json::from_slice(&payload_bytes)
        .map_err(|e| format!("Invalid license payload JSON: {e}"))?;

    if now_unix + 120 < max_seen_unix {
        return Err("System clock tampering detected — restore automatic internet time".into());
    }
    if payload.exp_unix <= now_unix {
        return Err("Subscription expired — renew on the ValTrack website".into());
    }
    if let Some(ref bound_dev) = payload.bound_device_id
        && !bound_dev.is_empty()
        && !bound_dev.eq_ignore_ascii_case(device_id)
    {
        return Err("License is bound to another PC hardware ID".into());
    }
    Ok(payload)
}

fn license_file_path() -> PathBuf {
    app_data_dir().join("license.dat")
}

fn clock_file_path() -> PathBuf {
    app_data_dir().join("clock.dat")
}

pub fn load_monotonic_clock() -> u64 {
    let Ok(enc) = fs::read(clock_file_path()) else {
        return 0;
    };
    let Ok(plain) = win_crypto::dpapi_unprotect(&enc) else {
        return 0;
    };
    std::str::from_utf8(&plain)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn advance_monotonic_clock(now_unix: u64) -> u64 {
    let prev = load_monotonic_clock();
    let best = prev.max(now_unix);
    if best > prev
        && let Ok(enc) = win_crypto::dpapi_protect(best.to_string().as_bytes())
    {
        let p = clock_file_path();
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(p, enc);
    }
    best
}

pub fn load_stored_session() -> Option<StoredLicenseSession> {
    let enc = fs::read(license_file_path()).ok()?;
    let plain = win_crypto::dpapi_unprotect(&enc).ok()?;
    serde_json::from_slice(&plain).ok()
}

pub fn save_stored_session(sess: &StoredLicenseSession) {
    let p = license_file_path();
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec(sess)
        && let Ok(enc) = win_crypto::dpapi_protect(&json)
    {
        let _ = fs::write(p, enc);
    }
}

pub fn clear_stored_session() {
    let _ = fs::remove_file(license_file_path());
}

#[derive(Debug, Clone)]
pub struct LicenseRuntime {
    pub device_id: String,
    pub session: Option<StoredLicenseSession>,
    pub active_payload: Option<LicensePayload>,
    pub checking: bool,
    pub status_text: String,
}

impl LicenseRuntime {
    pub fn load_initial() -> Self {
        let device_id = get_device_id();
        let now = unix_now();
        let max_seen = load_monotonic_clock();
        let session = load_stored_session();
        let mut active_payload = None;
        let mut status_text = "Sign in or activate your ValTrack license to continue.".to_string();

        if let Some(ref s) = session {
            if let Ok(pubk) = embedded_pubkey_bytes() {
                match verify_token_with_pubkey(&s.raw_token, &device_id, max_seen, now, &pubk) {
                    Ok(payload) => {
                        let _ = advance_monotonic_clock(now);
                        status_text = format!(
                            "Active {} subscription ({})",
                            payload.plan.to_uppercase(),
                            payload.email
                        );
                        active_payload = Some(payload);
                    }
                    Err(e) => {
                        status_text = e;
                    }
                }
            }
        }

        Self {
            device_id,
            session,
            active_payload,
            checking: false,
            status_text,
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.active_payload.is_some()
    }

    pub fn effective_api_url(&self, settings_api_url: &str) -> String {
        let compile_api = DEFAULT_API_URL.trim().trim_end_matches('/');
        if !compile_api.is_empty() {
            return compile_api.to_string();
        }
        let s_api = settings_api_url.trim().trim_end_matches('/');
        if !s_api.is_empty() {
            return s_api.to_string();
        }
        self.session
            .as_ref()
            .map(|s| s.api_url.trim().trim_end_matches('/').to_string())
            .unwrap_or_default()
    }

    pub fn activate_raw_token(
        &mut self,
        raw_token: &str,
        api_url: &str,
        ip_hint: Option<String>,
    ) -> Result<LicensePayload, String> {
        let pubk = embedded_pubkey_bytes()?;
        let now = unix_now();
        let max_seen = load_monotonic_clock();
        let payload =
            verify_token_with_pubkey(raw_token, &self.device_id, max_seen, now, &pubk)?;
        let _ = advance_monotonic_clock(now);

        let clean_ip_hint = ip_hint.or_else(|| payload.ip_hint.clone());
        let sess = StoredLicenseSession {
            api_url: api_url.trim().trim_end_matches('/').to_string(),
            raw_token: raw_token.trim().to_string(),
            ip_hint: clean_ip_hint,
            last_verified_unix: now,
        };
        save_stored_session(&sess);
        self.status_text = format!(
            "Authenticated as {} ({})",
            payload.email,
            payload.plan.to_uppercase()
        );
        self.session = Some(sess);
        self.active_payload = Some(payload.clone());
        Ok(payload)
    }

    pub fn logout(&mut self, reason: Option<&str>) {
        clear_stored_session();
        self.session = None;
        self.active_payload = None;
        self.checking = false;
        self.status_text = reason
            .unwrap_or("Signed out. Log in with your subscribed account to continue.")
            .to_string();
    }

    pub fn revalidate_tick(&mut self) -> bool {
        let Some(ref p) = self.active_payload else {
            return false;
        };
        let now = unix_now();
        let max_seen = load_monotonic_clock();
        if now + 120 < max_seen || p.exp_unix <= now {
            self.logout(Some(if p.exp_unix <= now {
                "Subscription expired — renew on website to continue."
            } else {
                "System clock mismatch detected."
            }));
            return true;
        }
        let _ = advance_monotonic_clock(now);
        false
    }

    pub fn to_view(&self, settings_api_url: &str) -> AuthStateView {
        let api_url = self.effective_api_url(settings_api_url);
        let (email, plan, days_remaining, ip_hint) = if let Some(ref p) = self.active_payload {
            let now = unix_now();
            let days = if p.plan.eq_ignore_ascii_case("lifetime") {
                None
            } else {
                Some(((p.exp_unix as i64 - now as i64).max(0) + 86399) / 86400)
            };
            let hint = self
                .session
                .as_ref()
                .and_then(|s| s.ip_hint.clone())
                .or_else(|| p.ip_hint.clone());
            (Some(p.email.clone()), Some(p.plan.clone()), days, hint)
        } else {
            (None, None, None, None)
        };

        AuthStateView {
            authenticated: self.active_payload.is_some(),
            checking: self.checking,
            email,
            plan,
            days_remaining,
            device_id: self.device_id.clone(),
            ip_hint,
            has_server_api: !api_url.is_empty(),
            api_url,
            checkout_url: DEFAULT_WEB_URL.to_string(),
            status_text: self.status_text.clone(),
        }
    }
}

pub fn server_login(
    client: &reqwest::blocking::Client,
    api_url: &str,
    email: &str,
    secret_or_key: &str,
    device_id: &str,
) -> Result<(String, Option<String>), String> {
    let base = api_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("No License Server URL configured yet — use a signed Activation Token or configure your website API URL.".into());
    }
    let url = format!("{base}/v1/auth/login");
    let resp = client
        .post(url)
        .header("User-Agent", format!("ValTrack/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(12))
        .json(&json!({
            "email": email.trim(),
            "license_key": secret_or_key.trim(),
            "device_id": device_id,
            "app_version": CURRENT_VERSION,
        }))
        .send()
        .map_err(|e| format!("Could not reach ValTrack server: {e}"))?;

    let status = resp.status();
    let val: Value = resp.json().unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        let msg = val
            .get("message")
            .or_else(|| val.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("Authentication rejected by server");
        return Err(format!("{msg} (HTTP {})", status.as_u16()));
    }
    let tok = val
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Server login did not return a signed VT1 token".to_string())?
        .to_string();
    let ip_hint = val
        .get("ip_hint")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok((tok, ip_hint))
}

pub enum HeartbeatOutcome {
    Valid {
        refreshed_token: Option<String>,
        ip_hint: Option<String>,
    },
    Revoked(String),
    TransientError(String),
}

pub fn server_heartbeat(
    client: &reqwest::blocking::Client,
    api_url: &str,
    raw_token: &str,
    device_id: &str,
    last_verified_unix: u64,
) -> HeartbeatOutcome {
    let base = api_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return HeartbeatOutcome::Valid {
            refreshed_token: None,
            ip_hint: None,
        };
    }
    let url = format!("{base}/v1/auth/heartbeat");
    let resp = match client
        .post(url)
        .header("Authorization", format!("Bearer {}", raw_token.trim()))
        .header("X-ValTrack-Device", device_id)
        .timeout(Duration::from_secs(10))
        .json(&json!({ "device_id": device_id, "app_version": CURRENT_VERSION }))
        .send()
    {
        Ok(r) => r,
        Err(e) => {
            if unix_now().saturating_sub(last_verified_unix) > HEARTBEAT_OFFLINE_GRACE_SECS {
                return HeartbeatOutcome::Revoked(
                    "Offline grace window expired — reconnect to verify account/IP.".into(),
                );
            }
            return HeartbeatOutcome::TransientError(format!("Heartbeat skipped: {e}"));
        }
    };

    let code = resp.status().as_u16();
    let val: Value = resp.json().unwrap_or_else(|_| json!({}));
    if code == 401 || code == 403 {
        let msg = val
            .get("message")
            .or_else(|| val.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("Session revoked (Account/IP/Subscription mismatch)");
        return HeartbeatOutcome::Revoked(msg.to_string());
    }
    if ! (200..300).contains(&code) {
        return HeartbeatOutcome::TransientError(format!("Server returned HTTP {code}"));
    }
    if val.get("valid").and_then(Value::as_bool) == Some(false) {
        let msg = val
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Subscription no longer active");
        return HeartbeatOutcome::Revoked(msg.to_string());
    }
    HeartbeatOutcome::Valid {
        refreshed_token: val
            .get("token")
            .and_then(Value::as_str)
            .map(str::to_string),
        ip_hint: val
            .get("ip_hint")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ecdsa_p256_token_sign_verify_and_dpapi() {
        let (priv_blob, pub_xy) = p256_generate_keypair().expect("generate P-256 keypair");
        let now = unix_now().max(1_700_000_000);
        let payload = LicensePayload {
            ver: 1,
            token_id: "jti-1".into(),
            email: "exil@valtrack.gg".into(),
            plan: "lifetime".into(),
            exp_unix: now + 86_400 * 30,
            issued_unix: now,
            bound_device_id: Some("HWID-1234".into()),
            bound_ip_hash: Some("hash".into()),
            ip_hint: Some("49.36.*.*".into()),
        };

        let token = create_signed_token(&priv_blob, &payload).expect("sign VT1 token");
        let ok = verify_token_with_pubkey(&token, "HWID-1234", now, now, &pub_xy).unwrap();
        assert_eq!(ok.email, "exil@valtrack.gg");
        assert_eq!(ok.plan, "lifetime");

        // Wrong PC hardware ID rejected
        assert!(verify_token_with_pubkey(&token, "OTHER-PC", now, now, &pub_xy).is_err());

        // Clock rollback rejected
        assert!(verify_token_with_pubkey(&token, "HWID-1234", now + 3600, now, &pub_xy).is_err());

        // Expired token rejected
        assert!(
            verify_token_with_pubkey(&token, "HWID-1234", now, payload.exp_unix + 10, &pub_xy)
                .is_err()
        );

        // Tampered payload rejected by P-256 signature verification
        let mut parts: Vec<&str> = token.split('.').collect();
        let forged_payload = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&LicensePayload {
                email: "attacker@free.gg".into(),
                ..payload.clone()
            })
            .unwrap(),
        );
        parts[1] = &forged_payload;
        let forged_token = parts.join(".");
        assert!(verify_token_with_pubkey(&forged_token, "HWID-1234", now, now, &pub_xy).is_err());

        // DPAPI roundtrip
        let cipher = win_crypto::dpapi_protect(b"secret-vt1").unwrap();
        assert_ne!(cipher, b"secret-vt1");
        let plain = win_crypto::dpapi_unprotect(&cipher).unwrap();
        assert_eq!(plain, b"secret-vt1");
    }

    #[test]
    fn test_is_safe_external_url() {
        assert!(is_safe_external_url("https://valtrack.gg/pricing"));
        assert!(is_safe_external_url("http://127.0.0.1:8080/checkout"));
        assert!(is_safe_external_url("http://localhost:3000/checkout"));
        assert!(!is_safe_external_url("http://valtrack.gg/pricing"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("file:///C:/Windows/System32/cmd.exe"));
        assert!(!is_safe_external_url("https://valtrack.gg\n&calc.exe"));
        assert!(!is_safe_external_url("https://valtrack.gg\n"));
    }
}
