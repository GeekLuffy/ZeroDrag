use std::io::Write;
use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/GeekLuffy/ZeroDrag/releases/latest";
pub const RELEASES_URL_PREFIX: &str = "https://github.com/GeekLuffy/ZeroDrag/";
pub const DOWNLOAD_URL_PREFIX: &str = "https://github.com/GeekLuffy/ZeroDrag/releases/download/";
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

pub fn is_allowed_download_url(url: &str) -> bool {
    url.trim().starts_with(DOWNLOAD_URL_PREFIX)
}

/// Parses a `SHA256SUMS.txt` line like `<64-hex>  zerodrag.exe` for the target filename.
pub fn parse_sha256sums(contents: &str, filename: &str) -> Option<String> {
    let target = filename.to_ascii_lowercase();
    for line in contents.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim();
        let name = parts
            .next()?
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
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
        .timeout(Duration::from_secs(60))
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
        if name.eq_ignore_ascii_case("zerodrag.exe") && is_allowed_download_url(url) {
            exe_url = Some(url.to_string());
        } else if name.eq_ignore_ascii_case("SHA256SUMS.txt") && is_allowed_download_url(url) {
            sums_url = Some(url.to_string());
        }
    }

    let exe_url = exe_url.ok_or_else(|| "release missing zerodrag.exe asset".to_string())?;
    let sums_url = sums_url.ok_or_else(|| "release missing SHA256SUMS.txt asset".to_string())?;

    let sums_text = client
        .get(&sums_url)
        .send()
        .await
        .map_err(|e| format!("checksum download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("checksum HTTP error: {e}"))?
        .text()
        .await
        .map_err(|e| format!("checksum read failed: {e}"))?;
    let expected_hash = parse_sha256sums(&sums_text, "zerodrag.exe")
        .ok_or_else(|| "SHA256SUMS.txt has no valid hash for zerodrag.exe".to_string())?;

    let current_exe =
        std::env::current_exe().map_err(|e| format!("cannot locate current executable: {e}"))?;
    let new_path = current_exe.with_extension("exe.new");
    let old_path = current_exe.with_extension("exe.old");

    let mut stream = client
        .get(&exe_url)
        .send()
        .await
        .map_err(|e| format!("binary download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("binary HTTP error: {e}"))?
        .bytes_stream();

    let mut file = std::fs::File::create(&new_path).map_err(|e| format!("write failed: {e}"))?;
    let mut hasher = Sha256::new();
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&new_path);
                return Err(format!("binary stream error: {e}"));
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
}
