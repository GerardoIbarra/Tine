//! Repository statistics engine (date range, contributor, merge, and bot filters).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Lightweight commit metadata loaded across the full repository history for statistics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatsCommitEntry {
    pub id: String,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    /// Author's timezone offset from UTC in seconds (e.g. `-21600` for `-0600`).
    pub tz_offset_secs: i64,
    pub is_merge: bool,
    /// Lines added (only populated by the `--numstat` personal loader).
    pub additions: u32,
    /// Lines deleted (only populated by the `--numstat` personal loader).
    pub deletions: u32,
    /// Unique languages touched by this commit (only populated by the `--numstat` loader).
    pub languages: Vec<String>,
}

/// A local repository with its commits for the personal multi-repo dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalRepoData {
    pub name: String,
    pub path: PathBuf,
    pub primary_language: Option<String>,
    pub entries: Vec<StatsCommitEntry>,
}

/// Daily contribution counts aligned to full weeks (first day is always a Sunday).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContributionCalendar {
    /// Days since 1970-01-01 of the first cell (a Sunday).
    pub start_day: i64,
    /// One count per day starting at `start_day`.
    pub counts: Vec<usize>,
}

impl ContributionCalendar {
    pub fn total(&self) -> usize {
        self.counts.iter().sum()
    }
}

/// Share of a language in the personal dashboard donuts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageShare {
    pub language: String,
    pub count: usize,
}

/// Quick date-range presets for the statistics filter bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateRangePreset {
    AllTime,
    Last7Days,
    Last30Days,
    Last90Days,
    LastYear,
    Custom,
}

/// Active filter criteria for computing repository statistics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsFilter {
    pub preset: DateRangePreset,
    /// Optional inclusive start date (`YYYY-MM-DD`) used when `preset == DateRangePreset::Custom`.
    pub from_date: Option<String>,
    /// Optional inclusive end date (`YYYY-MM-DD`) used when `preset == DateRangePreset::Custom`.
    pub to_date: Option<String>,
    /// Optional normalized (lowercased) author email filter.
    pub contributor_email: Option<String>,
    /// Exclude merge commits (`parent_count > 1`).
    pub exclude_merges: bool,
    /// Exclude common CI/dependency bots.
    pub exclude_bots: bool,
}

impl Default for StatsFilter {
    fn default() -> Self {
        Self {
            preset: DateRangePreset::AllTime,
            from_date: None,
            to_date: None,
            contributor_email: None,
            exclude_merges: false,
            exclude_bots: false,
        }
    }
}

/// A single bar in a chart (label + count).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartBucket {
    pub label: String,
    pub count: usize,
}

/// Aggregated stats for a single contributor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContributorStat {
    pub name: String,
    pub email: String,
    pub commits: usize,
    pub share_permille: u32,
}

/// Complete computed statistics report for the UI dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatsReport {
    pub total_commits: usize,
    pub active_contributors: usize,
    pub active_days: usize,
    pub timeline_title: String,
    pub timeline: Vec<ChartBucket>,
    pub by_weekday: Vec<ChartBucket>,
    pub by_hour: Vec<ChartBucket>,
    pub contributors: Vec<ContributorStat>,
}

/// Per-repository commit share inside the personal multi-repo statistics dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalRepoBreakdown {
    pub repo_name: String,
    pub repo_path: PathBuf,
    pub commits: usize,
    pub share_permille: u32,
}

/// Aggregated personal statistics across multiple local repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalStatsReport {
    pub total_commits: usize,
    pub active_repos: usize,
    pub active_days: usize,
    pub current_streak_days: usize,
    pub longest_streak_days: usize,
    pub timeline_title: String,
    pub timeline: Vec<ChartBucket>,
    pub by_weekday: Vec<ChartBucket>,
    pub by_hour: Vec<ChartBucket>,
    pub by_repo: Vec<PersonalRepoBreakdown>,
    pub total_additions: u64,
    pub total_deletions: u64,
    pub languages_by_commit: Vec<LanguageShare>,
    pub languages_by_repo: Vec<LanguageShare>,
    /// Last-year calendar (ignores the date preset; respects identity/merge filters).
    pub calendar: ContributionCalendar,
    /// Weekly totals for the last year (for the smooth area curve).
    pub yearly_curve: Vec<ChartBucket>,
}

/// Map a file path to a display language name based on its extension.
pub fn language_for_path(path: &str) -> Option<&'static str> {
    let file = path.rsplit('/').next().unwrap_or(path);
    let lower = file.to_lowercase();
    match lower.as_str() {
        "dockerfile" => return Some("Dockerfile"),
        "makefile" => return Some("Makefile"),
        _ => {}
    }
    let ext = lower.rsplit_once('.').map(|(_, e)| e)?;
    let lang = match ext {
        "rs" => "Rust",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "vue" => "Vue",
        "svelte" => "Svelte",
        "css" => "CSS",
        "scss" | "sass" => "SCSS",
        "less" => "Less",
        "html" | "htm" => "HTML",
        "py" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "dart" => "Dart",
        "rb" => "Ruby",
        "php" => "PHP",
        "cs" => "C#",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "C++",
        "sh" | "bash" | "zsh" => "Shell",
        "sql" => "SQL",
        "blp" => "Blueprint",
        "lua" => "Lua",
        "ex" | "exs" => "Elixir",
        "md" | "mdx" => "Markdown",
        _ => return None,
    };
    Some(lang)
}

/// Return the most common language among `paths` (by file count), ignoring Markdown.
pub fn primary_language_from_files<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for p in paths {
        if let Some(lang) = language_for_path(p) {
            if lang != "Markdown" {
                *counts.entry(lang).or_insert(0) += 1;
            }
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(lang, _)| lang.to_string())
}

/// Parse `git log --numstat --date=raw --format=%x1e%H%x1f%an%x1f%ae%x1f%ad%x1f%P` output.
pub fn parse_numstat_log(stdout: &str) -> Vec<StatsCommitEntry> {
    let mut out = Vec::new();
    for record in stdout.split('\x1e') {
        let mut lines = record.lines();
        let Some(header) = lines.next() else {
            continue;
        };
        let mut parsed = parse_stats_log(header);
        let Some(mut entry) = parsed.pop() else {
            continue;
        };

        let mut langs: Vec<String> = Vec::new();
        for line in lines {
            let mut cols = line.split('\t');
            let (Some(add), Some(del), Some(path)) = (cols.next(), cols.next(), cols.next()) else {
                continue;
            };
            entry.additions = entry
                .additions
                .saturating_add(add.trim().parse::<u32>().unwrap_or(0));
            entry.deletions = entry
                .deletions
                .saturating_add(del.trim().parse::<u32>().unwrap_or(0));
            // Renames look like `src/{old => new}.rs` or `old => new`; keep the destination.
            let dest = path
                .rsplit(" => ")
                .next()
                .unwrap_or(path)
                .trim_end_matches('}');
            if let Some(lang) = language_for_path(dest) {
                if !langs.iter().any(|l| l == lang) {
                    langs.push(lang.to_string());
                }
            }
        }
        entry.languages = langs;
        out.push(entry);
    }
    out
}

/// Recursively discover Git repositories under `root` (up to `max_depth` levels).
///
/// Skips hidden directories and heavy dependency folders, and stops descending once a
/// directory containing `.git` is found.
pub fn discover_git_repos(root: &Path, max_depth: usize, limit: usize) -> Vec<PathBuf> {
    const SKIP: &[&str] = &[
        "node_modules",
        "target",
        "vendor",
        "dist",
        "build",
        "__pycache__",
        ".venv",
        "venv",
    ];

    let mut found = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if found.len() >= limit {
            break;
        }
        if dir.join(".git").exists() {
            found.push(dir);
            continue;
        }
        if depth >= max_depth {
            continue;
        }
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for item in read.flatten() {
            let Ok(ft) = item.file_type() else {
                continue;
            };
            if !ft.is_dir() {
                continue;
            }
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || SKIP.contains(&name.as_ref()) {
                continue;
            }
            stack.push((item.path(), depth + 1));
        }
    }
    found.sort();
    found
}

fn last_year_calendar_start(today_day: i64) -> i64 {
    let start = today_day - 364;
    // Weekday with Sunday = 0 (1970-01-01 was a Thursday = 4).
    let weekday = (start + 4).rem_euclid(7);
    start - weekday
}

/// Build a GitHub-style last-year calendar from local day indexes.
pub fn build_calendar(
    day_indexes: impl IntoIterator<Item = i64>,
    today_day: i64,
) -> ContributionCalendar {
    let start_day = last_year_calendar_start(today_day);
    let len = (today_day - start_day + 1).max(0) as usize;
    let mut counts = vec![0usize; len];
    for d in day_indexes {
        if d >= start_day && d <= today_day {
            counts[(d - start_day) as usize] += 1;
        }
    }
    ContributionCalendar { start_day, counts }
}

/// Aggregate a calendar into weekly buckets (labelled `dd/mm` of each week's Sunday).
pub fn calendar_weekly_curve(calendar: &ContributionCalendar) -> Vec<ChartBucket> {
    calendar
        .counts
        .chunks(7)
        .enumerate()
        .map(|(week, chunk)| {
            let day = calendar.start_day + (week as i64) * 7;
            let (y, m, _) = civil_from_days(day);
            ChartBucket {
                label: format!("{:02}/{m:02}", y.rem_euclid(100)),
                count: chunk.iter().sum(),
            }
        })
        .collect()
}

/// `(year, month, day)` for a day index since 1970-01-01 (public helper for UI labels).
pub fn ymd_from_day_index(day: i64) -> (i64, u32, u32) {
    civil_from_days(day)
}

/// Parse `git log --date=raw --format=%H%x1f%an%x1f%ae%x1f%ad%x1f%P` output into `StatsCommitEntry` rows.
/// Also accepts plain Unix timestamps without timezone offset (`%at`).
pub fn parse_stats_log(stdout: &str) -> Vec<StatsCommitEntry> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.split('\x1f');
        let Some(id) = parts.next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let author_name = parts.next().unwrap_or("Unknown").trim().to_string();
        let author_email = parts.next().unwrap_or("").trim().to_lowercase();
        let raw_date = parts.next().unwrap_or("").trim();
        let (timestamp, tz_offset_secs) = parse_raw_git_date(raw_date);
        let parents = parts.next().unwrap_or("");
        let is_merge = parents.split_whitespace().count() > 1;

        out.push(StatsCommitEntry {
            id: id.to_string(),
            author_name,
            author_email,
            timestamp,
            tz_offset_secs,
            is_merge,
            ..Default::default()
        });
    }
    out
}

fn parse_raw_git_date(raw: &str) -> (i64, i64) {
    let mut parts = raw.split_whitespace();
    let ts = parts
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let offset = parts.next().and_then(parse_tz_offset).unwrap_or(0);
    (ts, offset)
}

fn parse_tz_offset(tz: &str) -> Option<i64> {
    if tz.len() != 5 {
        return None;
    }
    let sign = match tz.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hours = tz[1..3].parse::<i64>().ok()?;
    let mins = tz[3..5].parse::<i64>().ok()?;
    Some(sign * (hours * 3_600 + mins * 60))
}

/// Return all unique contributors (sorted by total commits descending) for populating the filter dropdown.
pub fn list_contributors(entries: &[StatsCommitEntry]) -> Vec<ContributorStat> {
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    for entry in entries {
        let key = contributor_key(entry);
        let slot = counts
            .entry(key)
            .or_insert_with(|| (entry.author_name.clone(), 0));
        slot.1 += 1;
    }

    let total = entries.len().max(1);
    let mut list: Vec<ContributorStat> = counts
        .into_iter()
        .map(|(email, (name, commits))| ContributorStat {
            name,
            email,
            commits,
            share_permille: ((commits as u64 * 1000) / total as u64) as u32,
        })
        .collect();

    list.sort_by(|a, b| b.commits.cmp(&a.commits).then_with(|| a.name.cmp(&b.name)));
    list
}

/// Compute a `RepoStatsReport` applying all filters in `StatsFilter`.
pub fn compute_repo_stats(
    entries: &[StatsCommitEntry],
    filter: &StatsFilter,
    now_unix: i64,
) -> RepoStatsReport {
    let (min_ts, max_ts) = resolve_time_bounds(filter, now_unix);

    let filtered: Vec<&StatsCommitEntry> = entries
        .iter()
        .filter(|e| {
            if filter.exclude_merges && e.is_merge {
                return false;
            }
            if filter.exclude_bots && is_bot_author(&e.author_name, &e.author_email) {
                return false;
            }
            if let Some(min) = min_ts {
                if e.timestamp < min {
                    return false;
                }
            }
            if let Some(max) = max_ts {
                if e.timestamp > max {
                    return false;
                }
            }
            if let Some(ref target_email) = filter.contributor_email {
                if !target_email.is_empty() && contributor_key(e) != *target_email {
                    return false;
                }
            }
            true
        })
        .collect();

    let total_commits = filtered.len();
    let mut active_day_set: HashSet<i64> = HashSet::new();
    let mut weekday_counts = [0usize; 7]; // 0 = Lun .. 6 = Dom
    let mut hour_counts = [0usize; 24];
    let mut contrib_map: HashMap<String, (String, usize)> = HashMap::new();

    let mut earliest_ts = i64::MAX;
    let mut latest_ts = i64::MIN;

    for entry in &filtered {
        let local_ts = entry.timestamp + entry.tz_offset_secs;
        let day_index = local_ts.div_euclid(86_400);
        active_day_set.insert(day_index);

        // 1970-01-01 was a Thursday (index 3 when Mon=0..Sun=6).
        let weekday = (day_index + 3).rem_euclid(7) as usize;
        weekday_counts[weekday] += 1;

        let hour = (local_ts.rem_euclid(86_400) / 3_600) as usize;
        hour_counts[hour] += 1;

        let key = contributor_key(entry);
        let slot = contrib_map
            .entry(key)
            .or_insert_with(|| (entry.author_name.clone(), 0));
        slot.1 += 1;

        earliest_ts = earliest_ts.min(local_ts);
        latest_ts = latest_ts.max(local_ts);
    }

    let mut contributors: Vec<ContributorStat> = contrib_map
        .into_iter()
        .map(|(email, (name, commits))| ContributorStat {
            name,
            email,
            commits,
            share_permille: if total_commits > 0 {
                ((commits as u64 * 1000) / total_commits as u64) as u32
            } else {
                0
            },
        })
        .collect();
    contributors.sort_by(|a, b| b.commits.cmp(&a.commits).then_with(|| a.name.cmp(&b.name)));

    let (timeline_title, timeline) = build_timeline(&filtered, earliest_ts, latest_ts);

    let weekday_labels = ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"];
    let by_weekday = weekday_labels
        .iter()
        .enumerate()
        .map(|(idx, label)| ChartBucket {
            label: (*label).to_string(),
            count: weekday_counts[idx],
        })
        .collect();

    let by_hour = (0..24)
        .map(|h| ChartBucket {
            label: format!("{h:02}h"),
            count: hour_counts[h],
        })
        .collect();

    RepoStatsReport {
        total_commits,
        active_contributors: contributors.len(),
        active_days: active_day_set.len(),
        timeline_title,
        timeline,
        by_weekday,
        by_hour,
        contributors,
    }
}

/// Compute personal statistics aggregated across multiple repositories.
///
/// `identity_terms` is a list of lowercased substrings (e.g. user email(s) or name)
/// used to match the user's own commits across repositories. If empty, all commits are included.
pub fn compute_personal_stats(
    repos: &[PersonalRepoData],
    identity_terms: &[String],
    filter: &StatsFilter,
    now_unix: i64,
) -> PersonalStatsReport {
    let (min_ts, max_ts) = resolve_time_bounds(filter, now_unix);
    let normalized_terms: Vec<String> = identity_terms
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    let mut matched: Vec<&StatsCommitEntry> = Vec::new();
    let mut repo_counts: Vec<(String, PathBuf, usize)> = Vec::new();
    let mut calendar_days: Vec<i64> = Vec::new();
    let mut repo_lang_counts: HashMap<String, usize> = HashMap::new();
    let mut latest_tz_offset = 0i64;
    let mut latest_seen_ts = i64::MIN;

    for repo in repos {
        let mut count_for_repo = 0usize;
        for entry in &repo.entries {
            if filter.exclude_merges && entry.is_merge {
                continue;
            }
            if filter.exclude_bots && is_bot_author(&entry.author_name, &entry.author_email) {
                continue;
            }
            if !normalized_terms.is_empty() {
                let email_lc = entry.author_email.to_lowercase();
                let name_lc = entry.author_name.to_lowercase();
                let is_me = normalized_terms
                    .iter()
                    .any(|term| email_lc.contains(term) || name_lc.contains(term));
                if !is_me {
                    continue;
                }
            }

            // Calendar always covers the last year regardless of the date preset.
            calendar_days.push((entry.timestamp + entry.tz_offset_secs).div_euclid(86_400));
            if entry.timestamp > latest_seen_ts {
                latest_seen_ts = entry.timestamp;
                latest_tz_offset = entry.tz_offset_secs;
            }

            if let Some(min) = min_ts {
                if entry.timestamp < min {
                    continue;
                }
            }
            if let Some(max) = max_ts {
                if entry.timestamp > max {
                    continue;
                }
            }
            matched.push(entry);
            count_for_repo += 1;
        }
        if count_for_repo > 0 {
            repo_counts.push((repo.name.clone(), repo.path.clone(), count_for_repo));
            if let Some(ref lang) = repo.primary_language {
                *repo_lang_counts.entry(lang.clone()).or_insert(0) += 1;
            }
        }
    }

    let total_commits = matched.len();
    let mut active_day_set: HashSet<i64> = HashSet::new();
    let mut weekday_counts = [0usize; 7];
    let mut hour_counts = [0usize; 24];
    let mut earliest_ts = i64::MAX;
    let mut latest_ts = i64::MIN;
    let mut total_additions: u64 = 0;
    let mut total_deletions: u64 = 0;
    let mut commit_lang_counts: HashMap<String, usize> = HashMap::new();

    for entry in &matched {
        let local_ts = entry.timestamp + entry.tz_offset_secs;
        let day_index = local_ts.div_euclid(86_400);
        active_day_set.insert(day_index);

        let weekday = (day_index + 3).rem_euclid(7) as usize;
        weekday_counts[weekday] += 1;

        let hour = (local_ts.rem_euclid(86_400) / 3_600) as usize;
        hour_counts[hour] += 1;

        latest_ts = latest_ts.max(local_ts);
        earliest_ts = earliest_ts.min(local_ts);

        total_additions += u64::from(entry.additions);
        total_deletions += u64::from(entry.deletions);
        for lang in &entry.languages {
            *commit_lang_counts.entry(lang.clone()).or_insert(0) += 1;
        }
    }

    let today_day = (now_unix + latest_tz_offset).div_euclid(86_400);
    let (current_streak_days, longest_streak_days) = compute_streaks(&active_day_set, today_day);
    let calendar = build_calendar(calendar_days, today_day);
    let yearly_curve = calendar_weekly_curve(&calendar);

    let (timeline_title, timeline) = build_timeline(&matched, earliest_ts, latest_ts);

    let weekday_labels = ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"];
    let by_weekday = weekday_labels
        .iter()
        .enumerate()
        .map(|(idx, label)| ChartBucket {
            label: (*label).to_string(),
            count: weekday_counts[idx],
        })
        .collect();

    let by_hour = (0..24)
        .map(|h| ChartBucket {
            label: format!("{h:02}h"),
            count: hour_counts[h],
        })
        .collect();

    repo_counts.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let by_repo = repo_counts
        .into_iter()
        .map(|(repo_name, repo_path, commits)| PersonalRepoBreakdown {
            repo_name,
            repo_path,
            commits,
            share_permille: if total_commits > 0 {
                ((commits as u64 * 1000) / total_commits as u64) as u32
            } else {
                0
            },
        })
        .collect::<Vec<_>>();

    PersonalStatsReport {
        total_commits,
        active_repos: by_repo.len(),
        active_days: active_day_set.len(),
        current_streak_days,
        longest_streak_days,
        timeline_title,
        timeline,
        by_weekday,
        by_hour,
        by_repo,
        total_additions,
        total_deletions,
        languages_by_commit: sorted_language_shares(commit_lang_counts),
        languages_by_repo: sorted_language_shares(repo_lang_counts),
        calendar,
        yearly_curve,
    }
}

fn sorted_language_shares(map: HashMap<String, usize>) -> Vec<LanguageShare> {
    let mut list: Vec<LanguageShare> = map
        .into_iter()
        .map(|(language, count)| LanguageShare { language, count })
        .collect();
    list.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.language.cmp(&b.language))
    });
    list
}

fn compute_streaks(days: &HashSet<i64>, today_day: i64) -> (usize, usize) {
    if days.is_empty() {
        return (0, 0);
    }
    let mut sorted: Vec<i64> = days.iter().copied().collect();
    sorted.sort_unstable();

    let mut longest = 1usize;
    let mut run = 1usize;
    for pair in sorted.windows(2) {
        if pair[1] == pair[0] + 1 {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 1;
        }
    }

    // Current streak counts consecutive days ending today or yesterday.
    let anchor = if days.contains(&today_day) {
        Some(today_day)
    } else if days.contains(&(today_day - 1)) {
        Some(today_day - 1)
    } else {
        None
    };

    let current = match anchor {
        Some(mut d) => {
            let mut count = 0usize;
            while days.contains(&d) {
                count += 1;
                d -= 1;
            }
            count
        }
        None => 0,
    };

    (current, longest)
}

/// Parse a `YYYY-MM-DD` string into Unix seconds (start of UTC day).
pub fn parse_ymd_date(input: &str) -> Option<i64> {
    let trimmed = input.trim();
    let mut parts = trimmed.split('-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400)
}

fn resolve_time_bounds(filter: &StatsFilter, now_unix: i64) -> (Option<i64>, Option<i64>) {
    match filter.preset {
        DateRangePreset::AllTime => (None, None),
        DateRangePreset::Last7Days => (Some(now_unix - 7 * 86_400), None),
        DateRangePreset::Last30Days => (Some(now_unix - 30 * 86_400), None),
        DateRangePreset::Last90Days => (Some(now_unix - 90 * 86_400), None),
        DateRangePreset::LastYear => (Some(now_unix - 365 * 86_400), None),
        DateRangePreset::Custom => {
            let from = filter.from_date.as_deref().and_then(parse_ymd_date);
            // Inclusive end-of-day (+86_399s).
            let to = filter
                .to_date
                .as_deref()
                .and_then(parse_ymd_date)
                .map(|ts| ts + 86_399);
            (from, to)
        }
    }
}

fn build_timeline(
    filtered: &[&StatsCommitEntry],
    earliest_ts: i64,
    latest_ts: i64,
) -> (String, Vec<ChartBucket>) {
    if filtered.is_empty() {
        return ("Commits en el tiempo".to_string(), Vec::new());
    }

    let span_days = ((latest_ts - earliest_ts).max(0)) / 86_400;
    if span_days <= 60 {
        let mut map: BTreeMap<i64, usize> = BTreeMap::new();
        let start_day = earliest_ts.div_euclid(86_400);
        let end_day = latest_ts.div_euclid(86_400);
        for d in start_day..=end_day {
            map.insert(d, 0);
        }
        for entry in filtered {
            let local_ts = entry.timestamp + entry.tz_offset_secs;
            *map.entry(local_ts.div_euclid(86_400)).or_insert(0) += 1;
        }
        let buckets = map
            .into_iter()
            .map(|(day, count)| {
                let (_, m, d) = civil_from_days(day);
                ChartBucket {
                    label: format!("{d:02}/{m:02}"),
                    count,
                }
            })
            .collect();
        ("Commits por día".to_string(), buckets)
    } else if span_days <= 365 {
        let mut map: BTreeMap<i64, usize> = BTreeMap::new();
        let start_week = earliest_ts.div_euclid(86_400 * 7);
        let end_week = latest_ts.div_euclid(86_400 * 7);
        for w in start_week..=end_week {
            map.insert(w, 0);
        }
        for entry in filtered {
            let local_ts = entry.timestamp + entry.tz_offset_secs;
            *map.entry(local_ts.div_euclid(86_400 * 7)).or_insert(0) += 1;
        }
        let buckets = map
            .into_iter()
            .map(|(week, count)| {
                let (_, m, d) = civil_from_days(week * 7);
                ChartBucket {
                    label: format!("{d:02}/{m:02}"),
                    count,
                }
            })
            .collect();
        ("Commits por semana".to_string(), buckets)
    } else {
        let mut map: BTreeMap<(i64, u32), usize> = BTreeMap::new();
        for entry in filtered {
            let local_ts = entry.timestamp + entry.tz_offset_secs;
            let (y, m, _) = civil_from_days(local_ts.div_euclid(86_400));
            *map.entry((y, m)).or_insert(0) += 1;
        }
        let buckets = map
            .into_iter()
            .map(|((y, m), count)| ChartBucket {
                label: format!("{m:02}/{:02}", y.rem_euclid(100)),
                count,
            })
            .collect();
        ("Commits por mes".to_string(), buckets)
    }
}

fn contributor_key(entry: &StatsCommitEntry) -> String {
    if !entry.author_email.is_empty() {
        entry.author_email.clone()
    } else {
        entry.author_name.to_lowercase()
    }
}

fn is_bot_author(name: &str, email: &str) -> bool {
    let n = name.to_lowercase();
    let e = email.to_lowercase();
    n.contains("[bot]")
        || e.contains("[bot]")
        || n.contains("dependabot")
        || e.contains("dependabot")
        || n.contains("renovate")
        || e.contains("renovate")
        || n.contains("github-actions")
        || e.contains("github-actions")
}

/// Howard Hinnant's civil-date algorithm: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Inverse of `days_from_civil`: `(year, month, day)` from days since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<StatsCommitEntry> {
        vec![
            StatsCommitEntry {
                id: "1".into(),
                author_name: "Alice".into(),
                author_email: "alice@example.com".into(),
                timestamp: parse_ymd_date("2026-11-01").unwrap() + 36_000,
                tz_offset_secs: 0,
                is_merge: false,
                ..Default::default()
            },
            StatsCommitEntry {
                id: "2".into(),
                author_name: "Bob".into(),
                author_email: "bob@example.com".into(),
                timestamp: parse_ymd_date("2026-11-20").unwrap() + 43_200,
                tz_offset_secs: 0,
                is_merge: false,
                ..Default::default()
            },
            StatsCommitEntry {
                id: "3".into(),
                author_name: "Alice".into(),
                author_email: "alice@example.com".into(),
                timestamp: parse_ymd_date("2026-12-01").unwrap() + 50_400,
                tz_offset_secs: 0,
                is_merge: true,
                ..Default::default()
            },
            StatsCommitEntry {
                id: "4".into(),
                author_name: "dependabot[bot]".into(),
                author_email: "49699333+dependabot[bot]@users.noreply.github.com".into(),
                timestamp: parse_ymd_date("2026-12-02").unwrap() + 3_600,
                tz_offset_secs: 0,
                is_merge: false,
                ..Default::default()
            },
        ]
    }

    #[test]
    fn filters_by_custom_date_range_and_contributor() {
        let entries = sample_entries();
        let now = parse_ymd_date("2026-12-04").unwrap();

        let filter = StatsFilter {
            preset: DateRangePreset::Custom,
            from_date: Some("2026-11-15".into()),
            to_date: Some("2026-12-01".into()),
            contributor_email: Some("alice@example.com".into()),
            exclude_merges: false,
            exclude_bots: false,
        };

        let report = compute_repo_stats(&entries, &filter, now);
        assert_eq!(report.total_commits, 1);
        assert_eq!(report.active_contributors, 1);
        assert_eq!(report.contributors[0].name, "Alice");
    }

    #[test]
    fn excludes_merges_and_bots() {
        let entries = sample_entries();
        let now = parse_ymd_date("2026-12-04").unwrap();

        let filter = StatsFilter {
            exclude_merges: true,
            exclude_bots: true,
            ..Default::default()
        };

        let report = compute_repo_stats(&entries, &filter, now);
        assert_eq!(report.total_commits, 2);
        assert_eq!(report.active_contributors, 2);
    }

    #[test]
    fn parses_git_log_stats_format_and_local_timezone() {
        // 14:00 UTC with -0600 offset should map to 08:00 local time.
        let ts = parse_ymd_date("2026-12-04").unwrap() + 14 * 3_600;
        let raw = format!("abc123\x1fLuis\x1fluis@example.com\x1f{ts} -0600\x1fp1 p2\n");
        let parsed = parse_stats_log(&raw);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].author_name, "Luis");
        assert_eq!(parsed[0].tz_offset_secs, -6 * 3_600);
        assert!(parsed[0].is_merge);

        let report = compute_repo_stats(&parsed, &StatsFilter::default(), ts);
        assert_eq!(report.by_hour[8].count, 1);
        assert_eq!(report.by_hour[14].count, 0);
    }

    #[test]
    fn aggregates_personal_stats_across_repos_with_streaks() {
        let day1 = parse_ymd_date("2026-12-02").unwrap() + 15 * 3_600;
        let day2 = parse_ymd_date("2026-12-03").unwrap() + 15 * 3_600;
        let day3 = parse_ymd_date("2026-12-04").unwrap() + 15 * 3_600;

        let repo_a = PersonalRepoData {
            name: "RepoA".to_string(),
            path: PathBuf::from("/tmp/repo-a"),
            primary_language: Some("Vue".to_string()),
            entries: vec![
                StatsCommitEntry {
                    id: "a1".into(),
                    author_name: "Luis Ibarra".into(),
                    author_email: "luis@example.com".into(),
                    timestamp: day1,
                    tz_offset_secs: -6 * 3_600,
                    is_merge: false,
                    additions: 10,
                    deletions: 2,
                    languages: vec!["Vue".into(), "TypeScript".into()],
                },
                StatsCommitEntry {
                    id: "a2".into(),
                    author_name: "Other Dev".into(),
                    author_email: "other@example.com".into(),
                    timestamp: day2,
                    tz_offset_secs: -6 * 3_600,
                    is_merge: false,
                    ..Default::default()
                },
            ],
        };
        let repo_b = PersonalRepoData {
            name: "RepoB".to_string(),
            path: PathBuf::from("/tmp/repo-b"),
            primary_language: Some("TypeScript".to_string()),
            entries: vec![
                StatsCommitEntry {
                    id: "b1".into(),
                    author_name: "luis".into(),
                    author_email: "123+luis@users.noreply.github.com".into(),
                    timestamp: day2,
                    tz_offset_secs: -6 * 3_600,
                    is_merge: false,
                    ..Default::default()
                },
                StatsCommitEntry {
                    id: "b2".into(),
                    author_name: "Luis Ibarra".into(),
                    author_email: "luis@example.com".into(),
                    timestamp: day3,
                    tz_offset_secs: -6 * 3_600,
                    is_merge: false,
                    additions: 5,
                    deletions: 1,
                    languages: vec!["TypeScript".into()],
                },
            ],
        };

        let identity = vec!["luis@example.com".to_string(), "luis".to_string()];
        let report =
            compute_personal_stats(&[repo_a, repo_b], &identity, &StatsFilter::default(), day3);

        assert_eq!(report.total_commits, 3);
        assert_eq!(report.active_repos, 2);
        assert_eq!(report.active_days, 3);
        assert_eq!(report.current_streak_days, 3);
        assert_eq!(report.longest_streak_days, 3);
        assert_eq!(report.by_repo[0].repo_name, "RepoB");
        assert_eq!(report.by_repo[0].commits, 2);
        assert_eq!(report.total_additions, 15);
        assert_eq!(report.total_deletions, 3);
        assert_eq!(report.languages_by_commit[0].language, "TypeScript");
        assert_eq!(report.languages_by_commit[0].count, 2);
        assert_eq!(report.languages_by_repo.len(), 2);
        assert_eq!(report.calendar.total(), 3);
        // Calendar always starts on a Sunday.
        assert_eq!((report.calendar.start_day + 4).rem_euclid(7), 0);
    }

    #[test]
    fn parses_numstat_log_with_languages() {
        let raw = "\x1eabc\x1fLuis\x1fluis@example.com\x1f1700000000 -0600\x1fp1\n\n12\t3\tsrc/App.vue\n4\t0\tsrc/{old => new}.ts\n-\t-\tlogo.png\n";
        let parsed = parse_numstat_log(raw);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].additions, 16);
        assert_eq!(parsed[0].deletions, 3);
        assert_eq!(
            parsed[0].languages,
            vec!["Vue".to_string(), "TypeScript".to_string()]
        );
    }

    #[test]
    fn detects_primary_language_and_discovers_repos() {
        let files = [
            "src/a.ts",
            "src/b.ts",
            "src/c.vue",
            "README.md",
            "docs/x.md",
        ];
        assert_eq!(
            primary_language_from_files(files).as_deref(),
            Some("TypeScript")
        );

        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join("work/app-one/.git")).unwrap();
        std::fs::create_dir_all(dir.path().join("work/app-two/.git")).unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules/pkg/.git")).unwrap();
        let repos = discover_git_repos(dir.path(), 4, 50);
        assert_eq!(repos.len(), 2);
    }
}
