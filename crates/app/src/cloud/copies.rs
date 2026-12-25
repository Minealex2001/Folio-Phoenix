//! Backups in Folio Cloud (C4): one a day of the open notebook if it changed, «Subir ahora», the list, restoring
//! one and deleting one. How many stay and for how long nobody can delete them is the plan's, and the server sees
//! to it. A backup is the `.foliobackup` of `backups.rs`, made aside, sent and removed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use web_time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::Reject;
use folio_i18n::tr;
use folio_store::backup;
use folio_sync::{AccountError, CloudBackup, Rejected};
use folio_ui::prelude::*;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, FontWeight, SharedString, Task, Window, div};

use super::notebooks_dialog::{fold_away, tile};
use super::sync_dialog::{error_text, is_offline, space_label};
use crate::app::FolioApp;
use crate::backups::{RestoreFlow, RestoreStep, Target, date_time_label, file_stamp};

const DAY_MS: i64 = 86_400_000;
/// After a failure, an automatic one is tried again after this.
const RETRY: Duration = Duration::from_secs(3600);
const RETRY_OFFLINE: Duration = Duration::from_secs(600);

/// Where backups are while they go up or come down.
pub(super) fn scratch_dir(data: &Path) -> PathBuf {
    data.join("cloud").join("copies")
}

/// A folder of its own that goes with this.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(data: &Path) -> std::io::Result<Self> {
        let dir = scratch_dir(data).join(Uuid::new_v4().to_string());
        folio_store::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = folio_store::fs::remove_dir_all(&self.0);
    }
}

/// One being made and sent.
pub(crate) struct Job {
    notebook: Uuid,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    /// Made: it is going up.
    sending: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

#[derive(Default)]
pub(crate) struct Copies {
    pub job: Option<Job>,
    /// The account's, newest first; `None`: not asked yet.
    list: Option<Vec<CloudBackup>>,
    load: Option<Task<()>>,
    /// An automatic one is not tried before this.
    wait: Option<Instant>,
    /// Its row is folding away.
    folding: Option<Uuid>,
    deleting: Option<Uuid>,
    task: Option<Task<()>>,
}

impl Copies {
    /// Another notebook, or it was just switched on: do not wait.
    pub(crate) fn look_again(&mut self) {
        self.wait = None;
    }
}

/// What Ajustes shows of them.
#[derive(Clone, Debug)]
pub struct CloudPane {
    /// The plan has backups; if not, its name.
    pub plan: Result<(), String>,
    /// What is going on and how far.
    pub running: Option<(String, f32)>,
    /// One of another notebook is going up.
    pub busy: bool,
    pub last_ms: Option<i64>,
    pub error: Option<String>,
    pub rows: Vec<CloudBackup>,
    pub folding: Option<Uuid>,
    pub deleting: Option<Uuid>,
}

/// An automatic one may be due, as far as this computer knows: another may have sent one today.
fn may_be_due(last: Option<(i64, i64)>, now_ms: i64, marker: i64) -> bool {
    last.is_none_or(|(ms, m)| m != marker && now_ms - ms >= DAY_MS)
}

fn made_ms(b: &CloudBackup) -> i64 {
    b.about.as_ref().map_or(b.at_ms, |a| a.made_ms)
}

/// Why one was not sent.
fn send_error(e: &anyhow::Error) -> String {
    match e.downcast_ref::<Rejected>() {
        Some(Rejected(Reject::QuotaExceeded { .. })) => tr!("cloud-copy-err-space"),
        _ if folio_sync::http_status(e).is_some_and(|s| s != 409) || is_offline(e) || e.is::<AccountError>() || e.is::<Rejected>() => error_text(e),
        _ if folio_sync::http_status(e).is_some() => tr!("cloud-set-err-other"),
        _ => crate::backups::explain(e),
    }
}

impl FolioApp {
    /// The open notebook's id in the cloud.
    fn synced_notebook(&self, cx: &gpui::App) -> Option<Uuid> {
        self.cloud.read(cx).open_notebook()?.cloud
    }

    pub(crate) fn cloud_copies_pane(&self, cx: &gpui::App) -> Option<CloudPane> {
        let nb = self.synced_notebook(cx)?;
        let plan = self.cloud.read(cx).info.as_ref()?.plan.as_ref()?;
        let c = &self.cloud_ui.copies;
        let mine = c.job.as_ref().filter(|j| j.notebook == nb);
        let rows: Vec<_> = c.list.iter().flatten().filter(|b| b.notebook == nb).cloned().collect();
        Some(CloudPane {
            plan: if plan.backups.is_some() { Ok(()) } else { Err(plan_name(plan)) },
            running: mine.map(|j| {
                let f = (j.done.load(Ordering::Relaxed) as f64 / j.total.load(Ordering::Relaxed).max(1) as f64).min(1.) as f32;
                let pct = (f * 100.).round() as i64;
                (if j.sending.load(Ordering::Relaxed) { tr!("cloud-copy-sending", pct = pct) } else { tr!("cloud-copy-making", pct = pct) }, f)
            }),
            busy: c.job.is_some() && mine.is_none(),
            last_ms: rows.first().map(made_ms),
            error: self.bk.prefs.as_ref().and_then(|(_, p)| p.cloud_error.clone()),
            rows,
            folding: c.folding,
            deleting: c.deleting,
        })
    }

    /// Ask the server for the account's backups.
    pub(crate) fn load_cloud_copies(&mut self, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() {
            return;
        }
        let t = self.cloud.update(cx, |c, cx| c.with_account(|a| async move { a.backups().await }, cx));
        self.cloud_ui.copies.load = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                match r {
                    Ok((_, l)) => this.cloud_ui.copies.list = Some(l),
                    Err(e) => crate::diag::info("cloud: could not list the backups", &[("error", crate::diag::err(&e))]),
                }
                this.push_backup_pane(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Now and then, and as soon as a notebook opens: send today's if it is due.
    pub(crate) fn maybe_cloud_copy(&mut self, t: Target, cx: &mut Context<Self>) {
        let c = &self.cloud_ui.copies;
        if !self.settings.cloud_copies || c.job.is_some() || c.wait.is_some_and(|w| Instant::now() < w) {
            return;
        }
        let has = self.cloud.read(cx).info.as_ref().and_then(|i| i.plan.as_ref()).is_some_and(|p| p.backups.is_some());
        if has && self.synced_notebook(cx).is_some() {
            self.send_cloud_copy(t, true, cx);
        }
    }

    /// Make one of `t`, the open notebook, and send it. An automatic one, only if it changed and there is none of today.
    pub(crate) fn send_cloud_copy(&mut self, t: Target, auto: bool, cx: &mut Context<Self>) {
        let Some(nb) = self.synced_notebook(cx).filter(|_| self.cloud_ui.copies.job.is_none() && !self.sec.busy) else { return };
        if self.meet.busy() {
            if !auto {
                self.toast_info(tr!("data-backup-after-meeting"), cx);
            }
            return;
        }
        let last = crate::backups::BackupPrefs::load(&t.dir).cloud_last;
        let (done, total, sending, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let data = self.cloud.read(cx).data_dir().to_path_buf();
        let (d, n, s, stop) = (done.clone(), total.clone(), sending.clone(), cancel.clone());
        let dir = t.dir.clone();
        let task = cx.spawn(async move |this, cx| {
            let t0 = Instant::now();
            let r = async {
                if auto {
                    let (db, dek) = (t.db.clone(), t.dek.clone());
                    let marker = cx.background_spawn(async move { backup::change_marker(&db, dek.as_ref()) }).await?;
                    if !may_be_due(last, crate::keys::now_ms(), marker) {
                        return anyhow::Ok(None);
                    }
                    let (_, l) = this.update(cx, |this, cx| this.cloud.update(cx, |c, cx| c.with_account(|a| async move { a.backups().await }, cx)))?.await?;
                    let today = l.iter().any(|b| b.notebook == nb && crate::keys::now_ms() - made_ms(b) < DAY_MS);
                    this.update(cx, |this, _| this.cloud_ui.copies.list = Some(l))?;
                    if today {
                        return Ok(None);
                    }
                }
                let (name, locked) = (t.name.clone(), t.dek.is_some());
                let (d1, n1) = (d.clone(), n.clone());
                let (scratch, made) = cx
                    .background_spawn(async move {
                        let scratch = Scratch::new(&data)?;
                        let src = backup::BackupSource { db: &t.db, dek: t.dek.as_ref(), notebook_id: &t.id, notebook_name: &t.name, app_version: env!("CARGO_PKG_VERSION") };
                        let now = crate::keys::now_ms();
                        let told = |_, a, b| {
                            d1.store(a, Ordering::Relaxed);
                            n1.store(b, Ordering::Relaxed);
                        };
                        let made = backup::create_backup(&src, &scratch.0, now, &file_stamp(now, 0), &told, &stop)?;
                        anyhow::Ok((scratch, made))
                    })
                    .await?;
                d.store(0, Ordering::Relaxed);
                n.store(made.size, Ordering::Relaxed);
                s.store(true, Ordering::Relaxed);
                let progress: folio_sync::space::Progress = Arc::new(move |a, b| {
                    d.store(a, Ordering::Relaxed);
                    n.store(b, Ordering::Relaxed);
                });
                let device = super::account_dialog::parts::device_label();
                let path = made.path.clone();
                this.update(cx, |this, cx| {
                    this.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.send_backup(nb, &path, &name, locked, &device, progress).await }, cx))
                })?
                .await?;
                drop(scratch);
                Ok(Some(made))
            }
            .await;
            this.update(cx, |this, cx| {
                let c = &mut this.cloud_ui.copies;
                c.job = None;
                match r {
                    Ok(None) => c.wait = Some(Instant::now() + RETRY),
                    Ok(Some(made)) => {
                        crate::diag::info("cloud: backup sent", &[("kind", if auto { "auto" } else { "manual" }.into()), ("bytes", made.size.into()), ("ms", crate::diag::since(t0))]);
                        c.wait = None;
                        this.record_backup(
                            &dir,
                            |p| {
                                p.cloud_last = Some((made.manifest.created_ms, made.manifest.change_marker));
                                p.cloud_error = None;
                            },
                            cx,
                        );
                        this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                    }
                    Err(e) => {
                        let offline = is_offline(&e);
                        c.wait = Some(Instant::now() + if offline { RETRY_OFFLINE } else { RETRY });
                        crate::diag::warn("cloud: a backup was not sent", &[("kind", if auto { "auto" } else { "manual" }.into()), ("error", crate::diag::err(&e)), ("ms", crate::diag::since(t0))]);
                        // Without a connection the next one goes: nothing to say unless it was asked for.
                        if !(auto && offline) {
                            let text = send_error(&e);
                            this.record_backup(&dir, |p| p.cloud_error = Some(text), cx);
                        }
                    }
                }
                this.load_cloud_copies(cx);
                this.push_backup_pane(cx);
                cx.notify();
            })
            .ok();
        });
        self.cloud_ui.copies.job = Some(Job { notebook: nb, done, total, sending, cancel, _task: task });
        self.push_backup_pane(cx);
        cx.notify();
    }

    pub(crate) fn cancel_cloud_copy(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.cloud_ui.copies;
        if let Some(j) = c.job.take() {
            // Dropping its task stops what goes up; what is being made looks at this.
            j.cancel.store(true, Ordering::Relaxed);
            c.wait = Some(Instant::now() + RETRY);
            crate::diag::info("cloud: backup cancelled by the user", &[]);
        }
        self.push_backup_pane(cx);
        cx.notify();
    }

    pub(crate) fn delete_cloud_copy(&mut self, b: CloudBackup, cx: &mut Context<Self>) {
        if self.cloud_ui.copies.deleting.is_some() {
            return;
        }
        self.cloud_ui.copies.deleting = Some(b.id);
        let t = self.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.delete_backup(b.id).await }, cx));
        self.cloud_ui.copies.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let gone = this.update(cx, |this, cx| {
                this.cloud_ui.copies.deleting = None;
                let ok = match r {
                    Ok(()) => true,
                    Err(e) if folio_sync::http_status(&e) == Some(404) => true,
                    Err(e) => {
                        crate::diag::warn("cloud: could not delete a backup", &[("error", crate::diag::err(&e))]);
                        let text = if folio_sync::http_status(&e) == Some(409) { tr!("cloud-copy-err-locked") } else { error_text(&e) };
                        this.toast_error(text, cx);
                        false
                    }
                };
                if ok {
                    this.cloud_ui.copies.folding = Some(b.id);
                }
                this.push_backup_pane(cx);
                cx.notify();
                ok.then(|| tokens(cx).motion_slow)
            });
            let Ok(Some(hold)) = gone else {
                this.update(cx, |this, cx| this.load_cloud_copies(cx)).ok();
                return;
            };
            cx.background_executor().timer(hold).await;
            this.update(cx, |this, cx| {
                let c = &mut this.cloud_ui.copies;
                c.folding = None;
                if let Some(l) = &mut c.list {
                    l.retain(|x| x.id != b.id);
                }
                this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                this.load_cloud_copies(cx);
                this.push_backup_pane(cx);
                cx.notify();
            })
            .ok();
        }));
        self.push_backup_pane(cx);
        cx.notify();
    }

    /// The account's backups of a notebook, and which row is on its way out.
    pub(super) fn cloud_copies_of(&self, notebook: Uuid) -> (Vec<CloudBackup>, Option<Uuid>, Option<Uuid>) {
        let c = &self.cloud_ui.copies;
        (c.list.iter().flatten().filter(|b| b.notebook == notebook).cloned().collect(), c.folding, c.deleting)
    }

    pub(crate) fn ask_cloud_restore(&mut self, b: CloudBackup, cx: &mut Context<Self>) {
        if self.restore_running() {
            self.toast_info(tr!("data-backup-already-restoring"), cx);
            return;
        }
        self.only_flow(crate::ask::Flow::Restore, cx);
        self.bk.restore = Some(RestoreFlow { path: PathBuf::new(), step: RestoreStep::CloudConfirm(b), prog: Default::default(), cancel: Default::default(), task: None, brought: None });
        let hold = tokens(cx).motion_base;
        self.bk.restore_presence.set(true, hold, cx);
        cx.notify();
    }

    /// Bring it; checking it and restoring it follow by themselves.
    pub(crate) fn fetch_cloud_restore(&mut self, cx: &mut Context<Self>) {
        let data = self.cloud.read(cx).data_dir().to_path_buf();
        let Some(flow) = self.bk.restore.as_mut() else { return };
        let RestoreStep::CloudConfirm(b) = &flow.step else { return };
        let b = b.clone();
        let scratch = match Scratch::new(&data) {
            Ok(s) => s,
            Err(e) => {
                flow.step = RestoreStep::Failed(e.to_string());
                cx.notify();
                return;
            }
        };
        flow.step = RestoreStep::Fetching;
        flow.prog = Default::default();
        // Its name is shown while it is checked.
        let when = file_stamp(made_ms(&b), crate::clock::Clock::now().offset_ms);
        let path = scratch.0.join(format!("Folio Cloud {when}.foliobackup"));
        let (prog, dest) = (flow.prog.clone(), path.clone());
        let progress: folio_sync::space::Progress = Arc::new(move |a, n| prog.set(backup::Phase::Copying, a, n));
        let t = self.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.fetch_backup(&b, &dest, progress).await }, cx));
        let task = cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| match r {
                Ok(()) => this.check_restore(path, Some(scratch), cx),
                Err(e) => {
                    crate::diag::warn("cloud: could not bring a backup", &[("error", crate::diag::err(&e))]);
                    let Some(flow) = this.bk.restore.as_mut() else { return };
                    flow.step = RestoreStep::Failed(error_text(&e));
                    cx.notify();
                }
            })
            .ok();
        });
        if let Some(flow) = self.bk.restore.as_mut() {
            flow.task = Some(task);
        }
        cx.notify();
    }
}

pub(super) fn plan_name(p: &folio_cloud_proto::api::PlanInfo) -> String {
    match folio_i18n::lang() {
        folio_i18n::Lang::Es => p.name_es.clone(),
        folio_i18n::Lang::En => p.name_en.clone(),
    }
}

pub(crate) type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A backup in the cloud: when, how much, until when nobody can delete it, and what can be done with it.
pub(crate) fn copy_row(key: &str, b: &CloudBackup, folding: Option<Uuid>, deleting: Option<Uuid>, t: &Tokens, restore: Click, delete: Click) -> AnyElement {
    let offset = crate::clock::Clock::now().offset_ms;
    let id = |k: &str| SharedString::from(format!("{key}-{k}-{}", b.id));
    let locked = b.locked_until_ms > crate::keys::now_ms();
    let mut facts = vec![space_label(b.bytes)];
    if locked {
        facts.push(tr!("cloud-copy-locked", date = super::account_dialog::day(b.locked_until_ms).as_str()));
    } else if b.next_out {
        facts.push(tr!("cloud-copy-next-out"));
    }
    let row = div()
        .flex()
        .items_center()
        .gap(t.space_3)
        .px(t.space_4)
        .py(t.space_3)
        .child(tile(IconName::Cloud, t))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(t.space_0_5)
                .child(div().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(date_time_label(made_ms(b), offset)))
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(facts.join(" · "))),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_1)
                .child(Button::new(id("restore"), tr!("data-backup-restore")).sm().outline().disabled(b.about.is_none()).on_click(restore))
                .children((!locked).then(|| Button::new(id("delete"), tr!("common-delete")).sm().ghost().busy(deleting == Some(b.id)).disabled(deleting.is_some()).on_click(delete))),
        );
    fold_away(row, folding == Some(b.id), id("fold"), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_a_day_if_it_changed() {
        assert!(may_be_due(None, 0, 7));
        assert!(!may_be_due(Some((0, 7)), DAY_MS * 9, 7), "nothing changed");
        assert!(!may_be_due(Some((0, 7)), DAY_MS - 1, 8), "one went today");
        assert!(may_be_due(Some((0, 7)), DAY_MS, 8));
    }
}
