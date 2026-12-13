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
    cache_dir().join(format!("{}.json", login.to_ascii_lowercase()))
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

// Writes bytes via a PID-unique temp file in the same directory so readers never see partial data.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("cache");
    let tmp = path.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

// Writes the login, creating the directory when needed.
pub fn write_last_login(dir: &Path, login: &str) -> Result<()> {
    write_atomic(&dir.join("last-login"), login.as_bytes())
}

// Loads the cached snapshot from `dir`, checking lowercase first and falling back to legacy case.
pub fn load_in(dir: &Path, login: &str) -> Option<Snapshot> {
    let lower = login.to_ascii_lowercase();
    load_from(&dir.join(format!("{lower}.json"))).or_else(|| {
        (lower != login)
            .then(|| load_from(&dir.join(format!("{login}.json"))))
            .flatten()
    })
}

// Loads the cached snapshot; corrupt or missing files give None.
pub fn load(login: &str) -> Option<Snapshot> {
    load_in(&cache_dir(), login)
}

// Saves the snapshot to its cache file.
pub fn save(s: &Snapshot) -> Result<()> {
    save_to(&cache_path(&s.login), s)
}

// True when the snapshot is older than STALE_AFTER seconds.
pub fn is_stale(s: &Snapshot, now: i64) -> bool {
    now.saturating_sub(s.fetched_at) > STALE_AFTER
}

// Reads and parses a cache file; any failure is None.
pub fn load_from(path: &Path) -> Option<Snapshot> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

// Writes via a temp file and rename so readers never see a partial file.
pub fn save_to(path: &Path, s: &Snapshot) -> Result<()> {
    write_atomic(path, &serde_json::to_vec(s)?)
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

    #[test]
    fn cache_path_is_case_insensitive() {
        assert_eq!(cache_path("Furina-Star"), cache_path("furina-star"));
        assert!(cache_path("Furina-Star").ends_with("ghview/furina-star.json"));
    }

    #[test]
    fn load_migrates_legacy_mixed_case_file() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("Furina-Star.json");
        save_to(&legacy, &sample(42)).unwrap();
        assert_eq!(load_in(dir.path(), "Furina-Star"), Some(sample(42)));
        let lower = dir.path().join("furina-star.json");
        save_to(&lower, &sample(99)).unwrap();
        assert_eq!(load_in(dir.path(), "Furina-Star"), Some(sample(99)));
    }

    #[test]
    fn is_stale_handles_clock_skew() {
        assert!(!is_stale(&sample(2000), 1000));
        assert!(!is_stale(&sample(i64::MAX), -1000));
        assert!(is_stale(&sample(i64::MIN), 1000));
    }
}
