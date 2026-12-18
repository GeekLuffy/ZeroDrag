use std::time::Duration;

use serde::Serialize;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/GeekLuffy/ZeroDrag/releases/latest";
pub const RELEASES_URL_PREFIX: &str = "https://github.com/GeekLuffy/ZeroDrag/";
const RELEASES_FALLBACK_URL: &str = "https://github.com/GeekLuffy/ZeroDrag/releases";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateStatus {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: String,
    pub message: String,
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('-').next()?.split('.');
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
        };
    }

    if !resp.status().is_success() {
        return UpdateStatus {
            current_version: CURRENT_VERSION.to_string(),
            latest_version: None,
            update_available: false,
            release_url: RELEASES_FALLBACK_URL.to_string(),
            message: format!("GitHub check returned HTTP {}", resp.status().as_u16()),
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
        };
    }

    let available = is_newer_version(CURRENT_VERSION, &tag);
    let message = if available {
        format!("Update available: {tag}")
    } else {
        format!("v{CURRENT_VERSION} (up to date)")
    };

    UpdateStatus {
        current_version: CURRENT_VERSION.to_string(),
        latest_version: Some(tag),
        update_available: available,
        release_url: html_url,
        message,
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
}
