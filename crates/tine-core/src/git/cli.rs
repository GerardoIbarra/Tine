use tokio::process::Command;

use crate::error::{CoreError, Result};

/// Wrapper around the system `git` binary for write & network operations.
///
/// Using the system `git` CLI guarantees automatic compatibility with `ssh-agent`,
/// GPG signing, credential helpers, hooks, and the user's `.gitconfig`.
#[derive(Debug, Default, Clone)]
pub struct GitCliRunner;

impl GitCliRunner {
    pub fn new() -> Self {
        Self
    }

    /// Verify that `git` is available in `PATH` and return its version string.
    pub async fn version(&self) -> Result<String> {
        let output = Command::new("git").arg("--version").output().await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
}
