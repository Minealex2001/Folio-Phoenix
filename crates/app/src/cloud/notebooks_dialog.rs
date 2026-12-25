//! The account's notebooks: to bring them to this computer, open them or delete them from the cloud. Their list is in
//! the «Libretas» tab (`notebooks_page.rs`), and here only what has to be answered first (a password, a deletion).
//! During the first use there are no tabs: the list is a dialog, «En Folio Cloud». Closing either does not stop a
//! download: this is kept until the last one ends.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_i18n::tr;
use folio_sync::{AccountError, CloudNotebook};
use folio_ui::forms::{SettingsGroup, StrengthMeter};
use folio_ui::motion::{Presence, fade_in};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Chip, ProgressBar};
use folio_ui::surfaces::EmptyState;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnimationExt as _, AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px};
use zeroize::Zeroizing;

use super::notebooks::NotebookUnlock;
use super::sync_dialog::{Ask, AskEnd, SyncDialog, SyncDialogEnd, SyncKind, error_line, error_text, label, modal};
use super::ui::AccountFlow;
use super::{Cloud, CloudEvent, Session};
use crate::app::FolioApp;
use crate::field::{FieldEvent, TextField};
use crate::notebooks::NotebookInfo;
use crate::strength::{requirements, strength};

/// What the window keeps of these dialogs, and of the status popover.
#[derive(Default)]
pub struct NotebooksUi {
    list: Option<(Entity<CloudNotebooks>, Subscription)>,
    sync: Option<(Entity<SyncDialog>, Subscription)>,
    ask: Option<(Entity<Ask>, Subscription)>,
    pub(super) status: super::status_ui::StatusUi,
}

/// Something read from the server.
pub(super) enum Load<T> {
    Waiting,
    Ready(T),
    /// The sentence for the person.
    Failed(String),
}

impl<T> Load<T> {
    pub(super) fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(t) => Some(t),
            _ => None,
        }
    }
}

impl FolioApp {
    /// The account's notebooks. Signed out it asks to sign in instead.
    pub(crate) fn open_cloud_notebooks(&mut self, cx: &mut Context<Self>) {
        if self.is_locked() && self.sec.onboarding.is_none() {
            return;
        }
        if self.cloud.read(cx).account().is_none() {
            self.open_cloud_account(AccountFlow::SignIn, cx);
            return;
        }
        if self.sec.onboarding.is_none() && self.db.is_some() {
            self.show_notebooks(cx);
            return;
        }
        let v = self.cloud_list(cx);
        v.update(cx, |v, cx| v.reopen(cx));
    }

    fn cloud_list(&mut self, cx: &mut Context<Self>) -> Entity<CloudNotebooks> {
        if let Some((v, _)) = &self.cloud_ui.notebooks.list {
            return v.clone();
        }
        let (app, cloud) = (cx.weak_entity(), self.cloud.clone());
        let first_use = self.sec.onboarding.is_some() && self.db.is_none();
        let v = cx.new(|cx| CloudNotebooks::new(app, cloud, first_use, cx));
        let sub = cx.subscribe(&v, |this, _, _: &ListClosed, cx| {
            this.cloud_ui.notebooks.list = None;
            cx.notify();
        });
        self.cloud_ui.notebooks.list = Some((v.clone(), sub));
        cx.notify();
        v
    }

    /// The list for the «Libretas» tab, read again.
    pub(super) fn cloud_list_for_tab(&mut self, cx: &mut Context<Self>) -> Entity<CloudNotebooks> {
        let v = self.cloud_list(cx);
        v.update(cx, |v, cx| {
            v.tab = true;
            v.load(cx);
        });
        v
    }

    /// The tab closed.
    pub(super) fn cloud_list_leave_tab(&mut self, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.cloud_ui.notebooks.list {
            v.update(cx, |v, cx| {
                v.tab = false;
                v.close(cx);
                v.end_if_idle(cx);
            });
        }
    }

    pub(super) fn cloud_listed(&self, id: Uuid, cx: &Context<Self>) -> Option<CloudNotebook> {
        self.cloud_ui.notebooks.list.as_ref()?.0.read(cx).list.ready()?.iter().find(|n| n.id == id).cloned()
    }

    pub(super) fn cloud_list_delete(&mut self, nb: CloudNotebook, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.cloud_ui.notebooks.list {
            v.update(cx, |v, cx| v.go(Step::Delete(nb), cx));
        }
    }

    /// «Sincronizar esta libreta» switched on or off (asks for the password of an encrypted one).
    pub(crate) fn cloud_sync_toggle(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() {
            self.open_cloud_account(AccountFlow::SignIn, cx);
            return;
        }
        if self.db.is_none() || self.in_memory || self.is_locked() || self.sec.busy {
            return;
        }
        // The notebook closes for a moment: a recording writes in it when it ends.
        if self.meet.busy() {
            self.toast_info(tr!("cloud-set-wait-meeting"), cx);
            return;
        }
        if on {
            let encrypted = self.current_is_encrypted();
            self.open_sync_dialog(SyncKind::Publish { encrypted }, cx);
        } else {
            let app = cx.weak_entity();
            let what = if super::status_ui::open_is_gone(self.cloud.read(cx)) { tr!("cloud-set-unlink-gone") } else { tr!("cloud-set-unlink-sub") };
            self.cloud_ask(
                |cx| {
                    Ask::new(IconName::CloudOff, tr!("cloud-set-unlink-title"), what, tr!("cloud-set-unlink-go"), cx).run(move |cx| {
                        app.update(cx, |this, cx| this.cloud_unlink_open(cx)).unwrap_or_else(|e| Task::ready(Err(e)))
                    })
                },
                cx,
            );
        }
    }

    /// The open notebook has its own password in the cloud and this computer does not have its key.
    pub(crate) fn cloud_unlock_open(&mut self, cx: &mut Context<Self>) {
        self.open_sync_dialog(SyncKind::Unlock, cx);
    }

    fn open_sync_dialog(&mut self, kind: SyncKind, cx: &mut Context<Self>) {
        if self.cloud_ui.notebooks.sync.is_some() {
            return;
        }
        let (app, cloud, name) = (cx.weak_entity(), self.cloud.clone(), self.notebook_name.to_string());
        let v = cx.new(|cx| SyncDialog::new(kind, app, cloud, name, cx));
        let sub = cx.subscribe(&v, |this, _, _: &SyncDialogEnd, cx| {
            this.cloud_ui.notebooks.sync = None;
            cx.notify();
        });
        self.cloud_ui.notebooks.sync = Some((v, sub));
        cx.notify();
    }

    /// Show a confirmation (one at a time).
    pub(super) fn cloud_ask(&mut self, make: impl FnOnce(&mut Context<Ask>) -> Ask, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        let v = cx.new(|cx| make(cx).owner(app));
        let sub = cx.subscribe(&v, |this, _, _: &AskEnd, cx| {
            this.cloud_ui.notebooks.ask = None;
            cx.notify();
        });
        self.cloud_ui.notebooks.ask = Some((v, sub));
        cx.notify();
    }

    /// The notebook locks: nothing of it stays on screen (a download goes on).
    pub(crate) fn cloud_dialogs_leave(&mut self, cx: &mut Context<Self>) {
        self.cloud_ui.notebooks.ask = None;
        self.cloud_ui.notebooks.status.drop_now();
        self.cloud_share_leave(cx);
        self.publish_leave(cx);
        if let Some((v, _)) = &self.cloud_ui.notebooks.list {
            v.update(cx, |v, cx| v.close(cx));
        }
    }

    pub(crate) fn cloud_notebooks_overlay(&mut self, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = &self.cloud_ui.notebooks;
        let mut out = Vec::new();
        out.extend(ui.status.element());
        out.extend(ui.list.as_ref().map(|(v, _)| v.clone().into_any_element()));
        out.extend(ui.ask.as_ref().map(|(v, _)| v.clone().into_any_element()));
        out.extend(ui.sync.as_ref().map(|(v, _)| v.clone().into_any_element()));
        out
    }
}

/// The dialog left and nothing is downloading.
struct ListClosed;

/// A notebook on its way here.
struct Down {
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    _task: Task<()>,
}

#[derive(Clone)]
enum Step {
    List,
    /// The password of a notebook that has its own (or its recovery key and a new password).
    Password { nb: CloudNotebook, by_key: bool },
    Delete(CloudNotebook),
}

pub(super) struct CloudNotebooks {
    app: WeakEntity<FolioApp>,
    /// Open over the first use: there is no notebook, and no Ajustes, yet.
    first_use: bool,
    /// The «Libretas» tab shows the list: here, only the steps that ask something.
    tab: bool,
    cloud: Entity<Cloud>,
    presence: Presence,
    focus: FocusHandle,
    focus_request: bool,
    step: Step,
    /// What the dialog draws: the last step, while it leaves.
    shown: Step,
    step_epoch: usize,
    pub(super) list: Load<Vec<CloudNotebook>>,
    /// The copies on this computer: cloud id and notebook.
    pub(super) here: BTreeMap<Uuid, NotebookInfo>,
    /// The teams its notebooks are of, and their names.
    pub(super) teams: Vec<(Uuid, String)>,
    downs: BTreeMap<Uuid, Down>,
    /// A row folding away after its notebook was deleted.
    pub(super) folding: Option<Uuid>,
    f_pw: Entity<TextField>,
    f_key: Entity<TextField>,
    f_new: Entity<TextField>,
    f_rep: Entity<TextField>,
    busy: bool,
    error: Option<SharedString>,
    load_task: Option<Task<()>>,
    task: Option<Task<()>>,
    tick: Option<Task<()>>,
    close_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ListClosed> for CloudNotebooks {}

impl CloudNotebooks {
    fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, first_use: bool, cx: &mut Context<Self>) -> Self {
        let f_pw = cx.new(|cx| TextField::secret("cn-pw", "", cx));
        let f_key = cx.new(|cx| TextField::plain("cn-key", "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", cx).key_style());
        let f_new = cx.new(|cx| TextField::secret("cn-new", &tr!("data-security-dlg-min-chars"), cx));
        let f_rep = cx.new(|cx| TextField::secret("cn-rep", "", cx));
        let mut subs = Vec::new();
        for f in [&f_pw, &f_key, &f_new, &f_rep] {
            subs.push(cx.subscribe(f, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.submit(cx),
                FieldEvent::Escape => this.back(cx),
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
            }));
        }
        subs.push(cx.subscribe(&cloud, |this, cloud, ev: &CloudEvent, cx| {
            // Signed out or ended with the dialog open: there is nothing to list.
            if matches!(ev, CloudEvent::Account) && !matches!(cloud.read(cx).session(), Session::In(_)) {
                this.downs.clear();
                this.close(cx);
                if this.tab {
                    this.load(cx);
                }
            } else if this.tab && matches!(ev, CloudEvent::Account) {
                this.load(cx);
            }
        }));
        Self {
            app,
            first_use,
            tab: false,
            cloud,
            presence: Presence::new(false),
            focus: cx.focus_handle(),
            focus_request: true,
            step: Step::List,
            shown: Step::List,
            step_epoch: 0,
            list: Load::Waiting,
            here: BTreeMap::new(),
            teams: Vec::new(),
            downs: BTreeMap::new(),
            folding: None,
            f_pw,
            f_key,
            f_new,
            f_rep,
            busy: false,
            error: None,
            load_task: None,
            task: None,
            tick: None,
            close_task: None,
            _subs: subs,
        }
    }

    fn reopen(&mut self, cx: &mut Context<Self>) {
        self.close_task = None;
        self.focus_request = true;
        self.step = Step::List;
        self.shown = Step::List;
        let hold = tokens(cx).motion_base;
        self.presence.set(true, hold, cx);
        self.load(cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.wipe(cx);
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.close_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |this, cx| this.end_if_idle(cx)).ok();
        }));
        cx.notify();
    }

    fn end_if_idle(&mut self, cx: &mut Context<Self>) {
        if !self.tab && !self.presence.is_open() && self.downs.is_empty() {
            cx.emit(ListClosed);
        }
    }

    fn wipe(&mut self, cx: &mut Context<Self>) {
        for f in [&self.f_pw, &self.f_key, &self.f_new, &self.f_rep] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        self.error = None;
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        self.wipe(cx);
        // Over the tab there is a dialog only while there is something to answer.
        let list = matches!(step, Step::List);
        if self.tab {
            let hold = tokens(cx).motion_base;
            self.presence.set(!list, hold, cx);
        }
        if !(self.tab && list) {
            self.shown = step.clone();
            self.step_epoch += 1;
            self.focus_request = true;
        }
        self.step = step;
        cx.notify();
    }

    /// Escape, «Cancelar»: from a step to the list, from the list out.
    fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match self.step {
            Step::List => self.close(cx),
            _ => self.go(Step::List, cx),
        }
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        if self.list.ready().is_none() {
            self.list = Load::Waiting;
        }
        let (list, here) = self.cloud.update(cx, |c, cx| {
            let list = c.account().is_some().then(|| {
                c.with_account(
                    |a| async move {
                        let list = a.notebooks().await?;
                        // Their names: only if there is one of a team.
                        let teams = if list.iter().any(|n| n.team.is_some()) { a.teams().await?.into_iter().map(|t| (t.id, t.name)).collect() } else { Vec::new() };
                        Ok((list, teams))
                    },
                    cx,
                )
            });
            (list.unwrap_or_else(|| Task::ready(Ok((Vec::new(), Vec::new())))), c.local_copies(cx))
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let (list, here) = (list.await, here.await);
            this.update(cx, |this, cx| {
                this.here = here.into_iter().collect();
                this.list = match list {
                    Ok((l, teams)) => {
                        this.teams = teams;
                        Load::Ready(l)
                    }
                    Err(e) => {
                        crate::diag::info("cloud: could not list the account's notebooks", &[("error", crate::diag::err(&e))]);
                        Load::Failed(error_text(&e))
                    }
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn add(&mut self, nb: CloudNotebook, cx: &mut Context<Self>) {
        if self.downs.contains_key(&nb.id) {
            return;
        }
        // In the notebook trash it comes back as it was: nothing to ask.
        let trashed = super::notebooks::in_trash(self.cloud.read(cx).data_dir(), nb.id).is_some();
        if nb.own_password && !trashed {
            self.go(Step::Password { nb, by_key: false }, cx);
        } else {
            self.start(nb, None, cx);
        }
    }

    fn form_ok(&self, cx: &Context<Self>) -> bool {
        match &self.step {
            Step::Password { by_key: false, .. } => !self.f_pw.read(cx).is_empty(),
            Step::Password { by_key: true, .. } => {
                RecoveryKey::parse(self.f_key.read(cx).value()).is_ok() && requirements(self.f_new.read(cx).value(), self.f_rep.read(cx).value()).ok()
            }
            _ => false,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Step::Password { nb, by_key } = self.step.clone() else { return };
        if self.busy || !self.form_ok(cx) {
            return;
        }
        let read = |f: &Entity<TextField>, cx: &Context<Self>| Zeroizing::new(f.read(cx).value().to_string());
        let unlock = if by_key {
            let Ok(key) = RecoveryKey::parse(self.f_key.read(cx).value()) else { return };
            NotebookUnlock::Recovery { key, password: read(&self.f_new, cx) }
        } else {
            NotebookUnlock::Password(read(&self.f_pw, cx))
        };
        self.start(nb, Some(unlock), cx);
    }

    /// Download it. One with a password stays on its step until the password proves right (the download starts).
    fn start(&mut self, nb: CloudNotebook, unlock: Option<NotebookUnlock>, cx: &mut Context<Self>) {
        let id = nb.id;
        let asked = unlock.is_some();
        self.busy = asked;
        self.error = None;
        let (done, total, began) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(nb.bytes)), Arc::new(AtomicBool::new(false)));
        let report: Arc<dyn Fn(u64, u64) + Send + Sync> = {
            let (done, total, began) = (done.clone(), total.clone(), began.clone());
            Arc::new(move |d, t| {
                done.store(d, Ordering::Relaxed);
                total.store(t, Ordering::Relaxed);
                began.store(true, Ordering::Relaxed);
            })
        };
        let Ok(join) = self.app.update(cx, |a, cx| a.cloud_join(nb.clone(), unlock, report, cx)) else { return };
        let task = cx.spawn(async move |this, cx| {
            let r = join.await;
            this.update(cx, |this, cx| this.ended(nb, r, cx)).ok();
        });
        self.downs.insert(id, Down { done, total, _task: task });
        self.tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let more = this.update(cx, |this, cx| {
                    if this.busy && began.load(Ordering::Relaxed) {
                        this.busy = false;
                        this.go(Step::List, cx);
                    }
                    cx.notify();
                    !this.downs.is_empty()
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn ended(&mut self, nb: CloudNotebook, r: anyhow::Result<NotebookInfo>, cx: &mut Context<Self>) {
        self.downs.remove(&nb.id);
        let waiting = std::mem::take(&mut self.busy);
        let name = name_of(&nb);
        match r {
            Ok(info) => {
                self.here.insert(nb.id, info);
                if waiting {
                    self.go(Step::List, cx);
                }
                if self.tab {
                    self.app.update(cx, |a, cx| a.notebooks_refresh(cx)).ok();
                } else if !self.presence.is_open() {
                    self.app.update(cx, |a, cx| a.toast_info(tr!("cloud-set-list-added", name = name.as_str()), cx)).ok();
                }
            }
            Err(e) => {
                crate::diag::warn("cloud: could not bring a notebook", &[("error", crate::diag::err(&e))]);
                let text = error_text(&e);
                if waiting {
                    // Still on the password: say it there.
                    self.error = Some(text.into());
                    let Step::Password { by_key, .. } = &self.step else { return };
                    let f = if *by_key { &self.f_key } else { &self.f_pw };
                    if matches!(e.downcast_ref(), Some(AccountError::WrongPassword { .. } | AccountError::WrongRecoveryKey)) {
                        f.update(cx, |f, cx| f.fail(cx));
                    }
                } else {
                    self.app.update(cx, |a, cx| a.toast_error(tr!("cloud-set-list-add-failed", name = name.as_str(), error = text.as_str()), cx)).ok();
                }
            }
        }
        self.end_if_idle(cx);
        cx.notify();
    }

    fn cancel_download(&mut self, id: Uuid, cx: &mut Context<Self>) {
        // Dropping the task stops it; `join` leaves nothing half made.
        self.downs.remove(&id);
        cx.notify();
    }

    fn open(&mut self, info: NotebookInfo, cx: &mut Context<Self>) {
        self.close(cx);
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |a, cx| {
                a.close_settings_tab(cx);
                a.leave_create_flow(cx);
                a.switch_notebook(&info.id, cx);
            })
            .ok();
        });
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Step::Delete(nb) = self.step.clone() else { return };
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let id = nb.id;
        let t = self.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.delete_notebook(id).await }, cx));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let folded = this.update(cx, |this, cx| {
                this.busy = false;
                cx.notify();
                match r {
                    Ok(()) => {
                        this.go(Step::List, cx);
                        this.folding = Some(id);
                        this.app.update(cx, |a, cx| a.cloud_forget_deleted(id, cx)).ok();
                        this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                        true
                    }
                    Err(e) if e.downcast_ref() == Some(&AccountError::ConfirmPassword) => {
                        let me = cx.weak_entity();
                        let then = Box::new(move |_: &mut FolioApp, cx: &mut Context<FolioApp>| {
                            me.update(cx, |this, cx| this.delete(cx)).ok();
                        });
                        this.app.update(cx, |a, cx| a.cloud_confirm_password(then, cx)).ok();
                        false
                    }
                    Err(e) => {
                        crate::diag::warn("cloud: could not delete a notebook from the cloud", &[("error", crate::diag::err(&e))]);
                        this.error = Some(error_text(&e).into());
                        false
                    }
                }
            });
            if folded.unwrap_or(false) {
                let hold = this.read_with(cx, |_, cx| tokens(cx).motion_slow).unwrap_or_default();
                cx.background_executor().timer(hold).await;
                this.update(cx, |this, cx| {
                    this.folding = None;
                    this.here.remove(&id);
                    if let Load::Ready(l) = &mut this.list {
                        l.retain(|n| n.id != id);
                    }
                    this.load(cx);
                })
                .ok();
            }
        }));
        cx.notify();
    }

    /// The button that brings it here (`label`), or how much has come.
    pub(super) fn bring(&self, nb: &CloudNotebook, label: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = nb.id;
        let key = |k: &str| SharedString::from(format!("cn-{k}-{id}"));
        if let Some(d) = self.downs.get(&id) {
            let (done, total) = (d.done.load(Ordering::Relaxed), d.total.load(Ordering::Relaxed).max(1));
            let bar = div().map(|d| if t.phone.is_some() { d.flex_1() } else { d.w(px(120.)) }).child(ProgressBar::new((done as f32 / total as f32).min(1.)).animated(key("bar")));
            fade_in(
                div()
                    .when(t.phone.is_some(), |d| d.flex_1())
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(bar)
                    .child(IconButton::new(key("stop"), IconName::X).sm().tooltip(tr!("common-cancel")).on_click(cx.listener(move |this, _, _, cx| this.cancel_download(id, cx)))),
                key("down"),
                t,
            )
            .into_any_element()
        } else {
            let n = nb.clone();
            Button::new(key("add"), label).sm().outline().icon(IconName::Download).on_click(cx.listener(move |this, _, _, cx| this.add(n.clone(), cx))).into_any_element()
        }
    }

    fn row(&self, nb: &CloudNotebook, current: Option<&str>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = nb.id;
        let key = |k: &str| SharedString::from(format!("cn-{k}-{id}"));
        let mut facts = vec![super::sync_dialog::space_label(nb.bytes)];
        if let Some(ms) = nb.changed_ms {
            facts.push(crate::backups::date_time_label(ms, crate::clock::Clock::now().offset_ms));
        }
        if !nb.owned {
            facts.push(tr!("cloud-set-list-shared"));
        }
        let control: AnyElement = if self.downs.contains_key(&id) {
            self.bring(nb, tr!("common-add"), t, cx)
        } else if let Some(info) = self.here.get(&id).cloned() {
            let open = current == Some(info.id.as_str());
            fade_in(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(Chip::new(tr!("cloud-set-list-here")).icon(IconName::Check))
                    .children((!open).then(|| Button::new(key("open"), tr!("common-open")).sm().on_click(cx.listener(move |this, _, _, cx| this.open(info.clone(), cx))))),
                key("here"),
                t,
            )
            .into_any_element()
        } else {
            self.bring(nb, tr!("common-add"), t, cx)
        };
        let bin = (nb.owned && !self.downs.contains_key(&id)).then(|| {
            let n = nb.clone();
            IconButton::new(key("del"), IconName::Trash2).sm().tooltip(tr!("cloud-set-list-delete")).on_click(cx.listener(move |this, _, _, cx| this.go(Step::Delete(n.clone()), cx)))
        });
        // On a phone what can be done goes under the name.
        let phone = t.phone.is_some();
        let row = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .when(phone, |d| d.flex_wrap().gap_y(t.space_2))
            .px(t.space_4)
            .py(t.space_3)
            .child(tile(if nb.owned { IconName::BookOpen } else { IconName::Users }, t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name_of(nb)))
                            .children(nb.own_password.then(|| Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint))),
                    )
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(facts.join(" · "))),
            )
            .child(div().flex().flex_none().when(phone, |d| d.w_full().justify_end()).items_center().gap(t.space_1).child(control).children(bin));
        fold_away(row, self.folding == Some(id), key("fold"), t)
    }

    fn list_dialog(&self, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        let current = self.app.read_with(cx, |a, _| a.notebook_id.clone()).ok().flatten();
        let email = self.cloud.read(cx).account().map(|a| a.email.clone()).unwrap_or_default();
        let body: AnyElement = match &self.list {
            Load::Waiting => fade_in(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(t.space_2)
                    .h(px(120.))
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.text_muted).spin(true))
                    .child(tr!("common-loading")),
                "cn-wait",
                t,
            )
            .into_any_element(),
            Load::Failed(e) => fade_in(
                div().child(
                    EmptyState::new(if *e == tr!("cloud-set-err-offline") { IconName::CloudOff } else { IconName::CircleAlert }, e.clone())
                        .action(Button::new("cn-retry", tr!("common-retry")).icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.load(cx)))),
                ),
                "cn-failed",
                t,
            )
            .into_any_element(),
            Load::Ready(l) if l.is_empty() => {
                fade_in(div().child(EmptyState::new(IconName::Cloud, tr!("cloud-set-list-empty")).description(if self.first_use { tr!("cloud-set-list-empty-first") } else { tr!("cloud-set-list-empty-sub") })), "cn-empty", t).into_any_element()
            }
            Load::Ready(l) => {
                let mut g = SettingsGroup::new();
                for nb in l {
                    g = g.row(self.row(nb, current.as_deref(), t, cx));
                }
                fade_in(div().w_full().child(g), "cn-list", t).into_any_element()
            }
        };
        Dialog::new(tr!("cloud-set-list-title"))
            .icon(IconName::Cloud, false)
            .subtitle(email)
            .width(px(560.))
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(div().id("cn-scroll").flex().flex_col().max_h(px(400.)).overflow_y_scroll().child(div().flex_none().w_full().child(body)))
            .action(Button::new("cn-invited", tr!("cloud-share-paste")).ghost().icon(IconName::Link).on_click(cx.listener(|this, _, _, cx| {
                this.close(cx);
                let app = this.app.clone();
                cx.defer(move |cx| {
                    app.update(cx, |a, cx| a.cloud_invitation_open(None, cx)).ok();
                });
            })))
            .action(Button::new("cn-close", tr!("common-close")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
    }

    fn password_dialog(&self, nb: &CloudNotebook, by_key: bool, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        let name = name_of(nb);
        let mut d = Dialog::new(tr!("cloud-set-open-title", name = name.as_str())).icon(IconName::Lock, false).subtitle(tr!("cloud-set-open-sub"));
        if by_key {
            let s = strength(self.f_new.read(cx).value());
            d = d
                .child(label(tr!("cloud-set-recovery-key"), t))
                .child(self.f_key.clone())
                .child(label(tr!("cloud-set-open-new-password"), t))
                .child(self.f_new.clone())
                .child(StrengthMeter::new("cn-meter", s.level(), s.label()))
                .child(label(tr!("data-security-dlg-rep-pw"), t))
                .child(self.f_rep.clone());
        } else {
            d = d.child(label(tr!("data-security-dlg-nb-pw"), t)).child(self.f_pw.clone());
        }
        let nb = nb.clone();
        d.child(
            div().flex().child(
                Button::new("cn-swap", if by_key { tr!("cloud-set-open-by-password") } else { tr!("cloud-set-open-by-key") })
                    .ghost()
                    .sm()
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.go(Step::Password { nb: nb.clone(), by_key: !by_key }, cx))),
            ),
        )
        .children(self.error.clone().map(|e| error_line(e, t)))
        .action(Button::new("cn-back", tr!("common-cancel")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.back(cx))))
        .action(Button::new("cn-go", tr!("common-add")).primary().busy(self.busy).disabled(self.busy || !self.form_ok(cx)).on_click(cx.listener(|this, _, _, cx| this.submit(cx))))
    }

    fn delete_dialog(&self, nb: &CloudNotebook, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        Dialog::new(tr!("cloud-set-delete-title", name = name_of(nb).as_str()))
            .icon(IconName::Trash2, true)
            .subtitle(tr!("cloud-set-delete-sub"))
            .children(self.error.clone().map(|e| error_line(e, t)))
            .action(Button::new("cn-del-no", tr!("common-cancel")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.back(cx))))
            .action(Button::new("cn-del-go", tr!("cloud-set-delete-go")).danger().busy(self.busy).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.delete(cx))))
    }
}

impl Render for CloudNotebooks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        if std::mem::take(&mut self.focus_request) {
            match &self.step {
                Step::Password { by_key, .. } => {
                    let f = if *by_key { self.f_key.clone() } else { self.f_pw.clone() };
                    f.update(cx, |f, cx| f.focus(window, cx));
                }
                _ => window.focus(&self.focus, cx),
            }
        }
        let d = match self.shown.clone() {
            Step::List => self.list_dialog(&t, cx),
            Step::Password { nb, by_key } => self.password_dialog(&nb, by_key, &t, cx),
            Step::Delete(nb) => self.delete_dialog(&nb, &t, cx),
        };
        let d = d.leaving(!self.presence.is_open()).epoch(self.presence.epoch() * 64 + self.step_epoch);
        modal(d, &self.focus, cx.listener(|this, _: &(), _, cx| this.back(cx)))
    }
}

pub(super) fn name_of(nb: &CloudNotebook) -> String {
    nb.name.clone().unwrap_or_else(|| tr!("cloud-set-list-unnamed"))
}

/// The small square with an icon at the start of a row.
pub(super) fn tile(icon: IconName, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(30.))
        .rounded(t.radius_md)
        .bg(t.surface_hover)
        .child(Icon::new(icon).size(t.icon_md).color(t.text_muted))
        .into_any_element()
}

/// The height a folding row starts from: rows with one line of detail are about this tall.
const ROW_H: f32 = 72.;

/// `row`, or its folding away once `gone` (height and opacity; with reduced motion only the opacity).
pub(super) fn fold_away(row: gpui::Div, gone: bool, id: impl Into<gpui::ElementId>, t: &Tokens) -> AnyElement {
    if !gone {
        return row.into_any_element();
    }
    let still = t.reduce_motion;
    row.overflow_hidden()
        .with_animation(id, folio_ui::motion::anim(t, t.motion_slow, t.ease_in), move |d, v| {
            let d = d.opacity(1. - v);
            if still { d } else { d.max_h(px(ROW_H * (1. - v))) }
        })
        .into_any_element()
}
