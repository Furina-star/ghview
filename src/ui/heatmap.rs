//! Contribution calendar widget: GitHub-style squares, 7 weekday rows by one column per week.

use crate::model::Day;
use crate::theme::Theme;
use chrono::Datelike;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Widget,
};

// Two-column day tile from sextants (2x3 sub-blocks per column): the lower two thirds of
// column one plus the left half of column two. That leaves a 1/4-cell gap on the right
// and a 1/3-row gap on top, so tiles read as evenly spaced squares. Kitty, foot and
// WezTerm draw sextants themselves, pixel exact, independent of the font.
pub const TILE: [&str; 2] = ["\u{1fb39}", "\u{1fb13}"];

pub struct Heatmap<'a> {
    pub weeks: &'a [Vec<Day>],
    pub cell_w: u16,
    // Mouse position in terminal cells, if any.
    pub hover: Option<(u16, u16)>,
    pub theme: &'a Theme,
}

// Maps a contribution level (0..=4, higher clamps) to its palette color.
pub fn level_color(theme: &Theme, level: u8) -> Color {
    theme.levels[level.min(4) as usize]
}

// Returns the newest weeks that fit in avail_cols at cell_w columns each.
pub fn visible_weeks(weeks: &[Vec<Day>], avail_cols: u16, cell_w: u16) -> &[Vec<Day>] {
    let fit = (avail_cols / cell_w.max(1)) as usize;
    &weeks[weeks.len().saturating_sub(fit)..]
}

// Column offset and short month name wherever the month changes between weeks.
pub fn month_labels(weeks: &[Vec<Day>], cell_w: u16) -> Vec<(u16, String)> {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Candidate wherever a week's first day starts a different month than the last.
    let mut found: Vec<(u16, String)> = Vec::new();
    let mut last_month = None;
    for (i, week) in weeks.iter().enumerate() {
        let Some(first) = week.first() else { continue };
        let month = first.date.month0();
        if last_month != Some(month) {
            found.push((i as u16 * cell_w, NAMES[month as usize].to_string()));
            last_month = Some(month);
        }
    }
    // Drop a label that would overlap the next one (3 chars plus a space).
    let next_cols: Vec<u16> = found.iter().skip(1).map(|(c, _)| *c).collect();
    let mut kept = Vec::new();
    for (i, label) in found.into_iter().enumerate() {
        if next_cols.get(i).is_none_or(|n| n - label.0 >= 4) {
            kept.push(label);
        }
    }
    kept
}

// Day drawn at terminal cell (x, y) of a grid placed at area, if any.
pub fn day_at(weeks: &[Vec<Day>], area: Rect, cell_w: u16, x: u16, y: u16) -> Option<&Day> {
    if !area.contains(Position { x, y }) {
        return None;
    }
    let week = weeks.get(((x - area.x) / cell_w.max(1)) as usize)?;
    let row = (y - area.y) as u32;
    week.iter()
        .find(|d| d.date.weekday().num_days_from_sunday() == row)
}

// Tooltip line for one day, e.g. "12 contributions on Sat, Dec 5, 2026".
pub fn tooltip_text(day: &Day) -> Line<'static> {
    let count = match day.count {
        0 => "No contributions".to_string(),
        1 => "1 contribution".to_string(),
        n => format!("{n} contributions"),
    };
    Line::from(vec![
        Span::styled(count, Style::new().add_modifier(Modifier::BOLD)),
        Span::raw(format!(" on {}", day.date.format("%a, %b %-d, %Y"))),
    ])
}

// "Less" + one tile per level + "More" legend under the calendar.
pub fn legend(theme: &Theme, dim: Style) -> Line<'static> {
    let mut spans = vec![Span::styled("Less ", dim)];
    for level in 0..=4 {
        for g in TILE {
            spans.push(Span::styled(g, Style::new().fg(level_color(theme, level))));
        }
    }
    spans.push(Span::styled("More", dim));
    Line::from(spans)
}

impl Widget for Heatmap<'_> {
    // Draws one colored tile per day; rows follow the weekday (Sunday first).
    fn render(self, area: Rect, buf: &mut Buffer) {
        let hovered = self
            .hover
            .and_then(|(x, y)| day_at(self.weeks, area, self.cell_w, x, y))
            .map(|d| d.date);
        for (w, week) in self.weeks.iter().enumerate() {
            let x = area.x + w as u16 * self.cell_w;
            for day in week {
                let row = day.date.weekday().num_days_from_sunday() as u16;
                if row >= area.height {
                    continue;
                }
                let fg = if hovered == Some(day.date) {
                    self.theme.highlight
                } else {
                    level_color(self.theme, day.level)
                };
                for (i, cx) in (x..(x + self.cell_w).min(area.right())).enumerate() {
                    let symbol = TILE.get(i).copied().unwrap_or(" ");
                    buf[(cx, area.y + row)]
                        .set_symbol(symbol)
                        .set_fg(fg)
                        .set_bg(Color::Reset);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use ratatui::{Terminal, backend::TestBackend};

    // Builds a full Sunday-first week of 7 days; level equals the row index mod 5.
    fn week(start: NaiveDate) -> Vec<Day> {
        (0..7)
            .map(|i| Day {
                date: start + chrono::Days::new(i),
                count: i as u32,
                level: (i % 5) as u8,
            })
            .collect()
    }

    fn sunday(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    // Renders the calendar into a w x 7 buffer using the given theme.
    fn draw_with(weeks: &[Vec<Day>], w: u16, hover: Option<(u16, u16)>, theme: &Theme) -> Buffer {
        let mut term = Terminal::new(TestBackend::new(w, 7)).unwrap();
        term.draw(|f| {
            f.render_widget(
                Heatmap {
                    weeks,
                    cell_w: 2,
                    hover,
                    theme,
                },
                f.area(),
            )
        })
        .unwrap();
        term.backend().buffer().clone()
    }

    // Renders the calendar into a w x 7 buffer using the default theme.
    fn draw(weeks: &[Vec<Day>], w: u16, hover: Option<(u16, u16)>) -> Buffer {
        draw_with(weeks, w, hover, &Theme::default())
    }

    #[test]
    fn tile_glyphs_are_one_column_each() {
        use unicode_width::UnicodeWidthStr;
        assert_eq!(TILE.map(|g| g.width()), [1, 1]);
    }

    #[test]
    fn level_color_clamps() {
        let theme = Theme::default();
        assert_eq!(level_color(&theme, 0), Color::Rgb(0x33, 0x3d, 0x4d));
        assert_eq!(level_color(&theme, 4), Color::Rgb(0xcf, 0xe8, 0xff));
        assert_eq!(level_color(&theme, 9), level_color(&theme, 4));
    }

    #[test]
    fn visible_weeks_takes_newest() {
        let weeks: Vec<Vec<Day>> = (0..53)
            .map(|i| week(sunday(2026, 1, 4) + chrono::Days::new(i * 7)))
            .collect();
        let got = visible_weeks(&weeks, 20, 2);
        assert_eq!(got.len(), 10);
        assert_eq!(got.last(), weeks.last());
    }

    #[test]
    fn visible_weeks_empty_and_zero_width() {
        assert!(visible_weeks(&[], 20, 2).is_empty());
        let weeks = vec![week(sunday(2026, 1, 4))];
        assert!(visible_weeks(&weeks, 1, 2).is_empty());
    }

    #[test]
    fn heatmap_draws_squares_with_gap() {
        let theme = Theme::default();
        let weeks = vec![week(sunday(2026, 11, 29)), week(sunday(2026, 12, 6))];
        let buf = draw(&weeks, 4, None);
        // Both columns carry the tile in the same color; the gap is inside the glyphs.
        assert_eq!(buf[(0, 0)].symbol(), TILE[0]);
        assert_eq!(buf[(1, 0)].symbol(), TILE[1]);
        assert_eq!(buf[(0, 0)].fg, level_color(&theme, 0));
        assert_eq!(buf[(1, 3)].fg, level_color(&theme, 3));
        assert_eq!(buf[(2, 4)].symbol(), TILE[0]);
        assert_eq!(buf[(3, 4)].fg, level_color(&theme, 4));
        assert_eq!(buf[(0, 0)].bg, Color::Reset);
    }

    #[test]
    fn heatmap_partial_first_week_aligns_by_weekday() {
        let theme = Theme::default();
        // Wednesday start: only rows 3..=6 hold days.
        let part: Vec<Day> = week(sunday(2026, 12, 6))[3..].to_vec();
        let buf = draw(&[part], 4, None);
        assert_eq!(buf[(0, 3)].fg, level_color(&theme, 3));
        assert_eq!(buf[(0, 0)].symbol(), " ");
    }

    #[test]
    fn day_at_maps_cells_to_days() {
        let weeks = vec![week(sunday(2026, 11, 29)), week(sunday(2026, 12, 6))];
        let area = Rect::new(10, 5, 4, 7);
        // Both columns of a cell hit the same day.
        let hit = day_at(&weeks, area, 2, 12, 9).unwrap();
        assert_eq!(hit.date, sunday(2026, 12, 10));
        assert_eq!(day_at(&weeks, area, 2, 13, 9).unwrap().date, hit.date);
        assert!(day_at(&weeks, area, 2, 9, 9).is_none());
        assert!(day_at(&weeks, area, 2, 12, 12).is_none());
        // A missing weekday in a partial week is not a hit.
        let part = vec![week(sunday(2026, 12, 6))[3..].to_vec()];
        assert!(day_at(&part, Rect::new(0, 0, 2, 7), 2, 0, 1).is_none());
    }

    #[test]
    fn hovered_cell_gets_highlight() {
        let theme = Theme::default();
        let weeks = vec![week(sunday(2026, 11, 29)), week(sunday(2026, 12, 6))];
        let buf = draw(&weeks, 4, Some((3, 4)));
        // The tile itself lights up; no background box around it.
        assert_eq!(buf[(2, 4)].fg, theme.highlight);
        assert_eq!(buf[(3, 4)].fg, theme.highlight);
        assert_eq!(buf[(2, 4)].bg, Color::Reset);
        assert_eq!(buf[(0, 4)].fg, level_color(&theme, 4));
    }

    #[test]
    fn custom_theme_colors_heatmap_and_hover() {
        let mut custom = Theme::from_seed((0xd9, 0x4b, 0x5f));
        custom.highlight = Color::Rgb(0xfe, 0xdc, 0xba);
        let weeks = vec![week(sunday(2026, 11, 29)), week(sunday(2026, 12, 6))];
        let buf = draw_with(&weeks, 4, Some((3, 4)), &custom);
        assert_eq!(buf[(0, 0)].fg, custom.levels[0]);
        assert_eq!(buf[(0, 4)].fg, custom.levels[4]);
        assert_eq!(buf[(2, 4)].fg, custom.highlight);
        assert_ne!(custom.levels[4], Theme::default().levels[4]);
    }

    #[test]
    fn tooltip_text_counts_and_date() {
        let day = |count| Day {
            date: sunday(2026, 12, 5),
            count,
            level: 1,
        };
        let text = |count| tooltip_text(&day(count)).to_string();
        assert_eq!(text(0), "No contributions on Sat, Dec 5, 2026");
        assert_eq!(text(1), "1 contribution on Sat, Dec 5, 2026");
        assert_eq!(text(12), "12 contributions on Sat, Dec 5, 2026");
    }

    #[test]
    fn month_labels_drop_crowded_and_place_changes() {
        let weeks: Vec<Vec<Day>> = (0..10)
            .map(|i| week(sunday(2026, 1, 25) + chrono::Days::new(i * 7)))
            .collect();
        assert_eq!(
            month_labels(&weeks, 2),
            vec![(2, "Feb".to_string()), (10, "Mar".to_string())]
        );
    }
}
