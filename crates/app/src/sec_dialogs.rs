//! The password dialogs of Ajustes: change password, remove password (decrypt in place), encrypt
//! this notebook (in place), and make a new recovery key. Every Argon2 / conversion step runs on the
//! background executor; the window is modal and cannot be closed while a conversion runs.
//!
//! Conversions need the notebook to have no other connection open: the dialog asks the app to
//! release them (`DialogEvent::ReleaseConnections`), the app does and calls [`SecDialog::run_exclusive`],
//! and when the result is in, the dialog asks the app to open the notebook again (`Reopen`).
//! The store converts crash-safely (see `folio_store::crypto`), so an interrupted run recovers
//! the next time the notebook is opened. The store gives no byte counts, so the progress bar is
//! indeterminate and the steps are listed, not ticked off.

use std::path::PathBuf;
use std::time::Duration;

use folio_store::CryptoError;
use folio_ui::forms::{CheckRow, StrengthMeter};
use folio_ui::motion::{Presence, pulse};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ProgressBar, Tone};
use folio_ui::surfaces::CalloutTone;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, FontWeight, Render, SharedString, Subscription, Task, Window, div};
use zeroize::Zeroizing;

use crate::cloud::password::{self, Due};
use crate::field::{FieldEvent, TextField};
use crate::keys;
use crate::recovery_ui;
use crate::strength::{requirements, strength};

/// Which dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    ChangePassword,
    RemovePassword,
    Encrypt,
    /// "Generar una nueva" in Ajustes (asks the password).
    NewRecoveryKey,
    /// Offered right after encrypting: the notebook is unlocked in this process, no password again.
    RecoveryAfterEncrypt,
    /// «Desbloqueo rápido» switched on in Ajustes: the password, then the system's own check.
    QuickUnlock,
}

/// What a dialog asks of the app.
pub enum DialogEvent {
    /// Close every other connection to the notebook, then call `run_exclusive`.
    ReleaseConnections,
    /// The notebook changed on disk: open it again.
    Reopen,
    /// The password is this one from now on (a synced notebook has it in the cloud too).
    PasswordSet(Zeroizing<String>),
    /// A new recovery key was made.
    RecoveryKey(Zeroizing<String>),
    /// Something Ajustes shows changed (recovery key status).
    Changed,
    /// Replace this dialog by another one.
    OpenDialog(DialogKind),
    /// The dialog is gone.
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Form,
    /// Waiting for the app to release the connections.
    Releasing,
    /// The conversion runs.
    Progress,
    Done,
    /// A new recovery key is shown.
    Key,
    /// Making the key (no password needed).
    Working,
}

/// The dialog entity.
pub struct SecDialog {
    kind: DialogKind,
    db: PathBuf,
    name: String,
    created_ms: i64,
    phase: Phase,
    presence: Presence,
    f_cur: Entity<TextField>,
    f_new: Entity<TextField>,
    f_rep: Entity<TextField>,
    ack: bool,
    /// The notebook is in the cloud.
    synced: bool,
    /// What is there goes up again under the new password's keys (Encrypt).
    reseal: bool,
    error: Option<SharedString>,
    busy: bool,
    /// Password held between "release connections" and the conversion (zeroized on drop).
    pending: Option<Zeroizing<String>>,
    key: Option<Zeroizing<String>>,
    key_epoch: usize,
    key_saved: bool,
    copied: bool,
    note: Option<SharedString>,
    focus_request: bool,
    /// What protects the key on this computer (QuickUnlock only).
    quick_method: crate::quick_unlock::Method,
    task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<DialogEvent> for SecDialog {}

impl SecDialog {
    /// A dialog of `kind` for the notebook at `db`.
    pub fn new(kind: DialogKind, db: PathBuf, name: String, _dir: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let f_cur = cx.new(|cx| TextField::secret("dlg-cur", "", cx));
        let f_new = cx.new(|cx| TextField::secret("dlg-new", &folio_i18n::tr!("data-security-dlg-min-chars"), cx));
        let f_rep = cx.new(|cx| TextField::secret("dlg-rep", "", cx));
        let mut subs = Vec::new();
        for f in [&f_cur, &f_new, &f_rep] {
            subs.push(cx.subscribe(f, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.submit(cx),
                FieldEvent::Escape => this.cancel(cx),
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
            }));
        }
        let created_ms = keys::now_ms();
        let mut me = Self {
            kind,
            db,
            name,
            created_ms,
            phase: if kind == DialogKind::RecoveryAfterEncrypt { Phase::Working } else { Phase::Form },
            presence: Presence::new(false),
            f_cur,
            f_new,
            f_rep,
            ack: false,
            synced: false,
            reseal: true,
            error: None,
            busy: false,
            pending: None,
            key: None,
            key_epoch: 0,
            key_saved: false,
            copied: false,
            note: None,
            focus_request: true,
            quick_method: crate::quick_unlock::Method::Keyring,
            task: None,
            _subs: subs,
        };
        let hold = tokens(cx).motion_base;
        me.presence.set(true, hold, cx);
        if kind == DialogKind::RecoveryAfterEncrypt {
            me.make_key_without_password(cx);
        }
        me
    }

    /// What protects the key here (shown in the QuickUnlock dialog).
    pub fn set_quick_method(&mut self, m: crate::quick_unlock::Method) {
        self.quick_method = m;
    }

    pub fn set_synced(&mut self, synced: bool) {
        self.synced = synced;
    }

    fn cancellable(&self) -> bool {
        !matches!(self.phase, Phase::Releasing | Phase::Progress | Phase::Working | Phase::Key) && !self.busy
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.cancellable() {
            self.close(cx);
        }
    }

    /// Leave animation, then tell the app.
    fn close(&mut self, cx: &mut Context<Self>) {
        for f in [&self.f_cur, &self.f_new, &self.f_rep] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        self.pending = None;
        self.key = None;
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(DialogEvent::Closed)).ok();
        }));
    }

    fn form_ok(&self, cx: &Context<Self>) -> bool {
        let (cur, new, rep) = (self.f_cur.read(cx).value(), self.f_new.read(cx).value(), self.f_rep.read(cx).value());
        match self.kind {
            DialogKind::ChangePassword => !cur.is_empty() && cur != new && requirements(new, rep).ok(),
            DialogKind::RemovePassword => !cur.is_empty() && self.ack,
            DialogKind::Encrypt => requirements(new, rep).ok(),
            DialogKind::NewRecoveryKey => !cur.is_empty(),
            DialogKind::RecoveryAfterEncrypt => false,
            DialogKind::QuickUnlock => !cur.is_empty(),
        }
    }

    fn fail_with(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        // What was being done and why it failed; never a password or a key.
        let op = match self.kind {
            DialogKind::ChangePassword => "change password",
            DialogKind::NewRecoveryKey => "create recovery key",
            DialogKind::RemovePassword => "remove password",
            DialogKind::Encrypt => "encrypt notebook",
            DialogKind::QuickUnlock => "enable quick unlock",
            DialogKind::RecoveryAfterEncrypt => "create recovery key after encrypting",
        };
        match e.downcast_ref::<CryptoError>() {
            Some(CryptoError::WrongPassword) => crate::diag::info("unlock: wrong current password in a dialog", &[("op", op.into())]),
            Some(CryptoError::LockedOut { retry_after_ms }) => crate::diag::warn("unlock: locked out after attempts in a dialog", &[("op", op.into()), ("wait_ms", (*retry_after_ms).into())]),
            _ => crate::diag::error("unlock: a security operation failed", &[("op", op.into()), ("error", crate::diag::err(e))]),
        }
        match e.downcast_ref::<CryptoError>() {
            Some(CryptoError::WrongPassword) => {
                self.error = Some(folio_i18n::tr!("data-security-dlg-wrong-pw").into());
                self.f_cur.update(cx, |f, cx| f.fail(cx));
            }
            Some(CryptoError::LockedOut { retry_after_ms }) => {
                self.error = Some(folio_i18n::tr!("data-security-dlg-too-many", secs = keys::countdown_secs(*retry_after_ms) as i64).into());
            }
            _ => self.error = Some(folio_i18n::tr!("data-security-dlg-failed", error = format!("{e:#}").as_str()).into()),
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.phase != Phase::Form || !self.form_ok(cx) {
            return;
        }
        let take = |f: &Entity<TextField>, cx: &mut Context<Self>| {
            let v = Zeroizing::new(f.read(cx).value().to_string());
            v
        };
        let (cur, new) = (take(&self.f_cur, cx), take(&self.f_new, cx));
        let db = self.db.clone();
        match self.kind {
            DialogKind::ChangePassword => {
                self.busy = true;
                cx.notify();
                self.task = Some(cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_spawn(async move {
                            keys::change_password(&db, &cur, &new)?;
                            password::want(&db, Due::Change);
                            anyhow::Ok(new)
                        })
                        .await;
                    this.update(cx, |this, cx| {
                        this.busy = false;
                        match res {
                            Ok(new) => {
                                crate::diag::info("unlock: password changed", &[]);
                                cx.emit(DialogEvent::PasswordSet(new));
                                this.wipe(cx);
                                this.phase = Phase::Done;
                                cx.emit(DialogEvent::Changed);
                            }
                            Err(e) => this.fail_with(&e, cx),
                        }
                        cx.notify();
                    })
                    .ok();
                }));
            }
            DialogKind::NewRecoveryKey => {
                self.busy = true;
                cx.notify();
                self.task = Some(cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_spawn(async move { keys::new_recovery_key(&db, &cur).map(|k| k.to_text()) })
                        .await;
                    this.update(cx, |this, cx| {
                        this.busy = false;
                        match res {
                            Ok(text) => this.show_key(text, cx),
                            Err(e) => this.fail_with(&e, cx),
                        }
                        cx.notify();
                    })
                    .ok();
                }));
            }
            DialogKind::RemovePassword | DialogKind::Encrypt => {
                // Keep the password only until the conversion has started.
                self.pending = Some(if self.kind == DialogKind::Encrypt { new } else { cur });
                // Before the file changes: the cloud follows even if Folio is closed meanwhile.
                password::want(&db, if self.kind == DialogKind::Encrypt { Due::Put { reseal: self.reseal } } else { Due::Remove });
                self.wipe(cx);
                self.phase = Phase::Releasing;
                self.error = None;
                keys::begin_conversion();
                cx.emit(DialogEvent::ReleaseConnections);
                cx.notify();
            }
            DialogKind::RecoveryAfterEncrypt => {}
            DialogKind::QuickUnlock => {
                let Some(id) = crate::quick_unlock::folder_id(&db) else { return };
                let reason = crate::quick_unlock::reason(&self.name);
                self.busy = true;
                self.error = None;
                self.phase = Phase::Working;
                self.f_cur.update(cx, |f, cx| f.clear(cx));
                cx.notify();
                self.task = Some(cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_spawn(async move { crate::quick_unlock::enable(crate::quick_unlock::system(), &db, &id, &cur, &reason) })
                        .await;
                    this.update(cx, |this, cx| {
                        this.busy = false;
                        match res {
                            Ok(m) => {
                                this.quick_method = m;
                                this.phase = Phase::Done;
                                cx.emit(DialogEvent::Changed);
                            }
                            Err(e) => {
                                this.phase = Phase::Form;
                                this.focus_request = true;
                                match e.downcast_ref::<crate::quick_unlock::QuickError>() {
                                    Some(crate::quick_unlock::QuickError::Cancelled) => {
                                        this.error = Some(folio_i18n::tr!("data-security-dlg-quick-cancelled").into());
                                    }
                                    Some(q) => this.error = Some(q.to_string().into()),
                                    None => this.fail_with(&e, cx),
                                }
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                }));
            }
        }
    }

    /// Called by the app once nothing else has the notebook open: run the conversion.
    pub fn run_exclusive(&mut self, cx: &mut Context<Self>) {
        let Some(pw) = self.pending.take() else { return };
        self.phase = Phase::Progress;
        let (db, kind) = (self.db.clone(), self.kind);
        self.task = Some(cx.spawn(async move |this, cx| {
            // A conversion that has started must not be dropped half-way: it runs to the end here.
            let res = cx
                .background_spawn(async move {
                    match kind {
                        DialogKind::Encrypt => keys::encrypt(&db, &pw).map(|_| Some(pw)),
                        _ => keys::decrypt(&db, &pw).map(|_| None),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                keys::end_conversion();
                match res {
                    Ok(pw) => {
                        if let Some(pw) = pw {
                            cx.emit(DialogEvent::PasswordSet(pw));
                        }
                        crate::diag::info("notebook: encryption conversion finished", &[("op", if kind == DialogKind::Encrypt { "encrypt" } else { "remove password" }.into())]);
                        this.phase = Phase::Done
                    }
                    Err(e) => {
                        this.phase = Phase::Form;
                        this.fail_with(&e, cx);
                        this.focus_request = true;
                    }
                }
                cx.emit(DialogEvent::Reopen);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn make_key_without_password(&mut self, cx: &mut Context<Self>) {
        let db = self.db.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { keys::add_recovery_key(&db).map(|k| k.to_text()) }).await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(t) => this.show_key(t, cx),
                    Err(e) => {
                        crate::diag::error("unlock: could not create the recovery key", &[("error", crate::diag::err(&e))]);
                        this.phase = Phase::Form;
                        this.error = Some(folio_i18n::tr!("data-security-dlg-key-failed", error = format!("{e:#}").as_str()).into());
                        this.kind = DialogKind::NewRecoveryKey;
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn show_key(&mut self, text: Zeroizing<String>, cx: &mut Context<Self>) {
        self.wipe(cx);
        cx.emit(DialogEvent::RecoveryKey(text.clone()));
        self.key = Some(text);
        self.key_epoch += 1;
        self.key_saved = false;
        self.copied = false;
        self.phase = Phase::Key;
        self.created_ms = keys::now_ms();
        cx.emit(DialogEvent::Changed);
    }

    fn wipe(&mut self, cx: &mut Context<Self>) {
        for f in [&self.f_cur, &self.f_new, &self.f_rep] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        self.ack = false;
    }

    fn header(&self) -> (IconName, bool, String, String) {
        match (self.kind, self.phase) {
            (DialogKind::RemovePassword, Phase::Progress | Phase::Releasing) => (
                IconName::LoaderCircle,
                true,
                folio_i18n::tr!("data-security-dlg-removing-title"),
                folio_i18n::tr!("data-security-dlg-dont-close"),
            ),
            (DialogKind::RemovePassword, Phase::Done) => {
                (IconName::Check, false, folio_i18n::tr!("data-security-dlg-removed-title"), folio_i18n::tr!("data-security-dlg-removed-sub"))
            }
            (DialogKind::RemovePassword, _) => (
                IconName::TriangleAlert,
                true,
                folio_i18n::tr!("data-security-dlg-remove-title"),
                folio_i18n::tr!("data-security-dlg-remove-sub"),
            ),
            (DialogKind::ChangePassword, Phase::Done) => {
                (IconName::Check, false, folio_i18n::tr!("data-security-dlg-changed-title"), folio_i18n::tr!("data-security-dlg-changed-sub"))
            }
            (DialogKind::ChangePassword, _) => (
                IconName::KeyRound,
                false,
                folio_i18n::tr!("data-security-dlg-change-title"),
                folio_i18n::tr!("data-security-dlg-change-sub"),
            ),
            (DialogKind::Encrypt, Phase::Progress | Phase::Releasing) => (
                IconName::LoaderCircle,
                false,
                folio_i18n::tr!("data-security-dlg-encrypting-title"),
                folio_i18n::tr!("data-security-dlg-dont-close"),
            ),
            (DialogKind::Encrypt, Phase::Done) => (
                IconName::Check,
                false,
                folio_i18n::tr!("data-security-dlg-encrypted-title"),
                folio_i18n::tr!("data-security-dlg-encrypted-sub"),
            ),
            (DialogKind::Encrypt, _) => (
                IconName::Lock,
                false,
                folio_i18n::tr!("data-security-dlg-encrypt-title"),
                folio_i18n::tr!("data-security-dlg-encrypt-sub"),
            ),
            (DialogKind::QuickUnlock, Phase::Working) => (
                IconName::ScanFace,
                false,
                folio_i18n::tr!("data-security-dlg-checking-title"),
                folio_i18n::tr!("data-security-dlg-checking-sub"),
            ),
            (DialogKind::QuickUnlock, Phase::Done) => (
                IconName::Check,
                false,
                folio_i18n::tr!("data-security-dlg-quick-on-title"),
                folio_i18n::tr!("data-security-dlg-quick-on-sub"),
            ),
            (DialogKind::QuickUnlock, _) => (
                IconName::ScanFace,
                false,
                folio_i18n::tr!("data-security-dlg-quick-title"),
                folio_i18n::tr!("data-security-dlg-quick-sub"),
            ),
            (_, Phase::Key | Phase::Working) => (IconName::KeyRound, false, folio_i18n::tr!("data-security-dlg-newkey-title"), folio_i18n::tr!("data-security-dlg-newkey-sub")),
            (_, _) => (
                IconName::RefreshCw,
                false,
                folio_i18n::tr!("data-security-dlg-genkey-title"),
                folio_i18n::tr!("data-security-dlg-genkey-sub"),
            ),
        }
    }
}

impl Render for SecDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if self.focus_request && self.phase == Phase::Form {
            self.focus_request = false;
            let f = if matches!(self.kind, DialogKind::Encrypt) { &self.f_new } else { &self.f_cur };
            f.update(cx, |f, cx| f.focus(window, cx));
        }
        let (icon, danger, title, sub) = self.header();
        let mut dlg = Dialog::new(title)
            .subtitle(sub)
            .icon(icon, danger)
            .layer(true)
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch());
        let label = |s: String| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let error = |e: SharedString| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_sm)
                .text_color(t.danger_text)
                .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger))
                .child(e)
        };
        let cancel_btn = Button::new("dlg-cancel", folio_i18n::tr!("common-cancel"))
            .disabled(!self.cancellable())
            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)));
        let ok = self.form_ok(cx);
        let busy = self.busy;

        match self.phase {
            Phase::Form => {
                match self.kind {
                    DialogKind::RemovePassword => {
                        let mut list = div().flex().flex_col().rounded(t.radius_md).bg(t.danger_soft).border_1().border_color(t.danger_border);
                        let items: [(IconName, String, String, &str); 4] = [
                            (IconName::FileText, folio_i18n::tr!("data-security-dlg-rm-pages"), folio_i18n::tr!("data-security-dlg-rm-pages-rest"), ""),
                            (IconName::Image, folio_i18n::tr!("data-security-dlg-rm-attach"), folio_i18n::tr!("data-security-dlg-rm-attach-rest"), ""),
                            (IconName::Users, folio_i18n::tr!("data-security-dlg-rm-anyone"), folio_i18n::tr!("data-security-dlg-rm-anyone-rest"), ""),
                            (IconName::KeyRound, folio_i18n::tr!("data-security-dlg-rm-key"), folio_i18n::tr!("data-security-dlg-rm-key-rest"), ""),
                        ];
                        for (i, (ic, bold, rest, _)) in items.into_iter().enumerate() {
                            if i > 0 {
                                list = list.child(div().h_px().w_full().bg(t.danger_border));
                            }
                            list = list.child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(t.space_2_5)
                                    .px(t.space_3)
                                    .py(t.space_2_5)
                                    .text_size(t.text_sm)
                                    .line_height(gpui::relative(t.line_normal))
                                    .text_color(t.text)
                                    .child(Icon::new(ic).size(t.icon_md).color(t.danger))
                                    .child(div().flex_1().child(div().font_weight(FontWeight::SEMIBOLD).child(bold.to_string())).child(rest.to_string())),
                            );
                        }
                        dlg = dlg
                            .child(list)
                            .child(label(folio_i18n::tr!("data-security-dlg-type-pw")))
                            .child(self.f_cur.clone())
                            .child(CheckRow::new("dlg-ack", self.ack, folio_i18n::tr!("data-security-dlg-ack")).on_change(
                                cx.listener_for_ack(),
                            ));
                    }
                    DialogKind::ChangePassword => {
                        let (new, rep) = (self.f_new.read(cx).value().to_string(), self.f_rep.read(cx).value().to_string());
                        let (new, rep) = (Zeroizing::new(new), Zeroizing::new(rep));
                        let s = strength(&new);
                        let same = !new.is_empty() && new.as_str() == self.f_cur.read(cx).value();
                        dlg = dlg
                            .child(label(folio_i18n::tr!("data-security-dlg-cur-pw")))
                            .child(self.f_cur.clone())
                            .child(label(folio_i18n::tr!("data-security-dlg-new-pw")))
                            .child(self.f_new.clone())
                            .child(StrengthMeter::new("dlg-meter", s.level(), s.label()))
                            .child(label(folio_i18n::tr!("data-security-dlg-rep-new-pw")))
                            .child(self.f_rep.clone())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.space_1_5)
                                    .text_size(t.text_xs)
                                    .text_color(if same { t.danger_text } else { t.text_faint })
                                    .child(Icon::new(IconName::Info).size(t.icon_xs).color(if same { t.danger } else { t.text_faint }))
                                    .child(if same {
                                        folio_i18n::tr!("data-security-dlg-must-differ")
                                    } else if !rep.is_empty() && *new != *rep {
                                        folio_i18n::tr!("data-security-dlg-no-match")
                                    } else {
                                        folio_i18n::tr!("data-security-dlg-must-differ")
                                    }),
                            );
                    }
                    DialogKind::Encrypt => {
                        let (new, _rep) = (self.f_new.read(cx).value().to_string(), ());
                        let new = Zeroizing::new(new);
                        let s = strength(&new);
                        dlg = dlg
                            .child(label(folio_i18n::tr!("data-security-dlg-pw")))
                            .child(self.f_new.clone())
                            .child(StrengthMeter::new("dlg-meter", s.level(), s.label()))
                            .child(label(folio_i18n::tr!("data-security-dlg-rep-pw")))
                            .child(self.f_rep.clone())
                            .child(
                                Callout::new()
                                    .tone(CalloutTone::Warning)
                                    .icon(IconName::TriangleAlert)
                                    .text(folio_i18n::tr!("data-security-dlg-cant-recover")),
                            )
                            .children(self.synced.then(|| {
                                CheckRow::new("dlg-reseal", self.reseal, folio_i18n::tr!("data-security-dlg-reseal")).on_change(cx.listener_for_reseal())
                            }));
                    }
                    DialogKind::QuickUnlock => {
                        let m = self.quick_method;
                        dlg = dlg
                            .child(Callout::new().tone(if m == crate::quick_unlock::Method::Keyring { CalloutTone::Warning } else { CalloutTone::Info }).text(crate::wording::quick_detail(m)))
                            .child(
                                div()
                                    .text_size(t.text_xs)
                                    .text_color(t.text_faint)
                                    .child(folio_i18n::tr!("data-security-dlg-quick-note")),
                            )
                            .child(label(folio_i18n::tr!("data-security-dlg-nb-pw")))
                            .child(self.f_cur.clone());
                    }
                    _ => {
                        dlg = dlg
                            .child(
                                Callout::new()
                                    .tone(CalloutTone::Info)
                                    .text(folio_i18n::tr!("data-security-dlg-old-key")),
                            )
                            .child(label(folio_i18n::tr!("data-security-dlg-type-pw")))
                            .child(self.f_cur.clone());
                    }
                }
                if let Some(e) = self.error.clone() {
                    dlg = dlg.child(error(e));
                }
                let go_label = match self.kind {
                    DialogKind::RemovePassword => folio_i18n::tr!("data-security-dlg-go-remove"),
                    DialogKind::ChangePassword => folio_i18n::tr!("data-security-dlg-change-title"),
                    DialogKind::Encrypt => folio_i18n::tr!("data-security-dlg-encrypt-title"),
                    DialogKind::QuickUnlock => folio_i18n::tr!("data-security-dlg-go-quick"),
                    _ => folio_i18n::tr!("data-security-dlg-go-genkey"),
                };
                let mut go = Button::new("dlg-go", go_label).disabled(!ok || busy).on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
                go = if self.kind == DialogKind::RemovePassword { go.danger() } else { go.primary() };
                dlg = dlg.action(cancel_btn).action(go);
            }
            Phase::Releasing | Phase::Progress | Phase::Working => {
                let waiting_text = crate::wording::quick_waiting(self.quick_method);
                let steps: [SharedString; 3] = if self.kind == DialogKind::QuickUnlock {
                    [waiting_text.into(), "".into(), "".into()]
                } else if self.kind == DialogKind::Encrypt {
                    [folio_i18n::tr!("data-security-dlg-step-enc-db").into(), folio_i18n::tr!("data-security-dlg-step-enc-att").into(), folio_i18n::tr!("data-security-dlg-step-del-plain").into()]
                } else if self.kind == DialogKind::RemovePassword {
                    [folio_i18n::tr!("data-security-dlg-step-dec-db").into(), folio_i18n::tr!("data-security-dlg-step-dec-att").into(), folio_i18n::tr!("data-security-dlg-step-rm-pw").into()]
                } else {
                    [folio_i18n::tr!("data-security-dlg-step-mk-key").into(), "".into(), "".into()]
                };
                let bar = pulse(div().w_full().child(ProgressBar::new(1.0).tone(if danger { Tone::Danger } else { Tone::Accent })), "dlg-bar", &t, 0.35);
                dlg = dlg.child(bar).children(steps.into_iter().filter(|s| !s.is_empty()).map(|s| {
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .text_size(t.text_md)
                        .text_color(t.text_secondary)
                        .child(Icon::new(IconName::Circle).size(t.icon_xs).color(t.text_faint))
                        .child(s)
                }));
                if !matches!(self.kind, DialogKind::RecoveryAfterEncrypt | DialogKind::QuickUnlock) {
                    dlg = dlg.child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("data-security-dlg-cant-close")));
                }
            }
            Phase::Done => {
                if self.kind == DialogKind::Encrypt {
                    dlg = dlg
                        .action(Button::new("dlg-later", folio_i18n::tr!("data-security-dlg-later")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                        .action(
                            Button::new("dlg-mk-key", folio_i18n::tr!("data-security-dlg-mk-key"))
                                .primary()
                                .icon(IconName::KeyRound)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(DialogEvent::OpenDialog(DialogKind::RecoveryAfterEncrypt)))),
                        );
                } else {
                    dlg = dlg.action(
                        Button::new("dlg-done", if matches!(self.kind, DialogKind::ChangePassword | DialogKind::QuickUnlock) { folio_i18n::tr!("common-done") } else { folio_i18n::tr!("data-security-dlg-understood") })
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    );
                }
            }
            Phase::Key => {
                if let Some(key) = self.key.clone() {
                    let (k1, k2) = (key.clone(), key.clone());
                    let (name, created) = (self.name.clone(), self.created_ms);
                    let panel = recovery_ui::key_panel(
                        "dlg-key",
                        &key,
                        self.key_epoch,
                        self.copied,
                        {
                            let this = cx.entity();
                            move |_, _, cx| {
                                let (n, k) = (name.clone(), k1.clone());
                                this.update(cx, |_, cx| {
                                    recovery_ui::save_pdf(cx, n, created, k, |this: &mut SecDialog, res, cx| {
                                        match res {
                                            Ok(Some(p)) => this.note = Some(folio_i18n::tr!("data-security-dlg-pdf-saved", path = p.display().to_string().as_str()).into()),
                                            Ok(None) => {}
                                            Err(e) => this.note = Some(e.into()),
                                        }
                                        cx.notify();
                                    })
                                });
                            }
                        },
                        {
                            let this = cx.entity();
                            move |_, _, cx| {
                                recovery_ui::copy_key(cx, &k2);
                                this.update(cx, |this, cx| {
                                    this.copied = true;
                                    cx.notify();
                                });
                            }
                        },
                        &t,
                    );
                    dlg = dlg.child(panel);
                }
                if let Some(n) = self.note.clone() {
                    dlg = dlg.child(div().text_size(t.text_xs).text_color(t.text_muted).child(n));
                }
                dlg = dlg
                    .child(CheckRow::new("dlg-saved", self.key_saved, folio_i18n::tr!("data-security-dlg-saved")).on_change(cx.listener_for_saved()))
                    .action(Button::new("dlg-key-done", folio_i18n::tr!("common-done")).primary().disabled(!self.key_saved).on_click(cx.listener(|this, _, _, cx| {
                        if this.key_saved {
                            this.close(cx);
                        }
                    })));
            }
        }
        dlg.into_any_element()
    }
}

/// Small helpers so the check rows can be wired without repeating closures.
trait ListenerExt {
    fn listener_for_ack(&self) -> Box<dyn Fn(bool, &mut Window, &mut gpui::App) + 'static>;
    fn listener_for_saved(&self) -> Box<dyn Fn(bool, &mut Window, &mut gpui::App) + 'static>;
    fn listener_for_reseal(&self) -> Box<dyn Fn(bool, &mut Window, &mut gpui::App) + 'static>;
}

impl ListenerExt for Context<'_, SecDialog> {
    fn listener_for_ack(&self) -> Box<dyn Fn(bool, &mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |v, _, cx| {
            me.update(cx, |this, cx| {
                this.ack = v;
                cx.notify();
            })
        })
    }
    fn listener_for_reseal(&self) -> Box<dyn Fn(bool, &mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |v, _, cx| {
            me.update(cx, |this, cx| {
                this.reseal = v;
                cx.notify();
            })
        })
    }
    fn listener_for_saved(&self) -> Box<dyn Fn(bool, &mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |v, _, cx| {
            me.update(cx, |this, cx| {
                this.key_saved = v;
                cx.notify();
            })
        })
    }
}
