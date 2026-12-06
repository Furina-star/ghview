//! Contribution heatmap widget: 7 weekday rows by one column group per week.

use crate::model::Day;
use chrono::Datelike;
use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget};

pub struct Heatmap<'a> {
    pub weeks: &'a [Vec<Day>],
    pub cell_w: u16,
}

// Maps a contribution level (0..=4, higher clamps) to its palette color.
pub fn level_color(level: u8) -> Color {
    const PALETTE: [(u8, u8, u8); 5] = [
        (0x1b, 0x23, 0x30),
        (0x24, 0x4a, 0x6b),
        (0x2f, 0x76, 0xa8),
        (0x5a, 0xa9, 0xe6),
        (0xcf, 0xe8, 0xff),
    ];
    let (r, g, b) = PALETTE[level.min(4) as usize];
    Color::Rgb(r, g, b)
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

impl Widget for Heatmap<'_> {
    // Fills one background-colored cell per day; rows follow the weekday (Sunday first).
    fn render(self, area: Rect, buf: &mut Buffer) {
        for (w, week) in self.weeks.iter().enumerate() {
            let x = area.x + w as u16 * self.cell_w;
            for day in week {
                let row = day.date.weekday().num_days_from_sunday() as u16;
                if row >= area.height {
                    continue;
                }
                for cx in x..(x + self.cell_w).min(area.right()) {
                    buf[(cx, area.y + row)]
                        .set_symbol(" ")
                        .set_bg(level_color(day.level));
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

    #[test]
    fn level_color_clamps() {
        assert_eq!(level_color(0), Color::Rgb(0x1b, 0x23, 0x30));
        assert_eq!(level_color(4), Color::Rgb(0xcf, 0xe8, 0xff));
        assert_eq!(level_color(9), level_color(4));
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
    fn heatmap_renders_levels() {
        let weeks = vec![week(sunday(2026, 11, 29)), week(sunday(2026, 12, 6))];
        let mut term = Terminal::new(TestBackend::new(10, 7)).unwrap();
        term.draw(|f| {
            f.render_widget(
                Heatmap {
                    weeks: &weeks,
                    cell_w: 2,
                },
                f.area(),
            )
        })
        .unwrap();
        let buf = term.backend().buffer();
        assert_eq!(buf[(0, 0)].bg, level_color(0));
        assert_eq!(buf[(1, 3)].bg, level_color(3));
        assert_eq!(buf[(2, 4)].bg, level_color(4));
        assert_eq!(buf[(3, 4)].bg, level_color(4));
    }

    #[test]
    fn heatmap_partial_first_week_aligns_by_weekday() {
        // Wednesday start: only rows 3..=6 hold days.
        let part: Vec<Day> = week(sunday(2026, 12, 6))[3..].to_vec();
        let weeks = vec![part];
        let mut term = Terminal::new(TestBackend::new(4, 7)).unwrap();
        term.draw(|f| {
            f.render_widget(
                Heatmap {
                    weeks: &weeks,
                    cell_w: 2,
                },
                f.area(),
            )
        })
        .unwrap();
        let buf = term.backend().buffer();
        assert_eq!(buf[(0, 3)].bg, level_color(3));
        assert_ne!(buf[(0, 0)].bg, level_color(0));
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
