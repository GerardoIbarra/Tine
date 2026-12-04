use std::path::Path;

use tokio::process::Command;

use crate::error::{CoreError, Result};
use crate::model::{ChangedFile, CommitDetail, FileChangeStatus};
use crate::stats::{parse_stats_log, StatsCommitEntry};

/// Wrapper around the system `git` binary for write, network, and patch operations.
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

    /// Load changed files (`--name-status`) and unified diff (`--patch`) for a commit.
    pub async fn commit_detail(&self, repo_root: &Path, commit_id: &str) -> Result<CommitDetail> {
        let files_out = Command::new("git")
            .current_dir(repo_root)
            .args([
                "show",
                "--no-color",
                "--format=",
                "--name-status",
                "--first-parent",
                "-M",
                commit_id,
            ])
            .output()
            .await?;

        if !files_out.status.success() {
            let stderr = String::from_utf8_lossy(&files_out.stderr);
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }

        let files = parse_name_status(&String::from_utf8_lossy(&files_out.stdout));

        let diff_out = Command::new("git")
            .current_dir(repo_root)
            .args([
                "show",
                "--no-color",
                "--format=",
                "--patch",
                "--first-parent",
                "-M",
                commit_id,
            ])
            .output()
            .await?;

        if !diff_out.status.success() {
            let stderr = String::from_utf8_lossy(&diff_out.stderr);
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }

        let diff = String::from_utf8_lossy(&diff_out.stdout).into_owned();

        Ok(CommitDetail {
            commit_id: commit_id.to_string(),
            files,
            diff,
        })
    }

    /// Load lightweight commit metadata across the full repository history for statistics.
    pub async fn repo_stats_entries(&self, repo_root: &Path) -> Result<Vec<StatsCommitEntry>> {
        let output = Command::new("git")
            .current_dir(repo_root)
            .args([
                "log",
                "--all",
                "--no-color",
                "--date=raw",
                "--format=%H%x1f%an%x1f%ae%x1f%ad%x1f%P",
            ])
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // Empty/unborn repositories have no commits yet.
            if stderr.contains("does not have any commits yet") {
                return Ok(Vec::new());
            }
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }

        Ok(parse_stats_log(&String::from_utf8_lossy(&output.stdout)))
    }
}

fn parse_name_status(output: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(code) = parts.next() else {
            continue;
        };
        let path = match (parts.next(), parts.next()) {
            (Some(old_path), Some(new_path)) => format!("{old_path} -> {new_path}"),
            (Some(single), None) => single.to_string(),
            _ => continue,
        };
        files.push(ChangedFile {
            status: FileChangeStatus::from_git_code(code),
            path,
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_name_status_lines() {
        let sample = "A\tsrc/main.rs\nM\tREADME.md\nR100\told.rs\tnew.rs\nD\tlegacy.txt\n";
        let files = parse_name_status(sample);

        assert_eq!(files.len(), 4);
        assert_eq!(files[0].status, FileChangeStatus::Added);
        assert_eq!(files[0].path, "src/main.rs");
        assert_eq!(files[1].status, FileChangeStatus::Modified);
        assert_eq!(files[2].status, FileChangeStatus::Renamed);
        assert_eq!(files[2].path, "old.rs -> new.rs");
        assert_eq!(files[3].status, FileChangeStatus::Deleted);
    }
}
