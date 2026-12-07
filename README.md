# ghview

Terminal dashboard of your GitHub contributions, built with Rust and ratatui. It scales from a compact card to a full dashboard by terminal width.

```
ghview            # the logged-in gh user
ghview <login>    # any GitHub user
```

Needs the [GitHub CLI](https://cli.github.com) signed in (`gh auth login`). No token is stored. Data is cached in `~/.cache/ghview`, so repeat launches draw instantly and refresh in the background.

Keys: `1` `2` `3` switch tabs, `j`/`k` scroll, `r` refresh, `q` quit. Hover a calendar square to see that day's contribution count.

Install: `cargo install --path . --locked`. See [TROUBLESHOOT.md](TROUBLESHOOT.md) for details.

## License

MIT, see [LICENSE](LICENSE).
