//! ghview: terminal dashboard of GitHub contributions.

mod cache;
mod data;
mod layout;
mod model;
mod stats;
mod theme;
mod ui;

use clap::Parser;
use color_eyre::eyre::Result;
use model::Snapshot;
use ratatui::{
    DefaultTerminal,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event as TermEvent, KeyCode,
            KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
        },
        execute,
    },
};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use theme::ThemeWatcher;
use ui::{App, Status, Tab};

#[derive(Parser)]
#[command(version, about = "GitHub contribution dashboard for the terminal")]
struct Cli {
    // GitHub login to show; defaults to the logged-in gh user.
    login: Option<String>,
    // Path to a theme JSON file; overrides GHVIEW_THEME and ~/.config/ghview/theme.json.
    #[arg(long, value_name = "PATH")]
    theme: Option<PathBuf>,
}

// Result of a background fetch, delivered to the UI loop.
pub enum Msg {
    Fetched(Result<Snapshot, String>),
}

// What the loop should do after a key press.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Redraw,
    Quit,
    Refresh,
}

// Maps a key to a state change on the app and the action for the loop.
fn handle_key(app: &mut App, key: KeyCode, mods: KeyModifiers) -> Action {
    if mods.contains(KeyModifiers::CONTROL) && key == KeyCode::Char('c') {
        return Action::Quit;
    }
    let tab = match key {
        KeyCode::Char('1') => Some(Tab::Overview),
        KeyCode::Char('2') => Some(Tab::Repos),
        KeyCode::Char('3') => Some(Tab::Activity),
        _ => None,
    };
    if let Some(tab) = tab {
        let changed = app.tab != tab || app.scroll != 0;
        app.tab = tab;
        app.scroll = 0;
        return if changed {
            Action::Redraw
        } else {
            Action::None
        };
    }
    match key {
        KeyCode::Char('j') | KeyCode::Down => {
            // Only the list tabs scroll, and never past the last row.
            let len = match (&app.snapshot, app.tab) {
                (Some(s), Tab::Repos) => s.repos.len(),
                (Some(s), Tab::Activity) => s.events.len(),
                _ => 0,
            };
            let prev = app.scroll;
            app.scroll = (app.scroll + 1).min(len.saturating_sub(1));
            if app.scroll != prev {
                Action::Redraw
            } else {
                Action::None
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            let prev = app.scroll;
            app.scroll = app.scroll.saturating_sub(1);
            if app.scroll != prev {
                Action::Redraw
            } else {
                Action::None
            }
        }
        KeyCode::Char('r') => Action::Refresh,
        KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
        _ => Action::None,
    }
}

// Tracks hover and maps the wheel to list scrolling; true when a redraw is needed.
fn handle_mouse(app: &mut App, m: MouseEvent) -> bool {
    match m.kind {
        MouseEventKind::Moved | MouseEventKind::Drag(_) => {
            let pos = Some((m.column, m.row));
            let changed = app.hover != pos;
            app.hover = pos;
            changed
        }
        MouseEventKind::ScrollDown => {
            handle_key(app, KeyCode::Down, KeyModifiers::NONE) == Action::Redraw
        }
        MouseEventKind::ScrollUp => {
            handle_key(app, KeyCode::Up, KeyModifiers::NONE) == Action::Redraw
        }
        _ => false,
    }
}

// Turns mouse reporting on or off; errors are ignored since hover is optional.
fn mouse_capture(on: bool) {
    let mut out = std::io::stdout();
    let _ = if on {
        execute!(out, EnableMouseCapture)
    } else {
        execute!(out, DisableMouseCapture)
    };
}

// Folds a fetch result into the app state.
fn apply_msg(app: &mut App, msg: Msg, now: i64) {
    match msg {
        Msg::Fetched(Ok(snapshot)) => {
            app.set_snapshot(snapshot, now);
            app.status = Status::Fresh;
            app.error = None;
        }
        Msg::Fetched(Err(e)) => match &app.snapshot {
            Some(s) => app.status = Status::Offline(stats::relative_age(now, s.fetched_at)),
            // No data to show: the error replaces the dashboard, so clear the spinner.
            None => {
                app.error = Some(e);
                app.status = Status::Fresh;
            }
        },
    }
}

// True when a refresh may start; false while a fetch is already running.
fn should_fetch(app: &App) -> bool {
    app.status != Status::Updating
}

// Current unix time in seconds.
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

// Fetches in a background thread, caches the result, and reports back.
fn spawn_fetch(login: String, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let result = data::fetch(&login, now()).map_err(|e| format!("{e:#}"));
        if let Ok(s) = &result {
            let _ = cache::save(s);
        }
        let _ = tx.send(Msg::Fetched(result));
    });
}

// Draws on input, fetch results, resize, and live theme file changes; idle use costs almost nothing.
fn run(
    term: &mut DefaultTerminal,
    app: &mut App,
    login: &str,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    theme_watcher: &mut ThemeWatcher,
) -> Result<()> {
    let mut dirty = true;
    loop {
        while let Ok(msg) = rx.try_recv() {
            apply_msg(app, msg, now());
            dirty = true;
        }
        if let Some(t) = theme_watcher.poll()
            && t != app.theme
        {
            app.theme = t;
            dirty = true;
        }
        if dirty {
            term.draw(|f| ui::draw(f, app, now()))?;
            dirty = false;
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        // Drain every queued event so a burst of mouse moves costs one redraw.
        loop {
            match event::read()? {
                TermEvent::Key(k) if k.kind == KeyEventKind::Press => {
                    match handle_key(app, k.code, k.modifiers) {
                        Action::Quit => return Ok(()),
                        Action::Refresh => {
                            if let Some(t) = theme_watcher.check_now()
                                && t != app.theme
                            {
                                app.theme = t;
                                dirty = true;
                            }
                            if should_fetch(app) {
                                app.status = Status::Updating;
                                spawn_fetch(login.to_string(), tx.clone());
                                dirty = true;
                            }
                        }
                        Action::Redraw => dirty = true,
                        Action::None => {}
                    }
                }
                TermEvent::Mouse(m) => dirty |= handle_mouse(app, m),
                TermEvent::Resize(..) => dirty = true,
                _ => {}
            }
            if !event::poll(Duration::ZERO)? {
                break;
            }
        }
    }
}

// Prints one error line and exits with status 1.
fn die(msg: &str) -> ! {
    eprintln!("ghview: {msg}");
    std::process::exit(1);
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let cli = Cli::parse();
    if let Some(l) = &cli.login
        && !data::valid_login(l)
    {
        die(&format!("invalid GitHub login: {l:?}"));
    }
    // The remembered login skips a network lookup before the first frame.
    let remembered = cache::last_login().filter(|l| data::valid_login(l));
    let login = match cli.login.or(remembered) {
        Some(l) => l,
        None => match data::resolve_login(None) {
            Ok(l) if data::valid_login(&l) => l,
            Ok(l) => die(&format!("gh returned an invalid login: {l:?}")),
            Err(e) => die(&format!("{e:#}")),
        },
    };
    let _ = cache::set_last_login(&login);

    let mut app = App::new();
    let theme_path = theme::resolve_path(cli.theme);
    let (mut theme_watcher, initial_theme) = ThemeWatcher::new(theme_path);
    app.theme = initial_theme;
    let t = now();
    if let Some(s) = cache::load(&login) {
        app.set_snapshot(s, t);
    }
    let needs_fetch = app.snapshot.as_ref().is_none_or(|s| cache::is_stale(s, t));
    app.status = if needs_fetch {
        Status::Updating
    } else {
        Status::Fresh
    };
    let (tx, rx) = mpsc::channel();
    if needs_fetch {
        spawn_fetch(login.clone(), tx.clone());
    }

    // ratatui::init installs a panic hook that restores the terminal;
    // ours runs first so a panic also stops mouse reporting.
    let mut term = ratatui::init();
    let restore_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        mouse_capture(false);
        restore_hook(info);
    }));
    mouse_capture(true);
    let result = run(&mut term, &mut app, &login, rx, tx, &mut theme_watcher);
    mouse_capture(false);
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Event, RepoStat};

    fn snap(repos: usize, events: usize) -> Snapshot {
        Snapshot {
            login: "demo".into(),
            fetched_at: 1000,
            total: 1,
            weeks: vec![],
            repo_count: repos as u32,
            followers: 0,
            stars: 0,
            repos: (0..repos)
                .map(|i| RepoStat {
                    name: format!("r{i}"),
                    stars: 0,
                    language: None,
                    language_color: None,
                    commits_year: 0,
                })
                .collect(),
            events: (0..events)
                .map(|i| Event {
                    repo: "r".into(),
                    text: format!("e{i}"),
                    at: 0,
                })
                .collect(),
        }
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: ratatui::crossterm::event::KeyModifiers::NONE,
        }
    }

    #[test]
    fn mouse_move_tracks_hover_and_skips_redundant_redraws() {
        let mut app = app_with(None);
        assert!(handle_mouse(&mut app, mouse(MouseEventKind::Moved, 5, 7)));
        assert_eq!(app.hover, Some((5, 7)));
        assert!(!handle_mouse(&mut app, mouse(MouseEventKind::Moved, 5, 7)));
        assert!(!handle_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left),
                1,
                1
            )
        ));
    }

    #[test]
    fn mouse_wheel_scrolls_lists() {
        let mut app = app_with(Some(snap(5, 5)));
        handle_key(&mut app, KeyCode::Char('3'), KeyModifiers::NONE);
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 0, 0));
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 0, 0));
        assert_eq!(app.scroll, 2);
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 0, 0));
        assert_eq!(app.scroll, 1);
    }

    fn app_with(s: Option<Snapshot>) -> App {
        let mut app = App::new();
        app.snapshot = s;
        app
    }

    #[test]
    fn keys_switch_tabs_and_reset_scroll() {
        let mut app = app_with(Some(snap(5, 5)));
        app.scroll = 3;
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('2'), KeyModifiers::NONE),
            Action::Redraw
        );
        assert_eq!((app.tab, app.scroll), (Tab::Repos, 0));
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('2'), KeyModifiers::NONE),
            Action::None
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('3'), KeyModifiers::NONE),
            Action::Redraw
        );
        assert_eq!(app.tab, Tab::Activity);
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('1'), KeyModifiers::NONE),
            Action::Redraw
        );
        assert_eq!(app.tab, Tab::Overview);
    }

    #[test]
    fn scroll_never_negative() {
        let mut app = app_with(Some(snap(5, 5)));
        handle_key(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
        assert_eq!(app.scroll, 0);
    }

    #[test]
    fn scroll_clamped_to_list_len() {
        let mut app = app_with(Some(snap(5, 3)));
        handle_key(&mut app, KeyCode::Char('3'), KeyModifiers::NONE);
        for _ in 0..10 {
            handle_key(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
        }
        assert_eq!(app.scroll, 2);
        let mut empty = app_with(None);
        handle_key(&mut empty, KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(empty.scroll, 0);
    }

    #[test]
    fn refresh_blocked_while_updating() {
        let mut app = app_with(None);
        assert!(!should_fetch(&app));
        app.status = Status::Fresh;
        assert!(should_fetch(&app));
        app.status = Status::Offline("1h".into());
        assert!(should_fetch(&app));
    }

    #[test]
    fn r_requests_refresh() {
        let mut app = app_with(None);
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('r'), KeyModifiers::NONE),
            Action::Refresh
        );
    }

    #[test]
    fn q_and_esc_quit() {
        let mut app = app_with(None);
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('q'), KeyModifiers::NONE),
            Action::Quit
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Esc, KeyModifiers::NONE),
            Action::Quit
        );
    }

    #[test]
    fn ctrl_c_quits() {
        let mut app = app_with(None);
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL),
            Action::Quit
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('c'), KeyModifiers::NONE),
            Action::None
        );
    }

    #[test]
    fn unhandled_key_skips_redraw() {
        let mut app = app_with(Some(snap(5, 5)));
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('x'), KeyModifiers::NONE),
            Action::None
        );
    }

    #[test]
    fn mouse_wheel_skips_redraw_when_scroll_unchanged() {
        let mut app = app_with(Some(snap(5, 5)));
        assert!(!handle_mouse(
            &mut app,
            mouse(MouseEventKind::ScrollDown, 0, 0)
        ));
        handle_key(&mut app, KeyCode::Char('3'), KeyModifiers::NONE);
        assert!(!handle_mouse(
            &mut app,
            mouse(MouseEventKind::ScrollUp, 0, 0)
        ));
        assert!(handle_mouse(
            &mut app,
            mouse(MouseEventKind::ScrollDown, 0, 0)
        ));
    }

    #[test]
    fn fetch_success_sets_fresh() {
        let mut app = app_with(None);
        app.error = Some("old".into());
        apply_msg(&mut app, Msg::Fetched(Ok(snap(1, 1))), 2000);
        assert_eq!(app.status, Status::Fresh);
        assert!(app.snapshot.is_some() && app.error.is_none());
    }

    #[test]
    fn fetch_error_with_cache_goes_offline() {
        let mut app = app_with(Some(snap(1, 1)));
        apply_msg(&mut app, Msg::Fetched(Err("net".into())), 1000 + 3 * 3600);
        assert_eq!(app.status, Status::Offline("3h".into()));
        assert!(app.snapshot.is_some() && app.error.is_none());
    }

    #[test]
    fn fetch_error_without_cache_sets_error() {
        let mut app = app_with(None);
        apply_msg(&mut app, Msg::Fetched(Err("gh failed".into())), 2000);
        assert_eq!(app.error.as_deref(), Some("gh failed"));
        assert!(app.snapshot.is_none());
        assert_ne!(app.status, Status::Updating);
    }
}
