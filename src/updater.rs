use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[allow(dead_code)]
pub const DEFAULT_UPDATE_REPO: &str = match option_env!("VALTRACK_UPDATE_REPO") {
    Some(r) => r,
    None => "xgoat-tbh/valtrack",
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub asset_api_url: Option<String>,
    pub browser_download_url: String,
    pub expected_sha256: Option<String>,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    pub version: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
}

#[allow(dead_code)]
pub fn app_data_dir_fallback() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ValTrack")
}

#[allow(dead_code)]
pub fn install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Programs")
        .join("ValTrack")
}

#[allow(dead_code)]
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next().unwrap_or(cleaned);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

#[allow(dead_code)]
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver_tuple(latest), parse_semver_tuple(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Standard FIPS 180-4 SHA-256 digest helper returning raw 32 bytes (zero external crates).
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let vals = [a, b, c, d, e, f, g, hh];
        for (slot, delta) in h.iter_mut().zip(vals) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let bytes = sha256_bytes(data);
    let mut hex = String::with_capacity(64);
    for b in bytes {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

#[allow(dead_code)]
pub fn check_backend_update(
    client: &reqwest::blocking::Client,
    api_url: &str,
    bearer_token: &str,
    device_id: &str,
) -> Result<ReleaseInfo, String> {
    let base = api_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("License API URL not configured".into());
    }
    let url = format!("{base}/v1/updates/latest?current={CURRENT_VERSION}");
    let resp = client
        .get(url)
        .header("User-Agent", "ValTrack-Updater/0.2")
        .header("Authorization", format!("Bearer {}", bearer_token.trim()))
        .header("X-ValTrack-Device", device_id)
        .timeout(Duration::from_secs(12))
        .send()
        .map_err(|e| format!("Update server unreachable: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update server returned HTTP {}", resp.status()));
    }
    let v: Value = resp
        .json()
        .map_err(|e| format!("Invalid update manifest JSON: {e}"))?;
    let ver = v
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or(CURRENT_VERSION)
        .trim_start_matches(['v', 'V'])
        .to_string();
    let dl = v
        .get("download_url")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{base}/v1/updates/download?version={ver}"));
    Ok(ReleaseInfo {
        version: ver.clone(),
        tag_name: format!("v{ver}"),
        asset_api_url: Some(dl.clone()),
        browser_download_url: dl,
        expected_sha256: v
            .get("sha256")
            .and_then(Value::as_str)
            .map(|s| s.to_ascii_lowercase()),
        notes: v
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    })
}

fn is_allowed_https_url(raw: &str, extra_allowed_prefix: Option<&str>) -> bool {
    if raw.is_empty()
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    if let Some(prefix) = extra_allowed_prefix
        && !prefix.is_empty()
        && raw.starts_with(prefix)
    {
        return raw.starts_with("https://")
            || raw.starts_with("http://127.0.0.1")
            || raw.starts_with("http://localhost");
    }
    let Some(rest) = raw.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    !host.is_empty()
        && !host.contains('@')
        && (host.eq_ignore_ascii_case("github.com")
            || host.eq_ignore_ascii_case("api.github.com")
            || host.eq_ignore_ascii_case("objects.githubusercontent.com"))
}

fn verify_expected_sha256(bytes: &[u8], expected_opt: Option<&str>) -> Result<(), String> {
    let expected = expected_opt
        .map(str::trim)
        .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| "Release manifest missing required 64-char SHA-256 checksum".to_string())?;
    let actual = sha256_hex(bytes);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err("SHA-256 verification failed on downloaded executable".into());
    }
    Ok(())
}

#[allow(dead_code)]
pub fn download_backend_binary(
    client: &reqwest::blocking::Client,
    info: &ReleaseInfo,
    bearer_token: &str,
    device_id: &str,
) -> Result<Vec<u8>, String> {
    if !is_allowed_https_url(&info.browser_download_url, None)
        && !info.browser_download_url.starts_with("https://")
    {
        return Err("Blocked insecure non-HTTPS update URL".into());
    }
    let resp = client
        .get(&info.browser_download_url)
        .header("User-Agent", "ValTrack-Updater/0.2")
        .header("Authorization", format!("Bearer {}", bearer_token.trim()))
        .header("X-ValTrack-Device", device_id)
        .timeout(Duration::from_secs(60))
        .send()
        .map_err(|e| format!("Update download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .map_err(|e| format!("Failed reading update bytes: {e}"))?
        .to_vec();
    if bytes.len() < 500_000 || &bytes[..2] != b"MZ" {
        return Err("Downloaded payload is not a valid Windows executable".into());
    }
    verify_expected_sha256(&bytes, info.expected_sha256.as_deref())?;
    Ok(bytes)
}

pub fn check_latest_release(
    client: &reqwest::blocking::Client,
    repo_slug: &str,
    github_token: &str,
) -> Result<ReleaseInfo, String> {
    let repo = repo_slug.trim().trim_matches('/');
    if repo.is_empty() || !repo.contains('/') {
        return Err("Invalid update repo (expected owner/repo)".into());
    }

    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut req = client
        .get(&api_url)
        .header("User-Agent", "ValTrack-Updater/0.2")
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(12));
    if !github_token.trim().is_empty() {
        req = req.header("Authorization", format!("Bearer {}", github_token.trim()));
    }

    if let Ok(resp) = req.send() {
        if resp.status().is_success() {
            let js: Value = resp
                .json()
                .map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
            return parse_github_release_json(&js, repo);
        }
        let code = resp.status().as_u16();
        if code == 404 || code == 401 {
            // Try direct public release manifest fallback if public release mirror exists.
            if let Ok(manifest_info) = check_public_manifest_fallback(client, repo) {
                return Ok(manifest_info);
            }
            return Err(format!(
                "Release feed HTTP {code} (if {repo} is private, add a read-only Releases PAT or point to a public releases repo)."
            ));
        }
        return Err(format!("Release check failed (HTTP {code})"));
    }

    check_public_manifest_fallback(client, repo)
}

fn check_public_manifest_fallback(
    client: &reqwest::blocking::Client,
    repo: &str,
) -> Result<ReleaseInfo, String> {
    let manifest_url = format!("https://github.com/{repo}/releases/latest/download/version.json");
    let resp = client
        .get(&manifest_url)
        .header("User-Agent", "ValTrack-Updater/0.2")
        .timeout(Duration::from_secs(10))
        .send()
        .map_err(|e| format!("Update server unreachable: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Manifest HTTP {}", resp.status()));
    }
    let m: VersionManifest = resp
        .json()
        .map_err(|e| format!("Invalid version.json manifest: {e}"))?;
    let ver = m.version.trim().trim_start_matches(['v', 'V']).to_string();
    let dl = m.download_url.unwrap_or_else(|| {
        format!("https://github.com/{repo}/releases/latest/download/valtrack.exe")
    });
    Ok(ReleaseInfo {
        version: ver.clone(),
        tag_name: format!("v{ver}"),
        asset_api_url: None,
        browser_download_url: dl,
        expected_sha256: m.sha256,
        notes: String::new(),
    })
}

pub fn parse_github_release_json(js: &Value, repo: &str) -> Result<ReleaseInfo, String> {
    let tag = js
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let ver = tag.trim().trim_start_matches(['v', 'V']).to_string();
    if ver.is_empty() {
        return Err("Release missing tag_name".into());
    }
    let notes = js
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let assets = js
        .get("assets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let exe_asset = assets.iter().find(|a| {
        a.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case("valtrack.exe"))
    });
    let asset_api_url = exe_asset
        .and_then(|a| a.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let browser_download_url = exe_asset
        .and_then(|a| a.get("browser_download_url"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            format!("https://github.com/{repo}/releases/download/{tag}/valtrack.exe")
        });

    let mut expected_sha256: Option<String> = None;
    for line in notes.lines() {
        let low = line.to_ascii_lowercase();
        if low.contains("sha256") {
            for tok in line.split_whitespace() {
                let clean = tok.trim_matches(|c: char| !c.is_ascii_hexdigit());
                if clean.len() == 64 {
                    expected_sha256 = Some(clean.to_ascii_lowercase());
                }
            }
        }
    }

    Ok(ReleaseInfo {
        version: ver,
        tag_name: tag,
        asset_api_url,
        browser_download_url,
        expected_sha256,
        notes,
    })
}

pub fn download_release_binary(
    client: &reqwest::blocking::Client,
    info: &ReleaseInfo,
    github_token: &str,
) -> Result<Vec<u8>, String> {
    let tok = github_token.trim();
    let (target_url, use_api_octet) = if !tok.is_empty()
        && let Some(ref api_u) = info.asset_api_url
    {
        (api_u.as_str(), true)
    } else {
        (info.browser_download_url.as_str(), false)
    };
    if !is_allowed_https_url(target_url, None) {
        return Err("Blocked untrusted release download host or non-HTTPS URL".into());
    }

    let mut req = client
        .get(target_url)
        .header("User-Agent", "ValTrack-Updater/0.2")
        .timeout(Duration::from_secs(60));
    if !tok.is_empty() {
        req = req.header("Authorization", format!("Bearer {tok}"));
    }
    if use_api_octet {
        req = req.header("Accept", "application/octet-stream");
    }

    let resp = req
        .send()
        .map_err(|e| format!("Binary download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download returned HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .map_err(|e| format!("Failed reading downloaded binary: {e}"))?
        .to_vec();

    if bytes.len() < 500_000 || &bytes[..2] != b"MZ" {
        return Err("Downloaded payload is not a valid Windows executable".into());
    }
    verify_expected_sha256(&bytes, info.expected_sha256.as_deref())?;
    Ok(bytes)
}

/// Clean NTFS self-update swap (renames running exe -> `.old.exe`, moves new exe into place,
/// spawns new process cleanly without launching `cmd.exe` or `powershell.exe`).
#[allow(dead_code)]
pub fn apply_self_update_and_relaunch(bytes: &[u8]) -> Result<PathBuf, String> {
    let cur_exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let parent = cur_exe
        .parent()
        .ok_or_else(|| "Invalid executable directory".to_string())?;
    let old_exe = parent.join("valtrack.old.exe");
    let staged_exe = parent.join("valtrack.new.exe");

    let _ = fs::remove_file(&old_exe);
    let _ = fs::remove_file(&staged_exe);
    fs::write(&staged_exe, bytes).map_err(|e| format!("Failed staging update: {e}"))?;
    if let Err(e) = fs::rename(&cur_exe, &old_exe) {
        let _ = fs::remove_file(&staged_exe);
        return Err(format!("Failed preparing running binary swap: {e}"));
    }
    if let Err(e) = fs::rename(&staged_exe, &cur_exe) {
        let _ = fs::rename(&old_exe, &cur_exe);
        return Err(format!("Failed activating updated binary: {e}"));
    }
    Ok(cur_exe)
}

#[allow(dead_code)]
pub fn cleanup_stale_old_binary() {
    if let Ok(cur) = std::env::current_exe()
        && let Some(parent) = cur.parent()
    {
        let old = parent.join("valtrack.old.exe");
        if old.exists() {
            let _ = fs::remove_file(&old);
        }
    }
}

#[allow(dead_code)]
pub fn spawn_clean_relaunch(exe_path: &Path) -> Result<(), String> {
    std::process::Command::new(exe_path)
        .spawn()
        .map_err(|e| format!("Relaunch failed: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_sha256_and_release_parse() {
        assert!(is_newer_version("v0.3.0", "0.2.0"));
        assert!(is_newer_version("0.2.1", "0.2.0"));
        assert!(!is_newer_version("v0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.1.9", "0.2.0"));

        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let sample = serde_json::json!({
            "tag_name": "v0.3.1",
            "body": "Notes\nsha256: ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "assets": [{
                "name": "valtrack.exe",
                "url": "https://api.github.com/repos/xgoat-tbh/valtrack/releases/assets/99",
                "browser_download_url": "https://github.com/xgoat-tbh/valtrack/releases/download/v0.3.1/valtrack.exe"
            }]
        });
        let parsed = parse_github_release_json(&sample, "xgoat-tbh/valtrack").unwrap();
        assert_eq!(parsed.version, "0.3.1");
        assert_eq!(
            parsed.asset_api_url.as_deref(),
            Some("https://api.github.com/repos/xgoat-tbh/valtrack/releases/assets/99")
        );
        assert_eq!(
            parsed.expected_sha256.as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
    }

    #[test]
    fn test_updater_url_and_mandatory_sha256_verification() {
        assert!(is_allowed_https_url(
            "https://github.com/xgoat-tbh/valtrack/releases/download/v0.3.1/valtrack.exe",
            None
        ));
        assert!(is_allowed_https_url(
            "https://objects.githubusercontent.com/some/asset",
            None
        ));
        assert!(is_allowed_https_url(
            "https://api.valtrack.gg/v1/updates/download",
            Some("https://api.valtrack.gg")
        ));
        assert!(!is_allowed_https_url(
            "http://github.com/xgoat-tbh/valtrack/releases/download/v0.3.1/valtrack.exe",
            None
        ));
        assert!(!is_allowed_https_url(
            "https://evil.example.com/valtrack.exe",
            Some("https://api.valtrack.gg")
        ));
        assert!(!is_allowed_https_url(
            "https://github.com/xgoat-tbh/valtrack\n",
            None
        ));

        let valid_hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_expected_sha256(b"abc", Some(valid_hash)).is_ok());
        assert!(verify_expected_sha256(b"abc", None).is_err());
        assert!(verify_expected_sha256(b"abc", Some("short")).is_err());
        assert!(verify_expected_sha256(b"abcd", Some(valid_hash)).is_err());
    }
}
