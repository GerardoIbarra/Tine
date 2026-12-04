use std::path::PathBuf;

/// High-level summary of an opened Git repository.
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

/// Classification of a Git reference shown in the sidebar and commit badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefKind {
    LocalBranch,
    RemoteBranch,
    Tag,
}

/// A local branch, remote-tracking branch, or tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefInfo {
    pub name: String,
    pub full_name: String,
    pub kind: RefKind,
    pub target_id: String,
    pub is_head: bool,
}

/// A single commit entry for the history list and inspector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub id: String,
    pub short_id: String,
    pub summary: String,
    pub body: String,
    pub author_name: String,
    pub author_email: String,
    pub committer_name: String,
    pub committer_email: String,
    pub timestamp: i64,
    pub parent_ids: Vec<String>,
    pub refs: Vec<RefInfo>,
}

/// Combined read-only snapshot loaded when opening or refreshing a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSnapshot {
    pub summary: RepoSummary,
    pub refs: Vec<RefInfo>,
    pub commits: Vec<CommitSummary>,
    pub has_more_commits: bool,
}

/// Change type for a file touched by a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Other(String),
}

impl FileChangeStatus {
    pub fn from_git_code(code: &str) -> Self {
        match code.chars().next() {
            Some('A') => Self::Added,
            Some('M') => Self::Modified,
            Some('D') => Self::Deleted,
            Some('R') => Self::Renamed,
            Some('C') => Self::Copied,
            _ => Self::Other(code.to_string()),
        }
    }

    pub fn short_label(&self) -> &str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::Other(code) => code.as_str(),
        }
    }
}

/// A file modified in a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub status: FileChangeStatus,
    pub path: String,
}

/// Detailed view of a selected commit (changed files + unified diff patch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetail {
    pub commit_id: String,
    pub files: Vec<ChangedFile>,
    pub diff: String,
}

/// A file entry in the working tree (either staged in the index or unstaged in the worktree).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingFile {
    pub path: String,
    pub status: FileChangeStatus,
    pub is_untracked: bool,
}

/// Snapshot of staged and unstaged changes in the repository working tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkingTreeStatus {
    pub staged: Vec<WorkingFile>,
    pub unstaged: Vec<WorkingFile>,
}

impl WorkingTreeStatus {
    pub fn total_changes(&self) -> usize {
        self.staged.len() + self.unstaged.len()
    }
}
