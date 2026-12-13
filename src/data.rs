//! Fetches GitHub data through the `gh` CLI and parses it into a Snapshot.

use crate::model::{Day, Event, RepoStat, Snapshot};
use chrono::{DateTime, NaiveDate};
use color_eyre::eyre::{Result, eyre};
use serde_json::Value;
use std::process::Command;

// GraphQL query: calendar, followers, and the 30 most recently pushed owned repos.
const QUERY: &str = "query($login:String!,$since:GitTimestamp!){user(login:$login){login \
followers{totalCount} repositories(first:30,ownerAffiliations:OWNER,orderBy:{field:PUSHED_AT,direction:DESC}){\
totalCount nodes{name stargazerCount primaryLanguage{name color} \
defaultBranchRef{target{... on Commit{history(since:$since){totalCount}}}}}} \
contributionsCollection{contributionCalendar{totalContributions weeks{contributionDays{\
date contributionCount contributionLevel}}}}}}";

// Runs gh and returns stdout; errors name a missing or logged-out gh.
fn gh(args: &[&str]) -> Result<String> {
    let out = Command::new("gh").args(args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            eyre!("gh not found: install GitHub CLI, then run: gh auth login")
        } else {
            eyre!("failed to run gh: {e}")
        }
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(eyre!(
            "gh failed: {} (not logged in? run: gh auth login)",
            err.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

// Reads a non-negative integer at a JSON pointer, clamping to u32::MAX.
fn num(v: &Value, ptr: &str) -> u32 {
    v.pointer(ptr)
        .and_then(Value::as_u64)
        .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

// True for a plausible GitHub login: 1-39 ASCII letters, digits, '-' or '_'.
pub fn valid_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// Returns the login argument, or the authenticated user's login from gh.
pub fn resolve_login(arg: Option<&str>) -> Result<String> {
    match arg {
        Some(l) => Ok(l.to_string()),
        None => Ok(gh(&["api", "user", "-q", ".login"])?.trim().to_string()),
    }
}

// Parses the GraphQL response; events stay empty and are filled by fetch.
pub fn parse_graphql(json: &str, now: i64) -> Result<Snapshot> {
    let v: Value = serde_json::from_str(json)?;
    let user = v
        .pointer("/data/user")
        .filter(|u| !u.is_null())
        .ok_or_else(|| {
            let msg = v.pointer("/errors/0/message").and_then(Value::as_str);
            eyre!("GitHub user not found: {}", msg.unwrap_or("no such user"))
        })?;

    // Calendar weeks arrive oldest first; map GitHub's level names to 0..=4.
    let mut weeks = Vec::new();
    let cal = user.pointer("/contributionsCollection/contributionCalendar/weeks");
    for week in cal.and_then(Value::as_array).into_iter().flatten() {
        let days = week["contributionDays"].as_array().into_iter().flatten();
        weeks.push(
            days.filter_map(|d| {
                let date = NaiveDate::parse_from_str(d["date"].as_str()?, "%Y-%m-%d").ok()?;
                let level = match d["contributionLevel"].as_str()? {
                    "FIRST_QUARTILE" => 1,
                    "SECOND_QUARTILE" => 2,
                    "THIRD_QUARTILE" => 3,
                    "FOURTH_QUARTILE" => 4,
                    _ => 0,
                };
                let count = d["contributionCount"].as_u64()? as u32;
                Some(Day { date, count, level })
            })
            .collect(),
        );
    }

    // Repos with no language or an empty default branch fall back to None / 0.
    let nodes = user
        .pointer("/repositories/nodes")
        .and_then(Value::as_array);
    let repos: Vec<RepoStat> = nodes
        .into_iter()
        .flatten()
        .map(|r| RepoStat {
            name: r["name"].as_str().unwrap_or_default().to_string(),
            stars: num(r, "/stargazerCount"),
            language: r
                .pointer("/primaryLanguage/name")
                .and_then(Value::as_str)
                .map(String::from),
            language_color: r
                .pointer("/primaryLanguage/color")
                .and_then(Value::as_str)
                .map(String::from),
            commits_year: num(r, "/defaultBranchRef/target/history/totalCount"),
        })
        .collect();

    Ok(Snapshot {
        login: user["login"].as_str().unwrap_or_default().to_string(),
        fetched_at: now,
        total: num(
            user,
            "/contributionsCollection/contributionCalendar/totalContributions",
        ),
        weeks,
        repo_count: num(user, "/repositories/totalCount"),
        followers: num(user, "/followers/totalCount"),
        stars: repos.iter().map(|r| r.stars).sum(),
        repos,
        events: Vec::new(),
    })
}

// Parses the REST events response into short one-line events.
pub fn parse_events(json: &str) -> Result<Vec<Event>> {
    let v: Value = serde_json::from_str(json)?;
    let list = v
        .as_array()
        .ok_or_else(|| eyre!("events response is not a list"))?;
    Ok(list.iter().map(event_from).collect())
}

// Builds one event: repo name without owner, short label, unix time.
fn event_from(e: &Value) -> Event {
    let repo = e["repo"]["name"].as_str().unwrap_or_default();
    let p = &e["payload"];
    let get = |k: &str| p[k].as_str().unwrap_or_default();
    let text = match e["type"].as_str().unwrap_or_default() {
        "PushEvent" => match get("ref").strip_prefix("refs/heads/") {
            Some(b) => format!("pushed to {b}"),
            None => "pushed".to_string(),
        },
        "CreateEvent" => format!("created {} {}", get("ref_type"), get("ref")),
        "DeleteEvent" => format!("deleted {} {}", get("ref_type"), get("ref")),
        "PullRequestEvent" => format!("{} pull request", get("action")),
        "IssuesEvent" => format!("{} issue", get("action")),
        "WatchEvent" => "starred".to_string(),
        "ReleaseEvent" => "published release".to_string(),
        other => other.to_string(),
    };
    let at = e["created_at"]
        .as_str()
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
        .map_or(0, |t| t.timestamp());
    Event {
        repo: repo.rsplit('/').next().unwrap_or(repo).to_string(),
        text: text.trim().to_string(),
        at,
    }
}

// Runs both gh calls concurrently and merges them into one Snapshot.
pub fn fetch(login: &str, now: i64) -> Result<Snapshot> {
    let since = DateTime::from_timestamp(now - 365 * 86_400, 0)
        .ok_or_else(|| eyre!("bad timestamp"))?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let query = format!("query={QUERY}");
    let login_arg = format!("login={login}");
    let since_arg = format!("since={since}");
    let events_path = format!("users/{login}/events?per_page=30");

    let (graphql, events) = std::thread::scope(|s| {
        let ev_handle = s.spawn(|| gh(&["api", &events_path]));
        let gql_res = gh(&[
            "api", "graphql", "-f", &query, "-f", &login_arg, "-f", &since_arg,
        ]);
        let ev_res = ev_handle
            .join()
            .unwrap_or_else(|_| Err(eyre!("events thread panicked")));
        (gql_res, ev_res)
    });

    let mut snap = parse_graphql(&graphql?, now)?;
    snap.events = parse_events(&events?)?;
    Ok(snap)
}

#[cfg(test)]
mod tests {
    #[test]
    fn valid_login_accepts_real_names() {
        for l in ["demo", "Furina-star", "a", "user_abc", &"x".repeat(39)] {
            assert!(super::valid_login(l), "{l}");
        }
    }

    #[test]
    fn valid_login_rejects_unsafe_names() {
        for l in ["", "../x", "a/b", "a b", "a\nb", "日本", &"x".repeat(40)] {
            assert!(!super::valid_login(l), "{l:?}");
        }
    }

    use super::*;
    use chrono::DateTime;

    const GRAPHQL: &str = include_str!("../tests/fixtures/graphql.json");
    const EVENTS: &str = include_str!("../tests/fixtures/events.json");

    #[test]
    fn parse_graphql_totals() {
        let s = parse_graphql(GRAPHQL, 1000).unwrap();
        assert_eq!(s.login, "demo");
        assert_eq!(s.fetched_at, 1000);
        assert_eq!(s.total, 242);
        assert_eq!(s.followers, 3);
        assert_eq!(s.repo_count, 15);
        assert_eq!(s.stars, 3);
        assert_eq!(s.weeks.len(), 2);
        assert_eq!(s.weeks[0].len(), 7);
        assert_eq!(s.weeks[0][4].level, 4);
        assert_eq!(s.weeks[0][4].count, 14);
        assert_eq!(s.repos[0].commits_year, 88);
        assert_eq!(s.repos[0].language_color.as_deref(), Some("#dea584"));
        assert_eq!(s.repos[1].language, None);
        assert_eq!(s.repos[1].language_color, None);
        assert_eq!(s.repos[2].commits_year, 0);
        assert_eq!(s.repos[2].language_color.as_deref(), Some("#3572A5"));
        assert!(s.events.is_empty());
    }

    #[test]
    fn parse_graphql_missing_language_color_is_none() {
        let json = r#"{"data":{"user":{"login":"x","followers":{"totalCount":0},
            "repositories":{"totalCount":1,"nodes":[{"name":"a","stargazerCount":0,"primaryLanguage":{"name":"Rust"},"defaultBranchRef":null}]},
            "contributionsCollection":{"contributionCalendar":{"totalContributions":0,"weeks":[]}}}}}"#;
        let s = parse_graphql(json, 1).unwrap();
        assert_eq!(s.repos[0].language.as_deref(), Some("Rust"));
        assert_eq!(s.repos[0].language_color, None);
    }

    #[test]
    fn parse_graphql_empty_calendar() {
        let json = r#"{"data":{"user":{"login":"x","followers":{"totalCount":0},
            "repositories":{"totalCount":0,"nodes":[]},
            "contributionsCollection":{"contributionCalendar":{"totalContributions":0,"weeks":[]}}}}}"#;
        let s = parse_graphql(json, 1).unwrap();
        assert!(s.weeks.is_empty() && s.repos.is_empty());
        assert_eq!(s.total, 0);
    }

    #[test]
    fn parse_graphql_unknown_user_errors() {
        assert!(parse_graphql(r#"{"data":{"user":null}}"#, 1).is_err());
    }

    #[test]
    fn parse_events_push_uses_branch() {
        let ev = parse_events(EVENTS).unwrap();
        let at = DateTime::parse_from_rfc3339("2026-12-05T02:20:10Z")
            .unwrap()
            .timestamp();
        assert_eq!(ev[0].repo, "alpha");
        assert_eq!(ev[0].text, "pushed to main");
        assert_eq!(ev[0].at, at);
    }

    #[test]
    fn parse_events_labels_and_unknown_type() {
        let texts: Vec<String> = parse_events(EVENTS)
            .unwrap()
            .into_iter()
            .map(|e| e.text)
            .collect();
        assert_eq!(
            texts,
            [
                "pushed to main",
                "created branch feature/ui",
                "opened pull request",
                "starred",
                "GollumEvent"
            ]
        );
    }

    // Hits the real API for the logged-in user; run with --ignored.
    #[test]
    #[ignore]
    fn live_fetch() {
        let login = resolve_login(None).unwrap();
        let s = fetch(&login, 0).unwrap();
        assert!(s.total > 0);
    }
}
