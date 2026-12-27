//! Backups on a server or a NAS (WebDAV, or a folder such as a network share): where they go, one every so often if
//! the notebook changed, «Enviar ahora», and restoring one. What travels is only what is not there yet
//! (`folio_store::backup_far`). One place for this computer, which each notebook can leave out; as often, and as many,
//! as the other backups. The password is in the system's keyring, never in a file.

pub(crate) mod ui;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use folio_i18n::tr;
use folio_store::backup;
use folio_store::backup_far::{self, FarBackup, Place};
use folio_store::backup_prefs::far_due as due;
pub(crate) use folio_sync::far::{Config, away, explain};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Task};
use web_time::{Duration, Instant};

use crate::app::FolioApp;
use crate::backups::{BackupPrefs, Prog, RestoreFlow, RestoreStep, Target};
use crate::cloud::copies::Scratch;

/// After a failure, an automatic one is tried again after this.
const RETRY: Duration = Duration::from_secs(1800);
const SECRET: &str = "backups/server";
const FILE: &str = "backup-server.json";

/// Blocking, with the password that is kept.
fn open(c: &Config) -> Result<Box<dyn Place>> {
    let kept = match c {
        Config::Dav { .. } => crate::quill::keys::read_named(SECRET).map(|k| k.0),
        Config::Folder { .. } => None,
    };
    c.open(kept.as_ref().map(|k| k.as_str()))
}

/// Days without reaching it before saying so.
const QUIET_MS: i64 = 3 * 86_400_000;

struct Job {
    /// It is due, or was asked for: before that there is nothing to show.
    on: Arc<AtomicBool>,
    notebook: String,
    prog: Arc<Prog>,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

pub struct Far {
    dir: Option<PathBuf>,
    config: Option<Config>,
    job: Option<Job>,
    list: Option<Vec<FarBackup>>,
    load: Option<Task<()>>,
    /// Why the list could not be read.
    list_error: Option<String>,
    wait: Option<Instant>,
}

/// What Ajustes shows of them.
#[derive(Clone, Debug)]
pub struct FarPane {
    pub config: Config,
    /// How far the one going is, for this notebook.
    pub running: Option<f32>,
    pub busy: bool,
    pub error: Option<String>,
    /// `None`: still asking.
    pub rows: Option<Vec<FarBackup>>,
}

impl Far {
    pub fn load(dir: Option<&Path>) -> Self {
        let config = dir.and_then(|d| folio_store::fs::read(d.join(FILE)).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        Self { dir: dir.map(Path::to_path_buf), config, job: None, list: None, load: None, list_error: None, wait: None }
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(p) = self.dir.as_ref().map(|d| d.join(FILE)) else { return Ok(()) };
        match &self.config {
            Some(c) => {
                let tmp = p.with_extension("tmp");
                folio_store::fs::write(&tmp, serde_json::to_vec_pretty(c)?)?;
                folio_store::fs::rename(&tmp, &p)
            }
            None if folio_store::fs::is_file(&p) => folio_store::fs::remove_file(&p),
            None => Ok(()),
        }
    }

    pub fn is_set(&self) -> bool {
        self.config.is_some()
    }

    pub fn running(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.on.load(Ordering::Relaxed))
    }

    pub fn look_again(&mut self) {
        self.wait = None;
    }

    pub fn cancel(&self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl FolioApp {
    pub(crate) fn far_pane(&self) -> Option<FarPane> {
        let config = self.far.config.clone()?;
        let mine = self.far.job.as_ref().filter(|j| Some(&j.notebook) == self.notebook_id.as_ref() && j.on.load(Ordering::Relaxed));
        Some(FarPane {
            config,
            running: mine.map(|j| j.prog.fraction()),
            busy: self.far.running() && mine.is_none(),
            error: self.bk.prefs.as_ref().and_then(|(_, p)| p.far_error.clone()).or_else(|| self.far.list_error.clone()),
            rows: self.far.list.clone(),
        })
    }

    /// Use another place from now on, or none. What is in the one before stays there.
    pub(crate) fn set_far(&mut self, c: Option<Config>, cx: &mut Context<Self>) {
        self.far.cancel();
        if !matches!(c, Some(Config::Dav { .. })) {
            cx.background_spawn(async { crate::quill::keys::erase_named(SECRET) }).detach();
        }
        crate::diag::info("backups: the server for them changed", &[("kind", match &c { Some(Config::Dav { .. }) => "webdav", Some(Config::Folder { .. }) => "folder", None => "none" }.into())]);
        let moved = c != self.far.config;
        self.far.config = c;
        self.far.list = None;
        self.far.list_error = None;
        self.far.wait = None;
        if let Err(e) = self.far.save() {
            crate::diag::warn("backups: could not save where the server is", &[("error", crate::diag::err(&e))]);
        }
        self.edit_backup_prefs(
            |p| {
                p.far_error = None;
                if moved {
                    p.far_last = None;
                }
            },
            cx,
        );
        self.load_far_copies(cx);
        self.backup_check_now();
        self.push_backup_pane(cx);
        cx.notify();
    }

    /// Ask it for the backups it has.
    pub(crate) fn load_far_copies(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.far.config.clone() else { return };
        let nb = self.notebook_id.clone();
        self.far.load = Some(cx.spawn(async move |this, cx| {
            let asked = c.clone();
            let r = cx.background_spawn(async move { backup_far::list(&*open(&c)?, nb.as_deref()) }).await;
            this.update(cx, |this, cx| {
                if this.far.config.as_ref() != Some(&asked) {
                    return;
                }
                match r {
                    Ok(l) => {
                        this.far.list = Some(l);
                        this.far.list_error = None;
                    }
                    Err(e) => {
                        crate::diag::info("backups: could not list those on the server", &[("error", crate::diag::err(&e))]);
                        this.far.list.get_or_insert_default();
                        this.far.list_error = Some(explain(&e));
                    }
                }
                this.push_backup_pane(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Now and then, and as soon as a notebook opens.
    pub(crate) fn maybe_far_copy(&mut self, t: Target, cx: &mut Context<Self>) {
        if self.far.config.is_none() || self.far.job.is_some() || self.far.wait.is_some_and(|w| Instant::now() < w) || !BackupPrefs::load(&t.dir).far {
            return;
        }
        self.send_far_copy(t, true, cx);
    }

    /// Send one of `t`. An automatic one, only if it is due.
    pub(crate) fn send_far_copy(&mut self, t: Target, auto: bool, cx: &mut Context<Self>) {
        let Some(c) = self.far.config.clone().filter(|_| self.far.job.is_none() && !self.sec.busy) else { return };
        if self.meet.busy() {
            if !auto {
                self.toast_info(tr!("data-backup-after-meeting"), cx);
            }
            return;
        }
        let prefs = BackupPrefs::load(&t.dir);
        let (prog, cancel) = (Arc::new(Prog::default()), Arc::new(AtomicBool::new(false)));
        let on = Arc::new(AtomicBool::new(!auto));
        let (p2, c2, o2, id, dir) = (prog.clone(), cancel.clone(), on.clone(), t.id.clone(), t.dir.clone());
        let data = self.cloud.read(cx).data_dir().to_path_buf();
        let device = crate::meetings_glue::this_device();
        let task = cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let now = crate::keys::now_ms();
                    if auto && !due(&prefs, now, backup::change_marker(&t.db, t.dek.as_ref())?) {
                        return anyhow::Ok(None);
                    }
                    o2.store(true, Ordering::Relaxed);
                    let place = open(&c)?;
                    let scratch = Scratch::new(&data)?;
                    let src = backup::BackupSource { db: &t.db, dek: t.dek.as_ref(), notebook_id: &t.id, notebook_name: &t.name, app_version: env!("CARGO_PKG_VERSION") };
                    backup_far::send(&src, &device, &*place, &scratch.0, now, prefs.keep as usize, &|ph, a, b| p2.set(ph, a, b), &c2).map(Some)
                })
                .await;
            this.update(cx, |this, cx| {
                this.far.job = None;
                match r {
                    Ok(None) => {}
                    Ok(Some(s)) => {
                        this.record_backup(
                            &dir,
                            |p| {
                                p.far_last = Some((s.manifest.created_ms, s.manifest.change_marker));
                                p.far_error = None;
                            },
                            cx,
                        );
                        this.load_far_copies(cx);
                    }
                    Err(e) if matches!(e.downcast_ref(), Some(backup::BackupError::Cancelled)) => this.far.wait = Some(Instant::now() + RETRY),
                    Err(e) => {
                        this.far.wait = Some(Instant::now() + RETRY);
                        let last = BackupPrefs::load(&dir).far_last;
                        let quiet = auto && away(&e) && last.is_some_and(|(ms, _)| crate::keys::now_ms() - ms < QUIET_MS);
                        if !quiet {
                            let text = explain(&e);
                            this.record_backup(&dir, |p| p.far_error = Some(text), cx);
                        }
                    }
                }
                this.push_backup_pane(cx);
                cx.notify();
            })
            .ok();
        });
        self.far.job = Some(Job { on, notebook: id, prog, cancel, _task: task });
        self.push_backup_pane(cx);
        cx.notify();
    }

    pub(crate) fn ask_far_restore(&mut self, b: FarBackup, cx: &mut Context<Self>) {
        if self.restore_running() {
            self.toast_info(tr!("data-backup-already-restoring"), cx);
            return;
        }
        self.only_flow(crate::ask::Flow::Restore, cx);
        self.bk.restore = Some(RestoreFlow { path: PathBuf::new(), step: RestoreStep::FarConfirm(b), prog: Default::default(), cancel: Default::default(), task: None, brought: None });
        let hold = tokens(cx).motion_base;
        self.bk.restore_presence.set(true, hold, cx);
        cx.notify();
    }

    /// Bring it; checking it and restoring it follow by themselves.
    pub(crate) fn fetch_far_restore(&mut self, cx: &mut Context<Self>) {
        let data = self.cloud.read(cx).data_dir().to_path_buf();
        let (Some(c), Some(flow)) = (self.far.config.clone(), self.bk.restore.as_mut()) else { return };
        let RestoreStep::FarConfirm(b) = &flow.step else { return };
        let b = b.clone();
        let (prog, cancel) = (Arc::new(Prog::default()), Arc::new(AtomicBool::new(false)));
        (flow.step, flow.prog, flow.cancel) = (RestoreStep::Fetching, prog.clone(), cancel.clone());
        // Its name is shown while it is checked.
        let when = crate::backups::file_stamp(b.manifest.created_ms, crate::clock::Clock::now().offset_ms);
        flow.task = Some(cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let scratch = Scratch::new(&data)?;
                    let path = scratch.0.join(format!("Folio {when}.foliobackup"));
                    backup_far::bring(&*open(&c)?, &b, &path, &|ph, a, n| prog.set(ph, a, n), &cancel)?;
                    anyhow::Ok((path, scratch))
                })
                .await;
            this.update(cx, |this, cx| match r {
                Ok((path, scratch)) => this.check_restore(path, Some(scratch), cx),
                Err(e) => {
                    crate::diag::warn("backups: could not bring one from the server", &[("error", crate::diag::err(&e))]);
                    let Some(flow) = this.bk.restore.as_mut() else { return };
                    flow.step = RestoreStep::Failed(explain(&e));
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_names_the_place_and_never_the_password() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Far::load(Some(d.path()));
        assert!(!f.is_set());
        for c in [Config::Dav { address: "https://nas.local/dav/".into(), user: "ana".into() }, Config::Folder { path: "/mnt/nas".into() }] {
            f.config = Some(c.clone());
            f.save().unwrap();
            assert_eq!(Far::load(Some(d.path())).config, Some(c));
        }
        let text = std::fs::read_to_string(d.path().join(FILE)).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap(), serde_json::json!({"kind": "folder", "path": "/mnt/nas"}));
        f.config = None;
        f.save().unwrap();
        assert!(!Far::load(Some(d.path())).is_set());
    }

    #[test]
    fn as_often_as_the_others() {
        let mut p = BackupPrefs { every_minutes: 60, ..Default::default() };
        assert!(due(&p, 0, 1));
        p.far_last = Some((0, 1));
        assert!(!due(&p, 100 * 3_600_000, 1), "nothing changed");
        assert!(!due(&p, 3_599_999, 2) && due(&p, 3_600_000, 2));
    }
}
