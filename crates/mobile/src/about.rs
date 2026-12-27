//! «Acerca de»: what is inside that others wrote, with its licence, and what is kept when Folio fails. Nothing here sends anything.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;

use crate::{Folio, Result};

/// Made by `tools/licenses`; the desktop has the same.
const DATA: &str = include_str!("../../app/assets/third_party.json");
/// Reports older than the newest this many go.
const KEEP: usize = 20;
/// How much of the log a report takes.
const TAIL: usize = 150;

/// Something in this app that somebody else wrote.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Borrowed {
    pub name: String,
    pub version: String,
    pub license: String,
    pub url: String,
    /// Which texts are its own ([`borrowed_text`]).
    pub texts: Vec<u32>,
}

fn data() -> &'static Value {
    static V: OnceLock<Value> = OnceLock::new();
    V.get_or_init(|| serde_json::from_str(DATA).unwrap_or_default())
}

#[uniffi::export]
pub fn borrowed() -> Vec<Borrowed> {
    let s = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
    data()["components"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["os"].as_array().is_some_and(|l| l.iter().any(|o| o == "android")))
        .map(|c| Borrowed { name: s(c, "name"), version: s(c, "version"), license: s(c, "license"), url: s(c, "url"), texts: c["texts"].as_array().into_iter().flatten().filter_map(|n| n.as_u64().map(|n| n as u32)).collect() })
        .collect()
}

#[uniffi::export]
pub fn borrowed_text(n: u32) -> String {
    data()["texts"][n as usize]["text"].as_str().unwrap_or_default().trim().to_string()
}

// ------------------------------------------------------------------ when it fails

/// What was written when Folio failed.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Fall {
    pub id: String,
    /// Exactly what is kept: what is seen is what is shared.
    pub text: String,
    pub at_ms: i64,
    /// It has not been shown.
    pub new: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Falls {
    pub last: Option<Fall>,
    pub count: u32,
}

fn dir(data: &Path) -> PathBuf {
    data.join("reports")
}

fn all(data: &Path) -> Vec<(i64, PathBuf)> {
    let mut v: Vec<(i64, PathBuf)> = std::fs::read_dir(dir(data)).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().to_str()?.strip_suffix(".txt")?.parse().ok()?, e.path()))).collect();
    v.sort();
    v
}

/// Folio is about to end by an error nobody took: it is written down. `system`: version of Folio, of Android, and the phone.
/// From the thread that failed, whatever the core was doing.
#[uniffi::export]
pub fn fell(data: String, system: String, what: String) {
    let (data, at) = (PathBuf::from(data), crate::notebook::now_ms());
    let text = folio_log::scrub(&format!("Folio\n{system}\n{}\n\n{}\n\n{}\n", folio_log::utc_stamp(at), folio_log::redact_secrets(what.trim_end()), folio_log::tail(TAIL).join("\n")));
    let to = dir(&data);
    let _ = std::fs::create_dir_all(&to);
    let _ = std::fs::write(to.join(format!("{at}.txt")), text);
    folio_log::log_now(folio_log::Level::Error, "phone: Folio ended by an error", &[]);
    let old = self::all(&data);
    for (_, p) in old.iter().take(old.len().saturating_sub(KEEP)) {
        let _ = std::fs::remove_file(p);
    }
}

#[uniffi::export]
impl Folio {
    pub fn falls(&self) -> Falls {
        let data = &self.0.data;
        let l = all(data);
        let seen: i64 = std::fs::read_to_string(dir(data).join("seen")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        let last = l.last().and_then(|(at, p)| Some(Fall { id: at.to_string(), text: std::fs::read_to_string(p).ok()?, at_ms: *at, new: *at > seen }));
        Falls { last, count: l.len() as u32 }
    }

    /// The last one was offered: not again.
    pub fn falls_seen(&self) {
        if let Some((at, _)) = all(&self.0.data).last() {
            let _ = std::fs::write(dir(&self.0.data).join("seen"), at.to_string());
        }
    }

    /// The log and every report.
    pub fn falls_clear(&self) -> Result<()> {
        folio_log::clear().map_err(anyhow::Error::from)?;
        let d = dir(&self.0.data);
        if d.exists() {
            std::fs::remove_dir_all(d).map_err(anyhow::Error::from)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_others_wrote_has_its_text() {
        let l = borrowed();
        assert!(l.len() > 100, "{}", l.len());
        for name in ["SQLCipher", "Jetpack Compose y AndroidX", "Inter", "loro"] {
            assert!(l.iter().any(|b| b.name == name), "{name}");
        }
        assert!(l.iter().all(|b| !b.texts.is_empty() && b.texts.iter().all(|t| !borrowed_text(*t).is_empty())));
        // What only a computer has.
        assert!(!l.iter().any(|b| b.name == "gpui"));
    }

    #[test]
    fn a_fall_is_kept_without_anything_private() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..KEEP + 2 {
            std::fs::create_dir_all(dir(d.path())).unwrap();
            std::fs::write(dir(d.path()).join(format!("{}.txt", i + 1)), "x").unwrap();
        }
        let secret = format!("sk-{}", "a1B2c3D4e5F6g7H8".repeat(3));
        fell(d.path().to_string_lossy().into_owned(), "0.1 · Android 15".into(), format!("java.lang.IllegalStateException: no\n at x\n key {secret}"));
        let l = all(d.path());
        assert_eq!(l.len(), KEEP);
        let t = std::fs::read_to_string(&l.last().unwrap().1).unwrap();
        assert!(t.contains("IllegalStateException") && t.contains("Android 15") && !t.contains(&secret), "{t}");
    }
}
