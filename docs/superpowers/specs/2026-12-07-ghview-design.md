# ghview: GitHub contribution overview for the terminal

Date: 2026-12-07. Status: awaiting approval.

## Intent and why

Furina wants a GitHub contribution overview that lives in the terminal (kitty), in the style of a small
"GitHub - <user>" card she saw: a contribution heatmap, a big yearly total, a few stats, and a recent
activity list. She wants it as a Rust program using ratatui. She also wants it to scale up to a full
screen without feeling empty or stretched, and she wants it listed in her custom `commands` command.

The program is a personal, glanceable status view of her own GitHub account. It is not a general GitHub client.

## Goals

- `ghview` shows the compact card from the reference: heatmap, total contributions per year, best streak,
  current streak, repo / star / follower counts, and the latest activity rows.
- One binary adapts to terminal size. Wider terminals gain more panels instead of bigger cells.
- Starts instantly: it draws cached data first, then refreshes in the background.
- Low memory, no UI lag on resize or key presses (the network call never runs on the UI thread).
- Listed in the `commands()` function in `~/.config/bash/aliases.sh`.

## Non-goals

- No writing to GitHub (no starring, following, issues, PRs).
- No browsing of other people's accounts beyond passing a login as an argument.
- No kitty graphics images, no mouse support, no theme-switcher integration in v1.
- No notifications and no daemon.

## Anti-goals (failure even if it works)

- Needs a token file or secret stored by ghview.
- Blocks the UI or shows a blank screen while the network call runs.
- Breaks over ssh or tmux because it relied on image protocols.
- Layout looks cramped under 70 columns or empty above 120.

## Constraints

- Language and UI: Rust, ratatui 0.30 (same as `~/Projects/sysmo`), edition 2024, `color-eyre`, `clap` derive.
- Auth: reuse the existing `gh` CLI login (`Furina-star`). ghview never reads or stores a token.
- Project location: `~/Projects/ghview`.
- File style (Furina rules): one short top docstring per file, brief comments above each function and above
  important logic, no function or class docstrings, every touched file formatted (`cargo fmt`).
- Bug fixes start with a reproducing test.
- Update `TROUBLESHOOT.md` (verified paths and flags, no secrets) on every change; track via `dot add` if
  the file is dotfile-tracked.
- Commits: one per implemented piece of logic, `type: Capitalized description`; ask before push.

## Approaches considered

**Data source**
- (a) Shell out to `gh api graphql` and `gh api users/<login>/events`. Chosen. No token handling, gives
  everything needed (calendar, repos, stars, followers, language, events).
- (b) `reqwest` with a stored personal access token. Rejected: adds secret storage and more code for no gain.

**Heatmap rendering**
- (a) Colored block cells drawn with ratatui. Chosen. Resizes smoothly, works in ssh and tmux.
- (b) Kitty graphics protocol image. Rejected: extra image code, resize flicker, breaks over ssh and tmux.

**Full-screen layout** (chosen in the mockup session)
- A: the compact card stretched. Rejected by Furina.
- B: dashboard panels with tabs. Chosen.

## Design

### Layout by terminal width

| Width | Layout |
|-------|--------|
| under 70 cols | Compact card: title, small heatmap (last ~14 weeks), summary on the right, 4 activity rows. No tabs. |
| 70 to 119 cols | Dashboard without side panels: summary, full-year heatmap with month labels, activity. |
| 120 cols and up | Full dashboard (mockup B): summary, year heatmap, languages, top repos, recent activity. |

Heatmap: 7 rows by up to 53 weeks. One column per week at 2 terminal cells wide when there is room,
1 cell wide when not. Five levels from GitHub's own `contributionLevel`, drawn with a blue ramp
(`#1b2330`, `#244a6b`, `#2f76a8`, `#5aa9e6`, `#cfe8ff`) taken from the mockup. A fixed palette in v1
(theme integration is a non-goal).

### Tabs and keys (dashboard layouts only)

`1` Overview (default), `2` Repos (full list sorted by commits in the last year), `3` Activity (full event
list, scrollable with `j`/`k`). `r` force refresh, `q` or `Esc` quit.

### Data

- Login: `ghview [LOGIN]`; with no argument use `gh api user -q .login`.
- One GraphQL call returns: contribution calendar (`totalContributions`, per-day count and level),
  followers count, repository count, and for the 30 most recently pushed owned repos: name, stargazer count,
  primary language, and commit count on the default branch over the last year.
- One REST call, `users/<login>/events`, returns recent events. Rows show repo, a one-line message
  (commit message for pushes, otherwise a short event label) and relative age (`6h`, `15d`).
- Derived locally: best streak, current streak, busiest weekday and peak day (from the calendar), star
  total (sum over repos), language percentages (by share of repos per primary language; my call, because
  byte counts cost one extra call per repo).
- Cache: `~/.cache/ghview/<login>.json`. On start, draw from cache immediately if it exists, then fetch in a
  background thread and send the result over a channel. Cache older than 10 minutes counts as stale and
  refreshes automatically; a fresh cache still refreshes on `r`. A small "updating" / "offline: showing
  cached data from <age>" marker sits in the title row. With no cache and no network, show a clear error
  panel, not a crash.
- `gh` missing or not logged in: print one line telling her to run `gh auth login`, exit non-zero.

### Code shape (suggested, builder may adjust)

- `src/main.rs`: arg parsing, terminal setup and restore (restore on panic too), event loop.
- `src/data.rs`: `gh` calls, JSON models, streak and language derivation, cache read/write.
- `src/ui/`: `compact.rs`, `dashboard.rs`, `heatmap.rs`, shared palette module.
- Pure functions (streaks, language shares, relative time, heatmap layout) are separate from I/O so they
  can be tested without network or terminal.

### Verification

- Reproducing-style unit tests first for the pure functions, using a fixed calendar fixture.
- Render tests with ratatui's `TestBackend` at 60, 100 and 140 columns, asserting no panic and key text present.
- One manual run in kitty at each width. Screenshot with `grim` per her no-desktop-input rule
  (never use wtype or ydotool on the live desktop).
- Startup-to-first-frame measured with a cache present; target is imperceptible (well under 100 ms).

### `commands` entry

In `~/.config/bash/aliases.sh`, under "DEVELOPMENT & NAVIGATION" in `commands()` (line ~155), add:

```
printf "  %-19s %s\n" "ghview" "GitHub contribution dashboard (TUI)"
```

and change `Total: 11 custom commands` to `Total: 12 custom commands`. `ghview` must be on `PATH`:
`cargo install --path ~/Projects/ghview` puts it in `~/.cargo/bin` (builder to confirm that is on `PATH`,
otherwise symlink into `~/.local/bin`). The isolation fragment wraps `commands()` and needs no change.

## Left to the builder

- Exact GraphQL query text and field names (check against the live API).
- Event label wording for non-push events.
- Column widths and padding at the three breakpoints.
- Whether the cache uses `serde_json` directly or a small versioned wrapper.

## My calls (flag if wrong)

- Language shares by repo count, not bytes.
- Top-repos list limited to the 30 most recently pushed repos.
- 10-minute cache staleness.
- Fixed blue palette in v1.
- No subagent builder-check was run, per her subagent rule; I read the doc as the builder myself.
