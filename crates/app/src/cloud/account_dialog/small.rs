//! The small dialogs Ajustes opens: confirm the password, change it, make a new recovery key, add a passkey.

use std::sync::Arc;
use web_time::Duration;

use anyhow::Result;
use folio_i18n::tr;
use folio_sync::account::{Account, AccountError};
use folio_ui::forms::CheckRow;
use folio_ui::motion::Presence;
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::surfaces::CalloutTone;
use folio_ui::tokens;
use futures::StreamExt as _;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Render, SharedString, Subscription, Task, Window, div};
use zeroize::Zeroizing;

use super::errors::{Shown, shown};
use super::parts;
use super::passkey::{self, Way};
use crate::cloud::{Cloud, Session};
use crate::field::{FieldEvent, TextField};
use crate::recovery_ui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Confirm,
    ChangePassword,
    NewKey,
    AddPasskey,
}

pub enum SmallEvent {
    /// The password was right.
    Confirmed,
    PasswordChanged,
    Closed,
}

pub struct SmallDialog {
    kind: Kind,
    cloud: Entity<Cloud>,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    window: isize,
    turn: usize,
    pw: Entity<TextField>,
    new1: Entity<TextField>,
    new2: Entity<TextField>,
    /// The passkey needs the password first (it was last given more than ten minutes ago).
    ask_password: bool,
    key: Option<Zeroizing<String>>,
    saved: bool,
    copied: bool,
    note: Option<SharedString>,
    /// The passkey just made: whether it opens the keys elsewhere.
    made: Option<bool>,
    page: bool,
    page_failed: bool,
    url: Option<String>,
    error: Option<Shown>,
    busy: bool,
    task: Option<Task<()>>,
    opener: Option<Task<()>>,
    _clock: Task<()>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SmallEvent> for SmallDialog {}

impl SmallDialog {
    pub fn new(kind: Kind, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let pw = cx.new(|cx| TextField::secret("acct2-pw", "", cx));
        let new1 = cx.new(|cx| TextField::secret("acct2-new1", &tr!("cloud-acct-pw-min"), cx));
        let new2 = cx.new(|cx| TextField::secret("acct2-new2", "", cx));
        let subs = [&pw, &new1, &new2]
            .map(|f| {
                cx.subscribe(f, |this: &mut Self, _, ev: &FieldEvent, cx| match ev {
                    FieldEvent::Submit => this.forward(cx),
                    FieldEvent::Escape => this.escape(cx),
                    FieldEvent::Changed => {
                        this.error = this.error.take().filter(Shown::waiting);
                        cx.notify();
                    }
                })
            })
            .into();
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let gone = this.update(cx, |this, cx| {
                    if matches!(this.error, Some(Shown::Wait(_))) {
                        cx.notify();
                    }
                });
                if gone.is_err() {
                    break;
                }
            }
        });
        Self {
            kind,
            cloud,
            presence,
            focus: cx.focus_handle(),
            before: None,
            focus_request: true,
            window: 0,
            turn: 0,
            pw,
            new1,
            new2,
            ask_password: false,
            key: None,
            saved: false,
            copied: false,
            note: None,
            made: None,
            page: false,
            page_failed: false,
            url: None,
            error: None,
            busy: false,
            task: None,
            opener: None,
            _clock: clock,
            _subs: subs,
        }
    }

    pub fn refocus(&mut self, cx: &mut Context<Self>) {
        self.focus_request = true;
        cx.notify();
    }

    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        cx: &mut Context<Self>,
        fut: impl FnOnce(Arc<Account>) -> std::pin::Pin<Box<dyn Future<Output = Result<T>> + Send>>,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(a) = self.cloud.read(cx).account() else {
            self.error = Some(Shown::text(tr!("cloud-acct-err-session")));
            return cx.notify();
        };
        self.busy = true;
        self.error = None;
        let fut = fut(a);
        let job = self.cloud.update(cx, |c, cx| c.run(fut, cx));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = job.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.url = None;
                match r {
                    Ok(v) => done(this, v, cx),
                    Err(e) => {
                        crate::diag::warn("cloud: an account change failed", &[("step", what.into()), ("error", crate::diag::err(&e))]);
                        this.failed(&e, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        self.focus_request = true;
        match e.downcast_ref() {
            Some(AccountError::WrongPassword { .. }) => self.pw.update(cx, |f, cx| {
                f.fail(cx);
                f.select_all(cx);
            }),
            Some(AccountError::ConfirmPassword) if self.kind == Kind::AddPasskey => {
                self.ask_password = true;
                return;
            }
            Some(AccountError::PasskeyFailed) if passkey::HAS_PAGE && !self.page => self.page_failed = true,
            _ => {}
        }
        self.error = Some(shown(e));
    }

    fn can_go(&self, cx: &gpui::App) -> bool {
        if self.busy || !self.presence.is_open() || self.error.as_ref().is_some_and(Shown::waiting) {
            return false;
        }
        let pw = !self.pw.read(cx).is_empty();
        match self.kind {
            Kind::NewKey if self.key.is_some() => self.saved,
            Kind::Confirm | Kind::NewKey => pw,
            Kind::ChangePassword => pw && !self.same(cx) && parts::new_password_ok(&self.new1, &self.new2, cx),
            Kind::AddPasskey => pw || !self.ask_password || self.made.is_some(),
        }
    }

    fn same(&self, cx: &gpui::App) -> bool {
        let pw = self.pw.read(cx).value();
        !pw.is_empty() && pw == self.new1.read(cx).value()
    }

    fn forward(&mut self, cx: &mut Context<Self>) {
        if self.kind == Kind::ChangePassword && !self.pw.read(cx).is_empty() && (self.new1.read(cx).is_empty() || self.new2.read(cx).is_empty()) {
            // On to the next field.
            self.focus_request = true;
            return cx.notify();
        }
        if !self.can_go(cx) {
            return;
        }
        let pw = parts::secret(&self.pw, cx);
        match self.kind {
            Kind::Confirm => self.run(
                "confirm the password",
                cx,
                move |a| Box::pin(async move { a.confirm_password(pw.as_bytes()).await }),
                |this, (), cx| {
                    this.close(cx);
                    cx.emit(SmallEvent::Confirmed);
                },
            ),
            Kind::ChangePassword => {
                let new = parts::secret(&self.new1, cx);
                self.run(
                    "change the password",
                    cx,
                    move |a| {
                        Box::pin(async move {
                            a.confirm_password(pw.as_bytes()).await?;
                            a.reset_password(new.as_bytes()).await
                        })
                    },
                    |this, (), cx| {
                        this.close(cx);
                        cx.emit(SmallEvent::PasswordChanged);
                    },
                );
            }
            Kind::NewKey if self.key.is_some() => self.close(cx),
            Kind::NewKey => self.run(
                "make a new recovery key",
                cx,
                move |a| {
                    Box::pin(async move {
                        a.confirm_password(pw.as_bytes()).await?;
                        Ok(Zeroizing::new(a.new_recovery_key().await?.to_text().to_string()))
                    })
                },
                |this, key, cx| {
                    this.wipe(cx);
                    this.key = Some(key);
                    this.turn += 1;
                    this.focus_request = true;
                    this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                },
            ),
            Kind::AddPasskey if self.made.is_some() => self.close(cx),
            Kind::AddPasskey if self.ask_password => self.run(
                "confirm the password",
                cx,
                move |a| Box::pin(async move { a.confirm_password(pw.as_bytes()).await }),
                |this, (), cx| {
                    this.ask_password = false;
                    this.wipe(cx);
                    this.add_passkey(this.page, cx);
                },
            ),
            Kind::AddPasskey => self.add_passkey(self.page, cx),
        }
    }

    fn add_passkey(&mut self, page: bool, cx: &mut Context<Self>) {
        let Some(a) = self.cloud.read(cx).account() else { return };
        let way = Way::pick(page);
        self.page = way.is_page();
        self.page_failed = false;
        let (job, mut pages) = passkey::add(way, self.window, a, parts::device_label());
        self.opener = Some(cx.spawn(async move |this, cx| {
            while let Some(url) = pages.next().await {
                this.update(cx, |this, cx| {
                    passkey::open(cx, &url);
                    this.url = Some(url);
                    cx.notify();
                })
                .ok();
            }
        }));
        self.run("add a passkey", cx, |_| job, |this, opens_keys, _| {
            this.made = Some(opens_keys);
            this.focus_request = true;
        });
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        // A key just made that nobody saved would be lost.
        if self.key.is_none() || self.saved {
            self.close(cx);
        }
    }

    fn wipe(&mut self, cx: &mut Context<Self>) {
        for f in [&self.pw, &self.new1, &self.new2] {
            f.update(cx, |f, cx| f.clear(cx));
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.opener = None;
        self.busy = false;
        self.wipe(cx);
        self.key = None;
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(SmallEvent::Closed)).ok();
        }));
        cx.notify();
    }

    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.before.is_none() {
            self.before = window.focused(cx);
        }
        let typed = |f: &Entity<TextField>, cx: &Context<Self>| !f.read(cx).is_empty();
        let f = match self.kind {
            Kind::NewKey if self.key.is_some() => return window.focus(&self.focus, cx),
            Kind::AddPasskey if !self.ask_password => return window.focus(&self.focus, cx),
            Kind::ChangePassword if typed(&self.pw, cx) && self.error.is_none() => if typed(&self.new1, cx) { &self.new2 } else { &self.new1 },
            _ => &self.pw,
        };
        f.update(cx, |f, cx| f.focus(window, cx));
    }
}

impl Render for SmallDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = parts::passkey_window(window);
        if !self.presence.is_open()
            && let Some(f) = self.before.take()
        {
            window.focus(&f, cx);
        }
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if self.focus_request && self.presence.is_open() {
            self.focus_request = false;
            self.take_focus(window, cx);
        }
        let t = tokens(cx).clone();
        let (icon, title, sub) = match self.kind {
            Kind::Confirm => (IconName::Lock, tr!("cloud-acct-confirm-title"), tr!("cloud-acct-confirm-sub")),
            Kind::ChangePassword => (IconName::Lock, tr!("cloud-acct-change-title"), tr!("cloud-acct-change-sub")),
            Kind::NewKey if self.key.is_some() => (IconName::KeyRound, tr!("cloud-acct-key-title"), tr!("cloud-acct-key-sub")),
            Kind::NewKey => (IconName::KeyRound, tr!("cloud-acct-newkey-title"), tr!("cloud-acct-newkey-sub")),
            Kind::AddPasskey if self.ask_password => (IconName::Lock, tr!("cloud-acct-confirm-title"), tr!("cloud-acct-confirm-sub")),
            Kind::AddPasskey => (IconName::KeyRound, tr!("cloud-acct-addpk-title"), tr!("cloud-acct-passkey-sub")),
        };
        let mut dlg = Dialog::new(title).subtitle(sub).icon(icon, false).layer(true).leaving(!self.presence.is_open()).epoch(self.presence.epoch()).step(self.turn, true);
        let mut go = tr!("cloud-acct-confirm-go");
        let mut error = self.error.as_ref().and_then(Shown::now).map(|e| parts::error(e, cx));
        match self.kind {
            Kind::NewKey if self.key.is_some() => {
                go = tr!("common-done");
                if let Some(key) = self.key.clone() {
                    let (k1, k2) = (key.clone(), key.clone());
                    let email = match self.cloud.read(cx).session() {
                        Session::In(a) => a.email.clone(),
                        _ => String::new(),
                    };
                    dlg = dlg.child(recovery_ui::key_panel(
                        "acct2-key",
                        &key,
                        1,
                        self.copied,
                        cx.listener(move |_, _, _, cx| {
                            recovery_ui::save_account_pdf(cx, email.clone(), k1.clone(), |this: &mut Self, res, cx| {
                                match res {
                                    Ok(Some(p)) => this.note = Some(tr!("cloud-acct-key-pdf-saved", name = p.file_name().unwrap_or_default().to_string_lossy().as_ref()).into()),
                                    Ok(None) => {}
                                    Err(e) => this.note = Some(e.into()),
                                }
                                cx.notify();
                            });
                        }),
                        cx.listener(move |this, _, _, cx| {
                            recovery_ui::copy_key(cx, &k2);
                            this.copied = true;
                            cx.notify();
                        }),
                        &t,
                    ));
                }
                let me = cx.entity();
                dlg = dlg.children(self.note.clone().map(|n| parts::note(n, cx))).child(CheckRow::new("acct2-saved", self.saved, tr!("cloud-acct-key-saved")).on_change(move |v, _, cx| {
                    me.update(cx, |this, cx| {
                        this.saved = v;
                        this.focus_request = true;
                        cx.notify();
                    })
                }));
            }
            Kind::Confirm | Kind::NewKey => {
                if self.kind == Kind::NewKey {
                    go = tr!("cloud-acct-newkey-go");
                }
                dlg = dlg.child(parts::label(tr!("cloud-acct-pw-title"), cx)).child(self.pw.clone());
            }
            Kind::ChangePassword => {
                go = tr!("cloud-acct-save-pw");
                dlg = dlg
                    .child(parts::label(tr!("cloud-acct-change-current"), cx))
                    .child(self.pw.clone())
                    .children(if self.pw.read(cx).is_invalid() { error.take() } else { None })
                    .children(parts::new_password(tr!("cloud-acct-change-new").into(), &self.new1, &self.new2, cx))
                    .child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(tr!("cloud-acct-pw-warning")));
                if self.same(cx) {
                    dlg = dlg.child(parts::error(tr!("cloud-acct-change-same").into(), cx));
                }
            }
            Kind::AddPasskey if self.ask_password => dlg = dlg.child(parts::label(tr!("cloud-acct-pw-title"), cx)).child(self.pw.clone()),
            Kind::AddPasskey => {
                go = if self.made.is_some() { tr!("common-done") } else { tr!("cloud-acct-passkey-create") };
                if self.busy {
                    let mut row = div().flex().items_center().child(parts::waiting(if self.page { tr!("cloud-acct-passkey-browser") } else { tr!("cloud-acct-passkey-system") }, cx));
                    if let Some(url) = self.url.clone() {
                        row = row.child(parts::gap()).child(parts::link("acct2-reopen", tr!("cloud-acct-passkey-reopen"), false, move |_, _, cx| crate::kinds::open_url(cx, &url)));
                    }
                    dlg = dlg.child(row);
                }
                if let Some(opens_keys) = self.made {
                    dlg = dlg.child(parts::good(tr!("cloud-acct-passkey-created"), cx));
                    if !opens_keys {
                        dlg = dlg.child(parts::note(tr!("cloud-acct-passkey-no-keys"), cx));
                    }
                }
            }
        }
        dlg = dlg.children(error);
        if self.key.is_none() && self.made.is_none() {
            dlg = dlg.action(Button::new("acct2-cancel", tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx))));
        }
        if self.page_failed {
            dlg = dlg.action(Button::new("acct2-page", tr!("cloud-acct-passkey-in-browser")).on_click(cx.listener(|this, _, _, cx| this.add_passkey(true, cx))));
        }
        let dlg = dlg.action(
            Button::new("acct2-go", go).primary().busy(self.busy && (self.kind != Kind::AddPasskey || self.ask_password)).disabled((!self.busy || self.kind == Kind::AddPasskey) && !self.can_go(cx)).on_click(cx.listener(|this, _, _, cx| this.forward(cx))),
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "enter" if this.focus.is_focused(window) => this.forward(cx),
                    "escape" => this.escape(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(dlg)
            .into_any_element()
    }
}
