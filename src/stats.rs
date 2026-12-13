//! Pure derivations from a contribution calendar and repo list.

use crate::model::{Day, RepoStat, Snapshot};
use chrono::{DateTime, Datelike, NaiveDate, Weekday};
use std::collections::BTreeMap;

// Precomputed dashboard metrics cached on App so hover/scroll redraws avoid re-sorting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedStats {
    pub best_streak: u32,
    pub current_streak: u32,
    pub busiest: Option<(Weekday, u32)>,
    pub languages: Vec<LanguageShare>,
    pub repos_by_commits: Vec<usize>,
}

// Newest calendar day, or the date of `now` when the calendar is empty.
pub fn latest_day(s: &Snapshot, now: i64) -> NaiveDate {
    s.weeks
        .iter()
        .rev()
        .flat_map(|w| w.iter().rev())
        .next()
        .map(|d| d.date)
        .unwrap_or_else(|| {
            DateTime::from_timestamp(now, 0)
                .unwrap_or_default()
                .date_naive()
        })
}

impl DerivedStats {
    // Computes all derived dashboard metrics once per snapshot load.
    pub fn from_snapshot(s: &Snapshot, now: i64) -> Self {
        let total_days = s.weeks.iter().map(Vec::len).sum();
        let mut days = Vec::with_capacity(total_days);
        for w in &s.weeks {
            days.extend(w.iter().cloned());
        }
        let (best_streak, current_streak) = streaks(&days, latest_day(s, now));
        let busiest = busiest(&days);
        let languages = language_shares(&s.repos);
        let mut repos_by_commits: Vec<usize> = (0..s.repos.len()).collect();
        repos_by_commits.sort_by(|&a, &b| {
            s.repos[b]
                .commits_year
                .cmp(&s.repos[a].commits_year)
                .then(s.repos[a].name.cmp(&s.repos[b].name))
        });
        Self {
            best_streak,
            current_streak,
            busiest,
            languages,
            repos_by_commits,
        }
    }
}

// Returns (best, current) streak lengths in O(N); days ascending by date.
pub fn streaks(days: &[Day], today: NaiveDate) -> (u32, u32) {
    // Best: longest run of consecutive dates with contributions.
    let (mut best, mut run) = (0u32, 0u32);
    let mut prev: Option<NaiveDate> = None;
    for d in days {
        let consecutive = prev.is_some_and(|p| d.date.signed_duration_since(p).num_days() == 1);
        run = match (d.count > 0, consecutive) {
            (false, _) => 0,
            (true, true) => run + 1,
            (true, false) => 1,
        };
        best = best.max(run);
        prev = Some(d.date);
    }

    // Current: binary-search anchor (today, or yesterday if today is empty) and walk backward.
    let mut anchor = today;
    let at_today = days.partition_point(|d| d.date <= anchor);
    let today_active = at_today
        .checked_sub(1)
        .is_some_and(|i| days[i].date == anchor && days[i].count > 0);
    if !today_active {
        let Some(prev_day) = today.pred_opt() else {
            return (best, 0);
        };
        anchor = prev_day;
    }

    let mut idx = days.partition_point(|d| d.date <= anchor);
    let mut current = 0;
    while idx > 0 {
        idx -= 1;
        let d = &days[idx];
        if d.date != anchor || d.count == 0 {
            break;
        }
        current += 1;
        match anchor.pred_opt() {
            Some(p) => anchor = p,
            None => break,
        }
    }
    (best, current)
}

// Weekday with the most contributions plus the single-day peak.
pub fn busiest(days: &[Day]) -> Option<(Weekday, u32)> {
    let mut totals = [0u32; 7];
    let mut peak = 0;
    for d in days {
        totals[d.date.weekday().num_days_from_monday() as usize] += d.count;
        peak = peak.max(d.count);
    }
    // First weekday wins ties because max_by_key keeps the last, so scan reversed.
    let (idx, total) = totals.iter().enumerate().rev().max_by_key(|(_, t)| **t)?;
    (*total > 0).then(|| (Weekday::try_from(idx as u8).unwrap(), peak))
}

// Aggregated language bucket for the Languages gauge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageShare {
    pub name: String,
    pub pct: u8,
    pub color: Option<String>,
}

// Top 4 languages by repo count as exact-sum percentages, plus "Other" when more exist.
pub fn language_shares(repos: &[RepoStat]) -> Vec<LanguageShare> {
    let mut counts: BTreeMap<&str, (u32, Option<&str>)> = BTreeMap::new();
    for r in repos {
        let Some(lang) = r.language.as_deref() else {
            continue;
        };
        let entry = counts.entry(lang).or_insert((0, None));
        entry.0 += 1;
        if entry.1.is_none() {
            entry.1 = r.language_color.as_deref();
        }
    }
    let total: u32 = counts.values().map(|(c, _)| *c).sum();
    if total == 0 {
        return Vec::new();
    }
    // Count descending; BTreeMap order keeps ties alphabetical (sort is stable).
    let mut sorted: Vec<(&str, u32, Option<&str>)> = counts
        .into_iter()
        .map(|(lang, (count, color))| (lang, count, color))
        .collect();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut buckets: Vec<(&str, u32, Option<&str>)> = sorted.iter().take(4).copied().collect();
    if sorted.len() > 4 {
        let rest: u32 = sorted[4..].iter().map(|(_, c, _)| *c).sum();
        buckets.push(("Other", rest, None));
    }

    // Hamilton / largest-remainder allocation so displayed shares always sum to 100%.
    let mut pcts: Vec<u8> = Vec::with_capacity(buckets.len());
    let mut remainders: Vec<(u32, usize)> = Vec::with_capacity(buckets.len());
    let mut sum: u32 = 0;
    for (i, (_, count, _)) in buckets.iter().enumerate() {
        let num = *count * 100;
        let floor = num / total;
        pcts.push(floor as u8);
        remainders.push((num % total, i));
        sum += floor;
    }
    let leftover = 100u32.saturating_sub(sum) as usize;
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, idx) in remainders.into_iter().take(leftover) {
        pcts[idx] += 1;
    }

    buckets
        .into_iter()
        .zip(pcts)
        .map(|((name, _, color), pct)| LanguageShare {
            name: name.to_string(),
            pct,
            color: color.map(String::from),
        })
        .collect()
}

// Compact age label: minutes under 1h, hours under 1d, else days.
pub fn relative_age(now: i64, at: i64) -> String {
    let secs = (now - at).max(0);
    match secs {
        0..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32, count: u32) -> Day {
        Day {
            date: NaiveDate::from_ymd_opt(y, m, d).unwrap(),
            count,
            level: 0,
        }
    }

    fn repo(lang: Option<&str>) -> RepoStat {
        RepoStat {
            name: "r".into(),
            stars: 0,
            language: lang.map(String::from),
            language_color: None,
            commits_year: 0,
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    }

    #[test]
    fn streaks_best_and_current() {
        let days = [
            day(2026, 12, 1, 1),
            day(2026, 12, 2, 2),
            day(2026, 12, 3, 1),
            day(2026, 12, 4, 0),
            day(2026, 12, 5, 3),
            day(2026, 12, 6, 1),
            day(2026, 12, 7, 1),
        ];
        assert_eq!(streaks(&days, today()), (3, 3));
    }

    #[test]
    fn streak_current_skips_empty_today() {
        let days = [
            day(2026, 12, 4, 1),
            day(2026, 12, 5, 1),
            day(2026, 12, 6, 1),
            day(2026, 12, 7, 0),
        ];
        assert_eq!(streaks(&days, today()), (3, 3));
    }

    #[test]
    fn streaks_empty_calendar_is_zero_zero() {
        assert_eq!(streaks(&[], today()), (0, 0));
    }

    #[test]
    fn streaks_full_year_and_gaps() {
        let start = NaiveDate::from_ymd_opt(2025, 12, 8).unwrap();
        let full: Vec<Day> = (0..365u64)
            .map(|i| {
                let date = start + chrono::Days::new(i);
                Day {
                    date,
                    count: 1,
                    level: 1,
                }
            })
            .collect();
        let last = full.last().unwrap().date;
        assert_eq!(streaks(&full, last), (365, 365));

        // Single-day streak today when yesterday had 0 contributions.
        let single = [
            day(2026, 12, 5, 4),
            day(2026, 12, 6, 0),
            day(2026, 12, 7, 2),
        ];
        assert_eq!(streaks(&single, today()), (1, 1));

        // Date gap breaks current streak even if counts are non-zero.
        let gap = [day(2026, 12, 5, 2), day(2026, 12, 7, 1)];
        assert_eq!(streaks(&gap, today()), (1, 1));
    }

    #[test]
    fn busiest_none_for_empty() {
        assert_eq!(busiest(&[]), None);
    }

    #[test]
    fn busiest_picks_top_weekday_and_peak() {
        // 2026-12-01 is a Tuesday, 12-02 a Wednesday.
        let days = [
            day(2026, 12, 1, 4),
            day(2026, 12, 2, 2),
            day(2026, 12, 8, 14),
        ];
        assert_eq!(busiest(&days), Some((Weekday::Tue, 14)));
    }

    #[test]
    fn language_shares_top4_plus_other() {
        let repos = [
            repo(Some("Rust")),
            repo(Some("Rust")),
            repo(Some("Rust")),
            repo(Some("Python")),
            repo(Some("Python")),
            repo(Some("Lua")),
            repo(Some("Shell")),
            repo(Some("Go")),
            repo(Some("C")),
            repo(None),
        ];
        let got = language_shares(&repos);
        assert_eq!(got.len(), 5);
        assert_eq!(
            got[0],
            LanguageShare {
                name: "Rust".to_string(),
                pct: 34,
                color: None,
            }
        );
        assert_eq!(got[4].name, "Other");
        assert_eq!(got.iter().map(|s| s.pct as u32).sum::<u32>(), 100);
    }

    #[test]
    fn language_shares_empty_repos() {
        assert!(language_shares(&[]).is_empty());
        assert!(language_shares(&[repo(None)]).is_empty());
    }

    #[test]
    fn language_shares_sum_to_100() {
        // 29 repos across 5 buckets: previously summed to 99%.
        let mut repos = Vec::new();
        for (lang, count) in [
            ("Python", 12),
            ("Rust", 7),
            ("Java", 3),
            ("HTML", 2),
            ("Lua", 2),
            ("Shell", 2),
            ("Go", 1),
        ] {
            for _ in 0..count {
                repos.push(repo(Some(lang)));
            }
        }
        let shares = language_shares(&repos);
        let sum: u32 = shares.iter().map(|s| s.pct as u32).sum();
        assert_eq!(sum, 100);

        // Equal 3-way split: previously summed to 99%.
        let equal = [repo(Some("A")), repo(Some("B")), repo(Some("C"))];
        let equal_shares = language_shares(&equal);
        let equal_sum: u32 = equal_shares.iter().map(|s| s.pct as u32).sum();
        assert_eq!(equal_sum, 100);
    }

    #[test]
    fn relative_age_units() {
        assert_eq!(relative_age(10_000, 10_000 - 300), "5m");
        assert_eq!(relative_age(100_000, 100_000 - 6 * 3600), "6h");
        assert_eq!(relative_age(2_000_000, 2_000_000 - 15 * 86_400), "15d");
        assert_eq!(relative_age(100, 500), "0m");
    }
}
