//! Unified-to-side-by-side diff parser for parallel diff rendering.

/// Visual classification of one side of a diff row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Header,
    Hunk,
    Context,
    Added,
    Deleted,
    Empty,
}

/// One side (left/old or right/new) of a side-by-side diff row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffSideLine {
    pub line_no: Option<usize>,
    pub text: String,
    pub kind: DiffLineKind,
}

/// A paired row for side-by-side diff views.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBySideRow {
    pub left: DiffSideLine,
    pub right: DiffSideLine,
}

/// Convert a unified Git diff into aligned left/right rows.
///
/// Consecutive deletion (`-`) and addition (`+`) blocks are paired 1-to-1 on the
/// same rows, padding the shorter side with `DiffLineKind::Empty` so both panes
/// stay vertically aligned line-for-line.
pub fn parse_side_by_side_diff(unified: &str) -> Vec<SideBySideRow> {
    let mut rows = Vec::new();
    let mut old_line: usize = 0;
    let mut new_line: usize = 0;

    let mut pending_dels: Vec<(Option<usize>, String)> = Vec::new();
    let mut pending_adds: Vec<(Option<usize>, String)> = Vec::new();

    let flush_pending = |rows: &mut Vec<SideBySideRow>,
                         dels: &mut Vec<(Option<usize>, String)>,
                         adds: &mut Vec<(Option<usize>, String)>| {
        let count = dels.len().max(adds.len());
        for i in 0..count {
            let left = match dels.get(i) {
                Some((no, text)) => DiffSideLine {
                    line_no: *no,
                    text: text.clone(),
                    kind: DiffLineKind::Deleted,
                },
                None => DiffSideLine {
                    line_no: None,
                    text: String::new(),
                    kind: DiffLineKind::Empty,
                },
            };
            let right = match adds.get(i) {
                Some((no, text)) => DiffSideLine {
                    line_no: *no,
                    text: text.clone(),
                    kind: DiffLineKind::Added,
                },
                None => DiffSideLine {
                    line_no: None,
                    text: String::new(),
                    kind: DiffLineKind::Empty,
                },
            };
            rows.push(SideBySideRow { left, right });
        }
        dels.clear();
        adds.clear();
    };

    for raw_line in unified.lines() {
        if raw_line.starts_with("diff --git")
            || raw_line.starts_with("index ")
            || raw_line.starts_with("--- ")
            || raw_line.starts_with("+++ ")
            || raw_line.starts_with("new file mode")
            || raw_line.starts_with("deleted file mode")
            || raw_line.starts_with("rename from")
            || raw_line.starts_with("rename to")
            || raw_line.starts_with("similarity index")
            || raw_line.starts_with("Binary files")
        {
            flush_pending(&mut rows, &mut pending_dels, &mut pending_adds);
            let side = DiffSideLine {
                line_no: None,
                text: raw_line.to_string(),
                kind: DiffLineKind::Header,
            };
            rows.push(SideBySideRow {
                left: side.clone(),
                right: side,
            });
        } else if raw_line.starts_with("@@") {
            flush_pending(&mut rows, &mut pending_dels, &mut pending_adds);
            if let Some((o, n)) = parse_hunk_starts(raw_line) {
                old_line = o;
                new_line = n;
            }
            let side = DiffSideLine {
                line_no: None,
                text: raw_line.to_string(),
                kind: DiffLineKind::Hunk,
            };
            rows.push(SideBySideRow {
                left: side.clone(),
                right: side,
            });
        } else if let Some(rest) = raw_line.strip_prefix('-') {
            let line_no = if old_line > 0 { Some(old_line) } else { None };
            old_line = old_line.saturating_add(1);
            pending_dels.push((line_no, rest.to_string()));
        } else if let Some(rest) = raw_line.strip_prefix('+') {
            let line_no = if new_line > 0 { Some(new_line) } else { None };
            new_line = new_line.saturating_add(1);
            pending_adds.push((line_no, rest.to_string()));
        } else if let Some(rest) = raw_line.strip_prefix(' ') {
            flush_pending(&mut rows, &mut pending_dels, &mut pending_adds);
            let left_no = if old_line > 0 { Some(old_line) } else { None };
            let right_no = if new_line > 0 { Some(new_line) } else { None };
            old_line = old_line.saturating_add(1);
            new_line = new_line.saturating_add(1);
            rows.push(SideBySideRow {
                left: DiffSideLine {
                    line_no: left_no,
                    text: rest.to_string(),
                    kind: DiffLineKind::Context,
                },
                right: DiffSideLine {
                    line_no: right_no,
                    text: rest.to_string(),
                    kind: DiffLineKind::Context,
                },
            });
        } else if raw_line.starts_with('\\') {
            // "\ No newline at end of file" — keep buffers aligned without altering line numbers.
            flush_pending(&mut rows, &mut pending_dels, &mut pending_adds);
            let side = DiffSideLine {
                line_no: None,
                text: raw_line.to_string(),
                kind: DiffLineKind::Context,
            };
            rows.push(SideBySideRow {
                left: side.clone(),
                right: side,
            });
        }
    }

    flush_pending(&mut rows, &mut pending_dels, &mut pending_adds);
    rows
}

fn parse_hunk_starts(hunk_header: &str) -> Option<(usize, usize)> {
    // Format: "@@ -old_start[,old_len] +new_start[,new_len] @@ ..."
    let mut parts = hunk_header.split_whitespace();
    let _at = parts.next()?;
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;

    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_deletions_and_additions_with_line_numbers() {
        let diff = "\
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -10,4 +10,5 @@ fn demo()
 context line
-old line 1
-old line 2
+new line 1
+new line 2
+new line 3
 trailing context
";
        let rows = parse_side_by_side_diff(diff);
        // 3 headers + 1 hunk + 1 context + 3 paired change rows + 1 trailing context = 9
        assert_eq!(rows.len(), 9);

        assert_eq!(rows[4].left.kind, DiffLineKind::Context);
        assert_eq!(rows[4].left.line_no, Some(10));
        assert_eq!(rows[4].right.line_no, Some(10));

        assert_eq!(rows[5].left.kind, DiffLineKind::Deleted);
        assert_eq!(rows[5].left.line_no, Some(11));
        assert_eq!(rows[5].right.kind, DiffLineKind::Added);
        assert_eq!(rows[5].right.line_no, Some(11));

        // 3rd added line has Empty placeholder on the left
        assert_eq!(rows[7].left.kind, DiffLineKind::Empty);
        assert_eq!(rows[7].left.line_no, None);
        assert_eq!(rows[7].right.kind, DiffLineKind::Added);
        assert_eq!(rows[7].right.line_no, Some(13));

        // Trailing context aligns at old=13, new=14
        assert_eq!(rows[8].left.line_no, Some(13));
        assert_eq!(rows[8].right.line_no, Some(14));
    }
}
