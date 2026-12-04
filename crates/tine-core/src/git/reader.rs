use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::error::{CoreError, Result};
use crate::model::{CommitSummary, RefInfo, RefKind, RepoSnapshot, RepoSummary};

/// Default upper bound of commits loaded in a single history pass.
pub const DEFAULT_COMMIT_LIMIT: usize = 500;

/// Fast, read-only repository access backed by `gix` (gitoxide).
#[derive(Debug)]
pub struct GitReader {
    repo: gix::Repository,
}

impl GitReader {
    /// Discover and open a Git repository starting from `path` (working tree or `.git`).
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path_ref = path.as_ref();
        let repo = gix::discover(path_ref).map_err(|source| CoreError::RepoDiscover {
            path: path_ref.to_path_buf(),
            source: Box::new(source),
        })?;
        Ok(Self { repo })
    }

    /// Return a basic summary of the repository (name, root path, current HEAD branch).
    pub fn summary(&self) -> Result<RepoSummary> {
        let root_path = self
            .repo
            .work_dir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.repo.git_dir().to_path_buf());

        let name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Repositorio")
            .to_string();

        let head_branch = self
            .repo
            .head_name()
            .map_err(|e| CoreError::HeadRead(e.to_string()))?
            .map(|full_name| full_name.shorten().to_string());

        Ok(RepoSummary {
            name,
            root_path,
            head_branch,
            is_bare: self.repo.is_bare(),
        })
    }

    /// Load summary, references, and up to `limit` commits in a single snapshot.
    pub fn snapshot(&self, limit: usize) -> Result<RepoSnapshot> {
        let summary = self.summary()?;
        let refs = self.list_refs()?;
        let (commits, has_more_commits) = self.list_commits_page(&refs, 0, limit)?;
        Ok(RepoSnapshot {
            summary,
            refs,
            commits,
            has_more_commits,
        })
    }

    /// List all local branches, remote-tracking branches, and tags.
    pub fn list_refs(&self) -> Result<Vec<RefInfo>> {
        let head_full_name = self
            .repo
            .head_name()
            .ok()
            .flatten()
            .map(|n| String::from_utf8_lossy(n.as_bstr().as_ref()).into_owned());

        let platform = self
            .repo
            .references()
            .map_err(|e| CoreError::HeadRead(e.to_string()))?;
        let iter = platform
            .all()
            .map_err(|e| CoreError::HeadRead(e.to_string()))?;

        let mut refs = Vec::new();
        for reference in iter {
            let Ok(mut r) = reference else {
                continue;
            };

            let full_name = String::from_utf8_lossy(r.name().as_bstr().as_ref()).into_owned();
            let short_name = String::from_utf8_lossy(r.name().shorten().as_ref()).into_owned();

            let kind = if full_name.starts_with("refs/heads/") {
                RefKind::LocalBranch
            } else if full_name.starts_with("refs/remotes/") {
                if short_name.ends_with("/HEAD") {
                    continue;
                }
                RefKind::RemoteBranch
            } else if full_name.starts_with("refs/tags/") {
                RefKind::Tag
            } else {
                continue;
            };

            let Ok(peeled_id) = r.peel_to_id_in_place() else {
                continue;
            };

            let is_head = head_full_name.as_deref() == Some(full_name.as_str());
            refs.push(RefInfo {
                name: short_name,
                full_name,
                kind,
                target_id: peeled_id.to_string(),
                is_head,
            });
        }

        refs.sort_by(|a, b| b.is_head.cmp(&a.is_head).then_with(|| a.name.cmp(&b.name)));

        Ok(refs)
    }

    /// Walk commits reachable from `HEAD` and all known branch/tag tips, sorted by commit time.
    pub fn list_commits(&self, refs: &[RefInfo], limit: usize) -> Result<Vec<CommitSummary>> {
        self.list_commits_page(refs, 0, limit).map(|(c, _)| c)
    }

    /// Walk a page of commits skipping `skip` entries and returning `(commits, has_more)`.
    pub fn list_commits_page(
        &self,
        refs: &[RefInfo],
        skip: usize,
        limit: usize,
    ) -> Result<(Vec<CommitSummary>, bool)> {
        let mut ref_map: HashMap<&str, Vec<RefInfo>> = HashMap::new();
        for r in refs {
            ref_map
                .entry(r.target_id.as_str())
                .or_default()
                .push(r.clone());
        }

        let mut seen_tips = HashSet::new();
        let mut tips = Vec::new();

        if let Ok(head_id) = self.repo.head_id() {
            let detached = head_id.detach();
            if seen_tips.insert(detached) {
                tips.push(detached);
            }
        }

        for r in refs {
            if let Ok(oid) = gix::ObjectId::from_hex(r.target_id.as_bytes()) {
                if let Ok(obj) = self.repo.find_object(oid) {
                    if let Ok(commit) = obj.peel_to_commit() {
                        let cid = commit.id;
                        if seen_tips.insert(cid) {
                            tips.push(cid);
                        }
                    }
                }
            }
        }

        if tips.is_empty() {
            return Ok((Vec::new(), false));
        }

        let walk = self
            .repo
            .rev_walk(tips)
            .sorting(gix::revision::walk::Sorting::ByCommitTime(
                Default::default(),
            ))
            .all()
            .map_err(|e| CoreError::HeadRead(e.to_string()))?;

        let mut commits = Vec::new();
        for info in walk.skip(skip).take(limit.saturating_add(1)) {
            let Ok(info) = info else {
                continue;
            };
            let Ok(commit) = info.object() else {
                continue;
            };

            let id = commit.id().to_string();
            let short_id = id.chars().take(7).collect();

            let raw_msg = commit
                .message_raw()
                .map(|m| String::from_utf8_lossy(m.as_ref()).into_owned())
                .unwrap_or_default();
            let summary = raw_msg
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_string();
            let body = raw_msg.trim().to_string();

            let (author_name, author_email) = commit
                .author()
                .map(|sig| {
                    (
                        String::from_utf8_lossy(sig.name.as_ref()).into_owned(),
                        String::from_utf8_lossy(sig.email.as_ref()).into_owned(),
                    )
                })
                .unwrap_or_default();

            let (committer_name, committer_email) = commit
                .committer()
                .map(|sig| {
                    (
                        String::from_utf8_lossy(sig.name.as_ref()).into_owned(),
                        String::from_utf8_lossy(sig.email.as_ref()).into_owned(),
                    )
                })
                .unwrap_or_default();

            let timestamp = commit.time().map(|t| t.seconds).unwrap_or(0);
            let parent_ids = commit.parent_ids().map(|pid| pid.to_string()).collect();
            let commit_refs = ref_map.get(id.as_str()).cloned().unwrap_or_default();

            commits.push(CommitSummary {
                id,
                short_id,
                summary,
                body,
                author_name,
                author_email,
                committer_name,
                committer_email,
                timestamp,
                parent_ids,
                refs: commit_refs,
            });
        }

        let has_more = commits.len() > limit;
        if has_more {
            commits.truncate(limit);
        }

        Ok((commits, has_more))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn opens_fresh_git_repo_and_reads_summary() {
        let dir = tempfile::tempdir().expect("create temp dir");
        gix::init(dir.path()).expect("init git repo");

        let reader = GitReader::open(dir.path()).expect("open repo");
        let summary = reader.summary().expect("read summary");

        assert!(!summary.is_bare);
        assert_eq!(summary.root_path, dir.path());
        assert!(summary.head_branch.is_some());
    }

    #[test]
    fn fails_cleanly_on_non_repo_directory() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let err = GitReader::open(dir.path()).unwrap_err();
        assert!(matches!(err, CoreError::RepoDiscover { .. }));
    }

    #[test]
    fn reads_commits_and_refs_from_repo() {
        let dir = tempfile::tempdir().expect("create temp dir");
        gix::init(dir.path()).expect("init git repo");

        std::fs::write(dir.path().join("README.md"), "# hello\n").expect("write file");

        let status = Command::new("git")
            .current_dir(dir.path())
            .args(["add", "README.md"])
            .status()
            .expect("git add");
        assert!(status.success());

        let status = Command::new("git")
            .current_dir(dir.path())
            .args([
                "-c",
                "user.name=Test Dev",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "feat: initial commit",
            ])
            .status()
            .expect("git commit");
        assert!(status.success());

        let reader = GitReader::open(dir.path()).expect("open repo");
        let snapshot = reader.snapshot(50).expect("load snapshot");

        assert_eq!(snapshot.commits.len(), 1);
        assert_eq!(snapshot.commits[0].summary, "feat: initial commit");
        assert_eq!(snapshot.commits[0].author_name, "Test Dev");
        assert!(!snapshot.refs.is_empty());
        assert!(!snapshot.commits[0].refs.is_empty());
        assert!(!snapshot.has_more_commits);
    }

    #[test]
    fn list_commits_page_paginates_history() {
        let dir = tempfile::tempdir().expect("create temp dir");
        gix::init(dir.path()).expect("init git repo");

        for (file, msg) in [("a.txt", "first commit"), ("b.txt", "second commit")] {
            std::fs::write(dir.path().join(file), msg).expect("write file");
            assert!(Command::new("git")
                .current_dir(dir.path())
                .args(["add", file])
                .status()
                .expect("git add")
                .success());
            assert!(Command::new("git")
                .current_dir(dir.path())
                .args([
                    "-c",
                    "user.name=Test Dev",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-m",
                    msg,
                ])
                .status()
                .expect("git commit")
                .success());
        }

        let reader = GitReader::open(dir.path()).expect("open repo");
        let refs = reader.list_refs().expect("list refs");

        let (page1, has_more1) = reader.list_commits_page(&refs, 0, 1).expect("page 1");
        assert_eq!(page1.len(), 1);
        assert!(has_more1);

        let (page2, has_more2) = reader.list_commits_page(&refs, 1, 10).expect("page 2");
        assert_eq!(page2.len(), 1);
        assert!(!has_more2);
        assert_ne!(page1[0].id, page2[0].id);
    }
}
