use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tar::Archive;

use crate::error::{CoreError, Result};

pub const GITHUB_OWNER: &str = "GerardoIbarra";
pub const GITHUB_REPO: &str = "Tine";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ASSET_TARBALL: &str = "tine-app-linux-x86_64.tar.gz";
pub const ASSET_CHECKSUMS: &str = "SHA256SUMS";
pub const CHECK_INTERVAL_SECS: u64 = 60 * 60 * 24;

/// Metadata for an available newer release on GitHub Releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub release_url: String,
    pub tarball_url: Option<String>,
    pub checksums_url: Option<String>,
    pub notes: String,
    pub can_self_update: bool,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// Returns `true` when running inside a Flatpak sandbox.
pub fn is_running_in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Returns `true` if `candidate` is strictly newer than `current` using semver.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Ok(cur) = Version::parse(current.trim_start_matches('v')) else {
        return false;
    };
    let Ok(cand) = Version::parse(candidate.trim_start_matches('v')) else {
        return false;
    };
    cand > cur
}

/// Extract the SHA-256 hex digest for `asset_name` from a `SHA256SUMS` file.
pub fn parse_checksum_for_asset(checksums: &str, asset_name: &str) -> Option<String> {
    for line in checksums.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        let normalized_file = file.trim_start_matches('*');
        if normalized_file == asset_name && hash.len() == 64 {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Verify that `bytes` matches `expected_hex` (case-insensitive SHA-256).
pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> bool {
    let digest = Sha256::digest(bytes);
    let actual_hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    actual_hex == expected_hex.to_ascii_lowercase()
}

fn can_replace_current_exe() -> bool {
    if is_running_in_flatpak() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let probe = dir.join(".tine-update-probe");
    match fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn build_http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("Tine/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|err| CoreError::Update(err.to_string()))
}

/// Query GitHub Releases for a version newer than `current_version`.
pub async fn check_for_updates(current_version: &str) -> Result<Option<UpdateInfo>> {
    let client = build_http_client()?;
    let url = format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");

    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|err| CoreError::Update(err.to_string()))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }

    if !resp.status().is_success() {
        return Err(CoreError::Update(format!(
            "GitHub API respondió HTTP {}",
            resp.status()
        )));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|err| CoreError::Update(err.to_string()))?;

    if !is_newer_version(current_version, &release.tag_name) {
        return Ok(None);
    }

    let tarball_url = release
        .assets
        .iter()
        .find(|a| a.name == ASSET_TARBALL)
        .map(|a| a.browser_download_url.clone());

    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name == ASSET_CHECKSUMS)
        .map(|a| a.browser_download_url.clone());

    let can_self_update =
        tarball_url.is_some() && checksums_url.is_some() && can_replace_current_exe();

    Ok(Some(UpdateInfo {
        version: release.tag_name.trim_start_matches('v').to_string(),
        tag_name: release.tag_name,
        release_url: release.html_url,
        tarball_url,
        checksums_url,
        notes: release.body,
        can_self_update,
    }))
}

/// Download the release tarball, verify its SHA-256 digest, and atomically replace `current_exe`.
pub async fn download_and_apply_update(info: &UpdateInfo) -> Result<PathBuf> {
    if is_running_in_flatpak() {
        return Err(CoreError::Update(
            "En Flatpak las actualizaciones se gestionan desde GNOME Software / Flatpak."
                .to_string(),
        ));
    }

    let tarball_url = info
        .tarball_url
        .as_deref()
        .ok_or_else(|| CoreError::Update("el release no incluye binario Linux".to_string()))?;
    let checksums_url = info
        .checksums_url
        .as_deref()
        .ok_or_else(|| CoreError::Update("el release no incluye SHA256SUMS".to_string()))?;

    let client = build_http_client()?;

    let checksums_text = client
        .get(checksums_url)
        .send()
        .await
        .map_err(|err| CoreError::Update(err.to_string()))?
        .error_for_status()
        .map_err(|err| CoreError::Update(err.to_string()))?
        .text()
        .await
        .map_err(|err| CoreError::Update(err.to_string()))?;

    let expected_hash = parse_checksum_for_asset(&checksums_text, ASSET_TARBALL)
        .ok_or_else(|| CoreError::Update("no se encontró checksum para el binario".to_string()))?;

    let tarball_bytes = client
        .get(tarball_url)
        .send()
        .await
        .map_err(|err| CoreError::Update(err.to_string()))?
        .error_for_status()
        .map_err(|err| CoreError::Update(err.to_string()))?
        .bytes()
        .await
        .map_err(|err| CoreError::Update(err.to_string()))?;

    if !verify_sha256(&tarball_bytes, &expected_hash) {
        return Err(CoreError::Update(
            "la verificación SHA-256 falló; actualización cancelada".to_string(),
        ));
    }

    let exe_path = std::env::current_exe()?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| CoreError::Update("ruta de ejecutable inválida".to_string()))?;
    let staged_path = exe_dir.join(".tine-app.update");

    extract_binary_from_tarball(&tarball_bytes, &staged_path)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged_path, fs::Permissions::from_mode(0o755))?;
    }

    fs::rename(&staged_path, &exe_path)?;
    Ok(exe_path)
}

fn extract_binary_from_tarball(tarball_bytes: &[u8], dest: &Path) -> Result<()> {
    let decoder = GzDecoder::new(Cursor::new(tarball_bytes));
    let mut archive = Archive::new(decoder);

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        if path.file_name().and_then(|n| n.to_str()) == Some("tine-app") {
            entry.unpack(dest)?;
            return Ok(());
        }
    }

    Err(CoreError::Update(
        "el archivo descargado no contiene el binario 'tine-app'".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_correctly() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "invalid"));
    }

    #[test]
    fn parses_sha256sums_lines() {
        let content = "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  other.deb
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *tine-app-linux-x86_64.tar.gz
";
        let hash = parse_checksum_for_asset(content, ASSET_TARBALL);
        assert_eq!(
            hash.as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
    }

    #[test]
    fn verifies_sha256_correctly() {
        // SHA-256 of "tine"
        let expected = "7a1d8804e325e98a1960d2d705e9a3d52a8a5219d261a99c00fb4b0e305f4c84";
        let actual_digest = Sha256::digest(b"tine");
        let actual_hex: String = actual_digest.iter().map(|b| format!("{b:02x}")).collect();
        assert!(verify_sha256(b"tine", &actual_hex));
        assert!(!verify_sha256(b"other", expected));
    }
}
