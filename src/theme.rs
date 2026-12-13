//! Dynamic color palette, HSL seed derivation, and live JSON theme watcher.

use ratatui::style::Color;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const MAX_THEME_BYTES: u64 = 65_536;
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(500);
const MAX_PARSE_RETRIES: u8 = 3;
// Slate blue fallback hue (218 deg) for neutral grey seeds, matching hl-btop.
const GREY_FALLBACK_HUE: f64 = 218.0 / 360.0;

// Colors used across every panel, heatmap level, and hover tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub accent: Color,
    pub text: Color,
    pub label: Color,
    pub dim: Color,
    pub border: Color,
    pub track: Color,
    pub highlight: Color,
    pub levels: [Color; 5],
}

impl Default for Theme {
    // Original blue palette; leaves zero-config output unchanged on dark and light terminals.
    fn default() -> Self {
        Self {
            accent: Color::Rgb(0x5a, 0xa9, 0xe6),
            text: Color::Reset,
            label: Color::Rgb(0x9f, 0xb0, 0xc3),
            dim: Color::Rgb(0x6b, 0x76, 0x86),
            border: Color::Rgb(0x2a, 0x33, 0x42),
            track: Color::Rgb(0x33, 0x3d, 0x4d),
            highlight: Color::Rgb(0xff, 0xff, 0xff),
            levels: [
                Color::Rgb(0x33, 0x3d, 0x4d),
                Color::Rgb(0x24, 0x4a, 0x6b),
                Color::Rgb(0x2f, 0x76, 0xa8),
                Color::Rgb(0x5a, 0xa9, 0xe6),
                Color::Rgb(0xcf, 0xe8, 0xff),
            ],
        }
    }
}

// Parses a 6-digit hex color string (with or without leading '#') into RGB bytes.
pub fn parse_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let raw = hex.strip_prefix('#').unwrap_or(hex);
    if raw.len() != 6 || !raw.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
    let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
    let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
    Some((r, g, b))
}

// Converts sRGB bytes to normalized (hue, saturation, lightness) matching Python colorsys.
fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let maxc = rf.max(gf).max(bf);
    let minc = rf.min(gf).min(bf);
    let sumc = maxc + minc;
    let l = sumc / 2.0;
    if (maxc - minc).abs() < f64::EPSILON {
        return (0.0, 0.0, l);
    }
    let rangec = maxc - minc;
    let s = if l <= 0.5 {
        rangec / sumc
    } else {
        rangec / (2.0 - sumc)
    };
    let rc = (maxc - rf) / rangec;
    let gc = (maxc - gf) / rangec;
    let bc = (maxc - bf) / rangec;
    let h = if (rf - maxc).abs() < f64::EPSILON {
        bc - gc
    } else if (gf - maxc).abs() < f64::EPSILON {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    ((h / 6.0).rem_euclid(1.0), s, l)
}

// Helper for a single RGB channel in HSL-to-RGB conversion.
fn hue_channel(m1: f64, m2: f64, hue: f64) -> f64 {
    let h = hue.rem_euclid(1.0);
    if h < 1.0 / 6.0 {
        m1 + (m2 - m1) * h * 6.0
    } else if h < 0.5 {
        m2
    } else if h < 2.0 / 3.0 {
        m1 + (m2 - m1) * (2.0 / 3.0 - h) * 6.0
    } else {
        m1
    }
}

// Converts normalized (hue, saturation, lightness) back to 8-bit RGB.
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    if s == 0.0 {
        let v = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return (v, v, v);
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - (l * s)
    };
    let m1 = 2.0 * l - m2;
    let to_u8 = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    (
        to_u8(hue_channel(m1, m2, h + 1.0 / 3.0)),
        to_u8(hue_channel(m1, m2, h)),
        to_u8(hue_channel(m1, m2, h - 1.0 / 3.0)),
    )
}

// Derives a color at target lightness and saturation using the seed's hue (falling back for grey).
pub fn tint(seed: (u8, u8, u8), lightness: f64, saturation: f64) -> (u8, u8, u8) {
    let (mut h, s, _) = rgb_to_hsl(seed.0, seed.1, seed.2);
    if s < 0.025 {
        h = GREY_FALLBACK_HUE;
    }
    hsl_to_rgb(h, saturation, lightness)
}

// Linearly interpolates two RGB triples with factor t in [0.0, 1.0].
fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    let lerp = |x: u8, y: u8| -> u8 {
        ((x as f64) + (y as f64 - x as f64) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2))
}

// Converts an RGB triple to a ratatui truecolor value.
fn rgb((r, g, b): (u8, u8, u8)) -> Color {
    Color::Rgb(r, g, b)
}

impl Theme {
    // Derives all dashboard roles and the 5-step heatmap ramp from a single seed color.
    pub fn from_seed(seed: (u8, u8, u8)) -> Self {
        let levels = [
            rgb(tint(seed, 0.25, 0.20)),
            rgb(tint(seed, 0.36, 0.36)),
            rgb(tint(seed, 0.50, 0.46)),
            rgb(tint(seed, 0.65, 0.56)),
            rgb(tint(seed, 0.82, 0.66)),
        ];
        Self {
            accent: rgb(tint(seed, 0.72, 0.58)),
            text: Color::Reset,
            label: rgb(tint(seed, 0.72, 0.20)),
            dim: rgb(tint(seed, 0.52, 0.14)),
            border: rgb(tint(seed, 0.30, 0.20)),
            track: levels[0],
            highlight: Color::Rgb(0xff, 0xff, 0xff),
            levels,
        }
    }
}

// Flat JSON schema compatible with Matugen templates and Furina's palette format.
#[derive(Deserialize)]
struct RawTheme {
    seed: Option<String>,
    accent: Option<String>,
    text: Option<String>,
    muted: Option<String>,
    label: Option<String>,
    dim: Option<String>,
    border: Option<String>,
    track: Option<String>,
    highlight: Option<String>,
    levels: Option<[String; 5]>,
}

// Extracts an RGB triple from a Color::Rgb, if that variant is held.
fn color_rgb(c: Color) -> Option<(u8, u8, u8)> {
    match c {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        _ => None,
    }
}

// Parses a theme JSON payload; unknown keys are ignored and missing fields fall back to seed/default.
pub fn from_json_bytes(bytes: &[u8]) -> Result<Theme, serde_json::Error> {
    let raw: RawTheme = serde_json::from_slice(bytes)?;
    let parsed_seed = raw
        .seed
        .as_deref()
        .and_then(parse_hex)
        .or_else(|| raw.accent.as_deref().and_then(parse_hex));

    let mut theme = parsed_seed.map(Theme::from_seed).unwrap_or_default();

    if let Some(c) = raw.accent.as_deref().and_then(parse_hex) {
        theme.accent = rgb(c);
    }
    if let Some(c) = raw.text.as_deref().and_then(parse_hex) {
        theme.text = rgb(c);
    }
    let border_rgb = match raw.border.as_deref().and_then(parse_hex) {
        Some(c) => {
            theme.border = rgb(c);
            c
        }
        None => color_rgb(theme.border).unwrap_or((0x2a, 0x33, 0x42)),
    };

    let muted_rgb = raw.muted.as_deref().and_then(parse_hex);
    if let Some(c) = raw.label.as_deref().and_then(parse_hex).or(muted_rgb) {
        theme.label = rgb(c);
    }
    if let Some(c) = raw.dim.as_deref().and_then(parse_hex) {
        theme.dim = rgb(c);
    } else if let Some(m) = muted_rgb {
        // Blend muted toward border so secondary metadata stays calmer than labels.
        theme.dim = rgb(mix_rgb(border_rgb, m, 0.45));
    }

    if let Some(arr) = &raw.levels
        && let (Some(l0), Some(l1), Some(l2), Some(l3), Some(l4)) = (
            parse_hex(&arr[0]),
            parse_hex(&arr[1]),
            parse_hex(&arr[2]),
            parse_hex(&arr[3]),
            parse_hex(&arr[4]),
        )
    {
        theme.levels = [rgb(l0), rgb(l1), rgb(l2), rgb(l3), rgb(l4)];
        if raw.track.is_none() {
            theme.track = theme.levels[0];
        }
    }
    if let Some(c) = raw.track.as_deref().and_then(parse_hex) {
        theme.track = rgb(c);
    }
    if let Some(c) = raw.highlight.as_deref().and_then(parse_hex) {
        theme.highlight = rgb(c);
    }
    Ok(theme)
}

// Resolves the theme path: --theme CLI arg, GHVIEW_THEME env, XDG_CONFIG_HOME, or ~/.config.
pub fn resolve_path(cli_override: Option<PathBuf>) -> PathBuf {
    if let Some(p) = cli_override {
        return p;
    }
    if let Some(env_path) = std::env::var_os("GHVIEW_THEME").filter(|v| !v.is_empty()) {
        return PathBuf::from(env_path);
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("ghview").join("theme.json")
}

// File fingerprint including inode/device on Unix to detect same-second atomic swaps.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    dev: u64,
}

// Reads metadata following symlinks so symlinked theme files reload cleanly.
fn read_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileStamp {
            modified: meta.modified().ok(),
            len: meta.len(),
            ino: meta.ino(),
            dev: meta.dev(),
        })
    }
    #[cfg(not(unix))]
    {
        Some(FileStamp {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

// Polls a theme file by metadata stamp and delivers updated Themes without blocking the UI.
pub struct ThemeWatcher {
    path: PathBuf,
    interval: Duration,
    last_check: Instant,
    last_stamp: Option<FileStamp>,
    parse_retries: u8,
}

impl ThemeWatcher {
    // Creates a watcher using the default 500 ms interval and loads the initial theme.
    pub fn new(path: PathBuf) -> (Self, Theme) {
        Self::with_interval(path, DEFAULT_POLL_INTERVAL)
    }

    // Creates a watcher with a custom poll interval and loads the initial theme.
    pub fn with_interval(path: PathBuf, interval: Duration) -> (Self, Theme) {
        let mut watcher = Self {
            path,
            interval,
            last_check: Instant::now(),
            last_stamp: None,
            parse_retries: 0,
        };
        let initial = watcher.check_now().unwrap_or_default();
        (watcher, initial)
    }

    // Checks for file changes once the poll interval has elapsed.
    pub fn poll(&mut self) -> Option<Theme> {
        if self.last_check.elapsed() < self.interval {
            return None;
        }
        self.check_now()
    }

    // Checks the theme file immediately; returns Some(Theme) only when a new theme should apply.
    pub fn check_now(&mut self) -> Option<Theme> {
        self.last_check = Instant::now();
        let Some(stamp) = read_stamp(&self.path) else {
            if self.last_stamp.is_some() {
                self.last_stamp = None;
                self.parse_retries = 0;
                return Some(Theme::default());
            }
            return None;
        };
        if Some(stamp) == self.last_stamp {
            return None;
        }
        if stamp.len > MAX_THEME_BYTES {
            self.last_stamp = Some(stamp);
            self.parse_retries = 0;
            return None;
        }
        let Ok(bytes) = fs::read(&self.path) else {
            return None;
        };
        match from_json_bytes(&bytes) {
            Ok(theme) => {
                self.last_stamp = Some(stamp);
                self.parse_retries = 0;
                Some(theme)
            }
            Err(_) => {
                // Retry a few ticks in case a non-atomic writer is mid-flush, then stop spinning.
                self.parse_retries = self.parse_retries.saturating_add(1);
                if self.parse_retries >= MAX_PARSE_RETRIES {
                    self.last_stamp = Some(stamp);
                    self.parse_retries = 0;
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_accepts_with_or_without_hash() {
        assert_eq!(parse_hex("#3173b9"), Some((0x31, 0x73, 0xb9)));
        assert_eq!(parse_hex("DEA584"), Some((0xde, 0xa5, 0x84)));
        assert_eq!(parse_hex("#123"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn tint_matches_hl_btop_and_handles_grey_seed() {
        // #a7c4f1 matches hl-btop's Celestia seed: hue ~0.601, temp_mid(0.65, 0.49) -> #7a9cd1.
        let c = tint((0xa7, 0xc4, 0xf1), 0.65, 0.49);
        assert_eq!(c, (0x7a, 0x9c, 0xd1));

        // Neutral grey (saturation < 0.025) must fall back to 218 deg slate blue, not red.
        let grey_tint = tint((0x80, 0x80, 0x80), 0.50, 0.46);
        assert!(
            grey_tint.2 > grey_tint.0,
            "expected cool blue-tinted grey, got {grey_tint:?}"
        );
    }

    #[test]
    fn from_seed_builds_monotonically_brighter_levels() {
        for seed in [
            (0x31, 0x73, 0xb9), // blue
            (0xd9, 0x4b, 0x5f), // red
            (0x4c, 0xaf, 0x6a), // green
            (0x88, 0x88, 0x88), // grey
        ] {
            let t = Theme::from_seed(seed);
            let lumas: Vec<u32> = t
                .levels
                .iter()
                .map(|c| match *c {
                    Color::Rgb(r, g, b) => 299 * r as u32 + 587 * g as u32 + 114 * b as u32,
                    _ => panic!("expected Rgb level"),
                })
                .collect();
            for pair in lumas.windows(2) {
                assert!(
                    pair[0] < pair[1],
                    "levels not increasing for {seed:?}: {lumas:?}"
                );
            }
            assert_eq!(t.track, t.levels[0]);
            assert_eq!(t.text, Color::Reset);
        }
    }

    #[test]
    fn from_json_empty_returns_default() {
        assert_eq!(from_json_bytes(b"{}").unwrap(), Theme::default());
    }

    #[test]
    fn from_json_seed_only_derives_palette() {
        let t = from_json_bytes(br##"{"seed":"#d94b5f"}"##).unwrap();
        assert_eq!(t, Theme::from_seed((0xd9, 0x4b, 0x5f)));
    }

    #[test]
    fn from_json_accent_fallback_acts_as_seed() {
        let t = from_json_bytes(br##"{"accent":"#4caf6a"}"##).unwrap();
        let expected = Theme {
            accent: Color::Rgb(0x4c, 0xaf, 0x6a),
            ..Theme::from_seed((0x4c, 0xaf, 0x6a))
        };
        assert_eq!(t, expected);
    }

    #[test]
    fn from_json_ignores_unknown_matugen_keys_and_preserves_hierarchy() {
        let payload = br##"{
          "bg": "#111418",
          "surface": "#1d2024",
          "raised": "#272a2f",
          "hover": "#334863",
          "border": "#414751",
          "accent": "#b3c8e9",
          "text": "#e1e2e9",
          "muted": "#c1c7d2",
          "seed": "#3173b9"
        }"##;
        let t = from_json_bytes(payload).unwrap();
        assert_eq!(t.accent, Color::Rgb(0xb3, 0xc8, 0xe9));
        assert_eq!(t.text, Color::Rgb(0xe1, 0xe2, 0xe9));
        assert_eq!(t.label, Color::Rgb(0xc1, 0xc7, 0xd2));
        assert_eq!(t.border, Color::Rgb(0x41, 0x47, 0x51));
        // "hover" must not overwrite tooltip/square highlight.
        assert_eq!(t.highlight, Color::Rgb(0xff, 0xff, 0xff));
        // "dim" blends border and muted rather than matching label identically.
        assert_ne!(t.dim, t.label);
        assert_ne!(t.dim, t.border);
        // "seed" drives the heatmap levels.
        assert_eq!(t.levels, Theme::from_seed((0x31, 0x73, 0xb9)).levels);
    }

    #[test]
    fn from_json_explicit_overrides_and_invalid_hex_fallback() {
        let payload = br##"{
          "seed": "#3173b9",
          "dim": "#778899",
          "label": "#aabbcc",
          "track": "#112233",
          "highlight": "#ffee00",
          "levels": ["#101010", "#202020", "#303030", "#404040", "#505050"],
          "border": "not-hex"
        }"##;
        let t = from_json_bytes(payload).unwrap();
        assert_eq!(t.dim, Color::Rgb(0x77, 0x88, 0x99));
        assert_eq!(t.label, Color::Rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(t.track, Color::Rgb(0x11, 0x22, 0x33));
        assert_eq!(t.highlight, Color::Rgb(0xff, 0xee, 0x00));
        assert_eq!(t.levels[0], Color::Rgb(0x10, 0x10, 0x10));
        assert_eq!(t.levels[4], Color::Rgb(0x50, 0x50, 0x50));
        assert_eq!(t.border, Theme::from_seed((0x31, 0x73, 0xb9)).border);
    }

    #[test]
    fn watcher_reloads_on_create_atomic_swap_delete_and_recovers_from_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");

        // Missing at startup -> default, poll reports no change.
        let (mut w, initial) = ThemeWatcher::with_interval(path.clone(), Duration::ZERO);
        assert_eq!(initial, Theme::default());
        assert_eq!(w.poll(), None);

        // Create file -> reloads.
        fs::write(&path, br##"{"seed":"#3173b9"}"##).unwrap();
        let blue = w.poll().expect("initial create should reload");
        assert_eq!(blue, Theme::from_seed((0x31, 0x73, 0xb9)));
        assert_eq!(w.poll(), None);

        // Atomic rename with identical byte length & same second -> inode change still reloads.
        let tmp = dir.path().join("theme.json.tmp");
        fs::write(&tmp, br##"{"seed":"#b93173"}"##).unwrap();
        fs::rename(&tmp, &path).unwrap();
        let pink = w.poll().expect("same-size atomic swap should reload");
        assert_eq!(pink, Theme::from_seed((0xb9, 0x31, 0x73)));

        // Corrupt JSON keeps previous theme and recovers when valid JSON returns.
        let tmp2 = dir.path().join("theme.json.tmp2");
        fs::write(&tmp2, b"{corrupt").unwrap();
        fs::rename(&tmp2, &path).unwrap();
        assert_eq!(w.poll(), None);

        let tmp3 = dir.path().join("theme.json.tmp3");
        fs::write(&tmp3, br##"{"seed":"#4caf6a"}"##).unwrap();
        fs::rename(&tmp3, &path).unwrap();
        let green = w.poll().expect("recovery from corrupt JSON should reload");
        assert_eq!(green, Theme::from_seed((0x4c, 0xaf, 0x6a)));

        // Delete file -> reverts to default.
        fs::remove_file(&path).unwrap();
        assert_eq!(w.poll(), Some(Theme::default()));
        assert_eq!(w.poll(), None);
    }
}
