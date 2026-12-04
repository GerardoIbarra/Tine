use std::path::PathBuf;

/// High-level summary of an opened Git repository (Fase 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSummary {
    /// Display name derived from the repository root directory.
    pub name: String,
    /// Root path of the working tree (or `.git` dir for bare repos).
    pub root_path: PathBuf,
    /// Current branch name if HEAD is symbolic, or `None` if detached / unborn.
    pub head_branch: Option<String>,
    /// Whether the repository is bare.
    pub is_bare: bool,
}
