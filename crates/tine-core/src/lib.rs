//! `tine-core`: Pure Rust Git & commit-graph engine with zero UI dependencies.

pub mod error;
pub mod git;
pub mod graph;
pub mod model;
pub mod service;
pub mod state;
pub mod watcher;

pub use error::{CoreError, Result};
pub use git::reader::GitReader;
pub use model::RepoSummary;
pub use service::{RepoCommand, RepoEvent, RepoHandle, RepoService};
pub use state::AppState;
