//! Panels and the compact card drawn from a Snapshot.

use crate::model::{Day, Event, RepoStat, Snapshot};
use crate::stats::{self, DerivedStats};
use crate::theme::{Theme, parse_hex};
use crate::ui::Tooltip;
use crate::ui::heatmap::{Heatmap, day_at, legend, month_labels, tooltip_text, visible_weeks};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

// Replaces control chars with spaces and cuts to max display columns with an ellipsis.
pub fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.is_ascii() && s.len() <= max && !s.bytes().any(|b| b.is_ascii_control()) {
        return s.to_string();
    }
    let has_ctrl = s.chars().any(char::is_control);
    if !has_ctrl && s.width() <= max {
        return s.to_string();
    }
    // Reserve one column for the ellipsis when truncation is needed.
    let mut out = String::with_capacity(max.min(s.len()));
    let mut used = 0;
    let mut chars = s.chars();
    for c in chars.by_ref() {
        let ch = if c.is_control() { ' ' } else { c };
        let w = ch.width().unwrap_or(0);
        if used + w > max {
            // Backtrack so the ellipsis fits inside `max` columns.
            while used + 1 > max {
                if let Some(prev) = out.pop() {
                    used -= prev.width().unwrap_or(0);
                } else {
                    break;
                }
            }
            out.push('…');
            return out;
        }
        out.push(ch);
        used += w;
    }
    out
}

// Truncates to w columns then pads with spaces in place so columns line up.
fn pad(s: &str, w: usize) -> String {
    let mut t = truncate(s, w);
    let fill = w.saturating_sub(t.width());
    if fill > 0 {
        t.reserve(fill);
        t.extend(std::iter::repeat_n(' ', fill));
    }
    t
}

fn dim(theme: &Theme) -> Style {
    Style::new().fg(theme.dim)
}

fn text_style(theme: &Theme) -> Style {
    Style::new().fg(theme.text)
}

fn bold(theme: &Theme) -> Style {
    Style::new().fg(theme.text).add_modifier(Modifier::BOLD)
}

// Bordered panel with an accent title.
fn panel<'a>(title: &str, theme: &Theme) -> Block<'a> {
    Block::bordered()
        .border_style(Style::new().fg(theme.border))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(theme.accent).add_modifier(Modifier::BOLD),
        ))
}

// "<bold n> label" line used for the repo, star and follower counts.
fn count_line(n: u32, label: &str, theme: &Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(n.to_string(), bold(theme)),
        Span::styled(format!(" {label}"), text_style(theme)),
    ])
}

// Lines for the summary: total, streaks, busiest day and the three counts.
fn summary_lines(s: &Snapshot, d: &DerivedStats, theme: &Theme) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                s.total.to_string(),
                bold(theme).add_modifier(Modifier::UNDERLINED),
            ),
            Span::styled(" contrib./yr", dim(theme)),
        ]),
        Line::styled(
            format!("Best {}d · Now {}d", d.best_streak, d.current_streak),
            dim(theme),
        ),
    ];
    if let Some((day, peak)) = d.busiest {
        lines.push(Line::styled(
            format!("Busiest {day} · Peak {peak}"),
            dim(theme),
        ));
    }
    lines.push(count_line(s.repo_count, "repos", theme));
    lines.push(count_line(s.stars, "stars", theme));
    lines.push(count_line(s.followers, "followers", theme));
    lines
}

// Summary text inside a bordered panel.
pub fn summary(f: &mut Frame, area: Rect, s: &Snapshot, d: &DerivedStats, theme: &Theme) {
    let block = panel("SUMMARY", theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(summary_lines(s, d, theme)), inner);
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
    theme: &Theme,
) -> Option<Tooltip> {
    let cell_w = CELL_W;
    if s.weeks.is_empty() {
        f.render_widget(Paragraph::new("no data").style(dim(theme)), area);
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
        Paragraph::new(month_row(weeks, cell_w, label_w as usize)).style(dim(theme)),
        label_area,
    );
    if gutter > 0 {
        for (row, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
            if row < grid.height {
                let at = Rect::new(left, grid.y + row, gutter, 1);
                f.render_widget(Paragraph::new(name).style(dim(theme)), at);
            }
        }
    }
    let grid = Rect::new(gx, grid.y, grid_w, grid.height);
    f.render_widget(
        Heatmap {
            weeks,
            cell_w,
            hover,
            theme,
        },
        grid,
    );
    // Legend right-aligned under the grid.
    if foot.height > 0 {
        let at = Rect::new(left, foot.y, gutter + grid_w, 1);
        f.render_widget(
            Paragraph::new(legend(theme, dim(theme))).alignment(Alignment::Right),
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
    theme: &Theme,
) -> Option<Tooltip> {
    let block = panel("CONTRIBUTIONS · LAST YEAR", theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    heatmap_view(f, inner, s, hover, theme)
}

// Lifts near-black Linguist colors so bars stay readable on translucent dark terminals.
fn readable_fg(r: u8, g: u8, b: u8) -> Color {
    let luma = (299 * r as u32 + 587 * g as u32 + 114 * b as u32) / 1000;
    if luma < 50 {
        Color::Rgb(
            (r / 2).saturating_add(64),
            (g / 2).saturating_add(80),
            (b / 2).saturating_add(110),
        )
    } else {
        Color::Rgb(r, g, b)
    }
}

// Fallback Linguist colors for cached snapshots fetched before colors were queried.
fn linguist_fallback(name: &str) -> Option<(u8, u8, u8)> {
    match name {
        "Python" => Some((0x35, 0x72, 0xa5)),
        "Rust" => Some((0xde, 0xa5, 0x84)),
        "Java" => Some((0xb0, 0x72, 0x19)),
        "HTML" => Some((0xe3, 0x4c, 0x26)),
        "CSS" => Some((0x66, 0x33, 0x99)),
        "JavaScript" => Some((0xf1, 0xe0, 0x5a)),
        "TypeScript" => Some((0x31, 0x78, 0xc6)),
        "C" => Some((0x55, 0x55, 0x55)),
        "C++" => Some((0xf3, 0x4b, 0x7d)),
        "C#" => Some((0x17, 0x86, 0x00)),
        "Go" => Some((0x00, 0xad, 0xd8)),
        "Lua" => Some((0x00, 0x00, 0x80)),
        "Shell" => Some((0x89, 0xe0, 0x51)),
        "Ruby" => Some((0x70, 0x15, 0x16)),
        "PHP" => Some((0x4f, 0x5d, 0x95)),
        "Swift" => Some((0xf0, 0x51, 0x38)),
        "Kotlin" => Some((0xa9, 0x7b, 0xff)),
        "Zig" => Some((0xec, 0x91, 0x5c)),
        "Vue" => Some((0x41, 0xb8, 0x83)),
        "Svelte" => Some((0xff, 0x3e, 0x00)),
        "SCSS" => Some((0xc6, 0x53, 0x8c)),
        "Dart" => Some((0x00, 0xb4, 0xab)),
        "Nix" => Some((0x7e, 0x7e, 0xff)),
        "Dockerfile" => Some((0x38, 0x4d, 0x54)),
        "Makefile" => Some((0x42, 0x78, 0x19)),
        "Markdown" => Some((0x08, 0x3f, 0xa1)),
        "Haskell" => Some((0x5e, 0x50, 0x86)),
        "Elixir" => Some((0x6e, 0x4a, 0x7e)),
        "OCaml" => Some((0xef, 0x7a, 0x08)),
        _ => None,
    }
}

// Resolves a language bar color: dim for "Other", else API Linguist hex, fallback table, or accent.
fn language_color(name: &str, api_color: Option<&str>, theme: &Theme) -> Color {
    if name == "Other" {
        return theme.dim;
    }
    api_color
        .and_then(parse_hex)
        .or_else(|| linguist_fallback(name))
        .map_or(theme.accent, |(r, g, b)| readable_fg(r, g, b))
}

// Language share bars using slim lower-half blocks over a muted track.
pub fn languages(f: &mut Frame, area: Rect, d: &DerivedStats, theme: &Theme) {
    let block = panel("LANGUAGES", theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let shares = &d.languages;
    if shares.is_empty() {
        f.render_widget(Paragraph::new("no data").style(dim(theme)), inner);
        return;
    }
    let bar_w = (inner.width as usize).saturating_sub(8 + 1 + 5);
    let label_fg = Style::new().fg(theme.label);
    let lines: Vec<Line> = shares
        .iter()
        .map(|share| {
            let filled = if share.pct > 0 && bar_w > 0 {
                ((bar_w * share.pct as usize + 50) / 100).clamp(1, bar_w)
            } else {
                0
            };
            let empty = bar_w.saturating_sub(filled);
            let label_style = if share.name == "Other" {
                dim(theme)
            } else {
                label_fg
            };
            let bar_color = language_color(&share.name, share.color.as_deref(), theme);
            Line::from(vec![
                Span::styled(pad(&share.name, 8), label_style),
                Span::raw(" "),
                Span::styled("▄".repeat(filled), Style::new().fg(bar_color)),
                Span::styled("▄".repeat(empty), Style::new().fg(theme.track)),
                Span::styled(format!("{:>4}%", share.pct), label_fg),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// Left text, right-aligned dim text, exactly `width` columns.
fn split_row(left: &str, right: &str, width: usize, theme: &Theme) -> Line<'static> {
    let rw = right.width();
    let left = pad(left, width.saturating_sub(rw + 1));
    Line::from(vec![
        Span::styled(left, text_style(theme)),
        Span::raw(" "),
        Span::styled(right.to_string(), dim(theme)),
    ])
}

// One repo row: name plus language, stars and commits.
fn repo_line(r: &RepoStat, width: usize, with_lang: bool, theme: &Theme) -> Line<'static> {
    let lang = r.language.as_deref().unwrap_or("-");
    let right = if with_lang {
        format!("{lang}  ★ {} · {} commits", r.stars, r.commits_year)
    } else {
        format!("★ {} · {} commits", r.stars, r.commits_year)
    };
    split_row(&r.name, &right, width, theme)
}

// Top repos by commits that fit in the panel.
pub fn top_repos(f: &mut Frame, area: Rect, s: &Snapshot, d: &DerivedStats, theme: &Theme) {
    let block = panel("TOP REPOS", theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let lines: Vec<Line> = d
        .repos_by_commits
        .iter()
        .take(inner.height as usize)
        .map(|&idx| repo_line(&s.repos[idx], inner.width as usize, false, theme))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// Full scrollable repo list for the Repos tab.
pub fn repos_tab(
    f: &mut Frame,
    area: Rect,
    s: &Snapshot,
    d: &DerivedStats,
    scroll: usize,
    theme: &Theme,
) {
    let block = panel("REPOS", theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let skip = scroll.min(s.repos.len().saturating_sub(1));
    let lines: Vec<Line> = d
        .repos_by_commits
        .iter()
        .skip(skip)
        .take(inner.height as usize)
        .map(|&idx| repo_line(&s.repos[idx], inner.width as usize, true, theme))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// One activity row: repo, message and relative age.
fn event_line(e: &Event, now: i64, width: usize, theme: &Theme) -> Line<'static> {
    let age = stats::relative_age(now, e.at);
    let repo_w = 12.min(width / 3);
    let text_w = width.saturating_sub(repo_w + age.width() + 2);
    Line::from(vec![
        Span::styled(pad(&e.repo, repo_w), dim(theme)),
        Span::raw(" "),
        Span::styled(pad(&e.text, text_w), text_style(theme)),
        Span::raw(" "),
        Span::styled(age, dim(theme)),
    ])
}

// Activity rows without chrome, skipping `skip` and showing up to `take`.
fn activity_lines(
    s: &Snapshot,
    now: i64,
    width: usize,
    skip: usize,
    take: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    s.events
        .iter()
        .skip(skip)
        .take(take)
        .map(|e| event_line(e, now, width, theme))
        .collect()
}

// Bordered activity list; `scroll` skips rows from the top.
pub fn activity(f: &mut Frame, area: Rect, s: &Snapshot, now: i64, scroll: usize, theme: &Theme) {
    let block = panel("RECENT ACTIVITY", theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let skip = scroll.min(s.events.len().saturating_sub(1));
    let lines = activity_lines(
        s,
        now,
        inner.width as usize,
        skip,
        inner.height as usize,
        theme,
    );
    f.render_widget(Paragraph::new(lines), inner);
}

// Borderless card for narrow terminals: heatmap, summary, 4 activity rows.
pub fn compact_card(
    f: &mut Frame,
    area: Rect,
    s: &Snapshot,
    d: &DerivedStats,
    now: i64,
    hover: Option<(u16, u16)>,
    theme: &Theme,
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
    let tip = heatmap_view(f, heat, s, hover, theme);
    // Summary starts below the month label row so it lines up with the grid.
    let sum = Rect {
        y: sum.y + 1,
        height: sum.height.saturating_sub(1),
        ..sum
    };
    f.render_widget(Paragraph::new(summary_lines(s, d, theme)), sum);
    f.render_widget(
        Paragraph::new(Span::styled(
            "RECENT ACTIVITY",
            Style::new().fg(theme.accent).add_modifier(Modifier::BOLD),
        )),
        label,
    );
    let take = (rows.height as usize).min(4);
    f.render_widget(
        Paragraph::new(activity_lines(s, now, rows.width as usize, 0, take, theme)),
        rows,
    );
    tip
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, NaiveDate};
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
        assert_eq!(
            stats::latest_day(&s, 0),
            NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
        );
        s.weeks.push(vec![]);
        assert_eq!(
            stats::latest_day(&s, 0),
            NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
        );
    }

    #[test]
    fn language_color_prefers_api_then_fallback_and_lifts_near_black() {
        let theme = Theme::default();
        assert_eq!(
            language_color("Python", Some("#3572A5"), &theme),
            Color::Rgb(0x35, 0x72, 0xa5)
        );
        assert_eq!(
            language_color("Rust", None, &theme),
            Color::Rgb(0xde, 0xa5, 0x84)
        );
        assert_eq!(language_color("Other", Some("#ffffff"), &theme), theme.dim);
        // Lua (#000080) is too dark for translucent terminal backgrounds, so it lifts.
        assert_ne!(
            language_color("Lua", Some("#000080"), &theme),
            Color::Rgb(0, 0, 0x80)
        );
    }

    #[test]
    fn languages_draws_slim_bars_with_track_and_linguist_colors() {
        use ratatui::{Terminal, backend::TestBackend};
        let theme = Theme::default();
        let s = Snapshot {
            login: "demo".into(),
            fetched_at: 0,
            total: 0,
            weeks: vec![],
            repo_count: 100,
            followers: 0,
            stars: 0,
            repos: (0..80)
                .map(|i| RepoStat {
                    name: format!("py-{i}"),
                    stars: 0,
                    language: Some("Python".into()),
                    language_color: Some("#3572A5".into()),
                    commits_year: 0,
                })
                .chain((0..19).map(|i| RepoStat {
                    name: format!("jv-{i}"),
                    stars: 0,
                    language: Some("Java".into()),
                    language_color: Some("#b07219".into()),
                    commits_year: 0,
                }))
                .chain([RepoStat {
                    name: "rs".into(),
                    stars: 0,
                    language: Some("Rust".into()),
                    language_color: None,
                    commits_year: 0,
                }])
                .collect(),
            events: vec![],
        };
        let mut term = Terminal::new(TestBackend::new(60, 8)).unwrap();
        let d = DerivedStats::from_snapshot(&s, 0);
        term.draw(|f| languages(f, f.area(), &d, &theme)).unwrap();
        let buf = term.backend().buffer();
        let all: String = (0..8)
            .flat_map(|y| (0..60).map(move |x| buf[(x, y)].symbol()))
            .collect();
        assert!(all.contains('▄'), "{all}");
        assert!(!all.contains('█'), "{all}");

        // Row 1 is Python (80%), row 3 is Rust (1% still renders at least 1 filled cell).
        let py_cells: Vec<_> = (10..53).map(|x| &buf[(x, 1)]).collect();
        assert!(
            py_cells
                .iter()
                .any(|c| c.symbol() == "▄" && c.fg == Color::Rgb(0x35, 0x72, 0xa5))
        );
        assert!(
            py_cells
                .iter()
                .any(|c| c.symbol() == "▄" && c.fg == theme.track)
        );

        let rs_cells: Vec<_> = (10..53).map(|x| &buf[(x, 3)]).collect();
        assert!(
            rs_cells
                .iter()
                .any(|c| c.symbol() == "▄" && c.fg == Color::Rgb(0xde, 0xa5, 0x84))
        );
    }

    #[test]
    fn custom_theme_colors_panels_and_tracks() {
        use ratatui::{Terminal, backend::TestBackend};
        let custom = Theme::from_seed((0xd9, 0x4b, 0x5f));
        let s = Snapshot {
            login: "demo".into(),
            fetched_at: 0,
            total: 10,
            weeks: vec![],
            repo_count: 2,
            followers: 1,
            stars: 3,
            repos: vec![
                RepoStat {
                    name: "r1".into(),
                    stars: 1,
                    language: Some("UnknownLang".into()),
                    language_color: None,
                    commits_year: 5,
                },
                RepoStat {
                    name: "r2".into(),
                    stars: 0,
                    language: Some("UnknownLang".into()),
                    language_color: None,
                    commits_year: 3,
                },
                RepoStat {
                    name: "r3".into(),
                    stars: 1,
                    language: Some("Python".into()),
                    language_color: Some("#3572A5".into()),
                    commits_year: 2,
                },
            ],
            events: vec![],
        };
        let d = DerivedStats::from_snapshot(&s, 0);
        let mut term = Terminal::new(TestBackend::new(60, 8)).unwrap();
        term.draw(|f| languages(f, f.area(), &d, &custom)).unwrap();
        let buf = term.backend().buffer();
        // Border top-left corner and title text follow custom theme.
        assert_eq!(buf[(0, 0)].fg, custom.border);
        assert_eq!(buf[(2, 0)].fg, custom.accent);
        // Language label and empty track follow custom theme.
        assert_eq!(buf[(1, 1)].fg, custom.label);
        let row_cells: Vec<_> = (10..53).map(|x| &buf[(x, 1)]).collect();
        assert!(row_cells.iter().any(|c| c.fg == custom.accent));
        assert!(row_cells.iter().any(|c| c.fg == custom.track));
    }
}
