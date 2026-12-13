# ghview troubleshooting

All paths and flags below were verified on Linux. No tokens are stored by ghview.

## Install and run

- Build and install from the repo root: `cargo install --path . --locked` (binary lands in `~/.cargo/bin/ghview`).
- If `~/.cargo/bin` is not on PATH, symlink the binary into a PATH directory: `ln -sf ~/.cargo/bin/ghview ~/.local/bin/ghview`.
- After code changes, re-run the install command; the symlink keeps pointing at the new binary.
- Usage: `ghview` (logged-in gh user) or `ghview <login>`. Flags: `--theme <PATH>`, `--help`, `--version`.
- Keys: `1` Overview, `2` Repos, `3` Activity, `j`/`k` or arrows scroll, `r` refresh, `q`/`Esc`/`Ctrl+C` quit.
- Mouse: hover a calendar square to turn it white and show a `N contributions on <date>` tooltip; the wheel scrolls the Repos and Activity lists.
- ghview captures the mouse, so selecting text in the terminal needs Shift held while dragging (kitty, foot and most terminals).
- If a crash ever leaves the terminal printing mouse codes, run `reset`.

## Login and data

- Data comes from the GitHub CLI (`gh api graphql` plus the REST events endpoint). Check it with `gh auth status`.
- Logins must be 1-39 characters of letters, digits, `-` or `_`; anything else exits with `invalid GitHub login`.
- Startup error `gh not found: install GitHub CLI, then run: gh auth login`: `gh` is not on PATH.
- Error containing `(not logged in? run: gh auth login)`: run `gh auth login`.
- ghview remembers the last login in `~/.cache/ghview/last-login` so startup skips a network lookup. After switching gh accounts, run `ghview <login>` once or delete that file.

## Cache

- Snapshot cache: `~/.cache/ghview/<login>.json` (`$XDG_CACHE_HOME/ghview/` when set); login filenames are lowercased (case-insensitive, with fallback read for legacy mixed-case files).
- A snapshot older than 600 seconds is stale: the cached data draws first, then a background fetch replaces it. `r` refetches, and is ignored while a fetch is already running.
- Header shows `updating…` while fetching and `offline · cached <age> ago` when the fetch failed but a cache exists.
- Without a cache and a failed fetch, the error text replaces the dashboard.
- Reset everything: `rm -r ~/.cache/ghview`.

## Layout

| Width (columns) | Layout |
|---|---|
| under 70 | Compact card: heatmap, summary, 4 recent events |
| 70 to 119 | Overview: summary, year heatmap, activity |
| 120 and up | Adds LANGUAGES and TOP REPOS panels |

- Below 40 columns or 12 rows it shows `terminal too small (need 40x12)`; resize the window.
- The calendar draws each day as a 2-column tile built from sextant blocks (U+1FB39 + U+1FB13), left-aligned in its panel, with `Mon`/`Wed`/`Fri` labels and a `Less … More` legend. The tile leaves a small gap on its right and top, so days read as evenly spaced squares. The weekday labels hide when fewer than 20 weeks would fit.
- On narrow terminals the calendar shows only the newest weeks that fit; a month label that would not fit fully at the right edge is left out.
- Tiles look broken or show boxes: the terminal lacks sextant support. kitty, foot and WezTerm draw them natively; elsewhere use a font with Symbols for Legacy Computing (e.g. Iosevka, Cascadia Code).
- Empty days use a light slate (`#333d4d`) by default (or `levels[0]` from the active theme) so they stay visible over a translucent terminal background.
- The LANGUAGES panel draws slim lower-half bars (`▄`) with GitHub Linguist colors (using built-in fallbacks for cached snapshots) over a subtle track (`#333d4d` by default, or `track` from the active theme).
- Push events read `pushed to <branch>`: the events API no longer includes commit messages.

## Themes & Matugen

- Theme path resolution order: `--theme <PATH>` CLI flag, `GHVIEW_THEME` environment variable, `$XDG_CONFIG_HOME/ghview/theme.json`, then `~/.config/ghview/theme.json`.
- Missing file falls back to the built-in slate-blue palette and `Color::Reset` foreground.
- Live hot-reload: `ghview` polls the theme file metadata every ~500 ms (or immediately when pressing `r`), follows symlinks, detects atomic same-second replacements via inode/device changes, and preserves the last valid theme if a write is temporarily incomplete or invalid. No restart or signal is required.
- Supported JSON keys (all optional; unknown keys are ignored):
  - `seed`: 6-digit hex color used to derive the full palette and 5-step heatmap ramp via HSL tinting (neutral grey seeds automatically fall back to a cool slate-blue hue). If omitted, `accent` is used as the seed.
  - `accent`: primary accent for titles, active tab, unknown-language fallback bar, and tooltip border.
  - `text`: primary text color (defaults to terminal `Reset` so light/dark terminal themes work cleanly).
  - `muted`: convenience role mapped to `label` and blended with `border` to derive `dim`.
  - `label`, `dim`, `border`, `track`, `highlight`: explicit hex overrides for language labels/percentages, secondary text, panel borders, empty bar tracks, and hovered calendar squares.
  - `levels`: 5-element array of hex colors for contribution levels `0..=4` (also sets `track` to `levels[0]` unless `track` is explicitly set).
- Example `~/.config/matugen/config.toml` entry using [contrib/matugen/ghview.json](contrib/matugen/ghview.json):

```toml
[templates.ghview]
input_path = "/path/to/ghview/contrib/matugen/ghview.json"
output_path = "~/.config/ghview/theme.json"
```

## Development

- Tests: `cargo test`. Lint: `cargo clippy --all-targets -- -D warnings`.
- Live API check (needs `gh` login): `cargo test live_fetch -- --ignored`.
- Test fixtures in `tests/fixtures/` are synthetic, not real account data.
