//! `tine-core`: Pure Rust Git & commit-graph engine with zero UI dependencies.

pub mod avatar;
pub mod diff;
pub mod error;
pub mod git;
pub mod github;
pub mod graph;
pub mod model;
pub mod service;
pub mod state;
pub mod stats;
pub mod updater;
pub mod watcher;

pub use diff::{parse_side_by_side_diff, DiffLineKind, DiffSideLine, SideBySideRow};
pub use error::{CoreError, Result};
pub use git::reader::{GitReader, DEFAULT_COMMIT_LIMIT};
pub use github::GithubProfile;
pub use graph::{compute_graph_layout, GraphEdge, GraphLayoutEngine, GraphRowLayout};
pub use model::{
    ChangedFile, CommitDetail, CommitSummary, FileChangeStatus, RefInfo, RefKind, RepoSnapshot,
    RepoSummary, WorkingFile, WorkingTreeStatus,
};
pub use service::{RepoCommand, RepoEvent, RepoHandle, RepoService};
pub use state::AppState;
pub use stats::{
    calendar_weekly_curve, compute_personal_stats, compute_repo_stats, discover_git_repos,
    list_contributors, ymd_from_day_index, ChartBucket, ContributionCalendar, ContributorStat,
    DateRangePreset, LanguageShare, PersonalRepoBreakdown, PersonalRepoData, PersonalStatsReport,
    RepoStatsReport, StatsCommitEntry, StatsFilter,
};
pub use updater::{UpdateInfo, CHECK_INTERVAL_SECS, CURRENT_VERSION};
