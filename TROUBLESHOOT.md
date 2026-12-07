# ghview troubleshooting

All paths and flags below were verified on Linux. No tokens are stored by ghview.

## Install and run

- Build and install from the repo root: `cargo install --path . --locked` (binary lands in `~/.cargo/bin/ghview`).
- If `~/.cargo/bin` is not on PATH, symlink the binary into a PATH directory: `ln -sf ~/.cargo/bin/ghview ~/.local/bin/ghview`.
- After code changes, re-run the install command; the symlink keeps pointing at the new binary.
- Usage: `ghview` (logged-in gh user) or `ghview <login>`. Flags: `--help`, `--version`.
- Keys: `1` Overview, `2` Repos, `3` Activity, `j`/`k` or arrows scroll, `r` refresh, `q`/`Esc` quit.
- Mouse: hover a calendar square for a `N contributions on <date>` tooltip; the wheel scrolls the Repos and Activity lists.
- ghview captures the mouse, so selecting text in the terminal needs Shift held while dragging (kitty, foot and most terminals).
- If a crash ever leaves the terminal printing mouse codes, run `reset`.

## Login and data

- Data comes from the GitHub CLI (`gh api graphql` plus the REST events endpoint). Check it with `gh auth status`.
- Logins must be 1-39 characters of letters, digits, `-` or `_`; anything else exits with `invalid GitHub login`.
- Startup error `gh not found: install GitHub CLI, then run: gh auth login`: `gh` is not on PATH.
- Error containing `(not logged in? run: gh auth login)`: run `gh auth login`.
- ghview remembers the last login in `~/.cache/ghview/last-login` so startup skips a network lookup. After switching gh accounts, run `ghview <login>` once or delete that file.

## Cache

- Snapshot cache: `~/.cache/ghview/<login>.json` (`$XDG_CACHE_HOME/ghview/` when set).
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
- The calendar draws one `■` per day with a gap after it (2 columns per week), centered in its panel, with `Mon`/`Wed`/`Fri` labels and a `Less … More` legend. Below 4 + 2 × 53 columns it drops to 1-column cells; the weekday labels hide when fewer than 20 weeks would fit.
- On narrow terminals the calendar shows only the newest weeks that fit; a month label that would not fit fully at the right edge is left out.
- Squares need a font with U+25A0 (`■`); JetBrains Mono, Iosevka and Nerd Fonts all have it.
- Push events read `pushed to <branch>`: the events API no longer includes commit messages.

## Development

- Tests: `cargo test`. Lint: `cargo clippy --all-targets -- -D warnings`.
- Live API check (needs `gh` login): `cargo test live_fetch -- --ignored`.
- Test fixtures in `tests/fixtures/` are synthetic, not real account data.
