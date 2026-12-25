//! Putting the open notebook in the cloud («Sincronizar esta libreta»), opening one that has its own
//! password there, and the confirmations of Folio Cloud. Also what the cloud's errors say to the person.

use web_time::Duration;

use anyhow::Result;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::wire::Reject;
use folio_i18n::tr;
use folio_store::CryptoError;
use folio_sync::{AccountError, HttpError, Rejected, SyncProblem, Unreachable};
use folio_ui::forms::CheckRow;
use folio_ui::motion::{Presence, pulse};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ProgressBar};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, Render, SharedString, Subscription, Task, WeakEntity, Window, div};
use zeroize::Zeroizing;

use super::notebooks::NotebookUnlock;
use super::Cloud;
use crate::app::FolioApp;
use crate::field::{FieldEvent, TextField};
use crate::recovery_ui;

// ---------------------------------------------------------------- shared pieces

/// What a cloud error says to the person (the log has the detail).
pub(crate) fn error_text(e: &anyhow::Error) -> String {
    if let Some(a) = e.downcast_ref::<AccountError>() {
        return match a {
            AccountError::WrongPassword { .. } => tr!("data-security-dlg-wrong-pw"),
            AccountError::WrongRecoveryKey => tr!("cloud-set-err-key"),
            AccountError::Locked { retry_after_ms } => locked(*retry_after_ms),
            AccountError::NeedsNotebookPassword => tr!("cloud-set-err-needs-password"),
            AccountError::NoSpace { .. } => tr!("cloud-set-err-quota"),
            AccountError::Unproven => tr!("cloud-set-server-unproven"),
            AccountError::NotFolioCloud => tr!("cloud-set-server-other"),
            AccountError::AppTooOld => tr!("cloud-set-err-app-old"),
            AccountError::ServerTooOld => tr!("cloud-set-err-server-old"),
            AccountError::PageTaken => tr!("cloud-pub-err-taken"),
            AccountError::PageWithdrawn => tr!("cloud-pub-withdrawn"),
            AccountError::PageGone => tr!("cloud-pub-err-gone"),
            AccountError::PageNotCopied => tr!("cloud-pub-err-not-copied"),
            AccountError::Deleting { at_ms } => tr!("cloud-acct-err-deleting", date = super::account_dialog::day(*at_ms).as_str()),
            _ => tr!("cloud-set-err-other"),
        };
    }
    match e.downcast_ref::<CryptoError>() {
        Some(CryptoError::WrongPassword) => return tr!("data-security-dlg-wrong-pw"),
        Some(CryptoError::LockedOut { retry_after_ms }) => return locked(*retry_after_ms),
        _ => {}
    }
    if let Some(Rejected(r)) = e.downcast_ref::<Rejected>() {
        return match r {
            Reject::QuotaExceeded { .. } => tr!("cloud-set-err-quota"),
            Reject::NotMember | Reject::ReadOnly => tr!("cloud-set-err-member"),
            Reject::UnknownNotebook => tr!("cloud-set-err-gone"),
            Reject::TooLarge { .. } => tr!("cloud-set-err-large"),
            Reject::Suspended => tr!("cloud-set-err-suspended"),
            Reject::RateLimited { retry_after_ms } => locked(*retry_after_ms),
            _ => tr!("cloud-set-err-other"),
        };
    }
    match e.downcast_ref::<HttpError>() {
        Some(h) if matches!(h.status, 403 | 404) => tr!("cloud-set-err-gone"),
        Some(_) => tr!("cloud-set-err-other"),
        None if is_offline(e) => tr!("cloud-set-err-offline"),
        None => tr!("cloud-set-err-other"),
    }
}

fn locked(ms: u64) -> String {
    tr!("cloud-set-err-wait", minutes = ms.div_ceil(60_000).max(1) as i64)
}

/// Space in the cloud, counted as the server, its panel and the backups do (1 GB = 1000 MB), so a full quota
/// reads «1 GB».
pub(super) fn space_label(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, u) = if b >= 999.95e6 { (b / 1e9, "GB") } else if b >= 999.5e3 { (b / 1e6, "MB") } else { ((b / 1e3).ceil(), "kB") };
    let v = (v * 10.).round() / 10.;
    format!("{} {u}", folio_i18n::decimal(v, usize::from(v.fract() != 0.)))
}

/// The server could not be reached.
pub(super) fn is_offline(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Unreachable>())
}

/// Why a notebook is not syncing.
pub(super) fn problem_text(p: Option<&SyncProblem>) -> String {
    match p {
        Some(SyncProblem::NoSpace { .. }) => tr!("cloud-set-err-quota"),
        Some(SyncProblem::TooLarge { .. }) => tr!("cloud-set-err-large"),
        Some(SyncProblem::Deleted) => tr!("cloud-set-err-gone"),
        Some(SyncProblem::Removed) => tr!("cloud-set-err-member"),
        Some(SyncProblem::Suspended) => tr!("cloud-set-err-suspended"),
        Some(SyncProblem::AppTooOld) => tr!("cloud-set-err-app-old"),
        Some(SyncProblem::ServerTooOld) => tr!("cloud-set-err-server-old"),
        Some(SyncProblem::SessionEnded) => tr!("cloud-set-ended"),
        Some(SyncProblem::Other | SyncProblem::OpensAnotherWay) | None => tr!("cloud-set-err-sync"),
    }
}

pub(super) fn label(s: String, t: &Tokens) -> gpui::Div {
    div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s)
}

pub(super) fn error_line(e: SharedString, t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .items_start()
        .gap(t.space_1_5)
        .text_size(t.text_sm)
        .text_color(t.danger_text)
        .child(div().flex_none().pt(t.space_0_5).child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger)))
        .child(div().flex_1().min_w_0().child(e))
}

/// A dialog over the window that has the keyboard. Escape reaches `on_escape` only when no field has it (a
/// field says it itself).
pub(crate) fn modal(d: Dialog, focus: &FocusHandle, on_escape: impl Fn(&(), &mut Window, &mut App) + 'static) -> AnyElement {
    let f = focus.clone();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .track_focus(focus)
        .on_key_down(move |e: &KeyDownEvent, w, cx| {
            if e.keystroke.key == "escape" && f.is_focused(w) {
                cx.stop_propagation();
                on_escape(&(), w, cx);
            }
        })
        .child(d)
        .into_any_element()
}

// ---------------------------------------------------------------- confirmations

pub struct AskEnd;

type Run = Box<dyn Fn(&mut Context<Ask>) -> Task<Result<()>>>;
type After = Box<dyn FnOnce(&mut App)>;

/// «¿Quitar «X»?»: a confirmation that does what it says while it is open, and says if it failed.
pub struct Ask {
    icon: IconName,
    title: String,
    sub: String,
    go: String,
    run: Option<Run>,
    after: Option<After>,
    app: Option<WeakEntity<FolioApp>>,
    presence: Presence,
    focus: FocusHandle,
    focus_request: bool,
    busy: bool,
    error: Option<SharedString>,
    task: Option<Task<()>>,
}

impl EventEmitter<AskEnd> for Ask {}

impl Ask {
    pub fn new(icon: IconName, title: String, sub: String, go: String, cx: &mut Context<Self>) -> Self {
        let mut presence = Presence::new(false);
        let hold = tokens(cx).motion_base;
        presence.set(true, hold, cx);
        Self { icon, title, sub, go, run: None, after: None, app: None, presence, focus: cx.focus_handle(), focus_request: true, busy: false, error: None, task: None }
    }

    pub fn run(mut self, f: impl Fn(&mut Context<Ask>) -> Task<Result<()>> + 'static) -> Self {
        self.run = Some(Box::new(f));
        self
    }

    /// Once it went well (the dialog is leaving).
    pub fn after(mut self, f: impl FnOnce(&mut App) + 'static) -> Self {
        self.after = Some(Box::new(f));
        self
    }

    pub(super) fn owner(mut self, app: WeakEntity<FolioApp>) -> Self {
        self.app = Some(app);
        self
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(AskEnd)).ok();
        }));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.busy && self.presence.is_open() {
            self.close(cx);
        }
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.presence.is_open() {
            return;
        }
        let Some(t) = self.run.as_ref().map(|r| r(cx)) else { return };
        self.busy = true;
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(()) => {
                        if let Some(f) = this.after.take() {
                            cx.defer(f);
                        }
                        this.close(cx);
                    }
                    Err(e) if e.downcast_ref() == Some(&AccountError::ConfirmPassword) => {
                        let me = cx.weak_entity();
                        if let Some(app) = &this.app {
                            app.update(cx, |a, cx| {
                                let then = move |_: &mut FolioApp, cx: &mut Context<FolioApp>| {
                                    // `go` may call the app: not while it is being updated.
                                    cx.defer(move |cx| {
                                        me.update(cx, |this, cx| this.go(cx)).ok();
                                    });
                                };
                                a.cloud_confirm_password(Box::new(then), cx)
                            })
                            .ok();
                        }
                    }
                    Err(e) => {
                        crate::diag::warn("cloud: a confirmed action failed", &[("error", crate::diag::err(&e))]);
                        this.error = Some(error_text(&e).into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}

impl Render for Ask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        if std::mem::take(&mut self.focus_request) {
            window.focus(&self.focus, cx);
        }
        let d = Dialog::new(self.title.clone())
            .icon(self.icon, true)
            .subtitle(self.sub.clone())
            .beside()
            .layer(true)
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.cancel(cx)))
            .children(self.error.clone().map(|e| error_line(e, &t)))
            .action(Button::new("cask-no", tr!("common-cancel")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.cancel(cx))))
            .action(Button::new("cask-go", self.go.clone()).danger().busy(self.busy).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.go(cx))));
        modal(d, &self.focus, cx.listener(|this, _: &(), _, cx| this.cancel(cx)))
    }
}

// ---------------------------------------------------------------- one notebook

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    /// Put the open notebook in the cloud.
    Publish { encrypted: bool },
    /// It is in the cloud with its own password and this computer does not have its key there.
    Unlock,
}

pub struct SyncDialogEnd;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Form,
    /// Going up: the notebook is closed meanwhile, so the window waits.
    Working,
    Key,
    /// A notebook without a password could not go up: nothing to type, only to try again.
    Failed,
}

pub struct SyncDialog {
    kind: SyncKind,
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    name: String,
    phase: Phase,
    by_key: bool,
    presence: Presence,
    epoch: usize,
    focus: FocusHandle,
    focus_request: bool,
    f_pw: Entity<TextField>,
    f_key: Entity<TextField>,
    busy: bool,
    error: Option<SharedString>,
    key: Option<Zeroizing<String>>,
    created_ms: i64,
    saved: bool,
    copied: bool,
    note: Option<SharedString>,
    task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SyncDialogEnd> for SyncDialog {}

impl SyncDialog {
    pub fn new(kind: SyncKind, app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, name: String, cx: &mut Context<Self>) -> Self {
        let f_pw = cx.new(|cx| TextField::secret("csync-pw", "", cx));
        let f_key = cx.new(|cx| TextField::plain("csync-key", "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", cx).key_style());
        let subs = [&f_pw, &f_key]
            .map(|f| {
                cx.subscribe(f, |this, _, ev: &FieldEvent, cx| match ev {
                    FieldEvent::Submit => this.submit(cx),
                    FieldEvent::Escape => this.cancel(cx),
                    FieldEvent::Changed => {
                        this.error = None;
                        cx.notify();
                    }
                })
            })
            .into();
        let mut presence = Presence::new(false);
        let hold = tokens(cx).motion_base;
        presence.set(true, hold, cx);
        let plain = kind == SyncKind::Publish { encrypted: false };
        if plain {
            // The caller is updating the app: start once it is done.
            let me = cx.weak_entity();
            cx.defer(move |cx| {
                me.update(cx, |this, cx| this.publish(None, cx)).ok();
            });
        }
        Self {
            kind,
            app,
            cloud,
            name,
            phase: if plain { Phase::Working } else { Phase::Form },
            by_key: false,
            presence,
            epoch: 0,
            focus: cx.focus_handle(),
            focus_request: true,
            f_pw,
            f_key,
            busy: false,
            error: None,
            key: None,
            created_ms: crate::keys::now_ms(),
            saved: false,
            copied: false,
            note: None,
            task: None,
            _subs: subs,
        }
    }

    fn set_phase(&mut self, p: Phase, cx: &mut Context<Self>) {
        self.phase = p;
        self.epoch += 1;
        self.focus_request = true;
        cx.notify();
    }

    fn wipe(&mut self, cx: &mut Context<Self>) {
        for f in [&self.f_pw, &self.f_key] {
            f.update(cx, |f, cx| f.clear(cx));
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.wipe(cx);
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |this, cx| {
                this.key = None;
                cx.emit(SyncDialogEnd)
            })
            .ok();
        }));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.busy && self.presence.is_open() && matches!(self.phase, Phase::Form | Phase::Failed) {
            self.close(cx);
        }
    }

    fn form_ok(&self, cx: &Context<Self>) -> bool {
        if self.by_key { RecoveryKey::parse(self.f_key.read(cx).value()).is_ok() } else { !self.f_pw.read(cx).is_empty() }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.phase != Phase::Form || !self.form_ok(cx) {
            return;
        }
        let pw = Zeroizing::new(self.f_pw.read(cx).value().to_string());
        match self.kind {
            SyncKind::Publish { .. } => self.publish(Some(pw), cx),
            SyncKind::Unlock => {
                let unlock = if self.by_key {
                    let Ok(key) = RecoveryKey::parse(self.f_key.read(cx).value()) else { return };
                    NotebookUnlock::Recovery { key, password: Zeroizing::default() }
                } else {
                    NotebookUnlock::Password(pw)
                };
                self.busy = true;
                self.error = None;
                let t = self.cloud.update(cx, |c, cx| c.unlock_open(unlock, cx));
                self.task = Some(cx.spawn(async move |this, cx| {
                    let r = t.await;
                    this.update(cx, |this, cx| {
                        this.busy = false;
                        match r {
                            Ok(()) => this.close(cx),
                            Err(e) => this.failed(&e, cx),
                        }
                    })
                    .ok();
                }));
                cx.notify();
            }
        }
    }

    fn failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        crate::diag::warn("cloud: the open notebook could not start syncing", &[("error", crate::diag::err(e))]);
        self.error = Some(error_text(e).into());
        let f = if self.by_key { &self.f_key } else { &self.f_pw };
        if matches!(e.downcast_ref(), Some(AccountError::WrongPassword { .. } | AccountError::WrongRecoveryKey)) || matches!(e.downcast_ref(), Some(CryptoError::WrongPassword)) {
            f.update(cx, |f, cx| f.fail(cx));
        }
        cx.notify();
    }

    fn publish(&mut self, password: Option<Zeroizing<String>>, cx: &mut Context<Self>) {
        let asked = password.is_some();
        self.error = None;
        self.set_phase(Phase::Working, cx);
        let t = self.app.update(cx, |a, cx| a.cloud_publish_open(password, cx)).unwrap_or_else(|e| Task::ready(Err(e)));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| match r {
                Ok(key) => {
                    this.wipe(cx);
                    this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                    match key {
                        Some(k) => {
                            this.key = Some(k.to_text());
                            this.created_ms = crate::keys::now_ms();
                            this.set_phase(Phase::Key, cx);
                        }
                        None => this.close(cx),
                    }
                }
                Err(e) => {
                    this.set_phase(if asked { Phase::Form } else { Phase::Failed }, cx);
                    this.failed(&e, cx);
                }
            })
            .ok();
        }));
    }

    fn form(&self, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        let publish = self.kind != SyncKind::Unlock;
        let title = if publish { tr!("cloud-set-sync-row") } else { tr!("cloud-set-open-title", name = self.name.as_str()) };
        let mut d = Dialog::new(title)
            .icon(if publish { IconName::CloudCheck } else { IconName::Lock }, false)
            .subtitle(if publish { tr!("cloud-set-publish-sub") } else { tr!("cloud-set-open-sub") });
        d = if self.by_key {
            d.child(label(tr!("cloud-set-recovery-key"), t)).child(self.f_key.clone())
        } else {
            d.child(label(tr!("data-security-dlg-nb-pw"), t)).child(self.f_pw.clone())
        };
        if !publish {
            let by_key = self.by_key;
            d = d.child(
                div().flex().child(
                    Button::new("csync-swap", if by_key { tr!("cloud-set-open-by-password") } else { tr!("cloud-set-open-by-key") }).ghost().sm().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| {
                        this.wipe(cx);
                        this.error = None;
                        this.by_key = !this.by_key;
                        this.focus_request = true;
                        cx.notify();
                    })),
                ),
            );
        }
        d.children(self.error.clone().map(|e| error_line(e, t)))
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.cancel(cx)))
            .action(Button::new("csync-no", tr!("common-cancel")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.cancel(cx))))
            .action(
                Button::new("csync-go", if publish { tr!("cloud-set-publish-go") } else { tr!("cloud-set-open-go") })
                    .primary()
                    .busy(self.busy)
                    .disabled(self.busy || !self.form_ok(cx))
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
    }

    fn key_dialog(&self, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        let mut d = Dialog::new(tr!("cloud-set-key-title")).icon(IconName::KeyRound, false).subtitle(tr!("cloud-set-key-sub"));
        if let Some(key) = self.key.clone() {
            let (k1, k2) = (key.clone(), key.clone());
            let (name, created) = (tr!("cloud-set-key-sheet", name = self.name.as_str()), self.created_ms);
            let (me, me2) = (cx.entity(), cx.entity());
            d = d.child(recovery_ui::key_panel(
                "csync-key",
                &key,
                self.epoch,
                self.copied,
                move |_, _, cx| {
                    let (n, k) = (name.clone(), k1.clone());
                    me.update(cx, |_, cx| {
                        recovery_ui::save_pdf(cx, n, created, k, |this: &mut SyncDialog, res, cx| {
                            match res {
                                Ok(Some(p)) => this.note = Some(tr!("data-security-dlg-pdf-saved", path = p.display().to_string().as_str()).into()),
                                Ok(None) => {}
                                Err(e) => this.note = Some(e.into()),
                            }
                            cx.notify();
                        })
                    });
                },
                move |_, _, cx| {
                    recovery_ui::copy_key(cx, &k2);
                    me2.update(cx, |this, cx| {
                        this.copied = true;
                        cx.notify();
                    });
                },
                t,
            ));
        }
        let me = cx.entity();
        d.children(self.note.clone().map(|n| div().text_size(t.text_xs).text_color(t.text_muted).child(n)))
            .child(CheckRow::new("csync-saved", self.saved, tr!("data-security-dlg-saved")).on_change(move |v, _, cx| {
                me.update(cx, |this, cx| {
                    this.saved = v;
                    cx.notify();
                })
            }))
            .action(Button::new("csync-done", tr!("common-done")).primary().disabled(!self.saved).on_click(cx.listener(|this, _, _, cx| {
                if this.saved {
                    this.close(cx);
                }
            })))
    }
}

impl Render for SyncDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        if std::mem::take(&mut self.focus_request) {
            if self.phase == Phase::Form {
                let f = if self.by_key { self.f_key.clone() } else { self.f_pw.clone() };
                f.update(cx, |f, cx| f.focus(window, cx));
            } else {
                // The editor behind must not keep the keyboard while its notebook is closed.
                window.focus(&self.focus, cx);
            }
        }
        let d = match self.phase {
            Phase::Form => self.form(&t, cx),
            Phase::Working => Dialog::new(tr!("cloud-set-publish-working"))
                .icon(IconName::CloudCheck, false)
                .subtitle(tr!("data-security-dlg-dont-close"))
                .child(pulse(div().w_full().child(ProgressBar::new(1.)), "csync-bar", &t, 0.35)),
            Phase::Failed => Dialog::new(tr!("cloud-set-publish-failed"))
                .icon(IconName::CloudOff, true)
                .children(self.error.clone().map(|e| error_line(e, &t)))
                .action(Button::new("csync-close", tr!("common-close")).on_click(cx.listener(|this, _, _, cx| this.cancel(cx))))
                .action(Button::new("csync-again", tr!("common-retry")).primary().on_click(cx.listener(|this, _, _, cx| this.publish(None, cx)))),
            Phase::Key => self.key_dialog(&t, cx),
        };
        let d = d.leaving(!self.presence.is_open()).epoch(self.presence.epoch() * 64 + self.epoch);
        modal(d, &self.focus, cx.listener(|this, _: &(), _, cx| this.cancel(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_reads_as_the_server_counts_it() {
        assert_eq!([0, 1, 300_000, 1_500_000, 1_000_000_000].map(space_label), ["0 kB", "1 kB", "300 kB", "1,5 MB", "1 GB"]);
    }

    #[test]
    fn errors_say_what_happened() {
        let offline = anyhow::Error::from(Unreachable("GET /account: refused".into())).context("reading the list");
        assert!(is_offline(&offline));
        assert_eq!(error_text(&offline), tr!("cloud-set-err-offline"));
        for e in [anyhow::Error::from(AccountError::WrongPassword { left: None }), HttpError { status: 500, message: "500".into() }.into(), Rejected(Reject::UnknownNotebook).into()] {
            assert!(!is_offline(&e), "{e}");
        }
        let full = SyncProblem::NoSpace { used: 1, quota: 1 };
        assert_eq!(error_text(&AccountError::NoSpace { used: 1, quota: 1 }.into()), problem_text(Some(&full)));
        assert_eq!(error_text(&AccountError::AppTooOld.into()), problem_text(Some(&SyncProblem::AppTooOld)));
        assert_eq!(error_text(&AccountError::ServerTooOld.into()), problem_text(Some(&SyncProblem::ServerTooOld)));
        assert_eq!(error_text(&Rejected(Reject::UnknownNotebook).into()), problem_text(Some(&SyncProblem::Deleted)));
        assert_eq!(error_text(&Rejected(Reject::NotMember).into()), problem_text(Some(&SyncProblem::Removed)));
    }
}
