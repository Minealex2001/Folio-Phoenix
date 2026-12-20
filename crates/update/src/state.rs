//! The updater's state, kept in `<data>/updates/state.json` so it survives a restart: the channel
//! chosen, automatic checks, the last check and error, the newest index seen per channel (an older
//! one is refused), and where an update stands (downloading, ready, being applied).
//!
//! Written atomically (temporary file, then rename). A damaged file reads as the defaults.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::channel::Channel;
use crate::index::Asset;
use crate::version::Version;

/// The release being fetched or installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub channel: Channel,
    pub version: String,
    pub date: String,
    pub notes: String,
    pub notebook_format: i64,
    pub platform: String,
    pub asset: Asset,
    /// Installs the other app apart (Nightly from Folio, or Folio from Nightly).
    pub side_install: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    /// Partly downloaded to `file.partial`; resumed on the next start or check.
    Downloading { target: Target, file: PathBuf },
    /// Downloaded and verified; waiting for «Reiniciar para actualizar». Re-hashed before use.
    Ready { target: Target, file: PathBuf },
    /// Handed to the installer / swapped in; the next start tells whether it took.
    Applying { target: Target, from_version: String, started_ms: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    /// None: the build's default channel.
    #[serde(default)]
    pub channel: Option<Channel>,
    #[serde(default = "yes")]
    pub auto_check: bool,
    #[serde(default)]
    pub last_check_ms: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
    /// `published_ms` of the newest index accepted per channel.
    #[serde(default)]
    pub newest_index_ms: BTreeMap<Channel, i64>,
    #[serde(default)]
    pub phase: Phase,
    /// Set after a successful update until the person has seen it: (from, to).
    #[serde(default)]
    pub just_updated: Option<(String, String)>,
}

fn yes() -> bool {
    true
}

impl Default for UpdateState {
    fn default() -> Self {
        UpdateState {
            channel: None,
            auto_check: true,
            last_check_ms: None,
            last_error: None,
            newest_index_ms: BTreeMap::new(),
            phase: Phase::Idle,
            just_updated: None,
        }
    }
}

/// What the start of the app found out about an update in flight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartOutcome {
    Nothing,
    /// The update was applied: now running `to`.
    Updated { from: String, to: String },
    /// Folio started again on the old version: the update did not take.
    DidNotApply { version: String },
}

impl UpdateState {
    pub fn path(updates_dir: &Path) -> PathBuf {
        updates_dir.join("state.json")
    }

    pub fn load(updates_dir: &Path) -> UpdateState {
        fs::read(Self::path(updates_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, updates_dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(updates_dir)?;
        let p = Self::path(updates_dir);
        let tmp = updates_dir.join("state.json.tmp");
        {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&serde_json::to_vec_pretty(self).expect("serialisable"))?;
            f.sync_all()?;
        }
        fs::rename(tmp, p)
    }

    /// Settle an update in flight against the version now running. Call once at start.
    pub fn on_start(&mut self, running: &Version) -> StartOutcome {
        let Phase::Applying { target, from_version, .. } = &self.phase else { return StartOutcome::Nothing };
        if target.side_install {
            // The other app was installed apart; this one did not change.
            self.phase = Phase::Idle;
            return StartOutcome::Nothing;
        }
        let out = match Version::parse(&target.version) {
            Some(t) if *running >= t => {
                self.just_updated = Some((from_version.clone(), running.to_string()));
                self.last_error = None;
                StartOutcome::Updated { from: from_version.clone(), to: running.to_string() }
            }
            _ => {
                self.last_error = Some(folio_i18n::tr!("store-update-not-applied", version = target.version.as_str(), running = running.to_string()));
                StartOutcome::DidNotApply { version: target.version.clone() }
            }
        };
        self.phase = Phase::Idle;
        out
    }

    /// Accept an index's publication time for a channel; false if it is older than one already seen.
    pub fn accept_index_time(&mut self, channel: Channel, published_ms: i64) -> bool {
        let seen = self.newest_index_ms.get(&channel).copied().unwrap_or(i64::MIN);
        if published_ms < seen {
            return false;
        }
        self.newest_index_ms.insert(channel, published_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(v: &str) -> Target {
        Target {
            channel: Channel::Beta,
            version: v.into(),
            date: "2026-12-11T04:00:00Z".into(),
            notes: String::new(),
            notebook_format: 1,
            platform: "linux-x86_64".into(),
            asset: Asset { url: "https://github.com/x".into(), size: 1, sha256: "00".repeat(32) },
            side_install: false,
        }
    }

    #[test]
    fn state_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = UpdateState { channel: Some(Channel::Stable), auto_check: false, ..Default::default() };
        s.phase = Phase::Ready { target: target("0.2.0"), file: dir.path().join("f") };
        s.accept_index_time(Channel::Stable, 42);
        s.save(dir.path()).unwrap();
        let back = UpdateState::load(dir.path());
        assert_eq!(back, s);
        // A damaged file reads as the defaults.
        fs::write(UpdateState::path(dir.path()), b"{not json").unwrap();
        assert_eq!(UpdateState::load(dir.path()), UpdateState::default());
        assert!(UpdateState::load(&dir.path().join("missing")).auto_check);
    }

    #[test]
    fn after_restart_an_applied_update_is_recognised() {
        let mut s = UpdateState {
            phase: Phase::Applying { target: target("0.2.0"), from_version: "0.1.0".into(), started_ms: 1 },
            ..Default::default()
        };
        let out = s.on_start(&Version::parse("0.2.0").unwrap());
        assert_eq!(out, StartOutcome::Updated { from: "0.1.0".into(), to: "0.2.0".into() });
        assert_eq!(s.phase, Phase::Idle);
        assert!(s.just_updated.is_some());
    }

    #[test]
    fn after_restart_an_update_that_did_not_take_is_reported() {
        let mut s = UpdateState {
            phase: Phase::Applying { target: target("0.2.0"), from_version: "0.1.0".into(), started_ms: 1 },
            ..Default::default()
        };
        let out = s.on_start(&Version::parse("0.1.0").unwrap());
        assert_eq!(out, StartOutcome::DidNotApply { version: "0.2.0".into() });
        assert!(s.last_error.as_deref().unwrap().contains("no se aplicó"));
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn an_older_index_is_refused() {
        let mut s = UpdateState::default();
        assert!(s.accept_index_time(Channel::Beta, 10));
        assert!(s.accept_index_time(Channel::Beta, 10));
        assert!(!s.accept_index_time(Channel::Beta, 9));
        assert!(s.accept_index_time(Channel::Stable, 1), "per channel");
    }
}
