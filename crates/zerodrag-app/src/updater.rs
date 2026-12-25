use std::io::Write;
use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const RELEASE_BINARY: &str = "zerodrag-linux-aarch64";
#[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
const RELEASE_BINARY: &str = "zerodrag-linux-x86_64";
#[cfg(not(target_os = "linux"))]
const RELEASE_BINARY: &str = "zerodrag.exe";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/GeekLuffy/ZeroDrag/releases/latest";
pub const RELEASES_URL_PREFIX: &str = "https://github.com/GeekLuffy/ZeroDrag/";
pub const DOWNLOAD_URL_PREFIX: &str = "https://github.com/GeekLuffy/ZeroDrag/releases/download/";
const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "github-releases.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
pub const MAX_UPDATE_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;
const RELEASES_FALLBACK_URL: &str = "https://github.com/GeekLuffy/ZeroDrag/releases";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateStatus {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: String,
    pub message: String,
    pub release_notes: Option<String>,
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    // Ignore pre-release versions (e.g. -beta.1, -rc.1) so stable users aren't offered them.
    if clean.contains('-') {
        return None;
    }
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn is_allowed_release_url(url: &str) -> bool {
    url.trim().starts_with(RELEASES_URL_PREFIX)
}

fn extract_https_host(url: &str) -> Option<&str> {
    if url
        .bytes()
        .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return None;
    }
    let rest = url
        .get(..8)
        .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
        .and_then(|_| url.get(8..))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return None,
        None => authority,
    };
    if host.is_empty() {
        return None;
    }
    Some(host)
}

pub fn is_allowed_download_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(host) = extract_https_host(trimmed) else {
        return false;
    };
    if !ALLOWED_DOWNLOAD_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return false;
    }
    if host.eq_ignore_ascii_case("github.com") {
        return trimmed.starts_with(DOWNLOAD_URL_PREFIX);
    }
    true
}

/// Parses a `SHA256SUMS.txt` line like `<64-hex>  zerodrag.exe` for the target filename.
pub fn parse_sha256sums(contents: &str, filename: &str) -> Option<String> {
    let contents = contents.trim_start_matches('\u{feff}');
    if contents.trim().is_empty() {
        return None;
    }
    let target = filename.to_ascii_lowercase();
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next().map(str::trim) else {
            continue;
        };
        let Some(name) = parts
            .next()
            .map(|n| n.trim().trim_start_matches('*').trim_start_matches("./"))
        else {
            continue;
        };
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && name.eq_ignore_ascii_case(&target)
        {
            return Some(hash.to_ascii_uppercase());
        }
    }
    None
}

/// Removes a leftover `zerodrag.exe.old` created by a previous in-place update.
pub fn cleanup_old_update_binary() {
    #[cfg(not(target_os = "linux"))]
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        let _ = std::fs::remove_file(old);
    }
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Downloads the latest `zerodrag.exe` release asset, verifies its SHA-256 against
/// `SHA256SUMS.txt`, and swaps the running binary safely (`exe` -> `exe.old`, `exe.new` -> `exe`).
pub async fn download_and_install_update() -> Result<String, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .user_agent(format!("ZeroDrag/{CURRENT_VERSION}"))
        .build()
        .map_err(|e| format!("update client error: {e}"))?;

    let body: serde_json::Value = client
        .get(RELEASES_API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("failed to contact GitHub: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub release check failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("invalid release JSON: {e}"))?;

    let tag = body["tag_name"].as_str().unwrap_or("").trim().to_string();
    if !is_newer_version(CURRENT_VERSION, &tag) {
        return Ok(format!("v{CURRENT_VERSION} is already up to date."));
    }

    let assets = body["assets"]
        .as_array()
        .ok_or_else(|| "release has no assets".to_string())?;
    let mut exe_url = None;
    let mut sums_url = None;
    for asset in assets {
        let name = asset["name"].as_str().unwrap_or("");
        let url = asset["browser_download_url"].as_str().unwrap_or("");
        if name.eq_ignore_ascii_case(RELEASE_BINARY) && is_allowed_download_url(url) {
            exe_url = Some(url.to_string());
        } else if name.eq_ignore_ascii_case("SHA256SUMS.txt") && is_allowed_download_url(url) {
            sums_url = Some(url.to_string());
        }
    }

    #[cfg(target_os = "linux")]
    let exe_url = exe_url.ok_or_else(|| format!("release missing {RELEASE_BINARY} asset"))?;
    #[cfg(not(target_os = "linux"))]
    let exe_url = exe_url.ok_or_else(|| "release missing zerodrag.exe asset".to_string())?;
    let sums_url = sums_url.ok_or_else(|| "release missing SHA256SUMS.txt asset".to_string())?;

    let sums_resp = client
        .get(&sums_url)
        .send()
        .await
        .map_err(|e| format!("checksum download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("checksum HTTP error: {e}"))?;
    if !is_allowed_download_url(sums_resp.url().as_str()) {
        return Err("checksum redirect target is not allowed".to_string());
    }
    let sums_text = sums_resp
        .text()
        .await
        .map_err(|e| format!("checksum read failed: {e}"))?;
    if sums_text.trim().is_empty() {
        return Err("SHA256SUMS.txt is empty — update aborted".to_string());
    }
    #[cfg(not(target_os = "linux"))]
    let expected_hash = parse_sha256sums(&sums_text, "zerodrag.exe")
        .ok_or_else(|| "SHA256SUMS.txt has no valid hash for zerodrag.exe".to_string())?;
    #[cfg(target_os = "linux")]
    let expected_hash = parse_sha256sums(&sums_text, RELEASE_BINARY)
        .ok_or_else(|| format!("SHA256SUMS.txt has no valid hash for {RELEASE_BINARY}"))?;

    let current_exe =
        std::env::current_exe().map_err(|e| format!("cannot locate current executable: {e}"))?;
    #[cfg(target_os = "linux")]
    let new_path = current_exe.with_extension(format!("zerodrag-{}.new", std::process::id()));
    #[cfg(not(target_os = "linux"))]
    let new_path = current_exe.with_extension("exe.new");
    #[cfg(not(target_os = "linux"))]
    let old_path = current_exe.with_extension("exe.old");

    let exe_resp = client
        .get(&exe_url)
        .send()
        .await
        .map_err(|e| format!("binary download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("binary HTTP error: {e}"))?;
    if !is_allowed_download_url(exe_resp.url().as_str()) {
        return Err("binary redirect target is not allowed".to_string());
    }
    if let Some(len) = exe_resp.content_length()
        && len > MAX_UPDATE_DOWNLOAD_BYTES
    {
        return Err(format!(
            "update binary exceeds maximum allowed size ({MAX_UPDATE_DOWNLOAD_BYTES} bytes)"
        ));
    }
    let mut stream = exe_resp.bytes_stream();

    #[cfg(target_os = "linux")]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new_path)
            .map_err(|e| format!("write failed: {e}"))?
    };
    #[cfg(not(target_os = "linux"))]
    let mut file = std::fs::File::create(&new_path).map_err(|e| format!("write failed: {e}"))?;
    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&new_path);
                return Err(format!("binary stream error: {e}"));
            }
        };
        total_bytes = match total_bytes.checked_add(bytes.len() as u64) {
            Some(n) if n <= MAX_UPDATE_DOWNLOAD_BYTES => n,
            _ => {
                drop(file);
                let _ = std::fs::remove_file(&new_path);
                return Err(format!(
                    "update binary exceeds maximum allowed size ({MAX_UPDATE_DOWNLOAD_BYTES} bytes)"
                ));
            }
        };
        if let Err(e) = file.write_all(&bytes) {
            drop(file);
            let _ = std::fs::remove_file(&new_path);
            return Err(format!("write failed: {e}"));
        }
        hasher.update(&bytes);
    }
    if let Err(e) = file.flush() {
        drop(file);
        let _ = std::fs::remove_file(&new_path);
        return Err(format!("flush failed: {e}"));
    }
    drop(file);

    let actual_hash = hex_upper(&hasher.finalize());
    if actual_hash != expected_hash {
        let _ = std::fs::remove_file(&new_path);
        return Err("SHA-256 verification failed — update aborted".into());
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let installed = std::fs::set_permissions(&new_path, std::fs::Permissions::from_mode(0o755))
            .and_then(|_| std::fs::rename(&new_path, &current_exe));
        if let Err(err) = installed {
            let _ = std::fs::remove_file(&new_path);
            return Err(format!("cannot install Linux update: {err}"));
        }
        let _ = crate::linux::UPDATED_EXE.set(current_exe);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = std::fs::remove_file(&old_path);
        std::fs::rename(&current_exe, &old_path)
            .map_err(|e| format!("cannot move current binary aside: {e}"))?;
        if let Err(e) = std::fs::rename(&new_path, &current_exe) {
            let rollback_err = std::fs::rename(&old_path, &current_exe).err();
            let _ = std::fs::remove_file(&new_path);
            return match rollback_err {
                Some(rb) => Err(format!(
                    "cannot install new binary ({e}); rollback from {} failed ({rb})",
                    old_path.display()
                )),
                None => Err(format!("cannot install new binary: {e}")),
            };
        }
    }
    Ok(format!("Updated to {tag}. Restart ZeroDrag to apply."))
}

pub async fn check_github_releases() -> UpdateStatus {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("ZeroDrag/{CURRENT_VERSION}"))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return UpdateStatus {
                current_version: CURRENT_VERSION.to_string(),
                latest_version: None,
                update_available: false,
                release_url: RELEASES_FALLBACK_URL.to_string(),
                message: format!("Update check client error: {e}"),
                release_notes: None,
            };
        }
    };

    let resp = match client
        .get(RELEASES_API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => {
            return UpdateStatus {
                current_version: CURRENT_VERSION.to_string(),
                latest_version: None,
                update_available: false,
                release_url: RELEASES_FALLBACK_URL.to_string(),
                message: "Offline or GitHub unreachable".to_string(),
                release_notes: None,
            };
        }
    };

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return UpdateStatus {
            current_version: CURRENT_VERSION.to_string(),
            latest_version: None,
            update_available: false,
            release_url: RELEASES_FALLBACK_URL.to_string(),
            message: format!("v{CURRENT_VERSION} (no releases published yet)"),
            release_notes: None,
        };
    }

    if !resp.status().is_success() {
        return UpdateStatus {
            current_version: CURRENT_VERSION.to_string(),
            latest_version: None,
            update_available: false,
            release_url: RELEASES_FALLBACK_URL.to_string(),
            message: format!("GitHub check returned HTTP {}", resp.status().as_u16()),
            release_notes: None,
        };
    }

    let body: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => {
            return UpdateStatus {
                current_version: CURRENT_VERSION.to_string(),
                latest_version: None,
                update_available: false,
                release_url: RELEASES_FALLBACK_URL.to_string(),
                message: format!("Invalid release response: {e}"),
                release_notes: None,
            };
        }
    };

    let tag = body["tag_name"].as_str().unwrap_or("").trim().to_string();
    let html_url = body["html_url"]
        .as_str()
        .filter(|u| is_allowed_release_url(u))
        .unwrap_or(RELEASES_FALLBACK_URL)
        .to_string();

    if tag.is_empty() {
        return UpdateStatus {
            current_version: CURRENT_VERSION.to_string(),
            latest_version: None,
            update_available: false,
            release_url: html_url,
            message: format!("v{CURRENT_VERSION} (up to date)"),
            release_notes: None,
        };
    }

    let available = is_newer_version(CURRENT_VERSION, &tag);
    let message = if available {
        format!("Update available: {tag}")
    } else {
        format!("v{CURRENT_VERSION} (up to date)")
    };

    let release_notes = body["body"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let truncated: String = s.chars().take(360).collect();
            if s.chars().count() > 360 {
                format!("{truncated}...")
            } else {
                truncated
            }
        });

    UpdateStatus {
        current_version: CURRENT_VERSION.to_string(),
        latest_version: Some(tag),
        update_available: available,
        release_url: html_url,
        message,
        release_notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_with_optional_v_prefix() {
        assert!(is_newer_version("1.0.0", "v1.0.1"));
        assert!(is_newer_version("1.0.0", "1.2.0"));
        assert!(is_newer_version("1.0.9", "v2.0.0"));
        assert!(!is_newer_version("1.0.0", "v1.0.0"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
        assert!(!is_newer_version("1.0.0", "not-a-version"));
    }

    #[test]
    fn validates_release_url_prefix() {
        assert!(is_allowed_release_url(
            "https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.0.1"
        ));
        assert!(!is_allowed_release_url("https://evil.example/payload.exe"));
        assert!(!is_allowed_release_url("javascript:alert(1)"));
    }

    #[test]
    fn validates_download_url_and_parses_sha256sums() {
        assert!(is_allowed_download_url(
            "https://github.com/GeekLuffy/ZeroDrag/releases/download/v1.1.0/zerodrag.exe"
        ));
        assert!(!is_allowed_download_url(
            "https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.1.0"
        ));
        let sample =
            "bac42b740783c7ee7141a91de205b1735816a4e7d02f0ca994ebef9a5409d2a9  zerodrag.exe\n";
        assert_eq!(
            parse_sha256sums(sample, "zerodrag.exe"),
            Some("BAC42B740783C7EE7141A91DE205B1735816A4E7D02F0CA994EBEF9A5409D2A9".into())
        );
        assert_eq!(
            parse_sha256sums("deadbeef  zerodrag.exe\n", "zerodrag.exe"),
            None
        );
    }

    #[test]
    fn enforces_strict_https_allowlist_for_download_urls() {
        assert!(is_allowed_download_url(
            "https://github.com/GeekLuffy/ZeroDrag/releases/download/v1.3.0/zerodrag.exe"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset-123/zerodrag.exe"
        ));
        assert!(is_allowed_download_url(
            "https://github-releases.githubusercontent.com/123/zerodrag.exe"
        ));
        assert!(is_allowed_download_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset-123/zerodrag.exe"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com:443/123/zerodrag.exe"
        ));

        for bad in [
            "http://github.com/GeekLuffy/ZeroDrag/releases/download/v1.3.0/zerodrag.exe",
            "http://objects.githubusercontent.com/123/zerodrag.exe",
            "https://evil.example/zerodrag.exe",
            "https://github.com@evil.example/zerodrag.exe",
            "https://github.com.evil.example/GeekLuffy/ZeroDrag/releases/download/v1.3.0/zerodrag.exe",
            "https://objects.githubusercontent.com:8443/123/zerodrag.exe",
            "https://github.com/other/repo/releases/download/v1.3.0/zerodrag.exe",
            "https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.3.0",
        ] {
            assert!(!is_allowed_download_url(bad), "expected reject for `{bad}`");
        }
    }

    #[test]
    fn sha256sums_fails_closed_and_skips_blank_or_comment_lines() {
        assert_eq!(parse_sha256sums("", "zerodrag.exe"), None);
        assert_eq!(parse_sha256sums("   \n\t\n", "zerodrag.exe"), None);
        assert_eq!(
            parse_sha256sums(
                "bac42b740783c7ee7141a91de205b1735816a4e7d02f0ca994ebef9a5409d2a9  other.exe\n",
                "zerodrag.exe"
            ),
            None
        );
        let with_comments = "\u{feff}\n# release checksums\n\nbac42b740783c7ee7141a91de205b1735816a4e7d02f0ca994ebef9a5409d2a9 *./zerodrag.exe\n";
        assert_eq!(
            parse_sha256sums(with_comments, "zerodrag.exe"),
            Some("BAC42B740783C7EE7141A91DE205B1735816A4E7D02F0CA994EBEF9A5409D2A9".into())
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_checksums_select_the_linux_asset() {
    let digest = "a".repeat(64);
    let sums = format!(
        "{}  zerodrag.exe\n{digest}  zerodrag-linux-x86_64\n{digest}  zerodrag-linux-aarch64\n",
        "b".repeat(64)
    );
    assert_eq!(
        parse_sha256sums(&sums, RELEASE_BINARY),
        Some(digest.to_uppercase())
    );
}
