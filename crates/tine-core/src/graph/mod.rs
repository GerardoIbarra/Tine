//! Commit graph lane-assignment engine (Fase 2).
//!
//! Each commit row receives a precomputed `GraphRowLayout` here so `tine-ui`
//! only paints primitives via `gtk::Snapshot` inside a virtualized `GtkListView`.

use crate::model::CommitSummary;

/// A directed edge segment within the top or bottom half of a single commit row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphEdge {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_index: usize,
}

/// Precomputed graph geometry for one commit row in the history list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRowLayout {
    /// Horizontal lane index where this commit's node dot is drawn.
    pub lane: usize,
    /// Palette index for this commit's node dot.
    pub color_index: usize,
    /// Line segments from the top edge of the row (`y = 0`) to vertical center (`y = h/2`).
    pub top_edges: Vec<GraphEdge>,
    /// Line segments from vertical center (`y = h/2`) to the bottom edge (`y = h`).
    pub bottom_edges: Vec<GraphEdge>,
    /// Number of lanes spanned by this row.
    pub lane_count: usize,
    /// Whether this commit has more than one parent (merge commit).
    pub is_merge: bool,
}

#[derive(Debug, Clone)]
struct ActiveLane {
    expected_commit_id: String,
    color_index: usize,
}

/// Stateful commit-graph lane-assignment engine supporting incremental batch loading.
///
/// Continuity guarantee: every `to_lane` in row `i`'s `bottom_edges` matches a `from_lane`
/// in row `i + 1`'s `top_edges`, even across separate `push_batch` calls.
#[derive(Debug, Default, Clone)]
pub struct GraphLayoutEngine {
    active_lanes: Vec<Option<ActiveLane>>,
    next_color: usize,
}

impl GraphLayoutEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compute graph rows for the next batch of commits in topological order (newest first).
    pub fn push_batch(&mut self, commits: &[CommitSummary]) -> Vec<GraphRowLayout> {
        let mut rows = Vec::with_capacity(commits.len());

        for commit in commits {
            let mut top_edges = Vec::new();
            let mut bottom_edges = Vec::new();

            // 1. Find all active lanes expecting this commit.
            let matching_lanes: Vec<usize> = self
                .active_lanes
                .iter()
                .enumerate()
                .filter_map(|(idx, slot)| {
                    slot.as_ref()
                        .filter(|lane| lane.expected_commit_id == commit.id)
                        .map(|_| idx)
                })
                .collect();

            let (commit_lane, commit_color) = if let Some(&primary_lane) = matching_lanes.first() {
                let color = self.active_lanes[primary_lane]
                    .as_ref()
                    .map(|l| l.color_index)
                    .unwrap_or(0);

                // Every currently active lane enters the top of this row.
                for (idx, slot) in self.active_lanes.iter().enumerate() {
                    if let Some(lane) = slot {
                        if lane.expected_commit_id == commit.id {
                            top_edges.push(GraphEdge {
                                from_lane: idx,
                                to_lane: primary_lane,
                                color_index: lane.color_index,
                            });
                        } else {
                            top_edges.push(GraphEdge {
                                from_lane: idx,
                                to_lane: idx,
                                color_index: lane.color_index,
                            });
                        }
                    }
                }

                // Vacate all lanes that converged on this commit.
                for idx in matching_lanes {
                    self.active_lanes[idx] = None;
                }

                (primary_lane, color)
            } else {
                // New branch tip (not expected by any child above).
                for (idx, slot) in self.active_lanes.iter().enumerate() {
                    if let Some(lane) = slot {
                        top_edges.push(GraphEdge {
                            from_lane: idx,
                            to_lane: idx,
                            color_index: lane.color_index,
                        });
                    }
                }

                let lane_idx = allocate_lane(&mut self.active_lanes);
                let color = self.next_color;
                self.next_color = self.next_color.wrapping_add(1);
                (lane_idx, color)
            };

            // 2. All remaining active lanes pass straight through the bottom half.
            for (idx, slot) in self.active_lanes.iter().enumerate() {
                if let Some(lane) = slot {
                    bottom_edges.push(GraphEdge {
                        from_lane: idx,
                        to_lane: idx,
                        color_index: lane.color_index,
                    });
                }
            }

            // 3. Route outgoing edges from `commit_lane` to each parent.
            for (parent_idx, parent_id) in commit.parent_ids.iter().enumerate() {
                let existing_lane = self.active_lanes.iter().position(|slot| {
                    slot.as_ref()
                        .is_some_and(|lane| lane.expected_commit_id == *parent_id)
                });

                if parent_idx == 0 {
                    // Keep the main line straight if any existing lane for this parent is further right;
                    // the rightward lane will curve back cleanly when we reach `parent_id`.
                    if let Some(target_lane) = existing_lane.filter(|&l| l <= commit_lane) {
                        bottom_edges.push(GraphEdge {
                            from_lane: commit_lane,
                            to_lane: target_lane,
                            color_index: commit_color,
                        });
                    } else {
                        self.active_lanes[commit_lane] = Some(ActiveLane {
                            expected_commit_id: parent_id.clone(),
                            color_index: commit_color,
                        });
                        bottom_edges.push(GraphEdge {
                            from_lane: commit_lane,
                            to_lane: commit_lane,
                            color_index: commit_color,
                        });
                    }
                } else if let Some(target_lane) = existing_lane {
                    let edge_color = self.active_lanes[target_lane]
                        .as_ref()
                        .map(|l| l.color_index)
                        .unwrap_or(commit_color);
                    bottom_edges.push(GraphEdge {
                        from_lane: commit_lane,
                        to_lane: target_lane,
                        color_index: edge_color,
                    });
                } else {
                    // Merge parent opens a new lane with a distinct color.
                    let new_lane = allocate_lane(&mut self.active_lanes);
                    let branch_color = self.next_color;
                    self.next_color = self.next_color.wrapping_add(1);
                    self.active_lanes[new_lane] = Some(ActiveLane {
                        expected_commit_id: parent_id.clone(),
                        color_index: branch_color,
                    });
                    bottom_edges.push(GraphEdge {
                        from_lane: commit_lane,
                        to_lane: new_lane,
                        color_index: branch_color,
                    });
                }
            }

            // Trim trailing empty slots so the graph stays compact.
            while matches!(self.active_lanes.last(), Some(None)) {
                self.active_lanes.pop();
            }

            let max_lane = top_edges
                .iter()
                .chain(bottom_edges.iter())
                .flat_map(|e| [e.from_lane, e.to_lane])
                .chain(std::iter::once(commit_lane))
                .max()
                .unwrap_or(0);

            rows.push(GraphRowLayout {
                lane: commit_lane,
                color_index: commit_color,
                top_edges,
                bottom_edges,
                lane_count: max_lane + 1,
                is_merge: commit.parent_ids.len() > 1,
            });
        }

        rows
    }
}

/// Compute per-row graph geometry for a topologically ordered list of commits (newest first).
///
/// Continuity guarantee: every `to_lane` in row `i`'s `bottom_edges` matches a `from_lane`
/// in row `i + 1`'s `top_edges`, so vertical lines and curves connect seamlessly across rows.
pub fn compute_graph_layout(commits: &[CommitSummary]) -> Vec<GraphRowLayout> {
    GraphLayoutEngine::new().push_batch(commits)
}

fn allocate_lane(active_lanes: &mut Vec<Option<ActiveLane>>) -> usize {
    if let Some(pos) = active_lanes.iter().position(|slot| slot.is_none()) {
        pos
    } else {
        active_lanes.push(None);
        active_lanes.len() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_commit(id: &str, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            id: id.to_string(),
            short_id: id.chars().take(7).collect(),
            summary: format!("commit {id}"),
            body: String::new(),
            author_name: "Test".to_string(),
            author_email: "test@example.com".to_string(),
            committer_name: "Test".to_string(),
            committer_email: "test@example.com".to_string(),
            timestamp: 0,
            parent_ids: parents.iter().map(|s| s.to_string()).collect(),
            refs: Vec::new(),
        }
    }

    #[test]
    fn linear_history_uses_single_lane() {
        let commits = vec![
            make_commit("c3", &["c2"]),
            make_commit("c2", &["c1"]),
            make_commit("c1", &[]),
        ];

        let layout = compute_graph_layout(&commits);
        assert_eq!(layout.len(), 3);
        assert_eq!(layout[0].lane, 0);
        assert!(layout[0].top_edges.is_empty());
        assert_eq!(layout[0].bottom_edges.len(), 1);
        assert_eq!(layout[1].lane, 0);
        assert_eq!(layout[1].top_edges.len(), 1);
        assert_eq!(layout[1].bottom_edges.len(), 1);
        assert_eq!(layout[2].lane, 0);
        assert!(layout[2].bottom_edges.is_empty());
    }

    #[test]
    fn merge_commit_splits_and_reconverges() {
        // m1 merges b1 into a1; both descend from base
        let commits = vec![
            make_commit("m1", &["a1", "b1"]),
            make_commit("b1", &["base"]),
            make_commit("a1", &["base"]),
            make_commit("base", &[]),
        ];

        let layout = compute_graph_layout(&commits);
        assert_eq!(layout.len(), 4);
        assert!(layout[0].is_merge);
        assert_eq!(layout[0].lane, 0);
        assert_eq!(layout[0].lane_count, 2);

        // b1 sits on lane 1 while lane 0 passes through to a1
        assert_eq!(layout[1].lane, 1);
        assert_eq!(layout[2].lane, 0);
        // base is back on lane 0 and ends the graph
        assert_eq!(layout[3].lane, 0);
        assert!(layout[3].bottom_edges.is_empty());
    }

    #[test]
    fn empty_commits_returns_empty_layout() {
        assert!(compute_graph_layout(&[]).is_empty());
    }

    #[test]
    fn incremental_batches_match_full_layout() {
        let commits = vec![
            make_commit("m1", &["a1", "b1"]),
            make_commit("b1", &["base"]),
            make_commit("a1", &["base"]),
            make_commit("base", &[]),
        ];

        let full = compute_graph_layout(&commits);
        let mut engine = GraphLayoutEngine::new();
        let mut incremental = engine.push_batch(&commits[..2]);
        incremental.extend(engine.push_batch(&commits[2..]));

        assert_eq!(incremental, full);
    }
}
