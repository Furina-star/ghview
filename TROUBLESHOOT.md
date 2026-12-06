# ghview troubleshooting

All paths and flags below were checked on this machine. No tokens are stored by ghview.

## Install and run

- Build and install: `cargo install --path ~/Projects/ghview --locked` (binary lands in `~/.cargo/bin/ghview`).
- `~/.cargo/bin` is not on PATH here, so `~/.local/bin/ghview` is a symlink to it: `ln -sf ~/.cargo/bin/ghview ~/.local/bin/ghview`.
- After code changes, re-run the install command; the symlink keeps pointing at the new binary.
- Usage: `ghview` (logged-in gh user) or `ghview <login>`. Flags: `--help`, `--version`.
- Keys: `1` Overview, `2` Repos, `3` Activity, `j`/`k` or arrows scroll, `r` refresh, `q`/`Esc` quit.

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
- On narrow terminals the heatmap shows only the newest weeks that fit; a month label that would not fit fully at the right edge is left out.
- Push events read `pushed to <branch>`: the events API no longer includes commit messages.

## Development

- Tests: `cargo test`. Lint: `cargo clippy --all-targets -- -D warnings`.
- Live API check (needs `gh` login): `cargo test live_fetch -- --ignored`.
- Test fixtures in `tests/fixtures/` are synthetic, not real account data.
