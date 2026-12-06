//! Pure derivations from a contribution calendar and repo list.

use crate::model::{Day, RepoStat};
use chrono::{Datelike, NaiveDate, Weekday};
use std::collections::BTreeMap;

// Returns (best, current) streak lengths; days ascending by date.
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

    // Current: walk back from today, or yesterday when today is still empty.
    let count_on = |date: NaiveDate| days.iter().find(|d| d.date == date).map_or(0, |d| d.count);
    let mut anchor = today;
    if count_on(anchor) == 0 {
        anchor = today.pred_opt().unwrap_or(today);
    }
    let mut current = 0;
    while count_on(anchor) > 0 {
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

// Top 4 languages by repo count as percentages, plus "Other" when more exist.
pub fn language_shares(repos: &[RepoStat]) -> Vec<(String, u8)> {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for lang in repos.iter().filter_map(|r| r.language.as_deref()) {
        *counts.entry(lang).or_default() += 1;
    }
    let total: u32 = counts.values().sum();
    if total == 0 {
        return Vec::new();
    }
    // Count descending; BTreeMap order keeps ties alphabetical (sort is stable).
    let mut sorted: Vec<(&str, u32)> = counts.into_iter().collect();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.1));
    let pct = |n: u32| ((n as f64) * 100.0 / total as f64).round() as u8;
    let mut out: Vec<(String, u8)> = sorted
        .iter()
        .take(4)
        .map(|(l, n)| (l.to_string(), pct(*n)))
        .collect();
    if sorted.len() > 4 {
        out.push((
            "Other".into(),
            pct(sorted[4..].iter().map(|(_, n)| n).sum()),
        ));
    }
    out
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
        assert_eq!(got[0], ("Rust".to_string(), 33));
        assert_eq!(got[4].0, "Other");
    }

    #[test]
    fn language_shares_empty_repos() {
        assert!(language_shares(&[]).is_empty());
        assert!(language_shares(&[repo(None)]).is_empty());
    }

    #[test]
    fn relative_age_units() {
        assert_eq!(relative_age(10_000, 10_000 - 300), "5m");
        assert_eq!(relative_age(100_000, 100_000 - 6 * 3600), "6h");
        assert_eq!(relative_age(2_000_000, 2_000_000 - 15 * 86_400), "15d");
        assert_eq!(relative_age(100, 500), "0m");
    }
}
