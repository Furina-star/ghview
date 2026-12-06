//! On-disk snapshot cache so the first frame can draw before the network answers.

use crate::model::Snapshot;
use color_eyre::eyre::Result;
use std::path::{Path, PathBuf};

// Seconds after which a cached snapshot counts as stale.
pub const STALE_AFTER: i64 = 600;

// Directory holding every ghview cache file.
fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("ghview")
}

// Cache file for a login under the user cache directory.
pub fn cache_path(login: &str) -> PathBuf {
    cache_dir().join(format!("{login}.json"))
}

// Login used on the previous run, so startup can skip a network lookup.
pub fn last_login() -> Option<String> {
    read_last_login(&cache_dir())
}

// Remembers the login for the next run.
pub fn set_last_login(login: &str) -> Result<()> {
    write_last_login(&cache_dir(), login)
}

// Reads the remembered login; blank or missing gives None.
pub fn read_last_login(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("last-login")).ok()?;
    let login = text.trim();
    (!login.is_empty()).then(|| login.to_string())
}

// Writes the login, creating the directory when needed.
pub fn write_last_login(dir: &Path, login: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("last-login"), login)?;
    Ok(())
}

// Loads the cached snapshot; corrupt or missing files give None.
pub fn load(login: &str) -> Option<Snapshot> {
    load_from(&cache_path(login))
}

// Saves the snapshot to its cache file.
pub fn save(s: &Snapshot) -> Result<()> {
    save_to(&cache_path(&s.login), s)
}

// True when the snapshot is older than STALE_AFTER seconds.
pub fn is_stale(s: &Snapshot, now: i64) -> bool {
    now - s.fetched_at > STALE_AFTER
}

// Reads and parses a cache file; any failure is None.
pub fn load_from(path: &Path) -> Option<Snapshot> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

// Writes via a temp file and rename so readers never see a partial file.
pub fn save_to(path: &Path, s: &Snapshot) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(s)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(fetched_at: i64) -> Snapshot {
        Snapshot {
            login: "demo".into(),
            fetched_at,
            total: 5,
            weeks: vec![],
            repo_count: 1,
            followers: 2,
            stars: 3,
            repos: vec![],
            events: vec![],
        }
    }

    #[test]
    fn cache_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("demo.json");
        save_to(&path, &sample(7)).unwrap();
        assert_eq!(load_from(&path), Some(sample(7)));
    }

    #[test]
    fn cache_corrupt_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.json");
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(load_from(&path), None);
        assert_eq!(load_from(&dir.path().join("missing.json")), None);
    }

    #[test]
    fn cache_stale_after_600s() {
        let s = sample(1000);
        assert!(!is_stale(&s, 1599));
        assert!(!is_stale(&s, 1600));
        assert!(is_stale(&s, 1601));
    }

    #[test]
    fn last_login_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_last_login(dir.path()), None);
        write_last_login(&dir.path().join("new"), "demo").unwrap();
        assert_eq!(
            read_last_login(&dir.path().join("new")),
            Some("demo".into())
        );
    }

    #[test]
    fn last_login_blank_is_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("last-login"), "  \n").unwrap();
        assert_eq!(read_last_login(dir.path()), None);
    }

    #[test]
    fn cache_path_ends_with_login_json() {
        let p = cache_path("demo");
        assert!(p.ends_with("ghview/demo.json"));
    }
}
