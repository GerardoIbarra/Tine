//! Background author avatar resolution with XDG disk caching.
//!
//! Resolves images for GitHub noreply addresses and Gravatar (SHA-256), caching results
//! under `$XDG_CACHE_HOME/tine/avatars/` so repeated opens are instant and offline-safe.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

const MISSING_TTL_SECS: u64 = 7 * 24 * 60 * 60;
const REQUEST_TIMEOUT_SECS: u64 = 5;

/// Normalize an email and compute its lowercase hex SHA-256 hash.
pub fn email_hash(email: &str) -> String {
    let normalized = email.trim().to_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Resolve `$XDG_CACHE_HOME/tine/avatars` with fallback to `$HOME/.cache/tine/avatars`.
pub fn default_cache_dir() -> Option<PathBuf> {
    if let Some(xdg) = env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("tine").join("avatars"));
    }
    env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
        PathBuf::from(home)
            .join(".cache")
            .join("tine")
            .join("avatars")
    })
}

/// Build the remote avatar URL for a given author email.
///
/// - GitHub noreply addresses (`12345+user@users.noreply.github.com` or `user@users.noreply.github.com`)
///   resolve to GitHub's avatar endpoint.
/// - All other valid emails resolve to Gravatar's SHA-256 endpoint with `d=404` so missing avatars
///   fall back cleanly to `Adw.Avatar` initials.
pub fn avatar_url_for_email(email: &str) -> Option<String> {
    let normalized = email.trim().to_lowercase();
    if normalized.is_empty() || !normalized.contains('@') {
        return None;
    }

    if let Some(local_part) = normalized.strip_suffix("@users.noreply.github.com") {
        if let Some((id_part, _)) = local_part.split_once('+') {
            if !id_part.is_empty() && id_part.chars().all(|c| c.is_ascii_digit()) {
                return Some(format!(
                    "https://avatars.githubusercontent.com/u/{id_part}?s=64"
                ));
            }
        }
        if !local_part.is_empty() {
            return Some(format!("https://github.com/{local_part}.png?size=64"));
        }
    }

    let hash = email_hash(&normalized);
    Some(format!("https://gravatar.com/avatar/{hash}?s=64&d=404"))
}

/// Load a cached avatar or fetch it asynchronously if not cached.
/// Returns `None` when no image exists or when offline.
pub async fn fetch_avatar_bytes(email: &str) -> Option<Vec<u8>> {
    let url = avatar_url_for_email(email)?;
    let hash = email_hash(email);
    let cache_dir = default_cache_dir();

    if let Some(ref dir) = cache_dir {
        let img_path = dir.join(format!("{hash}.img"));
        if let Ok(bytes) = fs::read(&img_path) {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }

        let missing_path = dir.join(format!("{hash}.none"));
        if is_fresh_marker(&missing_path, MISSING_TTL_SECS) {
            return None;
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .user_agent("Tine-Git-Client")
        .build()
        .ok()?;

    let response = client.get(&url).send().await.ok()?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        if let Some(ref dir) = cache_dir {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(dir.join(format!("{hash}.none")), b"");
        }
        return None;
    }

    if !response.status().is_success() {
        return None;
    }

    let is_image = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("image/"));
    if !is_image {
        return None;
    }

    let bytes = response.bytes().await.ok()?.to_vec();
    if bytes.is_empty() {
        return None;
    }

    if let Some(ref dir) = cache_dir {
        let _ = fs::create_dir_all(dir);
        let _ = fs::write(dir.join(format!("{hash}.img")), &bytes);
    }

    Some(bytes)
}

fn is_fresh_marker(path: &PathBuf, ttl_secs: u64) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .map(|elapsed| elapsed.as_secs() < ttl_secs)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_github_noreply_with_numeric_id() {
        let url = avatar_url_for_email("123456+gerardo@users.noreply.github.com");
        assert_eq!(
            url.as_deref(),
            Some("https://avatars.githubusercontent.com/u/123456?s=64")
        );
    }

    #[test]
    fn resolves_gravatar_sha256_url() {
        let url = avatar_url_for_email("  Alice@Example.com ").unwrap();
        assert!(url.starts_with("https://gravatar.com/avatar/"));
        assert!(url.ends_with("?s=64&d=404"));
    }

    #[test]
    fn rejects_empty_or_invalid_email() {
        assert!(avatar_url_for_email("").is_none());
        assert!(avatar_url_for_email("not-an-email").is_none());
    }
}
