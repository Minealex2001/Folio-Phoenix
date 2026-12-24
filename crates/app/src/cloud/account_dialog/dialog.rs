//! «Crear cuenta» and «Entrar en Folio Cloud»: one dialog, because each can turn into the other (an address
//! that has an account, or has none yet) without starting again.

use std::sync::Arc;
use web_time::{Duration, Instant};

use anyhow::Result;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_i18n::tr;
use folio_sync::account::{self, Account, AccountError, CodeChecked, Leaving, NewAccount, SignIn, SignedIn, Unlock};
use folio_sync::{LinkGuest, http_status};
use folio_ui::forms::{CheckRow, RadioCard};
use folio_ui::motion::{Edge, Presence, pulse, slide_in};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::{ProgressBar, Tone};
use folio_ui::surfaces::CalloutTone;
use folio_ui::tokens;
use futures::StreamExt as _;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Render, SharedString, Subscription, Task, Window, div, px};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use super::errors::{Shown, clock, shown};
use super::parts;
use super::passkey::{self, Pages, Way};
use crate::cloud::ui::AccountFlow;
use crate::cloud::Cloud;
use crate::field::{FieldEvent, TextField};
use crate::recovery_ui;

/// Another code can be asked for after this long.
const RESEND: Duration = Duration::from_secs(30);

pub enum AccountEvent {
    /// Sync the open notebook.
    Sync,
    /// «En Folio Cloud».
    Notebooks,
    /// Ask for the password, then add the passkey.
    ConfirmThenPasskey,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Email,
    Code,
    // Creating
    Password,
    Key,
    NoKey,
    Creating,
    Passkey,
    Created,
    // Signing in
    UsePasskey,
    Open,
    Device,
    NewPassword,
    /// The account is being deleted: keep it, or let it go.
    Going,
    Ready,
}

/// The passkey just made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    No,
    Yes { opens_keys: bool },
}

/// «Usar un equipo con sesión».
#[derive(Default)]
struct Guest {
    /// The task that waits or enters the code holds it.
    link: Arc<Mutex<Option<LinkGuest>>>,
    until: Option<Instant>,
    /// The other computer shows a code.
    shown: bool,
    /// It ended without opening: another code has to be asked for.
    over: bool,
}

pub struct AccountDialog {
    cloud: Entity<Cloud>,
    flow: AccountFlow,
    step: Step,
    /// Counts the steps shown, so each comes in from its side.
    turn: usize,
    forward: bool,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    window: isize,

    email: Entity<TextField>,
    code: Entity<TextField>,
    /// The encryption password of an account that exists.
    pw: Entity<TextField>,
    rec: Entity<TextField>,
    dev: Entity<TextField>,
    /// A new encryption password, twice.
    new1: Entity<TextField>,
    new2: Entity<TextField>,

    address: String,
    sent: Option<Instant>,
    resent: bool,
    bad_code: usize,
    fresh: Option<Arc<NewAccount>>,
    signed: Option<SignedIn>,
    /// When the account goes, and the passkey that found out (if it was one).
    going: Option<(i64, Option<Leaving>)>,
    kept: bool,
    /// Over the first use: it ends by closing, and offers nothing else.
    in_flow: bool,
    key: Option<(Arc<RecoveryKey>, Zeroizing<String>)>,
    key_epoch: usize,
    saved: bool,
    copied: bool,
    note: Option<SharedString>,
    /// Why «Abre tus claves» is being asked, when it is not what was expected.
    why: Option<SharedString>,
    more: bool,
    by_key: bool,
    guest: Guest,
    /// A new password has to be chosen (after the recovery key).
    must_change: bool,
    made: Made,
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

impl EventEmitter<AccountEvent> for AccountDialog {}

impl AccountDialog {
    pub fn new(flow: AccountFlow, in_flow: bool, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let email = cx.new(|cx| TextField::plain("acct-email", &tr!("cloud-acct-email-hint"), cx).max_chars(254));
        let known = |c: &Cloud| c.email().or_else(|| c.going().map(|g| g.email.clone()));
        if let Some(e) = known(cloud.read(cx)).filter(|_| flow == AccountFlow::SignIn) {
            email.update(cx, |f, cx| f.set_value(&e, cx));
        }
        let code = cx.new(|cx| TextField::plain("acct-code", "", cx));
        let pw = cx.new(|cx| TextField::secret("acct-pw", "", cx));
        let rec = cx.new(|cx| TextField::plain("acct-rec", "XXXX-XXXX-XXXX-XXXX-…", cx).key_style());
        let dev = cx.new(|cx| TextField::plain("acct-dev", "XXXX-XXXX-XXXX", cx).key_style());
        let new1 = cx.new(|cx| TextField::secret("acct-new1", &tr!("cloud-acct-pw-min"), cx));
        let new2 = cx.new(|cx| TextField::secret("acct-new2", "", cx));
        let mut subs = Vec::new();
        for f in [&email, &code, &pw, &rec, &dev, &new1, &new2] {
            subs.push(cx.subscribe(f, |this, f, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.forward(cx),
                FieldEvent::Escape => this.escape(cx),
                FieldEvent::Changed => this.changed(&f, cx),
            }));
        }
        subs.push(cx.observe(&cloud, |_, _, cx| cx.notify()));
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        // Countdowns.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let gone = this.update(cx, |this, cx| {
                    if !this.busy && this.guest.until.is_some_and(|u| u <= Instant::now()) {
                        this.task = None;
                        this.guest_failed(&AccountError::LinkExpired.into(), cx);
                    }
                    if this.counting() {
                        cx.notify();
                    }
                });
                if gone.is_err() {
                    break;
                }
            }
        });
        Self {
            cloud,
            flow,
            step: Step::Email,
            turn: 0,
            forward: true,
            presence,
            focus: cx.focus_handle(),
            before: None,
            focus_request: true,
            window: 0,
            email,
            code,
            pw,
            rec,
            dev,
            new1,
            new2,
            address: String::new(),
            sent: None,
            resent: false,
            bad_code: 0,
            fresh: None,
            signed: None,
            in_flow,
            going: None,
            kept: false,
            key: None,
            key_epoch: 0,
            saved: false,
            copied: false,
            note: None,
            why: None,
            more: false,
            by_key: false,
            guest: Guest::default(),
            must_change: false,
            made: Made::No,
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

    /// Ask for the keyboard again (it was hidden behind the lock).
    pub fn refocus(&mut self, cx: &mut Context<Self>) {
        self.focus_request = true;
        cx.notify();
    }

    fn counting(&self) -> bool {
        matches!(self.error, Some(Shown::Wait(_))) || (self.step == Step::Code && self.sent.is_some()) || (self.step == Step::Device && self.guest.until.is_some())
    }

    // ---------------------------------------------------------------- moving

    fn go(&mut self, step: Step, forward: bool, cx: &mut Context<Self>) {
        self.step = step;
        self.turn += 1;
        self.forward = forward;
        self.error = None;
        self.focus_request = true;
        cx.notify();
    }

    fn stop(&mut self) {
        self.task = None;
        self.opener = None;
        self.busy = false;
        self.url = None;
    }

    /// Run `fut` on the cloud's runtime; leaving the step or closing the dialog cancels it.
    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        fut: impl Future<Output = Result<T>> + Send + 'static,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        self.error = None;
        let job = self.cloud.update(cx, |c, cx| c.run(fut, cx));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = job.await;
            if let Err(e) = &r {
                crate::diag::warn("cloud: a step of the account dialog failed", &[("step", what.into()), ("error", crate::diag::err(e))]);
            }
            this.update(cx, |this, cx| {
                this.busy = false;
                done(this, r, cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn fail(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        self.error = Some(shown(e));
        self.focus_request = true;
        cx.notify();
    }

    fn fail_in(&mut self, f: &Entity<TextField>, e: &anyhow::Error, cx: &mut Context<Self>) {
        f.update(cx, |f, cx| {
            f.fail(cx);
            f.select_all(cx);
        });
        self.fail(e, cx);
    }

    fn changed(&mut self, f: &Entity<TextField>, cx: &mut Context<Self>) {
        // The wait of too many tries stays while something is typed.
        if !self.error.as_ref().is_some_and(Shown::waiting) {
            self.error = None;
        }
        if *f == self.code {
            f.update(cx, |f, cx| f.keep_digits(parts::CODE_DIGITS, cx));
            self.resent = false;
            if self.step == Step::Code && self.can_go(cx) {
                self.check_code(cx);
            }
        } else if *f == self.rec {
            f.update(cx, |f, cx| f.regroup(parts::KEY_CHARS, cx));
        } else if *f == self.dev {
            f.update(cx, |f, cx| f.regroup(parts::LINK_CHARS, cx));
        }
        cx.notify();
    }

    fn blocked(&self) -> bool {
        self.busy || !self.presence.is_open() || self.error.as_ref().is_some_and(Shown::waiting)
    }

    /// Whether the main button of the step can be pressed.
    fn can_go(&self, cx: &gpui::App) -> bool {
        if self.blocked() {
            return false;
        }
        let full = |f: &Entity<TextField>, n: usize| f.read(cx).value().chars().filter(char::is_ascii_alphanumeric).count() == n;
        match self.step {
            Step::Email => parts::is_email(self.email.read(cx).value()),
            Step::Code => full(&self.code, parts::CODE_DIGITS) && !self.code.read(cx).is_invalid(),
            Step::Password | Step::NewPassword => parts::new_password_ok(&self.new1, &self.new2, cx),
            Step::Key => self.saved,
            Step::Creating => false,
            Step::Open if self.by_key => full(&self.rec, parts::KEY_CHARS),
            Step::Open => !self.pw.read(cx).is_empty(),
            Step::Device => self.guest.over || (self.guest.shown && full(&self.dev, parts::LINK_CHARS)),
            Step::NoKey | Step::Passkey | Step::Created | Step::UsePasskey | Step::Going | Step::Ready => true,
        }
    }

    /// Enter, or the main button.
    fn forward(&mut self, cx: &mut Context<Self>) {
        // From the password to its repetition.
        if matches!(self.step, Step::Password | Step::NewPassword) && self.new2.read(cx).is_empty() && !self.new1.read(cx).is_empty() {
            self.focus_request = true;
            cx.notify();
            return;
        }
        if !self.can_go(cx) {
            return;
        }
        match self.step {
            Step::Email => self.ask_code(false, cx),
            Step::Code => self.check_code(cx),
            Step::Password => self.show_key(cx),
            Step::Key => self.create(true, cx),
            Step::NoKey => self.go(Step::Key, false, cx),
            Step::Creating => {}
            Step::Passkey if self.made != Made::No => self.go(Step::Created, true, cx),
            Step::Passkey => self.add_passkey(self.page, cx),
            Step::Created if self.can_sync(cx) => {
                cx.emit(AccountEvent::Sync);
                self.close(cx);
            }
            Step::Created => self.close(cx),
            Step::UsePasskey => self.use_passkey(self.page, cx),
            Step::Open => self.open_keys(cx),
            Step::Device if self.guest.over => self.start_guest(cx),
            Step::Device => self.enter_code(cx),
            Step::NewPassword => self.save_password(cx),
            Step::Going => self.keep(cx),
            Step::Ready if self.in_flow => self.close(cx),
            Step::Ready => {
                cx.emit(AccountEvent::Notebooks);
                self.close(cx);
            }
        }
    }

    /// Esc: closes, except where something would be lost without a word.
    fn escape(&mut self, cx: &mut Context<Self>) {
        match self.step {
            Step::Creating => {}
            Step::NewPassword if self.must_change => {}
            Step::NoKey => self.go(Step::Key, false, cx),
            Step::Passkey => {
                self.stop();
                self.go(Step::Created, true, cx);
            }
            _ => self.close(cx),
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.stop();
        self.drop_guest(cx);
        // A session that never opened its keys is of no use to anyone.
        let leaving = self.going.take().and_then(|g| g.1);
        let signed = self.signed.take();
        if signed.is_some() || leaving.is_some() {
            self.cloud.update(cx, |c, cx| {
                c.run(
                    async move {
                        if let Some(s) = signed {
                            s.sign_out().await;
                        }
                        if let Some(l) = leaving {
                            l.sign_out().await;
                        }
                        Ok(())
                    },
                    cx,
                )
                .detach();
            });
        }
        self.wipe(cx);
        self.key = None;
        self.fresh = None;
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(AccountEvent::Closed)).ok();
        }));
        cx.notify();
    }

    fn wipe(&mut self, cx: &mut Context<Self>) {
        for f in [&self.code, &self.pw, &self.rec, &self.dev, &self.new1, &self.new2] {
            f.update(cx, |f, cx| f.clear(cx));
        }
    }

    // ---------------------------------------------------------------- the address and its code

    fn ask_code(&mut self, again: bool, cx: &mut Context<Self>) {
        self.address = self.email.read(cx).value().trim().to_string();
        let (base, email) = (self.cloud.read(cx).server().base().to_string(), self.address.clone());
        self.resent = false;
        self.run("ask for a code", async move { account::request_code(&base, &email).await }, cx, move |this, r, cx| match r {
            Ok(()) => {
                this.sent = Some(Instant::now());
                this.resent = again;
                this.code.update(cx, |f, cx| f.clear(cx));
                if again {
                    this.focus_request = true;
                } else {
                    this.go(Step::Code, true, cx);
                }
            }
            Err(e) => this.fail(&e, cx),
        });
    }

    fn check_code(&mut self, cx: &mut Context<Self>) {
        let c = self.cloud.read(cx);
        let (base, place, email) = (c.server().base().to_string(), c.place(), self.address.clone());
        let code = parts::secret(&self.code, cx);
        self.run("check the code", async move { account::check_code(&base, &email, &code, &place, &parts::device_label()).await }, cx, |this, r, cx| match r {
            Ok(CodeChecked::New(n)) => {
                this.why = (this.flow == AccountFlow::SignIn).then(|| tr!("cloud-acct-pw-new-account").into());
                this.flow = AccountFlow::Create;
                this.fresh = Some(Arc::new(n));
                this.go(Step::Password, true, cx);
            }
            Ok(CodeChecked::Ready(s)) => {
                this.why = (this.flow == AccountFlow::Create).then(|| tr!("cloud-acct-open-sub-exists").into());
                this.flow = AccountFlow::SignIn;
                this.signed = Some(s);
                this.go(Step::Open, true, cx);
            }
            Err(e) => {
                if e.downcast_ref::<AccountError>().is_some_and(|e| matches!(e, AccountError::WrongCode | AccountError::CodeGone)) {
                    this.bad_code += 1;
                    let f = this.code.clone();
                    this.fail_in(&f, &e, cx);
                } else {
                    this.fail(&e, cx);
                }
            }
        });
    }

    // ---------------------------------------------------------------- creating

    fn show_key(&mut self, cx: &mut Context<Self>) {
        if self.key.is_none() {
            let k = RecoveryKey::generate();
            let text = Zeroizing::new(k.to_text().to_string());
            self.key = Some((Arc::new(k), text));
            self.key_epoch += 1;
        }
        self.go(Step::Key, true, cx);
    }

    fn create(&mut self, with_key: bool, cx: &mut Context<Self>) {
        let Some(n) = self.fresh.clone() else { return };
        let key = self.key.as_ref().filter(|_| with_key).map(|k| k.0.clone());
        let pw = parts::secret(&self.new1, cx);
        self.go(Step::Creating, true, cx);
        self.run("create the account", async move { n.create(pw.as_bytes(), key.as_deref()).await }, cx, |this, r, cx| match r {
            Ok(a) => {
                this.wipe(cx);
                this.key = None;
                this.fresh = None;
                this.cloud.update(cx, |c, cx| c.signed_in(a, cx));
                this.page = false;
                this.go(if this.passkeys(cx) { Step::Passkey } else { Step::Created }, true, cx);
            }
            // It was made (from another computer, or the answer was lost): it opens with its password.
            Err(e) if e.downcast_ref() == Some(&AccountError::AccountExists) => {
                this.wipe(cx);
                this.key = None;
                this.fresh = None;
                this.flow = AccountFlow::SignIn;
                this.go(Step::Email, false, cx);
                this.error = Some(shown(&AccountError::AccountExists.into()));
            }
            Err(e) => {
                this.go(Step::Key, false, cx);
                this.fail(&e, cx);
            }
        });
    }

    /// Whether the server's passkeys can be used here.
    fn passkeys(&self, cx: &App) -> bool {
        folio_sync::passkey::usable(self.cloud.read(cx).server().base())
    }

    pub fn add_passkey(&mut self, page: bool, cx: &mut Context<Self>) {
        let Some(a) = self.cloud.read(cx).account() else { return };
        let way = Way::pick(page);
        self.page = way.is_page();
        let (job, pages) = passkey::add(way, self.window, a, parts::device_label());
        self.follow(pages, cx);
        self.run("add a passkey", job, cx, |this, r, cx| {
            this.url = None;
            match r {
                Ok(opens_keys) => {
                    this.made = Made::Yes { opens_keys };
                    this.focus_request = true;
                }
                Err(e) if matches!(e.downcast_ref(), Some(AccountError::ConfirmPassword)) => cx.emit(AccountEvent::ConfirmThenPasskey),
                Err(e) => this.passkey_failed(&e, cx),
            }
        });
    }

    fn passkey_failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        self.page_failed = passkey::HAS_PAGE && !self.page && matches!(e.downcast_ref(), Some(AccountError::PasskeyFailed));
        self.fail(e, cx);
    }

    /// Open in the browser what the passkey job asks for.
    fn follow(&mut self, mut pages: Pages, cx: &mut Context<Self>) {
        self.url = None;
        self.page_failed = false;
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
    }

    fn can_sync(&self, cx: &gpui::App) -> bool {
        !self.in_flow && self.cloud.read(cx).open_notebook().is_some_and(|n| n.cloud.is_none())
    }

    // ---------------------------------------------------------------- signing in

    fn use_passkey(&mut self, page: bool, cx: &mut Context<Self>) {
        let way = Way::pick(page);
        self.page = way.is_page();
        if self.step != Step::UsePasskey {
            self.go(Step::UsePasskey, true, cx);
        }
        let c = self.cloud.read(cx);
        let (job, pages) = passkey::sign_in(way, self.window, c.server().base().to_string(), c.place(), parts::device_label());
        self.follow(pages, cx);
        self.run("sign in with a passkey", job, cx, |this, r, cx| {
            this.url = None;
            match r {
                Ok(s) => this.passkey_opened(s, cx),
                Err(e) => this.passkey_failed(&e, cx),
            }
        });
    }

    fn passkey_opened(&mut self, s: SignIn, cx: &mut Context<Self>) {
        match s {
            SignIn::Open(a) => self.opened(a, Step::Ready, cx),
            SignIn::Locked(s) => {
                self.address = s.email.clone();
                self.signed = Some(s);
                self.why = Some(tr!("cloud-acct-open-sub-passkey").into());
                self.go(Step::Open, true, cx);
            }
            SignIn::Deleting(l) => {
                self.address = l.email().to_string();
                self.going = Some((l.at_ms, Some(l)));
                self.go(Step::Going, true, cx);
            }
        }
    }

    /// «Conservar la cuenta», then on with what was being done.
    fn keep(&mut self, cx: &mut Context<Self>) {
        let Some((at_ms, leaving)) = &mut self.going else { return };
        let at_ms = *at_ms;
        if let Some(l) = leaving.take() {
            // If it fails its session is of no more use: the passkey can be used again.
            return self.run("keep the account", async move { l.keep().await }, cx, move |this, r, cx| match r {
                Ok(s) => {
                    this.kept = true;
                    this.passkey_opened(s, cx);
                }
                Err(e) => {
                    this.go(Step::Email, false, cx);
                    this.fail(&e, cx);
                }
            });
        }
        let Some(s) = self.signed.clone() else { return };
        self.run("keep the account", async move { s.keep().await }, cx, move |this, r, cx| match r {
            Ok(()) => {
                this.kept = true;
                crate::diag::info("cloud: account kept", &[("days_left", ((at_ms - crate::keys::now_ms()) / 86_400_000).into())]);
                this.open_keys(cx);
            }
            Err(e) => this.fail(&e, cx),
        });
    }

    /// The account is open on this computer.
    fn opened(&mut self, a: Account, then: Step, cx: &mut Context<Self>) {
        self.signed = None;
        self.wipe(cx);
        self.cloud.update(cx, |c, cx| c.signed_in(a, cx));
        self.go(then, true, cx);
    }

    fn open_keys(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.signed.clone() else { return };
        if self.by_key {
            let Ok(k) = RecoveryKey::parse(&parts::secret(&self.rec, cx)) else {
                let f = self.rec.clone();
                return self.fail_in(&f, &AccountError::WrongRecoveryKey.into(), cx);
            };
            self.run("open with the recovery key", async move { s.unlock(Unlock::Recovery(&k)).await }, cx, |this, r, cx| match r {
                Ok(a) => {
                    this.must_change = true;
                    this.opened(a, Step::NewPassword, cx);
                }
                Err(e) => this.keys_failed(true, &e, cx),
            });
        } else {
            let pw = parts::secret(&self.pw, cx);
            self.run("open with the password", async move { s.unlock(Unlock::Password(pw.as_bytes())).await }, cx, |this, r, cx| match r {
                Ok(a) => this.opened(a, Step::Ready, cx),
                Err(e) => this.keys_failed(false, &e, cx),
            });
        }
    }

    fn keys_failed(&mut self, by_key: bool, e: &anyhow::Error, cx: &mut Context<Self>) {
        match e.downcast_ref() {
            Some(AccountError::Deleting { at_ms }) => {
                self.going = Some((*at_ms, None));
                self.go(Step::Going, true, cx);
            }
            // Kept, but the keys did not open: back where they are asked for.
            _ if self.step == Step::Going => {
                self.go(Step::Open, false, cx);
                self.fail(e, cx);
            }
            Some(AccountError::WrongPassword { .. } | AccountError::WrongRecoveryKey) => {
                let f = if by_key { self.rec.clone() } else { self.pw.clone() };
                self.fail_in(&f, e, cx);
            }
            // The session of the mailed code is over: start again from the address.
            _ if http_status(e) == Some(401) => {
                self.signed = None;
                self.go(Step::Email, false, cx);
                self.fail(e, cx);
            }
            _ => self.fail(e, cx),
        }
    }

    fn save_password(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.cloud.read(cx).account() else { return };
        let pw = parts::secret(&self.new1, cx);
        self.run("set a new password", async move { a.reset_password(pw.as_bytes()).await }, cx, |this, r, cx| match r {
            Ok(()) => {
                this.wipe(cx);
                this.must_change = false;
                this.go(Step::Ready, true, cx);
            }
            Err(e) => this.fail(&e, cx),
        });
    }

    // ---------------------------------------------------------------- with another computer

    fn start_guest(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.signed.clone() else { return };
        self.drop_guest(cx);
        self.guest = Guest::default();
        self.dev.update(cx, |f, cx| f.clear(cx));
        if self.step != Step::Device {
            self.go(Step::Device, true, cx);
        }
        self.focus_request = true;
        self.run("ask another device for help", async move { s.start_link().await }, cx, |this, r, cx| match r {
            Ok(g) => {
                this.guest.until = Some(Instant::now() + g.expires_in());
                this.guest.link = Arc::new(Mutex::new(Some(g)));
                this.wait_code(cx);
            }
            Err(e) => this.guest_failed(&e, cx),
        });
    }

    fn wait_code(&mut self, cx: &mut Context<Self>) {
        let link = self.guest.link.clone();
        let wait = async move {
            match link.lock().await.as_mut() {
                Some(g) => g.wait_code().await,
                None => Err(AccountError::LinkCancelled.into()),
            }
        };
        self.run("wait for a code", wait, cx, |this, r, cx| match r {
            Ok(()) => this.guest.shown = true,
            Err(e) => this.guest_failed(&e, cx),
        });
        // The code can be typed while it waits.
        self.busy = false;
    }

    fn enter_code(&mut self, cx: &mut Context<Self>) {
        let link = self.guest.link.clone();
        let code = parts::secret(&self.dev, cx);
        let enter = async move {
            match link.lock().await.as_mut() {
                Some(g) => g.enter(&code).await,
                None => Err(AccountError::LinkCancelled.into()),
            }
        };
        self.run("enter another device's code", enter, cx, |this, r, cx| match r {
            Ok(a) => {
                this.guest = Guest::default();
                this.must_change = false;
                this.opened(a, Step::NewPassword, cx);
            }
            Err(e) => this.guest_failed(&e, cx),
        });
    }

    fn guest_failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        match e.downcast_ref() {
            Some(AccountError::WrongLinkCode | AccountError::BadLinkCode) => {
                let f = self.dev.clone();
                self.fail_in(&f, e, cx);
            }
            _ => {
                self.guest.over = true;
                self.guest.shown = false;
                self.guest.until = None;
                self.fail(e, cx);
            }
        }
    }

    /// Tell the server nobody waits any more.
    fn drop_guest(&mut self, cx: &mut Context<Self>) {
        let guest = std::mem::take(&mut self.guest);
        if guest.until.is_none() {
            return;
        }
        let link = guest.link;
        self.cloud.update(cx, |c, cx| {
            c.run(
                async move {
                    if let Some(g) = link.lock().await.take() {
                        g.cancel().await?;
                    }
                    Ok(())
                },
                cx,
            )
            .detach();
        });
    }

    // ---------------------------------------------------------------- drawing

    fn header(&self, cx: &App) -> (IconName, bool, String, Option<SharedString>) {
        let s = |t: String| Some(SharedString::from(t));
        match self.step {
            Step::Email if self.flow == AccountFlow::Create => (IconName::Cloud, false, tr!("cloud-acct-create-title"), s(tr!("cloud-acct-create-sub"))),
            Step::Email => (IconName::LogIn, false, tr!("cloud-acct-signin-title"), s(if self.passkeys(cx) { tr!("cloud-acct-signin-sub") } else { tr!("cloud-acct-signin-sub-email") })),
            Step::Code => (IconName::Mail, false, tr!("cloud-acct-code-title"), s(tr!("cloud-acct-code-sub", email = self.address.as_str()))),
            Step::Password => (IconName::Lock, false, tr!("cloud-acct-pw-title"), self.why.clone().or_else(|| s(tr!("cloud-acct-pw-sub")))),
            Step::Key => (IconName::KeyRound, false, tr!("cloud-acct-key-title"), s(tr!("cloud-acct-key-sub"))),
            Step::NoKey => (IconName::TriangleAlert, true, tr!("cloud-acct-skip-title"), s(tr!("cloud-acct-skip-body"))),
            Step::Creating => (IconName::Cloud, false, tr!("cloud-acct-creating"), s(tr!("cloud-acct-creating-keys"))),
            Step::Passkey => (IconName::KeyRound, false, tr!("cloud-acct-passkey-title"), s(tr!("cloud-acct-passkey-sub"))),
            Step::UsePasskey => (IconName::KeyRound, false, tr!("cloud-acct-passkey-use-title"), None),
            Step::Open => (IconName::Lock, false, tr!("cloud-acct-open-title"), self.by_key.then(|| tr!("cloud-acct-open-sub-key").into()).or_else(|| self.why.clone()).or_else(|| s(tr!("cloud-acct-open-sub")))),
            Step::Device => (IconName::Laptop, false, tr!("cloud-acct-device"), s(tr!("cloud-acct-device-sub"))),
            Step::NewPassword => (IconName::Lock, false, tr!("cloud-acct-newpw-title"), s(tr!("cloud-acct-newpw-sub"))),
            Step::Going => {
                let day = super::day(self.going.as_ref().map_or(0, |g| g.0));
                (IconName::Cloud, false, tr!("cloud-acct-going-title"), s(tr!("cloud-acct-going-sub", date = day.as_str(), email = self.address.as_str())))
            }
            Step::Created | Step::Ready => (IconName::Check, false, String::new(), None),
        }
    }

    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.before.is_none() {
            self.before = window.focused(cx);
        }
        let f = match self.step {
            Step::Email => &self.email,
            Step::Code => &self.code,
            Step::Password | Step::NewPassword if !self.new1.read(cx).is_empty() => &self.new2,
            Step::Password | Step::NewPassword => &self.new1,
            Step::Open if self.by_key => &self.rec,
            Step::Open => &self.pw,
            Step::Device if !self.guest.over => &self.dev,
            _ => return window.focus(&self.focus, cx),
        };
        f.update(cx, |f, cx| f.focus(window, cx));
    }

    fn main_button(&self, text: String, cx: &mut Context<Self>) -> Button {
        Button::new("acct-go", text).primary().busy(self.busy).disabled(!self.busy && !self.can_go(cx)).on_click(cx.listener(|this, _, _, cx| this.forward(cx)))
    }

    fn cancel_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("acct-cancel", tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)))
    }

    fn back_button(&self, to: Step, cx: &mut Context<Self>) -> Button {
        Button::new("acct-back", tr!("common-back")).on_click(cx.listener(move |this, _, _, cx| {
            this.stop();
            if this.step == Step::Device {
                this.drop_guest(cx);
            }
            this.go(to, false, cx);
        }))
    }

    /// What is said while the system or the browser has the passkey.
    fn passkey_wait(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.busy {
            return Vec::new();
        }
        let mut row = div().flex().items_center().gap(tokens(cx).space_3).child(parts::waiting(if self.page { tr!("cloud-acct-passkey-browser") } else { tr!("cloud-acct-passkey-system") }, cx));
        if let Some(url) = self.url.clone() {
            row = row.child(parts::gap()).child(parts::link("acct-reopen", tr!("cloud-acct-passkey-reopen"), false, move |_, _, cx| crate::kinds::open_url(cx, &url)));
        }
        vec![row.into_any_element()]
    }

    fn draw_step(&mut self, mut dlg: Dialog, window: &mut Window, cx: &mut Context<Self>) -> Dialog {
        let t = tokens(cx).clone();
        let error = self.error.as_ref().and_then(Shown::now).map(|e| parts::error(e, cx));
        let creating = self.flow == AccountFlow::Create;
        let steps = if self.passkeys(cx) { 5 } else { 4 };
        match self.step {
            Step::Email => {
                dlg = dlg.child(parts::label(tr!("cloud-acct-email"), cx)).child(self.email.clone()).children(error);
                if self.cloud.read(cx).may_be_away() {
                    let (cloud, email) = (self.cloud.clone(), self.email.clone());
                    dlg = dlg.child(CheckRow::new("acct-away", self.cloud.read(cx).wants_away(), tr!("cloud-acct-away")).detail(tr!("cloud-acct-away-detail")).on_change(move |v, window, cx| {
                        cloud.update(cx, |c, cx| c.set_away(v, cx));
                        // Enter goes on, rather than taking the mark off again.
                        email.update(cx, |f, cx| f.focus(window, cx));
                    }));
                }
                if creating {
                    dlg = dlg.action(parts::step_note(1, steps, cx));
                } else if self.passkeys(cx) {
                    dlg = dlg
                        .action(
                            Button::new("acct-passkey", tr!("cloud-acct-use-passkey"))
                                .ghost()
                                .icon(IconName::KeyRound)
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, _, cx| this.use_passkey(false, cx))),
                        )
                        .action(parts::gap());
                }
                dlg.action(self.cancel_button(cx)).action(self.main_button(tr!("common-continue"), cx))
            }
            Step::Code => {
                let left = self.sent.map_or(Duration::ZERO, |s| RESEND.saturating_sub(s.elapsed()));
                let resend = if left.is_zero() { tr!("cloud-acct-resend") } else { tr!("cloud-acct-resend-in", time = clock(left).as_str()) };
                let field = self.code.clone();
                dlg = dlg
                    .child(parts::code_cells(&field, self.bad_code, self.busy, window, cx))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .gap(t.space_4)
                            .child(parts::link("acct-resend", resend, self.busy || !left.is_zero(), cx.listener(|this, _, _, cx| this.ask_code(true, cx))))
                            .child(parts::link("acct-change", tr!("cloud-acct-change-email"), false, cx.listener(|this, _, _, cx| {
                                this.stop();
                                this.go(Step::Email, false, cx);
                            }))),
                    )
                    .children(error.map(parts::centred))
                    .when(self.resent, |d| d.child(parts::centred(parts::good(tr!("cloud-acct-resent"), cx))))
                    .when(self.busy, |d| d.child(parts::centred(parts::waiting(tr!("cloud-acct-checking"), cx).into_any_element())));
                if creating {
                    dlg = dlg.action(parts::step_note(2, steps, cx));
                }
                dlg.action(self.cancel_button(cx)).action(self.main_button(tr!("common-continue"), cx))
            }
            Step::Password => dlg
                .children(parts::new_password(tr!("cloud-acct-pw").into(), &self.new1, &self.new2, cx))
                .children(error)
                .child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(tr!("cloud-acct-pw-warning")))
                .action(parts::step_note(3, steps, cx))
                .action(self.cancel_button(cx))
                .action(self.main_button(tr!("common-continue"), cx)),
            Step::Key => {
                if let Some((_, key)) = self.key.clone() {
                    let (k1, k2, email) = (key.clone(), key.clone(), self.address.clone());
                    dlg = dlg.child(recovery_ui::key_panel(
                        "acct-key",
                        &key,
                        self.key_epoch,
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
                dlg.children(self.note.clone().map(|n| parts::note(n, cx)))
                    .child(CheckRow::new("acct-saved", self.saved, tr!("cloud-acct-key-saved")).on_change(move |v, _, cx| {
                        me.update(cx, |this, cx| {
                            this.saved = v;
                            // Enter goes on instead of ticking it again.
                            this.focus_request = true;
                            cx.notify();
                        })
                    }))
                    .child(parts::note(tr!("cloud-acct-key-note"), cx))
                    .children(error)
                    .action(parts::step_note(4, steps, cx))
                    .action(Button::new("acct-no-key", tr!("cloud-acct-key-skip")).ghost().on_click(cx.listener(|this, _, _, cx| this.go(Step::NoKey, true, cx))))
                    .action(self.main_button(tr!("cloud-acct-create-title"), cx))
            }
            Step::NoKey => dlg
                .child(parts::note(tr!("cloud-acct-skip-later"), cx))
                .action(self.main_button(tr!("cloud-acct-skip-back"), cx))
                .action(Button::new("acct-no-key-go", tr!("cloud-acct-key-skip")).danger().on_click(cx.listener(|this, _, _, cx| this.create(false, cx)))),
            Step::Creating => dlg.child(pulse(div().w_full().child(ProgressBar::new(1.0).tone(Tone::Accent)), "acct-bar", &t, 0.35)),
            Step::Passkey => {
                let made = self.made;
                dlg = dlg.children(self.passkey_wait(cx)).children(error);
                if let Made::Yes { opens_keys } = made {
                    dlg = dlg.child(parts::good(tr!("cloud-acct-passkey-created"), cx));
                    if !opens_keys {
                        dlg = dlg.child(parts::note(tr!("cloud-acct-passkey-no-keys"), cx));
                    }
                }
                dlg = dlg.action(parts::step_note(5, steps, cx));
                if made != Made::No {
                    return dlg.action(self.main_button(tr!("common-continue"), cx));
                }
                dlg.action(Button::new("acct-later", tr!("cloud-acct-not-now")).ghost().on_click(cx.listener(|this, _, _, cx| this.escape(cx))))
                    .children_action(self.page_failed.then(|| {
                        Button::new("acct-page", tr!("cloud-acct-passkey-in-browser")).on_click(cx.listener(|this, _, _, cx| this.add_passkey(true, cx)))
                    }))
                    .action(self.main_button(tr!("cloud-acct-passkey-create"), cx).busy(false).disabled(self.busy).icon(IconName::KeyRound))
            }
            Step::Created => {
                let ask = self.can_sync(cx);
                dlg = dlg.child(parts::done(tr!("cloud-acct-created"), ask.then(|| tr!("cloud-acct-created-sync").into()), self.turn, cx));
                if ask {
                    dlg.action(Button::new("acct-later", tr!("cloud-acct-not-now")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                        .action(self.main_button(tr!("cloud-acct-created-sync-go"), cx))
                } else {
                    dlg.action(self.main_button(tr!("common-done"), cx))
                }
            }
            Step::UsePasskey => dlg
                .children(self.passkey_wait(cx))
                .children(error)
                .action(
                    Button::new("acct-by-mail", tr!("cloud-acct-passkey-with-code")).ghost().icon(IconName::Mail).on_click(cx.listener(|this, _, _, cx| {
                        this.stop();
                        this.go(Step::Email, false, cx);
                        if this.can_go(cx) {
                            this.ask_code(false, cx);
                        }
                    })),
                )
                .action(parts::gap())
                .children_action(self.page_failed.then(|| {
                    Button::new("acct-page", tr!("cloud-acct-passkey-in-browser")).on_click(cx.listener(|this, _, _, cx| this.use_passkey(true, cx)))
                }))
                .action(self.cancel_button(cx))
                .action(self.main_button(tr!("cloud-acct-use-passkey"), cx).busy(false).disabled(self.busy)),
            Step::Open => {
                if !self.by_key {
                    dlg = dlg.child(parts::label(tr!("cloud-acct-pw-title"), cx)).child(self.pw.clone());
                }
                let mut error = error;
                if !self.by_key {
                    dlg = dlg.children(error.take());
                }
                if self.more {
                    let by_key = self.by_key;
                    let mut more = div().flex().flex_col().gap(t.space_3).child(
                        RadioCard::new("acct-by-key", IconName::KeyRound, tr!("cloud-acct-rec"), tr!("cloud-acct-rec-hint"), by_key).on_select(cx.listener(|this, _, _, cx| {
                            if !this.busy {
                                this.by_key = !this.by_key;
                                this.error = this.error.take().filter(Shown::waiting);
                                this.focus_request = true;
                                cx.notify();
                            }
                        })),
                    );
                    if by_key {
                        more = more.child(slide_in(div().flex().flex_col().gap(t.space_2).child(self.rec.clone()).children(error), "acct-rec-in", &t, Edge::Top, px(6.), t.motion_slow));
                    }
                    let more = more.child(
                        RadioCard::new("acct-by-device", IconName::Laptop, tr!("cloud-acct-device"), tr!("cloud-acct-device-hint"), false)
                            .on_select(cx.listener(|this, _, _, cx| if !this.busy { this.start_guest(cx) })),
                    );
                    dlg = dlg.child(slide_in(more, "acct-more", &t, Edge::Top, px(6.), t.motion_slow));
                } else {
                    dlg = dlg.child(div().flex().ml(-t.space_2_5).child(parts::link("acct-cant", tr!("cloud-acct-cant"), false, cx.listener(|this, _, _, cx| {
                        this.more = true;
                        this.focus_request = true;
                        cx.notify();
                    }))));
                }
                dlg.action(self.cancel_button(cx)).action(self.main_button(tr!("common-continue"), cx))
            }
            Step::Device => {
                if !self.guest.over {
                    dlg = dlg
                        .child(if self.guest.shown { parts::good(tr!("cloud-acct-device-shown"), cx) } else { parts::waiting(tr!("cloud-acct-device-waiting"), cx).into_any_element() })
                        .child(parts::label(tr!("cloud-acct-device-code"), cx))
                        .child(self.dev.clone());
                }
                dlg = dlg.children(error);
                if let Some(until) = self.guest.until {
                    dlg = dlg.child(parts::note(tr!("cloud-acct-help-left", time = clock(until.saturating_duration_since(Instant::now())).as_str()), cx));
                }
                let go = if self.guest.over { tr!("cloud-acct-device-again") } else { tr!("common-continue") };
                dlg.action(self.back_button(Step::Open, cx)).action(self.main_button(go, cx))
            }
            Step::NewPassword => {
                dlg = dlg.children(parts::new_password(tr!("cloud-acct-pw").into(), &self.new1, &self.new2, cx)).children(error);
                if !self.must_change {
                    dlg = dlg.action(Button::new("acct-later", tr!("cloud-acct-not-now")).ghost().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| {
                        this.wipe(cx);
                        this.go(Step::Ready, true, cx);
                    })));
                }
                dlg.action(self.main_button(tr!("cloud-acct-save-pw"), cx))
            }
            Step::Going => dlg
                .child(parts::note(tr!("cloud-acct-going-note"), cx))
                .children(error)
                .action(Button::new("acct-let-go", tr!("cloud-acct-going-let")).ghost().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(self.main_button(tr!("cloud-acct-going-keep"), cx)),
            Step::Ready => dlg
                .child(parts::done(if self.kept { tr!("cloud-acct-going-kept") } else { tr!("cloud-acct-ready") }, Some(tr!("cloud-acct-ready-sub").into()), self.turn, cx))
                .action(self.main_button(if self.in_flow { tr!("common-continue") } else { tr!("cloud-acct-see-notebooks") }, cx)),
        }
    }
}

trait MaybeAction {
    fn children_action(self, b: Option<Button>) -> Self;
}

impl MaybeAction for Dialog {
    fn children_action(self, b: Option<Button>) -> Self {
        match b {
            Some(b) => self.action(b),
            None => self,
        }
    }
}

impl Render for AccountDialog {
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
        let (icon, danger, title, sub) = self.header(cx);
        let bare = title.is_empty();
        let mut dlg = Dialog::new(title).layer(true).leaving(!self.presence.is_open()).epoch(self.presence.epoch()).step(self.turn, self.forward);
        if !bare {
            dlg = dlg.icon(icon, danger);
        }
        if let Some(s) = sub {
            dlg = dlg.subtitle(s);
        }
        let dlg = self.draw_step(dlg, window, cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    // A field or a focused button takes its own Enter.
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
