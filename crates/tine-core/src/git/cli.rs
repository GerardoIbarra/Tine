use std::fs;
use std::path::Path;

use tokio::process::Command;

use crate::error::{CoreError, Result};
use crate::model::{ChangedFile, CommitDetail, FileChangeStatus, WorkingFile, WorkingTreeStatus};
use crate::stats::{
    parse_numstat_log, parse_stats_log, primary_language_from_files, StatsCommitEntry,
};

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

    /// Load full-history commits with `--numstat` (lines +/- and languages) for personal stats.
    pub async fn personal_stats_entries(&self, repo_root: &Path) -> Result<Vec<StatsCommitEntry>> {
        let output = Command::new("git")
            .current_dir(repo_root)
            .args([
                "log",
                "--all",
                "--no-color",
                "--numstat",
                "--no-renames",
                "--date=raw",
                "--format=%x1e%H%x1f%an%x1f%ae%x1f%ad%x1f%P",
            ])
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("does not have any commits yet") {
                return Ok(Vec::new());
            }
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }

        Ok(parse_numstat_log(&String::from_utf8_lossy(&output.stdout)))
    }

    /// Detect the dominant language of the repository from tracked files (`git ls-files`).
    pub async fn primary_language(&self, repo_root: &Path) -> Option<String> {
        let output = Command::new("git")
            .current_dir(repo_root)
            .args(["ls-files"])
            .output()
            .await
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        primary_language_from_files(text.lines())
    }

    /// Return staged and unstaged/untracked changes via `git status --porcelain=v1 -uall`.
    pub async fn working_tree_status(&self, repo_root: &Path) -> Result<WorkingTreeStatus> {
        let output = Command::new("git")
            .current_dir(repo_root)
            .args(["status", "--porcelain=v1", "-uall"])
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }

        Ok(parse_porcelain_status(&String::from_utf8_lossy(
            &output.stdout,
        )))
    }

    /// Load the unified diff for a single staged, unstaged, or untracked file.
    pub async fn working_file_diff(
        &self,
        repo_root: &Path,
        file_path: &str,
        staged: bool,
        is_untracked: bool,
    ) -> Result<String> {
        if is_untracked && !staged {
            let full_path = repo_root.join(file_path);
            let bytes = fs::read(&full_path)?;
            const MAX_PREVIEW_BYTES: usize = 256 * 1024;
            let truncated = bytes.len() > MAX_PREVIEW_BYTES;
            let slice = if truncated {
                &bytes[..MAX_PREVIEW_BYTES]
            } else {
                &bytes[..]
            };
            if slice.contains(&0) {
                return Ok(format!("Binary files /dev/null and b/{file_path} differ\n"));
            }
            let text = String::from_utf8_lossy(slice);
            let line_count = text.lines().count();
            let mut out = format!(
                "diff --git a/{file_path} b/{file_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{file_path}\n@@ -0,0 +1,{line_count} @@\n"
            );
            for line in text.lines() {
                out.push('+');
                out.push_str(line);
                out.push('\n');
            }
            if truncated {
                out.push_str("+... (archivo truncado a 256 KB para vista previa)\n");
            }
            return Ok(out);
        }

        let mut args = vec!["diff", "--no-color"];
        if staged {
            args.push("--cached");
        }
        args.push("--");
        args.push(file_path);

        let output = Command::new("git")
            .current_dir(repo_root)
            .args(&args)
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CoreError::GitCli(stderr.trim().to_string()));
        }

        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub async fn stage_file(&self, repo_root: &Path, file_path: &str) -> Result<()> {
        run_git_checked(repo_root, &["add", "--", file_path]).await
    }

    pub async fn stage_all(&self, repo_root: &Path) -> Result<()> {
        run_git_checked(repo_root, &["add", "-A"]).await
    }

    pub async fn unstage_file(&self, repo_root: &Path, file_path: &str) -> Result<()> {
        let res = run_git_checked(repo_root, &["restore", "--staged", "--", file_path]).await;
        if res.is_ok() {
            return Ok(());
        }
        // Fallback for unborn HEAD (initial commit before HEAD exists).
        run_git_checked(repo_root, &["rm", "--cached", "--", file_path]).await
    }

    pub async fn unstage_all(&self, repo_root: &Path) -> Result<()> {
        let res = run_git_checked(repo_root, &["reset", "HEAD"]).await;
        if res.is_ok() {
            return Ok(());
        }
        run_git_checked(repo_root, &["rm", "--cached", "-r", "."]).await
    }

    pub async fn discard_file(
        &self,
        repo_root: &Path,
        file_path: &str,
        is_untracked: bool,
    ) -> Result<()> {
        if is_untracked {
            run_git_checked(repo_root, &["clean", "-f", "--", file_path]).await
        } else {
            run_git_checked(repo_root, &["checkout", "--", file_path]).await
        }
    }

    pub async fn create_commit(&self, repo_root: &Path, message: &str, amend: bool) -> Result<()> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(CoreError::GitCli(
                "el mensaje del commit no puede estar vacío".to_string(),
            ));
        }
        if amend {
            run_git_checked(repo_root, &["commit", "--amend", "-m", trimmed]).await
        } else {
            run_git_checked(repo_root, &["commit", "-m", trimmed]).await
        }
    }

    pub async fn checkout(&self, repo_root: &Path, target: &str) -> Result<()> {
        run_git_checked(repo_root, &["checkout", target]).await
    }

    pub async fn create_branch(
        &self,
        repo_root: &Path,
        name: &str,
        start_point: &str,
    ) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::GitCli(
                "el nombre de la rama no puede estar vacío".to_string(),
            ));
        }
        run_git_checked(repo_root, &["checkout", "-b", trimmed, start_point]).await
    }

    pub async fn delete_branch(&self, repo_root: &Path, name: &str) -> Result<()> {
        run_git_checked(repo_root, &["branch", "-d", name]).await
    }

    pub async fn create_tag(&self, repo_root: &Path, name: &str, target: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::GitCli(
                "el nombre del tag no puede estar vacío".to_string(),
            ));
        }
        run_git_checked(repo_root, &["tag", trimmed, target]).await
    }

    pub async fn cherry_pick(&self, repo_root: &Path, commit_id: &str) -> Result<()> {
        run_git_checked(repo_root, &["cherry-pick", commit_id]).await
    }

    /// Resolve the HTTPS web URL of the `origin` remote (if it points to GitHub/GitLab/Bitbucket).
    pub async fn remote_web_url(&self, repo_root: &Path) -> Option<String> {
        let output = Command::new("git")
            .current_dir(repo_root)
            .args(["remote", "get-url", "origin"])
            .output()
            .await
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let raw = String::from_utf8_lossy(&output.stdout);
        normalize_remote_web_url(raw.trim())
    }

    /// Read global Git `user.name` and `user.email` to prefill personal statistics identity.
    pub async fn global_user_identity(&self) -> Vec<String> {
        let mut terms = Vec::new();
        for key in ["user.email", "user.name"] {
            if let Ok(output) = Command::new("git")
                .args(["config", "--global", "--get", key])
                .output()
                .await
            {
                if output.status.success() {
                    let val = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !val.is_empty()
                        && !terms.iter().any(|t: &String| t.eq_ignore_ascii_case(&val))
                    {
                        terms.push(val);
                    }
                }
            }
        }
        terms
    }
}

async fn run_git_checked(repo_root: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .current_dir(repo_root)
        .args(args)
        .output()
        .await?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let msg = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else {
            stdout.trim().to_string()
        };
        return Err(CoreError::GitCli(msg));
    }
    Ok(())
}

/// Convert a Git remote URL (SSH or HTTPS) into a browsable HTTPS repository URL.
pub fn normalize_remote_web_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    let cleaned = if let Some(rest) = trimmed.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        format!("https://{host}/{path}")
    } else if let Some(rest) = trimmed.strip_prefix("ssh://git@") {
        format!("https://{rest}")
    } else if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else {
        return None;
    };

    Some(cleaned.strip_suffix(".git").unwrap_or(&cleaned).to_string())
}

/// Parse `git status --porcelain=v1` lines into staged and unstaged lists.
pub fn parse_porcelain_status(output: &str) -> WorkingTreeStatus {
    let mut status = WorkingTreeStatus::default();
    for line in output.lines() {
        if line.len() < 4 {
            continue;
        }
        let bytes = line.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let raw_path = &line[3..];
        let path = unquote_git_path(raw_path);
        // For renames (`old -> new`), keep the destination path for git commands.
        let effective_path = path
            .rsplit_once(" -> ")
            .map(|(_, new_p)| new_p.to_string())
            .unwrap_or(path);

        if x == '?' && y == '?' {
            status.unstaged.push(WorkingFile {
                path: effective_path,
                status: FileChangeStatus::Added,
                is_untracked: true,
            });
            continue;
        }

        if x != ' ' && x != '?' {
            status.staged.push(WorkingFile {
                path: effective_path.clone(),
                status: FileChangeStatus::from_git_code(&x.to_string()),
                is_untracked: false,
            });
        }
        if y != ' ' && y != '?' {
            status.unstaged.push(WorkingFile {
                path: effective_path,
                status: FileChangeStatus::from_git_code(&y.to_string()),
                is_untracked: false,
            });
        }
    }
    status
}

fn unquote_git_path(raw: &str) -> String {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        raw[1..raw.len() - 1].to_string()
    } else {
        raw.to_string()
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

    #[test]
    fn parses_porcelain_status_into_staged_and_unstaged() {
        let sample = "M  src/a.rs\n M src/b.rs\nMM src/both.rs\n?? new_file.txt\nD  removed.rs\n";
        let st = parse_porcelain_status(sample);

        assert_eq!(st.staged.len(), 3);
        assert_eq!(st.unstaged.len(), 3);
        assert_eq!(st.staged[0].path, "src/a.rs");
        assert_eq!(st.unstaged[0].path, "src/b.rs");
        assert!(st.unstaged[2].is_untracked);
        assert_eq!(st.unstaged[2].path, "new_file.txt");
    }

    #[test]
    fn normalizes_ssh_and_https_remote_urls() {
        assert_eq!(
            normalize_remote_web_url("git@github.com:GerardoIbarra/Tine.git").as_deref(),
            Some("https://github.com/GerardoIbarra/Tine")
        );
        assert_eq!(
            normalize_remote_web_url("https://github.com/GerardoIbarra/Tine.git").as_deref(),
            Some("https://github.com/GerardoIbarra/Tine")
        );
    }
}
