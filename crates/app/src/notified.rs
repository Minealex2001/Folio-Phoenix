//! What was already notified, kept across restarts: the reminders of events and tasks (`cal_alarms.rs`)
//! and the meetings from the calendar (`cal_meet.rs`) — the card at the start, the prepared note,
//! recording without asking. Without it, reopening Folio within the minutes of grace repeated them (and
//! could record an event again after it was stopped).
//!
//! `notified.json` in the app's data folder. Only a SHA-256 of each key (provider, calendar and event
//! ids with the time) is kept, never a title, for two days.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

/// How long a key is remembered.
const KEEP_MS: i64 = 2 * 24 * 3_600_000;
const FILE: &str = "notified.json";

#[derive(Default)]
struct Notified {
    path: Option<PathBuf>,
    /// Hashed key → when it can be forgotten (UTC ms).
    map: HashMap<String, i64>,
}

static STATE: Mutex<Option<Notified>> = Mutex::new(None);

fn hash(key: &str) -> String {
    Sha256::digest(key.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn load(path: &Path, now_ms: i64) -> HashMap<String, i64> {
    let map: HashMap<String, i64> = folio_store::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    map.into_iter().filter(|(_, until)| *until > now_ms).collect()
}

fn save(n: &Notified) {
    let Some(path) = &n.path else { return };
    let Ok(json) = serde_json::to_vec(&n.map) else { return };
    let tmp = path.with_extension("json.tmp");
    if folio_store::fs::write(&tmp, json).is_ok() {
        let _ = folio_store::fs::rename(&tmp, path);
    }
}

/// Read what was notified from `dir` (once, when the app starts). Without a folder (in memory), it is
/// only remembered while Folio runs.
pub fn init(dir: Option<&Path>, now_ms: i64) {
    let path = dir.map(|d| d.join(FILE));
    let map = path.as_deref().map(|p| load(p, now_ms)).unwrap_or_default();
    if let Ok(mut s) = STATE.lock() {
        *s = Some(Notified { path, map });
    }
}

/// `true` the first time `key` is seen (and remember it); `false` if it was already notified, also
/// before a restart.
pub fn first(key: &str, now_ms: i64) -> bool {
    let Ok(mut s) = STATE.lock() else { return true };
    let n = s.get_or_insert_with(Notified::default);
    let h = hash(key);
    if n.map.get(&h).is_some_and(|until| *until > now_ms) {
        return false;
    }
    n.map.retain(|_, until| *until > now_ms);
    n.map.insert(h, now_ms + KEEP_MS);
    save(n);
    true
}

/// Whether `key` was already notified (without remembering it).
pub fn seen(key: &str, now_ms: i64) -> bool {
    let Ok(s) = STATE.lock() else { return false };
    s.as_ref().is_some_and(|n| n.map.get(&hash(key)).is_some_and(|until| *until > now_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_notified_once_even_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("folio-notified-{}", std::process::id()));
        folio_store::fs::create_dir_all(&dir).unwrap();
        init(Some(&dir), 1_000);
        assert!(first("n:folio|cal|ev@5", 1_000));
        assert!(!first("n:folio|cal|ev@5", 2_000));
        // a restart reads the file again
        init(Some(&dir), 3_000);
        assert!(!first("n:folio|cal|ev@5", 3_000));
        assert!(!seen("n:folio|cal|ev@6", 3_000));
        assert!(first("n:folio|cal|ev@6", 3_000));
        assert!(seen("n:folio|cal|ev@6", 3_000));
        // nothing readable is kept
        let raw = folio_store::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!raw.contains("folio") && !raw.contains("ev@"));
        // after two days it is forgotten
        init(Some(&dir), 3_000 + KEEP_MS + 1);
        assert!(first("n:folio|cal|ev@5", 3_000 + KEEP_MS + 1));
        let _ = folio_store::fs::remove_dir_all(&dir);
    }
}
