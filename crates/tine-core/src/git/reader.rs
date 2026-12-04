use std::path::Path;

use crate::error::{CoreError, Result};
use crate::model::RepoSummary;

/// Fast, read-only repository access backed by `gix` (gitoxide).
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
