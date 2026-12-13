//! Panels and the compact card drawn from a Snapshot.

use crate::model::{Day, Event, RepoStat, Snapshot};
use crate::stats;
use crate::ui::Tooltip;
use crate::ui::heatmap::{Heatmap, day_at, legend, month_labels, tooltip_text, visible_weeks};
use chrono::{DateTime, NaiveDate};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const ACCENT: Color = Color::Rgb(0x5a, 0xa9, 0xe6);
pub const DIM: Color = Color::Rgb(0x6b, 0x76, 0x86);
const BORDER: Color = Color::Rgb(0x2a, 0x33, 0x42);

// Replaces control chars with spaces and cuts to max display columns with an ellipsis.
pub fn truncate(s: &str, max: usize) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.width() <= max {
        return clean;
    }
    if max == 0 {
        return String::new();
    }
    // Reserve one column for the ellipsis.
    let (mut out, mut used) = (String::new(), 0);
    for c in clean.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > max {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

// Truncates to w columns then pads with spaces so columns line up.
fn pad(s: &str, w: usize) -> String {
    let t = truncate(s, w);
    let fill = w.saturating_sub(t.width());
    format!("{t}{}", " ".repeat(fill))
}

fn dim() -> Style {
    Style::new().fg(DIM)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

// Bordered panel with an accent title.
fn panel(title: &str) -> Block<'_> {
    Block::bordered()
        .border_style(Style::new().fg(BORDER))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
}

// Newest calendar day, or the date of `now` when there is no calendar.
fn today(s: &Snapshot, now: i64) -> NaiveDate {
    let last = s
        .weeks
        .iter()
        .rev()
        .flat_map(|w| w.iter().rev())
        .next()
        .map(|d| d.date);
    last.unwrap_or_else(|| {
        DateTime::from_timestamp(now, 0)
            .unwrap_or_default()
            .date_naive()
    })
}

// "<bold n> label" line used for the repo, star and follower counts.
fn count_line(n: u32, label: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(n.to_string(), bold()),
        Span::raw(format!(" {label}")),
    ])
}

// Lines for the summary: total, streaks, busiest day and the three counts.
fn summary_lines(s: &Snapshot, now: i64) -> Vec<Line<'static>> {
    let days: Vec<Day> = s.weeks.iter().flatten().cloned().collect();
    let (best, current) = stats::streaks(&days, today(s, now));
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                s.total.to_string(),
                bold().fg(Color::White).add_modifier(Modifier::UNDERLINED),
            ),
            Span::styled(" contrib./yr", dim()),
        ]),
        Line::styled(format!("Best {best}d · Now {current}d"), dim()),
    ];
    if let Some((day, peak)) = stats::busiest(&days) {
        lines.push(Line::styled(format!("Busiest {day} · Peak {peak}"), dim()));
    }
    lines.push(count_line(s.repo_count, "repos"));
    lines.push(count_line(s.stars, "stars"));
    lines.push(count_line(s.followers, "followers"));
    lines
}

// Summary text inside a bordered panel.
pub fn summary(f: &mut Frame, area: Rect, s: &Snapshot, now: i64) {
    let block = panel("SUMMARY");
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(summary_lines(s, now)), inner);
}

// Columns of the weekday label gutter ("Mon " etc.) left of the calendar.
const GUTTER: u16 = 4;

// Columns per week: one sextant tile plus its built-in gap.
const CELL_W: u16 = 2;

// Month label row as text; a label that would be cut by the edge is dropped.
fn month_row(weeks: &[Vec<Day>], cell_w: u16, width: usize) -> String {
    let mut row = vec![' '; width];
    for (col, name) in month_labels(weeks, cell_w) {
        let col = col as usize;
        if col + name.chars().count() > width {
            continue;
        }
        for (i, c) in name.chars().enumerate() {
            row[col + i] = c;
        }
    }
    row.into_iter().collect()
}

// Calendar with month labels, weekday labels and a legend, left-aligned in area.
// Returns the tooltip for the hovered day so the caller can draw it on top of everything.
pub fn heatmap_view(
    f: &mut Frame,
    area: Rect,
    s: &Snapshot,
    hover: Option<(u16, u16)>,
) -> Option<Tooltip> {
    let cell_w = CELL_W;
    if s.weeks.is_empty() {
        f.render_widget(Paragraph::new("no data").style(dim()), area);
        return None;
    }
    // Weekday labels only when they leave room for at least 20 weeks.
    let gutter = if area.width >= GUTTER + cell_w * 20 {
        GUTTER
    } else {
        0
    };
    let weeks = visible_weeks(&s.weeks, area.width - gutter, cell_w);
    let grid_w = weeks.len() as u16 * cell_w;
    let left = area.x;
    let gx = left + gutter;
    let [labels, grid, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(7),
        Constraint::Min(0),
    ])
    .areas(area);

    // Month labels may run past the grid's right edge up to the panel edge.
    let label_w = area.right() - gx;
    let label_area = Rect::new(gx, labels.y, label_w, labels.height);
    f.render_widget(
        Paragraph::new(month_row(weeks, cell_w, label_w as usize)).style(dim()),
        label_area,
    );
    if gutter > 0 {
        for (row, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
            if row < grid.height {
                let at = Rect::new(left, grid.y + row, gutter, 1);
                f.render_widget(Paragraph::new(name).style(dim()), at);
            }
        }
    }
    let grid = Rect::new(gx, grid.y, grid_w, grid.height);
    f.render_widget(
        Heatmap {
            weeks,
            cell_w,
            hover,
        },
        grid,
    );
    // Legend right-aligned under the grid.
    if foot.height > 0 {
        let at = Rect::new(left, foot.y, gutter + grid_w, 1);
        f.render_widget(
            Paragraph::new(legend(dim())).alignment(Alignment::Right),
            at,
        );
    }
    let (hx, hy) = hover?;
    let day = day_at(weeks, grid, cell_w, hx, hy)?;
    Some(Tooltip {
        x: gx + (hx - gx) / cell_w * cell_w,
        y: hy,
        text: tooltip_text(day),
    })
}

// Year calendar inside a bordered panel.
pub fn heatmap_panel(
    f: &mut Frame,
    area: Rect,
    s: &Snapshot,
    hover: Option<(u16, u16)>,
) -> Option<Tooltip> {
    let block = panel("CONTRIBUTIONS · LAST YEAR");
    let inner = block.inner(area);
    f.render_widget(block, area);
    heatmap_view(f, inner, s, hover)
}

// Language share bars.
pub fn languages(f: &mut Frame, area: Rect, s: &Snapshot) {
    let block = panel("LANGUAGES");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let shares = stats::language_shares(&s.repos);
    if shares.is_empty() {
        f.render_widget(Paragraph::new("no data").style(dim()), inner);
        return;
    }
    let bar_w = (inner.width as usize).saturating_sub(8 + 1 + 5);
    let lines: Vec<Line> = shares
        .iter()
        .map(|(name, pct)| {
            let filled = bar_w * *pct as usize / 100;
            Line::from(vec![
                Span::styled(pad(name, 8), dim()),
                Span::raw(" "),
                Span::styled("█".repeat(filled), Style::new().fg(ACCENT)),
                Span::raw(format!("{}{pct:>4}%", " ".repeat(bar_w - filled))),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// Repos sorted by commits in the last year, most active first.
fn repos_by_commits(s: &Snapshot) -> Vec<&RepoStat> {
    let mut repos: Vec<&RepoStat> = s.repos.iter().collect();
    repos.sort_by(|a, b| {
        b.commits_year
            .cmp(&a.commits_year)
            .then(a.name.cmp(&b.name))
    });
    repos
}

// Left text, right-aligned dim text, exactly `width` columns.
fn split_row(left: &str, right: &str, width: usize) -> Line<'static> {
    let rw = right.width();
    let left = pad(left, width.saturating_sub(rw + 1));
    Line::from(vec![
        Span::raw(left),
        Span::raw(" "),
        Span::styled(right.to_string(), dim()),
    ])
}

// One repo row: name plus language, stars and commits.
fn repo_line(r: &RepoStat, width: usize, with_lang: bool) -> Line<'static> {
    let lang = r.language.as_deref().unwrap_or("-");
    let right = if with_lang {
        format!("{lang}  ★ {} · {} commits", r.stars, r.commits_year)
    } else {
        format!("★ {} · {} commits", r.stars, r.commits_year)
    };
    split_row(&r.name, &right, width)
}

// Top repos by commits that fit in the panel.
pub fn top_repos(f: &mut Frame, area: Rect, s: &Snapshot) {
    let block = panel("TOP REPOS");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let lines: Vec<Line> = repos_by_commits(s)
        .into_iter()
        .take(inner.height as usize)
        .map(|r| repo_line(r, inner.width as usize, false))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// Full scrollable repo list for the Repos tab.
pub fn repos_tab(f: &mut Frame, area: Rect, s: &Snapshot, scroll: usize) {
    let block = panel("REPOS");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let skip = scroll.min(s.repos.len().saturating_sub(1));
    let lines: Vec<Line> = repos_by_commits(s)
        .into_iter()
        .skip(skip)
        .take(inner.height as usize)
        .map(|r| repo_line(r, inner.width as usize, true))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// One activity row: repo, message and relative age.
fn event_line(e: &Event, now: i64, width: usize) -> Line<'static> {
    let age = stats::relative_age(now, e.at);
    let repo_w = 12.min(width / 3);
    let text_w = width.saturating_sub(repo_w + age.width() + 2);
    Line::from(vec![
        Span::styled(pad(&e.repo, repo_w), dim()),
        Span::raw(" "),
        Span::raw(pad(&e.text, text_w)),
        Span::raw(" "),
        Span::styled(age, dim()),
    ])
}

// Activity rows without chrome, skipping `skip` and showing up to `take`.
fn activity_lines(
    s: &Snapshot,
    now: i64,
    width: usize,
    skip: usize,
    take: usize,
) -> Vec<Line<'static>> {
    s.events
        .iter()
        .skip(skip)
        .take(take)
        .map(|e| event_line(e, now, width))
        .collect()
}

// Bordered activity list; `scroll` skips rows from the top.
pub fn activity(f: &mut Frame, area: Rect, s: &Snapshot, now: i64, scroll: usize) {
    let block = panel("RECENT ACTIVITY");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let skip = scroll.min(s.events.len().saturating_sub(1));
    let lines = activity_lines(s, now, inner.width as usize, skip, inner.height as usize);
    f.render_widget(Paragraph::new(lines), inner);
}

// Borderless card for narrow terminals: heatmap, summary, 4 activity rows.
pub fn compact_card(
    f: &mut Frame,
    area: Rect,
    s: &Snapshot,
    now: i64,
    hover: Option<(u16, u16)>,
) -> Option<Tooltip> {
    let [top, _, label, rows] = Layout::vertical([
        Constraint::Length(8),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    let [heat, _, sum] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(2),
        Constraint::Length(24),
    ])
    .areas(top);
    let tip = heatmap_view(f, heat, s, hover);
    // Summary starts below the month label row so it lines up with the grid.
    let sum = Rect {
        y: sum.y + 1,
        height: sum.height.saturating_sub(1),
        ..sum
    };
    f.render_widget(Paragraph::new(summary_lines(s, now)), sum);
    f.render_widget(
        Paragraph::new(Span::styled(
            "RECENT ACTIVITY",
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        label,
    );
    let take = (rows.height as usize).min(4);
    f.render_widget(
        Paragraph::new(activity_lines(s, now, rows.width as usize, 0, take)),
        rows,
    );
    tip
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;
    use unicode_width::UnicodeWidthStr;

    // One Sunday-first week starting on the given date.
    fn week_from(y: i32, m: u32, d: u32) -> Vec<Day> {
        let start = NaiveDate::from_ymd_opt(y, m, d).unwrap();
        (0..7)
            .map(|i| Day {
                date: start + chrono::Days::new(i),
                count: 0,
                level: 0,
            })
            .collect()
    }

    #[test]
    fn month_row_drops_label_cut_by_edge() {
        // Jan at col 0, Feb at col 8 (4 weeks x 2 cols); width 10 cuts "Feb".
        let weeks: Vec<Vec<Day>> = (0..5)
            .map(|i| {
                let d = NaiveDate::from_ymd_opt(2026, 1, 4).unwrap() + chrono::Days::new(i * 7);
                week_from(d.year(), d.month(), d.day())
            })
            .collect();
        let narrow = month_row(&weeks, 2, 10);
        assert_eq!(narrow.trim_end(), "Jan");
        let wide = month_row(&weeks, 2, 12);
        assert_eq!(wide.trim_end(), "Jan     Feb");
    }

    #[test]
    fn truncate_short_text_unchanged() {
        assert_eq!(truncate("hello", 10), "hello");
    }

    #[test]
    fn truncate_control_chars_become_spaces() {
        assert_eq!(truncate("line one\nline two", 40), "line one line two");
    }

    #[test]
    fn truncate_respects_display_width_of_wide_chars() {
        let out = truncate("日本語のコミットメッセージ", 9);
        assert!(out.width() <= 9, "{out}");
        assert!(out.ends_with('…'));
    }

    #[test]
    fn truncate_zero_width_is_empty() {
        assert_eq!(truncate("abc", 0), "");
    }

    #[test]
    fn today_uses_latest_day_in_last_week() {
        let mut s = Snapshot {
            login: "demo".into(),
            fetched_at: 0,
            total: 5,
            weeks: vec![vec![
                Day {
                    date: NaiveDate::from_ymd_opt(2026, 12, 6).unwrap(),
                    count: 0,
                    level: 0,
                },
                Day {
                    date: NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
                    count: 2,
                    level: 1,
                },
                Day {
                    date: NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
                    count: 3,
                    level: 2,
                },
            ]],
            repo_count: 0,
            followers: 0,
            stars: 0,
            repos: vec![],
            events: vec![],
        };
        assert_eq!(today(&s, 0), NaiveDate::from_ymd_opt(2026, 12, 8).unwrap());
        s.weeks.push(vec![]);
        assert_eq!(today(&s, 0), NaiveDate::from_ymd_opt(2026, 12, 8).unwrap());
    }
}
