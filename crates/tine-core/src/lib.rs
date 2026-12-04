//! `tine-core`: Pure Rust Git & commit-graph engine with zero UI dependencies.

pub mod avatar;
pub mod diff;
pub mod error;
pub mod git;
pub mod graph;
pub mod model;
pub mod service;
pub mod state;
pub mod stats;
pub mod updater;
pub mod watcher;

pub use diff::{parse_side_by_side_diff, DiffLineKind, DiffSideLine, SideBySideRow};
pub use error::{CoreError, Result};
pub use git::reader::GitReader;
pub use graph::{compute_graph_layout, GraphEdge, GraphRowLayout};
pub use model::{
    ChangedFile, CommitDetail, CommitSummary, FileChangeStatus, RefInfo, RefKind, RepoSnapshot,
    RepoSummary, WorkingFile, WorkingTreeStatus,
};
pub use service::{RepoCommand, RepoEvent, RepoHandle, RepoService};
pub use state::AppState;
pub use stats::{
    compute_personal_stats, compute_repo_stats, list_contributors, ChartBucket, ContributorStat,
    DateRangePreset, PersonalRepoBreakdown, PersonalStatsReport, RepoStatsReport, StatsCommitEntry,
    StatsFilter,
};
pub use updater::{UpdateInfo, CHECK_INTERVAL_SECS, CURRENT_VERSION};
