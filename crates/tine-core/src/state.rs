use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

pub const MAX_RECENT_REPOS: usize = 10;

/// Persisted lightweight user state stored under `$XDG_CONFIG_HOME/tine/state.json`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub recent_repos: Vec<PathBuf>,
    #[serde(default)]
    pub last_update_check_unix: Option<u64>,
    #[serde(default)]
    pub dismissed_update_version: Option<String>,
    /// Folders scanned recursively to discover repositories for personal statistics.
    #[serde(default)]
    pub scan_roots: Vec<PathBuf>,
}

impl AppState {
    /// Record an opened repository at the front of `recent_repos`, deduplicating and capping length.
    pub fn record_repo(&mut self, path: PathBuf) {
        self.recent_repos.retain(|existing| existing != &path);
        self.recent_repos.insert(0, path);
        self.recent_repos.truncate(MAX_RECENT_REPOS);
    }

    /// Return the most recently opened repository path, if any.
    pub fn last_repo(&self) -> Option<&Path> {
        self.recent_repos.first().map(PathBuf::as_path)
    }

    /// Returns `true` if at least `interval_secs` have elapsed since the last update check.
    pub fn should_check_updates(&self, now_unix: u64, interval_secs: u64) -> bool {
        match self.last_update_check_unix {
            Some(last) => now_unix.saturating_sub(last) >= interval_secs,
            None => true,
        }
    }

    /// Current Unix timestamp in seconds.
    pub fn now_unix() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Resolve `$XDG_CONFIG_HOME/tine/state.json` with fallback to `$HOME/.config/tine/state.json`.
    pub fn default_state_path() -> Option<PathBuf> {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg).join("tine").join("state.json"));
        }
        env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("tine")
                .join("state.json")
        })
    }

    /// Load state from the default XDG path, falling back to an empty state on error.
    pub fn load() -> Self {
        match Self::default_state_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    /// Save state to the default XDG path.
    pub fn save(&self) -> Result<()> {
        if let Some(path) = Self::default_state_path() {
            self.save_to(&path)?;
        }
        Ok(())
    }

    /// Load state from an explicit file path, returning `Default` if missing or invalid.
    pub fn load_from(path: &Path) -> Self {
        let Ok(contents) = fs::read_to_string(path) else {
            return Self::default();
        };

        match serde_json::from_str::<Self>(&contents) {
            Ok(state) => state,
            Err(err) => {
                tracing::warn!(
                    %err,
                    path = %path.display(),
                    "failed to parse state.json; resetting"
                );
                Self::default()
            }
        }
    }

    /// Save state to an explicit file path, creating parent directories if needed.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|err| CoreError::State(err.to_string()))?;
        fs::write(path, json)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_repo_deduplicates_and_caps_list() {
        let mut state = AppState::default();
        for idx in 0..(MAX_RECENT_REPOS + 3) {
            state.record_repo(PathBuf::from(format!("/tmp/repo-{idx}")));
        }

        assert_eq!(state.recent_repos.len(), MAX_RECENT_REPOS);
        assert_eq!(
            state.last_repo(),
            Some(Path::new(&format!("/tmp/repo-{}", MAX_RECENT_REPOS + 2)))
        );

        let existing = PathBuf::from("/tmp/repo-5");
        state.record_repo(existing.clone());
        assert_eq!(state.last_repo(), Some(existing.as_path()));
        assert_eq!(
            state
                .recent_repos
                .iter()
                .filter(|p| **p == existing)
                .count(),
            1
        );
    }

    #[test]
    fn roundtrip_save_and_load_state() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let state_path = dir.path().join("tine").join("state.json");

        let mut original = AppState::default();
        original.record_repo(PathBuf::from("/home/dev/project-a"));
        original.record_repo(PathBuf::from("/home/dev/project-b"));
        original.last_update_check_unix = Some(1_700_000_000);
        original.dismissed_update_version = Some("0.2.0".to_string());
        original.save_to(&state_path).expect("save state");

        let loaded = AppState::load_from(&state_path);
        assert_eq!(loaded, original);
    }

    #[test]
    fn throttles_update_checks_by_interval() {
        let mut state = AppState::default();
        assert!(state.should_check_updates(1_000, 3_600));

        state.last_update_check_unix = Some(1_000);
        assert!(!state.should_check_updates(2_000, 3_600));
        assert!(state.should_check_updates(4_600, 3_600));
    }
}
