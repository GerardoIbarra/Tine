//! GitHub GraphQL integration for personal statistics (contributions, PRs, reviews, issues).
//!
//! The personal access token is stored in `$XDG_CONFIG_HOME/tine/github_token` with `0600`
//! permissions (readable only by the current user). `GITHUB_TOKEN` / `GH_TOKEN` environment
//! variables are used as a fallback when no token file exists.

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use crate::error::{CoreError, Result};
use crate::stats::{build_calendar, parse_ymd_date, ContributionCalendar};
use crate::updater::CURRENT_VERSION;

const GRAPHQL_URL: &str = "https://api.github.com/graphql";

const PROFILE_QUERY: &str = r#"
query {
  viewer {
    login
    name
    location
    createdAt
    repositories(ownerAffiliations: OWNER, privacy: PUBLIC) { totalCount }
    contributionsCollection {
      totalCommitContributions
      totalPullRequestContributions
      totalPullRequestReviewContributions
      totalIssueContributions
      restrictedContributionsCount
      contributionCalendar {
        totalContributions
        weeks { contributionDays { date contributionCount } }
      }
    }
  }
}
"#;

/// Summary of the authenticated GitHub user's activity over the last year.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GithubProfile {
    pub login: String,
    pub name: Option<String>,
    pub location: Option<String>,
    /// Account creation date as `YYYY-MM-DD`.
    pub created_at: String,
    pub public_repos: usize,
    pub total_contributions: usize,
    pub commits: usize,
    pub pull_requests: usize,
    pub reviews: usize,
    pub issues: usize,
    /// Contributions to private repositories hidden from the public breakdown.
    pub restricted: usize,
    pub calendar: ContributionCalendar,
}

impl GithubProfile {
    /// Percentages (‰) for commits, pull requests, reviews, and issues.
    pub fn activity_permille(&self) -> [u32; 4] {
        let parts = [self.commits, self.pull_requests, self.reviews, self.issues];
        let total: usize = parts.iter().sum();
        if total == 0 {
            return [0; 4];
        }
        parts.map(|p| ((p as u64 * 1000) / total as u64) as u32)
    }
}

/// Path of the stored token file (`$XDG_CONFIG_HOME/tine/github_token`).
pub fn token_path() -> Option<PathBuf> {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("tine").join("github_token"));
    }
    env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("tine")
            .join("github_token")
    })
}

/// Load the token from the private file, falling back to `GITHUB_TOKEN` / `GH_TOKEN`.
pub fn load_token() -> Option<String> {
    if let Some(path) = token_path() {
        if let Ok(raw) = fs::read_to_string(path) {
            let t = raw.trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    ["GITHUB_TOKEN", "GH_TOKEN"]
        .iter()
        .filter_map(|k| env::var(k).ok())
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
}

/// Persist the token with `0600` permissions.
pub fn save_token(token: &str) -> Result<()> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(CoreError::GitHub("el token está vacío".to_string()));
    }
    let path = token_path().ok_or_else(|| {
        CoreError::GitHub("no se pudo resolver el directorio de configuración".to_string())
    })?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&path)?;
    file.write_all(trimmed.as_bytes())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Delete the stored token file (environment variables are left untouched).
pub fn clear_token() -> Result<()> {
    if let Some(path) = token_path() {
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Query the GitHub GraphQL API for the authenticated user's profile and contributions.
pub async fn fetch_profile(token: &str) -> Result<GithubProfile> {
    let client = reqwest::Client::builder()
        .user_agent(format!("Tine/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|err| CoreError::GitHub(err.to_string()))?;

    let resp = client
        .post(GRAPHQL_URL)
        .bearer_auth(token.trim())
        .json(&json!({ "query": PROFILE_QUERY }))
        .send()
        .await
        .map_err(|err| CoreError::GitHub(format!("sin conexión con GitHub ({err})")))?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(CoreError::GitHub(
            "token inválido o expirado; genera uno nuevo".to_string(),
        ));
    }
    if !status.is_success() {
        return Err(CoreError::GitHub(format!("la API respondió HTTP {status}")));
    }

    let body: Value = resp
        .json()
        .await
        .map_err(|err| CoreError::GitHub(err.to_string()))?;
    parse_profile_response(&body)
}

/// Parse a GraphQL response body into a `GithubProfile`.
pub fn parse_profile_response(body: &Value) -> Result<GithubProfile> {
    if let Some(errors) = body.get("errors").and_then(Value::as_array) {
        if let Some(msg) = errors
            .first()
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return Err(CoreError::GitHub(msg.to_string()));
        }
    }

    let viewer = body
        .pointer("/data/viewer")
        .ok_or_else(|| CoreError::GitHub("respuesta inesperada de GitHub".to_string()))?;
    let cc = viewer
        .get("contributionsCollection")
        .cloned()
        .unwrap_or(Value::Null);

    let as_usize = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0) as usize;
    let as_opt_string = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    };

    let mut day_entries: Vec<(i64, usize)> = Vec::new();
    if let Some(weeks) = cc
        .pointer("/contributionCalendar/weeks")
        .and_then(Value::as_array)
    {
        for week in weeks {
            if let Some(days) = week.get("contributionDays").and_then(Value::as_array) {
                for day in days {
                    let date = day.get("date").and_then(Value::as_str).unwrap_or("");
                    let count = as_usize(day.get("contributionCount"));
                    if let Some(ts) = parse_ymd_date(date) {
                        day_entries.push((ts.div_euclid(86_400), count));
                    }
                }
            }
        }
    }

    let today_day = day_entries.iter().map(|(d, _)| *d).max().unwrap_or(0);
    let calendar = build_calendar(
        day_entries
            .iter()
            .flat_map(|(d, c)| std::iter::repeat_n(*d, *c)),
        today_day,
    );

    let created_at = viewer
        .get("createdAt")
        .and_then(Value::as_str)
        .map(|s| s.chars().take(10).collect())
        .unwrap_or_default();

    Ok(GithubProfile {
        login: as_opt_string(viewer.get("login")).unwrap_or_default(),
        name: as_opt_string(viewer.get("name")),
        location: as_opt_string(viewer.get("location")),
        created_at,
        public_repos: as_usize(viewer.pointer("/repositories/totalCount")),
        total_contributions: as_usize(cc.pointer("/contributionCalendar/totalContributions")),
        commits: as_usize(cc.get("totalCommitContributions")),
        pull_requests: as_usize(cc.get("totalPullRequestContributions")),
        reviews: as_usize(cc.get("totalPullRequestReviewContributions")),
        issues: as_usize(cc.get("totalIssueContributions")),
        restricted: as_usize(cc.get("restrictedContributionsCount")),
        calendar,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_graphql_profile_response() {
        let body = json!({
            "data": { "viewer": {
                "login": "GerardoIbarra",
                "name": "Luis Ibarra",
                "location": "Colima/Guadalajara",
                "createdAt": "2018-03-10T12:00:00Z",
                "repositories": { "totalCount": 10 },
                "contributionsCollection": {
                    "totalCommitContributions": 93,
                    "totalPullRequestContributions": 6,
                    "totalPullRequestReviewContributions": 1,
                    "totalIssueContributions": 0,
                    "restrictedContributionsCount": 3400,
                    "contributionCalendar": {
                        "totalContributions": 3506,
                        "weeks": [
                            { "contributionDays": [
                                { "date": "2026-11-29", "contributionCount": 4 },
                                { "date": "2026-11-30", "contributionCount": 0 }
                            ]},
                            { "contributionDays": [
                                { "date": "2026-12-01", "contributionCount": 7 }
                            ]}
                        ]
                    }
                }
            }}
        });

        let p = parse_profile_response(&body).expect("parse profile");
        assert_eq!(p.login, "GerardoIbarra");
        assert_eq!(p.public_repos, 10);
        assert_eq!(p.total_contributions, 3506);
        assert_eq!(p.created_at, "2018-03-10");
        assert_eq!(p.calendar.total(), 11);
        assert_eq!(p.activity_permille()[0], 930);
    }

    #[test]
    fn surfaces_graphql_errors() {
        let body = json!({ "errors": [ { "message": "Bad credentials" } ] });
        let err = parse_profile_response(&body).unwrap_err();
        assert!(err.to_string().contains("Bad credentials"));
    }
}
