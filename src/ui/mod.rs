//! Rendering: app state and the screen picked from terminal size and tab.

pub mod heatmap;
pub mod panels;

use crate::layout::{Mode, mode_for, too_small};
use crate::model::Snapshot;
use crate::stats::DerivedStats;
use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Repos,
    Activity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Updating,
    Fresh,
    // Holds the age of the cached data, e.g. "3h".
    Offline(String),
}

pub struct App {
    pub snapshot: Option<Snapshot>,
    pub derived: Option<DerivedStats>,
    pub status: Status,
    pub tab: Tab,
    pub scroll: usize,
    pub error: Option<String>,
    // Last mouse position in terminal cells; drives the calendar tooltip.
    pub hover: Option<(u16, u16)>,
    pub theme: Theme,
}

// Hover popup for one calendar cell; x, y is the cell's first column and row.
pub struct Tooltip {
    pub x: u16,
    pub y: u16,
    pub text: Line<'static>,
}

impl App {
    // Starts empty, loading, on the overview tab.
    pub fn new() -> Self {
        App {
            snapshot: None,
            derived: None,
            status: Status::Updating,
            tab: Tab::Overview,
            scroll: 0,
            error: None,
            hover: None,
            theme: Theme::default(),
        }
    }

    // Stores a snapshot and precomputes its derived stats once.
    pub fn set_snapshot(&mut self, s: Snapshot, now: i64) {
        self.derived = Some(DerivedStats::from_snapshot(&s, now));
        self.snapshot = Some(s);
    }
}

// Draws the whole screen for the current size, tab and data.
pub fn draw(f: &mut Frame, app: &App, now: i64) {
    let area = f.area();
    if too_small(area.width, area.height) {
        let msg = Paragraph::new("terminal too small (need 40x12)")
            .style(Style::new().fg(app.theme.text))
            .alignment(Alignment::Center);
        f.render_widget(msg, area);
        return;
    }
    let [title, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let mode = mode_for(area.width);
    draw_title(f, title, app, mode);

    let Some(s) = &app.snapshot else {
        let msg = app.error.clone().unwrap_or_else(|| "loading…".to_string());
        f.render_widget(
            Paragraph::new(msg).style(Style::new().fg(app.theme.dim)),
            body,
        );
        return;
    };
    let derived = match &app.derived {
        Some(d) => Cow::Borrowed(d),
        None => Cow::Owned(DerivedStats::from_snapshot(s, now)),
    };
    let tip = match (mode, app.tab) {
        (Mode::Compact, _) => {
            panels::compact_card(f, body, s, &derived, now, app.hover, &app.theme)
        }
        (_, Tab::Overview) => overview(f, body, s, &derived, now, mode, app.hover, &app.theme),
        (_, Tab::Repos) => {
            panels::repos_tab(f, body, s, &derived, app.scroll, &app.theme);
            None
        }
        (_, Tab::Activity) => {
            panels::activity(f, body, s, now, app.scroll, &app.theme);
            None
        }
    };
    // Drawn last so it floats above every panel.
    if let Some(tip) = tip {
        draw_tooltip(f, &tip, &app.theme);
    }
}

// Rounded popup just above the hovered cell (below it near the top), kept on screen.
fn draw_tooltip(f: &mut Frame, tip: &Tooltip, theme: &Theme) {
    let screen = f.area();
    let w = (tip.text.width() as u16 + 4).min(screen.width);
    let h = 3.min(screen.height);
    let x = tip
        .x
        .saturating_sub(w / 2)
        .clamp(screen.x, screen.right().saturating_sub(w));
    let y = if tip.y >= screen.y + h {
        tip.y - h
    } else {
        (tip.y + 1).min(screen.bottom().saturating_sub(h))
    };
    let area = Rect::new(x, y, w, h);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme.accent));
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(tip.text.clone())
            .style(Style::new().fg(theme.text))
            .alignment(Alignment::Center)
            .block(block),
        area,
    );
}

// Title row: name, tab hints on wide layouts, and the status marker on the right.
fn draw_title(f: &mut Frame, area: Rect, app: &App, mode: Mode) {
    let accent = Style::new()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let name = match &app.snapshot {
        Some(s) => format!("GITHUB · {}", s.login.to_uppercase()),
        None => "GITHUB".to_string(),
    };
    let mut spans = vec![Span::styled(name, accent)];
    if mode != Mode::Compact {
        spans.push(Span::raw("   "));
        for (i, (label, tab)) in [
            ("Overview", Tab::Overview),
            ("Repos", Tab::Repos),
            ("Activity", Tab::Activity),
        ]
        .into_iter()
        .enumerate()
        {
            let style = if tab == app.tab {
                accent
            } else {
                Style::new().fg(app.theme.dim)
            };
            spans.push(Span::styled(format!("[{}] {label}  ", i + 1), style));
        }
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);

    let status = match &app.status {
        Status::Updating => "updating…".to_string(),
        Status::Fresh => String::new(),
        Status::Offline(age) => format!("offline · cached {age} ago"),
    };
    let right = Paragraph::new(status)
        .style(Style::new().fg(app.theme.dim))
        .alignment(Alignment::Right);
    f.render_widget(right, area);
}

// Overview tab: summary + heatmap on top, then (Full) languages and repos, then activity.
#[allow(clippy::too_many_arguments)]
fn overview(
    f: &mut Frame,
    body: Rect,
    s: &Snapshot,
    d: &DerivedStats,
    now: i64,
    mode: Mode,
    hover: Option<(u16, u16)>,
    theme: &Theme,
) -> Option<Tooltip> {
    // 11 rows: border, month labels, 7 weekdays, legend, border.
    let [top, rest] = Layout::vertical([Constraint::Length(11), Constraint::Min(0)]).areas(body);
    let [sum, heat] = Layout::horizontal([Constraint::Length(28), Constraint::Min(0)]).areas(top);
    panels::summary(f, sum, s, d, theme);
    let tip = panels::heatmap_panel(f, heat, s, hover, theme);
    if mode == Mode::Full {
        let [mid, bottom] =
            Layout::vertical([Constraint::Length(8), Constraint::Min(0)]).areas(rest);
        let [langs, repos] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(mid);
        panels::languages(f, langs, d, theme);
        panels::top_repos(f, repos, s, d, theme);
        panels::activity(f, bottom, s, now, 0, theme);
    } else {
        panels::activity(f, rest, s, now, 0, theme);
    }
    tip
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Day, Event, RepoStat};
    use chrono::NaiveDate;
    use ratatui::{Terminal, backend::TestBackend};

    // Snapshot with a full year of weeks, 6 repos and 6 events (one wide, one multi-line).
    fn sample() -> Snapshot {
        let start = NaiveDate::from_ymd_opt(2025, 12, 7).unwrap();
        let weeks = (0..53u64)
            .map(|w| {
                (0..7u64)
                    .map(|d| Day {
                        date: start + chrono::Days::new(w * 7 + d),
                        count: ((w + d) % 6) as u32,
                        level: ((w + d) % 5) as u8,
                    })
                    .collect()
            })
            .collect();
        let langs = ["Rust", "Python", "Lua", "Shell", "Go", "C"];
        let repos = (0..6)
            .map(|i| RepoStat {
                name: format!("repo-{i}"),
                stars: i as u32,
                language: Some(langs[i].to_string()),
                language_color: None,
                commits_year: 10 * (i as u32 + 1),
            })
            .collect();
        let texts = [
            "pushed to main",
            "日本語のとても長いコミットメッセージ🎉🎉🎉 に続く文章がここにある",
            "line one\nline two",
            "starred",
            "opened pull request",
            "pushed to dev",
        ];
        let events = texts
            .iter()
            .enumerate()
            .map(|(i, t)| Event {
                repo: format!("proj-{i}"),
                text: t.to_string(),
                at: 1_000_000 - 3600 * i as i64,
            })
            .collect();
        Snapshot {
            login: "furina-star".into(),
            fetched_at: 1_000_000,
            total: 242,
            weeks,
            repo_count: 15,
            followers: 3,
            stars: 2,
            repos,
            events,
        }
    }

    fn empty() -> Snapshot {
        Snapshot {
            weeks: vec![],
            repos: vec![],
            events: vec![],
            total: 0,
            repo_count: 0,
            followers: 0,
            stars: 0,
            ..sample()
        }
    }

    fn app_with(s: Snapshot, tab: Tab) -> App {
        let mut app = App::new();
        app.set_snapshot(s, 1_000_000);
        app.status = Status::Fresh;
        app.tab = tab;
        app
    }

    // Renders at a size and returns every row of the screen joined by newlines.
    fn render(app: &App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app, 1_000_000)).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn draw_compact_at_60() {
        let out = render(&app_with(sample(), Tab::Overview), 60, 20);
        assert!(out.contains("GITHUB"), "{out}");
        assert!(out.contains("242"), "{out}");
        assert!(out.contains("RECENT ACTIVITY"), "{out}");
    }

    #[test]
    fn draw_mid_at_100() {
        let out = render(&app_with(sample(), Tab::Overview), 100, 30);
        assert!(out.contains("CONTRIBUTIONS"), "{out}");
        assert!(out.contains("RECENT ACTIVITY"), "{out}");
        assert!(out.contains("[1]"), "{out}");
    }

    #[test]
    fn draw_full_at_140() {
        let out = render(&app_with(sample(), Tab::Overview), 140, 40);
        assert!(out.contains("LANGUAGES"), "{out}");
        assert!(out.contains("TOP REPOS"), "{out}");
    }

    #[test]
    fn draw_too_small_message() {
        let out = render(&app_with(sample(), Tab::Overview), 30, 8);
        assert!(out.contains("terminal too small"), "{out}");
    }

    #[test]
    fn draw_empty_snapshot_no_panic() {
        for (w, h) in [(40, 12), (60, 20), (100, 30), (140, 40)] {
            for tab in [Tab::Overview, Tab::Repos, Tab::Activity] {
                render(&app_with(empty(), tab), w, h);
            }
        }
    }

    #[test]
    fn draw_all_tabs_with_data_no_panic() {
        for (w, h) in [(40, 12), (70, 12), (100, 30), (120, 14), (200, 60)] {
            for tab in [Tab::Overview, Tab::Repos, Tab::Activity] {
                render(&app_with(sample(), tab), w, h);
            }
        }
    }

    #[test]
    fn draw_repos_tab_lists_by_commits() {
        let out = render(&app_with(sample(), Tab::Repos), 100, 30);
        let hi = out.find("repo-5").expect("repo-5 shown");
        let lo = out.find("repo-0").expect("repo-0 shown");
        assert!(hi < lo, "{out}");
    }

    #[test]
    fn draw_activity_single_line_per_event() {
        let out = render(&app_with(sample(), Tab::Activity), 100, 30);
        assert!(out.contains("line one line two"), "{out}");
    }

    #[test]
    fn draw_without_snapshot_shows_loading() {
        let mut app = App::new();
        assert!(render(&app, 100, 30).contains("loading"));
        app.error = Some("gh failed: boom".into());
        assert!(render(&app, 100, 30).contains("gh failed: boom"));
    }

    #[test]
    fn draw_offline_marker() {
        let mut app = app_with(sample(), Tab::Overview);
        app.status = Status::Offline("3h".into());
        assert!(render(&app, 100, 30).contains("offline"));
    }

    #[test]
    fn draw_full_shows_calendar_chrome() {
        let out = render(&app_with(sample(), Tab::Overview), 140, 40);
        for want in ["Mon", "Wed", "Fri", "Less", "More", "\u{1fb39}"] {
            assert!(out.contains(want), "missing {want}\n{out}");
        }
        assert!(!out.contains("contribution"), "{out}");
    }

    // First calendar square at or below row y, as (x, y).
    fn find_square(app: &App, w: u16, h: u16, from_y: u16) -> (u16, u16) {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app, 1_000_000)).unwrap();
        let buf = term.backend().buffer();
        (from_y..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .find(|&p| buf[p].symbol() == "\u{1fb39}")
            .expect("calendar square")
    }

    #[test]
    fn hover_on_cell_shows_tooltip() {
        for (w, h) in [(140, 40), (100, 30), (60, 20)] {
            let mut app = app_with(sample(), Tab::Overview);
            app.hover = Some(find_square(&app, w, h, 0));
            let out = render(&app, w, h);
            assert!(out.contains("contribution"), "{w}x{h}\n{out}");
            assert!(out.contains(", 2026") || out.contains(", 2025"), "{out}");
        }
    }

    #[test]
    fn hover_off_grid_or_other_tab_has_no_tooltip() {
        let mut app = app_with(sample(), Tab::Overview);
        app.hover = Some((0, 0));
        assert!(!render(&app, 140, 40).contains("contribution"));
        app.hover = Some(find_square(&app, 140, 40, 0));
        app.tab = Tab::Activity;
        assert!(!render(&app, 140, 40).contains("contribution"));
    }

    #[test]
    fn tooltip_stays_on_screen_at_edges() {
        // The calendar sits in the top rows; sweep them at every width layout.
        for (w, h) in [(40, 12), (70, 12), (120, 14), (200, 20)] {
            let mut app = app_with(sample(), Tab::Overview);
            for y in 0..h.min(13) {
                for x in (0..w).step_by(3).chain([w - 1]) {
                    app.hover = Some((x, y));
                    render(&app, w, h);
                }
            }
        }
    }

    #[test]
    fn calendar_hugs_left_of_panel() {
        let app = app_with(sample(), Tab::Overview);
        // Panel inner starts at col 29 (28-col summary + border); gutter is 4 cols.
        let (x, _) = find_square(&app, 236, 16, 0);
        assert_eq!(x, 29 + 4);
    }
}
