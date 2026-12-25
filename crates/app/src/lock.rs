//! Locking: the unlock screen, the idle policy, and what the app does to lock and unlock.
//!
//! An encrypted notebook is unlocked by [`LockView`] (password, recovery key, forced new
//! password after a recovery). Argon2 and the store run on the background executor; the screen shows
//! folio_i18n::tr!("data-security-lock-opening") meanwhile. Wrong attempts are throttled by the store's `LockoutStore` and the wait is
//! shown as a live countdown. Nothing typed is ever logged or put in a window title.
//!
//! Locking ([`FolioApp::lock_now`]) writes what is pending, closes the writer and read connection,
//! forgets the key, empties the page view, the tree and the tabs (remembering which pages were open)
//! and covers the window with the unlock screen. Unlocking reopens the notebook and restores the tabs.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use web_time::{Duration, Instant};

use folio_store::CryptoError;
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::overlays::{Menu, MenuItem};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ControlSize};
use folio_ui::forms::StrengthMeter;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FontWeight, Render, SharedString, Subscription, Task,
    Window, actions, div, px,
};
use zeroize::Zeroizing;

use crate::app::ROOT_CONTEXT;
use crate::field::{FieldEvent, TextField};
use crate::keys;
use crate::notebooks::NotebookInfo;
use crate::opener::{self, NeedsPassword, NoNotebooks, OpenedNotebook, Startup};
use crate::strength::{requirements, strength};

actions!(folio_security, [OpenSettings, LockNow]);

/// Key bindings of this module (root context).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new(crate::keys::cmd!(","), OpenSettings, Some(ROOT_CONTEXT)),
        gpui::KeyBinding::new(crate::keys::cmd!("l"), LockNow, Some(ROOT_CONTEXT)),
    ]);
}

// ---------------------------------------------------------------------------------------------
// Idle policy (pure)
// ---------------------------------------------------------------------------------------------

/// Decides when the app must lock because nobody used it. The clock is injected: every method
/// takes `now`, so tests do not wait.
#[derive(Debug, Clone)]
pub struct IdleTracker {
    timeout: Option<Duration>,
    last_activity: Instant,
}

impl IdleTracker {
    /// A tracker that locks after `timeout` without activity (`None`: never).
    pub fn new(timeout: Option<Duration>, now: Instant) -> Self {
        Self { timeout, last_activity: now }
    }

    /// Input happened at `now`.
    pub fn touch(&mut self, now: Instant) {
        if now > self.last_activity {
            self.last_activity = now;
        }
    }

    /// Change the timeout (counted from the last activity).
    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    /// Whether the idle time has run out at `now`.
    pub fn is_due(&self, now: Instant) -> bool {
        match self.timeout {
            Some(t) => now.saturating_duration_since(self.last_activity) >= t,
            None => false,
        }
    }

    /// Time left before locking (None: never locks).
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.timeout.map(|t| t.saturating_sub(now.saturating_duration_since(self.last_activity)))
    }
}

/// The auto-lock preference as a duration (`minutes` 1..=60; `None` = "Nunca").
///
/// Debug builds only: `FOLIO_DEBUG_IDLE_SECS=<n>` replaces the interval with `n` seconds (so the
/// idle lock can be exercised without waiting a minute). Release builds never look at it.
pub fn timeout_from_minutes(minutes: Option<u32>) -> Option<Duration> {
    if cfg!(debug_assertions) {
        if let Some(secs) = std::env::var("FOLIO_DEBUG_IDLE_SECS").ok().and_then(|v| v.parse::<u64>().ok()) {
            return minutes.map(|_| Duration::from_secs(secs.max(1)));
        }
    }
    minutes.map(|m| Duration::from_secs(60 * m.clamp(1, 60) as u64))
}

#[cfg(test)]
mod idle_tests {
    use super::*;

    #[test]
    fn locks_only_after_the_timeout_without_activity() {
        let t0 = Instant::now();
        let mut idle = IdleTracker::new(Some(Duration::from_secs(60)), t0);
        assert!(!idle.is_due(t0 + Duration::from_secs(59)));
        assert!(idle.is_due(t0 + Duration::from_secs(60)));
        idle.touch(t0 + Duration::from_secs(50));
        assert!(!idle.is_due(t0 + Duration::from_secs(100)), "activity restarts the count");
        assert!(idle.is_due(t0 + Duration::from_secs(110)));
    }

    #[test]
    fn never_means_never_and_old_touches_do_not_rewind() {
        let t0 = Instant::now();
        let mut idle = IdleTracker::new(None, t0);
        assert!(!idle.is_due(t0 + Duration::from_secs(10_000)));
        assert_eq!(idle.remaining(t0), None);
        idle.set_timeout(Some(Duration::from_secs(10)));
        idle.touch(t0 + Duration::from_secs(5));
        idle.touch(t0 + Duration::from_secs(2));
        assert!(!idle.is_due(t0 + Duration::from_secs(14)));
        assert!(idle.is_due(t0 + Duration::from_secs(15)));
        assert_eq!(idle.remaining(t0 + Duration::from_secs(8)), Some(Duration::from_secs(7)));
    }

    #[test]
    fn minutes_map_to_a_clamped_duration() {
        if std::env::var_os("FOLIO_DEBUG_IDLE_SECS").is_some() {
            return;
        }
        assert_eq!(timeout_from_minutes(Some(15)), Some(Duration::from_secs(900)));
        assert_eq!(timeout_from_minutes(Some(0)), Some(Duration::from_secs(60)));
        assert_eq!(timeout_from_minutes(Some(500)), Some(Duration::from_secs(3600)));
        assert_eq!(timeout_from_minutes(None), None);
    }
}

// ---------------------------------------------------------------------------------------------
// Opening, with the lock screen as an outcome instead of an error
// ---------------------------------------------------------------------------------------------

/// What opening a notebook came to.
pub enum OpenOutcome {
    /// The file of the notebook is damaged.
    Damaged,
    /// The notebook is encrypted and locked.
    NeedsPassword(NotebookInfo),
    /// First run: there is nothing to open.
    NoNotebooks,
    /// A real failure, as text for the user.
    Failed(String),
}

/// Log why an unlock attempt failed: the kind of failure only, never anything about what was typed.
fn log_unlock_failure(via: &'static str, e: &anyhow::Error) {
    let (kind, detail): (&'static str, Option<folio_log::Value>) = match e.downcast_ref::<CryptoError>() {
        Some(CryptoError::WrongPassword) => ("wrong password", None),
        Some(CryptoError::WrongRecoveryKey) => ("wrong recovery key", None),
        Some(CryptoError::RecoveryKeyMalformed) => ("malformed recovery key", None),
        Some(CryptoError::WrongKey) => ("wrong system key", None),
        Some(CryptoError::LockedOut { retry_after_ms }) => ("locked out", Some((*retry_after_ms).into())),
        Some(CryptoError::HeaderMissing) => ("key file missing", None),
        Some(_) => ("other crypto error", Some(crate::diag::err(e))),
        None => ("error", Some(crate::diag::err(e))),
    };
    crate::diag::warn("unlock: could not open notebook", &[("via", via.into()), ("reason", kind.into()), ("detail", detail.into())]);
}

/// `open_notebook` with panics and the two expected "errors" turned into [`OpenOutcome`]s.
pub fn open_guarded(startup: &Startup) -> Result<OpenedNotebook, OpenOutcome> {
    match catch_unwind(AssertUnwindSafe(|| opener::open_notebook(startup))) {
        Ok(Ok(n)) => Ok(n),
        Ok(Err(e)) => {
            if let Some(np) = e.downcast_ref::<NeedsPassword>() {
                Err(OpenOutcome::NeedsPassword(np.info.clone()))
            } else if e.downcast_ref::<NoNotebooks>().is_some() {
                Err(OpenOutcome::NoNotebooks)
            } else if keys::needs_password(&e) {
                // Should not happen (the opener checks first), but never show it as a failure.
                Err(OpenOutcome::Failed(folio_i18n::tr!("data-security-lock-locked").into()))
            } else if folio_store::rescue::is_damage(&e) {
                crate::diag::error("notebook: damaged, could not open", &[("error", crate::diag::err(&e))]);
                Err(OpenOutcome::Damaged)
            } else {
                crate::diag::error("notebook: could not open", &[("error", crate::diag::err(&e))]);
                Err(OpenOutcome::Failed(format!("{e:#}")))
            }
        }
        Err(_) => {
            crate::diag::error("notebook: panic while opening", &[]);
            Err(OpenOutcome::Failed(folio_i18n::tr!("data-security-lock-internal").into()))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The unlock screen
// ---------------------------------------------------------------------------------------------

/// What the unlock screen asks of the app.
pub enum LockEvent {
    /// The notebook is open for reading (its key is registered): load it.
    Unlocked,
    /// The password it was opened with, or its new one, just before [`LockEvent::Unlocked`]: the cloud waits for it.
    Typed(zeroize::Zeroizing<String>),
    /// The user picked another notebook in folio_i18n::tr!("data-security-lock-switch").
    SwitchNotebook(String),
    /// folio_i18n::tr!("data-security-lock-new-notebook") in the same menu.
    NewNotebook,
    /// «Ver calendario (solo ocupado)»: the in-memory busy slots, no content.
    PeekCalendar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Password,
    Recovery,
    NewPassword,
}

/// The unlock screen for one notebook.
pub struct LockView {
    db: PathBuf,
    name: SharedString,
    others: Vec<(String, String)>,
    mode: Mode,
    mode_epoch: usize,
    busy: bool,
    error: Option<SharedString>,
    /// Wall-clock end of a throttling wait, and how long it was in total.
    wait_until_ms: Option<i64>,
    wait_total_ms: i64,
    pw: Entity<TextField>,
    rec: Entity<TextField>,
    np1: Entity<TextField>,
    np2: Entity<TextField>,
    menu_open: bool,
    /// The notebook folder id (Desbloqueo rápido entries are per folder).
    notebook_id: String,
    /// Desbloqueo rápido for this notebook, once read (off the UI thread: it may ask D-Bus).
    quick: Option<crate::quick_unlock::QuickState>,
    /// The system's dialog is open.
    quick_busy: bool,
    /// The app holds a busy-slots snapshot of this notebook: offer to see it.
    peek: bool,
    focus_request: Option<Mode>,
    task: Option<Task<()>>,
    ticker: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<LockEvent> for LockView {}

impl LockView {
    /// The screen for `info`; `others` are the other notebooks (id, name) for the switcher.
    pub fn new(info: &NotebookInfo, others: Vec<(String, String)>, cx: &mut Context<Self>) -> Self {
        let pw = cx.new(|cx| TextField::secret("unlock-pw", "Escribe tu contraseña", cx));
        let rec = cx.new(|cx| TextField::plain("unlock-rec", "XXXX-XXXX-XXXX-XXXX-…", cx).key_style());
        let np1 = cx.new(|cx| TextField::secret("unlock-np1", &folio_i18n::tr!("data-security-dlg-min-chars"), cx));
        let np2 = cx.new(|cx| TextField::secret("unlock-np2", &folio_i18n::tr!("data-security-dlg-rep-pw"), cx));
        let mut subs = Vec::new();
        for (f, which) in [(&pw, 0u8), (&rec, 1), (&np1, 2), (&np2, 2)] {
            subs.push(cx.subscribe(f, move |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => match which {
                    0 => this.submit_password(cx),
                    1 => this.submit_recovery(cx),
                    _ => this.submit_new_password(cx),
                },
                FieldEvent::Escape if this.mode != Mode::Password => this.show_mode(Mode::Password, cx),
                FieldEvent::Changed => cx.notify(),
                FieldEvent::Escape => {}
            }));
        }
        let mut me = Self {
            db: info.db.clone(),
            name: info.name.clone().into(),
            others,
            mode: Mode::Password,
            mode_epoch: 0,
            busy: false,
            error: None,
            wait_until_ms: None,
            wait_total_ms: 0,
            pw,
            rec,
            np1,
            np2,
            menu_open: false,
            notebook_id: info.id.clone(),
            quick: None,
            quick_busy: false,
            peek: false,
            focus_request: None,
            task: None,
            ticker: None,
            _subs: subs,
        };
        me.check_wait(cx);
        me.focus_request = Some(Mode::Password);
        me.read_quick(cx);
        me
    }

    /// Read whether this notebook has Desbloqueo rápido here (background: the keyring is over D-Bus).
    fn read_quick(&mut self, cx: &mut Context<Self>) {
        let (db, id) = (self.db.clone(), self.notebook_id.clone());
        let task = cx.spawn(async move |this, cx| {
            let st = cx
                .background_spawn(async move {
                    // Nothing to ask the system when the notebook has no slot of ours.
                    if crate::quick_unlock::own_slots_in(&db, crate::quick_unlock::namespace(), &id).is_empty() {
                        None
                    } else {
                        Some(crate::quick_unlock::state(crate::quick_unlock::system(), &db, &id))
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.quick = st.filter(|s| s.on);
                cx.notify();
            })
            .ok();
        });
        task.detach();
    }

    /// «Usar Windows Hello» / «Usar Touch ID» / «Abrir con el llavero».
    fn submit_quick(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.waiting() || self.mode != Mode::Password {
            return;
        }
        let (db, id, reason) = (self.db.clone(), self.notebook_id.clone(), crate::quick_unlock::reason(&self.name));
        self.begin(cx);
        self.quick_busy = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move { crate::quick_unlock::unlock(crate::quick_unlock::system(), &db, &id, &reason) })
                .await;
            this.update(cx, |this, cx| this.finished_quick(res, cx)).ok();
        }));
    }

    fn finished_quick(&mut self, res: anyhow::Result<()>, cx: &mut Context<Self>) {
        use crate::quick_unlock::QuickError;
        self.busy = false;
        self.quick_busy = false;
        for f in [&self.pw, &self.rec] {
            f.update(cx, |f, cx| f.set_disabled(false, cx));
        }
        match &res {
            Ok(()) => crate::diag::info("unlock: notebook unlocked", &[("via", "system".into())]),
            Err(e) => match e.downcast_ref::<QuickError>() {
                Some(QuickError::Cancelled) => crate::diag::info("unlock: cancelled by the user", &[("via", "system".into())]),
                Some(_) => crate::diag::warn("unlock: quick unlock failed", &[("cause", crate::diag::err(e))]),
                None => log_unlock_failure("system", e),
            },
        }
        match res {
            Ok(()) => cx.emit(LockEvent::Unlocked),
            Err(e) => {
                if let Some(q) = e.downcast_ref::<QuickError>() {
                    match q {
                        QuickError::Cancelled => {}
                        QuickError::Missing | QuickError::NotEnabled => {
                            self.error = Some(q.to_string().into());
                            self.quick = None;
                        }
                        other => self.error = Some(other.to_string().into()),
                    }
                } else {
                    match e.downcast_ref::<CryptoError>() {
                        Some(CryptoError::LockedOut { .. }) => {}
                        Some(CryptoError::WrongKey) => {
                            self.error = Some(folio_i18n::tr!("data-security-lock-wrong-key").into());
                        }
                        _ => self.error = Some(folio_i18n::tr!("data-security-lock-open-failed", error = format!("{e:#}").as_str()).into()),
                    }
                }
                self.check_wait(cx);
                self.focus_request = Some(Mode::Password);
            }
        }
        cx.notify();
    }

    /// The notebook this screen unlocks.
    pub fn db(&self) -> &std::path::Path {
        &self.db
    }

    /// Give the keyboard back to the field on screen (after the locked calendar closes).
    pub fn refocus(&mut self, cx: &mut Context<Self>) {
        self.focus_request = Some(self.mode);
        cx.notify();
    }

    /// Offer «Ver calendario (solo ocupado)» (the app holds a snapshot of this notebook).
    pub fn set_peek(&mut self, on: bool) {
        self.peek = on;
    }

    /// Wipe everything typed.
    pub fn wipe(&mut self, cx: &mut Context<Self>) {
        for f in [&self.pw, &self.rec, &self.np1, &self.np2] {
            f.update(cx, |f, cx| f.clear(cx));
        }
    }

    fn remaining_ms(&self) -> i64 {
        self.wait_until_ms.map(|u| (u - keys::now_ms()).max(0)).unwrap_or(0)
    }

    fn waiting(&self) -> bool {
        self.remaining_ms() > 0
    }

    /// Start (or end) the throttling wait from what the store recorded.
    fn check_wait(&mut self, cx: &mut Context<Self>) {
        let ms = keys::lockout_remaining_ms(&self.db) as i64;
        if ms > 0 {
            self.wait_total_ms = ms;
            self.wait_until_ms = Some(keys::now_ms() + ms);
            self.error = None;
            if self.ticker.is_none() {
                self.ticker = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                        let keep = this
                            .update(cx, |this, cx| {
                                let waiting = this.waiting();
                                if !waiting {
                                    this.wait_until_ms = None;
                                    this.ticker = None;
                                }
                                cx.notify();
                                waiting
                            })
                            .unwrap_or(false);
                        if !keep {
                            break;
                        }
                    }
                }));
            }
        }
    }

    fn show_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode == Mode::Password && self.mode == Mode::NewPassword {
            // Giving up the forced new password: the recovery unlock is undone.
            keys::forget(&self.db);
        }
        self.mode = mode;
        self.mode_epoch += 1;
        self.error = None;
        self.wipe(cx);
        self.focus_request = Some(mode);
        cx.notify();
    }

    fn take(field: &Entity<TextField>, cx: &mut Context<Self>) -> Zeroizing<String> {
        let v = Zeroizing::new(field.read(cx).value().to_string());
        field.update(cx, |f, cx| f.clear(cx));
        v
    }

    fn submit_password(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.waiting() || self.pw.read(cx).is_empty() {
            return;
        }
        let secret = Self::take(&self.pw, cx);
        let db = self.db.clone();
        self.begin(cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            let (res, due) = cx
                .background_spawn(async move {
                    let r = keys::unlock_with_password(&db, &secret);
                    let due = r.is_ok() && crate::cloud::password::due(&db).is_some();
                    (r, due.then_some(secret))
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(pw) = due {
                    cx.emit(LockEvent::Typed(pw));
                }
                this.finished(res, false, cx)
            })
            .ok();
        }));
    }

    fn submit_recovery(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.waiting() || self.rec.read(cx).is_empty() {
            return;
        }
        let secret = Self::take(&self.rec, cx);
        let db = self.db.clone();
        self.begin(cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { keys::unlock_with_recovery(&db, &secret) }).await;
            this.update(cx, |this, cx| this.finished(res, true, cx)).ok();
        }));
    }

    fn submit_new_password(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let ok = requirements(self.np1.read(cx).value(), self.np2.read(cx).value()).ok();
        if !ok {
            return;
        }
        let secret = Self::take(&self.np1, cx);
        self.np2.update(cx, |f, cx| f.clear(cx));
        let db = self.db.clone();
        self.begin(cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            let (res, secret) = cx
                .background_spawn(async move {
                    let r = keys::reset_password(&db, &secret);
                    if r.is_ok() {
                        crate::cloud::password::want(&db, crate::cloud::password::Due::Change);
                    }
                    (r, secret)
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(()) => {
                        crate::diag::info("unlock: new password saved after the recovery key", &[]);
                        cx.emit(LockEvent::Typed(secret));
                        cx.emit(LockEvent::Unlocked)
                    }
                    Err(e) => {
                        crate::diag::error("unlock: could not save the new password", &[("error", crate::diag::err(&e))]);
                        this.error = Some(folio_i18n::tr!("data-security-lock-save-pw-failed", error = format!("{e:#}").as_str()).into())
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        for f in [&self.pw, &self.rec] {
            f.update(cx, |f, cx| f.set_disabled(true, cx));
        }
        cx.notify();
    }

    fn finished(&mut self, res: anyhow::Result<()>, recovery: bool, cx: &mut Context<Self>) {
        self.busy = false;
        for f in [&self.pw, &self.rec] {
            f.update(cx, |f, cx| f.set_disabled(false, cx));
        }
        match &res {
            Ok(()) => crate::diag::info("unlock: notebook unlocked", &[("via", if recovery { "recovery key" } else { "password" }.into())]),
            Err(e) => log_unlock_failure(if recovery { "recovery key" } else { "password" }, e),
        }
        match res {
            Ok(()) if recovery => {
                self.mode = Mode::NewPassword;
                self.mode_epoch += 1;
                self.error = None;
            }
            Ok(()) => cx.emit(LockEvent::Unlocked),
            Err(e) => {
                let field = if recovery { &self.rec } else { &self.pw };
                match e.downcast_ref::<CryptoError>() {
                    Some(CryptoError::WrongPassword) => {
                        self.error = Some(folio_i18n::tr!("data-security-dlg-wrong-pw").into());
                        field.update(cx, |f, cx| f.fail(cx));
                    }
                    Some(CryptoError::WrongRecoveryKey) => {
                        self.error = Some(folio_i18n::tr!("data-security-lock-wrong-recovery").into());
                        field.update(cx, |f, cx| f.fail(cx));
                    }
                    Some(CryptoError::RecoveryKeyMalformed) => {
                        self.error = Some(folio_i18n::tr!("data-security-lock-bad-recovery").into());
                        field.update(cx, |f, cx| f.fail(cx));
                    }
                    Some(CryptoError::LockedOut { .. }) => {}
                    Some(CryptoError::HeaderMissing | CryptoError::HeaderCorrupt(_)) => {
                        self.error = Some(folio_i18n::tr!("data-security-lock-header-missing").into());
                    }
                    _ => self.error = Some(folio_i18n::tr!("data-security-lock-open-failed", error = format!("{e:#}").as_str()).into()),
                }
                self.check_wait(cx);
            }
        }
        cx.notify();
    }

}

impl Render for LockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if let Some(mode) = self.focus_request.take() {
            let f = match mode {
                Mode::Password => &self.pw,
                Mode::Recovery => &self.rec,
                Mode::NewPassword => &self.np1,
            };
            f.update(cx, |f, cx| f.focus(window, cx));
        }
        let waiting = self.waiting();
        let busy = self.busy;

        // -- top bar --------------------------------------------------------------------
        let switcher = Button::new("lock-switch", folio_i18n::tr!("data-security-lock-switch"))
            .ghost()
            .sm()
            .trailing_icon(IconName::ChevronDown)
            .on_click(cx.listener(|this, _, _, cx| {
                this.menu_open = !this.menu_open;
                cx.notify();
            }));
        let top = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(t.space_6)
            .pt(t.space_5)
            .child(BrandRow::new(crate::theme::app_name()))
            .child(switcher);

        // -- the card -------------------------------------------------------------------
        let tile = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(60.))
            .rounded(t.radius_lg)
            .bg(t.accent_soft)
            .child(Icon::new(IconName::Lock).size(px(28.)).color(t.accent_text));
        let head = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_2)
            .child(tile)
            .child(
                div()
                    .font_family(t.title_family())
                    .text_size(t.text_h2 * 1.1)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(self.name.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::Lock).size(t.icon_sm).color(t.text_faint))
                    .child(folio_i18n::tr!("data-security-dlg-encrypted-title")),
            );

        let label = |s: String| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let error_row = |msg: SharedString| {
            div()
                .flex()
                .items_start()
                .gap(t.space_1_5)
                .text_size(t.text_sm)
                .line_height(gpui::relative(t.line_normal))
                .text_color(t.danger_text)
                .child(div().flex_none().pt(px(2.)).child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger)))
                .child(div().flex_1().min_w_0().child(msg))
        };
        let primary = |id: &'static str, text: String, enabled: bool, f: fn(&mut LockView, &mut Context<LockView>)| {
            Button::new(id, if busy { folio_i18n::tr!("data-security-lock-opening") } else { text })
                .primary()
                .size(ControlSize::Lg)
                .disabled(!enabled || busy)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| f(this, cx)))
        };

        let body: AnyElement = match self.mode {
            Mode::Password => {
                let mut col = div().flex().flex_col().gap(t.space_3).w_full().child(label(folio_i18n::tr!("data-security-dlg-pw"))).child(self.pw.clone());
                if let Some(e) = self.error.clone().filter(|_| !waiting) {
                    col = col.child(error_row(e));
                }
                if waiting {
                    let secs = keys::countdown_secs(self.remaining_ms() as u64);
                    let frac = (self.remaining_ms() as f32 / self.wait_total_ms.max(1) as f32).clamp(0., 1.);
                    col = col.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.space_2)
                            .p(t.space_3)
                            .rounded(t.radius_md)
                            .bg(t.warning_soft)
                            .border_1()
                            .border_color(t.warning_border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.space_2)
                                    .text_size(t.text_sm)
                                    .text_color(t.text)
                                    .child(Icon::new(IconName::Clock).size(t.icon_sm).color(t.warning))
                                    .child(folio_i18n::tr!("data-security-dlg-too-many", secs = secs as i64)),
                            )
                            .child(ProgressBar::new(frac).tone(Tone::Warning).animated("lock-progress")),
                    );
                }
                col = col
                    .child(primary("unlock-go", folio_i18n::tr!("data-security-lock-unlock"), !self.pw.read(cx).is_empty() && !waiting, Self::submit_password))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_3)
                            .child(div().flex_1().h_px().bg(t.border_subtle))
                            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("data-security-lock-or")))
                            .child(div().flex_1().h_px().bg(t.border_subtle)),
                    );
                // Desbloqueo rápido: only when this notebook has it here. The password above always stays.
                if let Some(q) = self.quick.clone() {
                    use crate::quick_unlock::Availability;
                    let m = q.availability.method();
                    let ready = matches!(q.availability, Availability::Ready(_));
                    let text: SharedString = if self.quick_busy { crate::wording::quick_waiting(m).into() } else { crate::wording::quick_button(m).into() };
                    let mut quick = div().flex().flex_col().gap(t.space_1_5).w_full().child(
                        Button::new("unlock-quick", text)
                            .outline()
                            .icon(if self.quick_busy { IconName::LoaderCircle } else { IconName::ScanFace })
                            .disabled(!ready || busy || waiting)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_quick(cx))),
                    );
                    if let Availability::Unavailable(_, why) = &q.availability {
                        quick = quick.child(div().text_size(t.text_xs).text_color(t.text_faint).child(why.clone()));
                    }
                    col = col.child(fade_in(quick, "unlock-quick-in", &t));
                }
                col = col
                    .child(
                        Button::new("unlock-to-recovery", folio_i18n::tr!("data-security-lock-use-recovery"))
                            .outline()
                            .icon(IconName::KeyRound)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.show_mode(Mode::Recovery, cx))),
                    );
                // Only the busy slots of the calendar, from memory: the notebook stays closed.
                if self.peek {
                    col = col.child(
                        Button::new("unlock-peek", folio_i18n::tr!("data-security-lock-peek"))
                            .ghost()
                            .icon(IconName::Calendar)
                            .disabled(busy)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(LockEvent::PeekCalendar))),
                    );
                }
                col.into_any_element()
            }
            Mode::Recovery => {
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .w_full()
                    .child(
                        div()
                            .text_size(t.text_md)
                            .line_height(gpui::relative(t.line_relaxed))
                            .text_color(t.text_muted)
                            .child(folio_i18n::tr!("data-security-lock-recovery-intro")),
                    )
                    .child(label(folio_i18n::tr!("data-security-lock-recovery-label")))
                    .child(self.rec.clone());
                if let Some(e) = self.error.clone().filter(|_| !waiting) {
                    col = col.child(error_row(e));
                }
                if waiting {
                    let secs = keys::countdown_secs(self.remaining_ms() as u64);
                    col = col.child(error_row(folio_i18n::tr!("data-security-dlg-too-many", secs = secs as i64).into()));
                }
                col = col
                    .child(primary("rec-go", folio_i18n::tr!("data-security-lock-unlock-key"), !self.rec.read(cx).is_empty() && !waiting, Self::submit_recovery))
                    .child(
                        Button::new("rec-back", folio_i18n::tr!("data-security-lock-back-pw"))
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .on_click(cx.listener(|this, _, _, cx| this.show_mode(Mode::Password, cx))),
                    );
                col.into_any_element()
            }
            Mode::NewPassword => {
                let (p1, p2) = (self.np1.read(cx).value().to_string(), self.np2.read(cx).value().to_string());
                let p1 = Zeroizing::new(p1);
                let p2 = Zeroizing::new(p2);
                let s = strength(&p1);
                let req = requirements(&p1, &p2);
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .w_full()
                    .child(
                        div()
                            .text_size(t.text_md)
                            .line_height(gpui::relative(t.line_relaxed))
                            .text_color(t.text_muted)
                            .child(folio_i18n::tr!("data-security-lock-newpw-intro")),
                    )
                    .child(label(folio_i18n::tr!("data-security-dlg-new-pw")))
                    .child(self.np1.clone())
                    .child(StrengthMeter::new("lock-meter", s.level(), s.label()))
                    .child(label(folio_i18n::tr!("data-security-dlg-rep-pw")))
                    .child(self.np2.clone());
                for (ok, text) in [
                    (req.long_enough, folio_i18n::tr!("data-security-lock-req-length")),
                    (req.good_enough, folio_i18n::tr!("data-security-lock-req-level")),
                    (req.matches, folio_i18n::tr!("data-security-lock-req-match")),
                ] {
                    col = col.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .text_size(t.text_sm)
                            .text_color(if ok { t.text } else { t.text_faint })
                            .child(Icon::new(IconName::Check).size(t.icon_xs).color(if ok { t.accent } else { t.border_strong }))
                            .child(text),
                    );
                }
                if let Some(e) = self.error.clone() {
                    col = col.child(error_row(e));
                }
                col = col
                    .child(primary("np-go", folio_i18n::tr!("data-security-lock-save-open"), req.ok(), Self::submit_new_password))
                    .child(
                        Button::new("np-cancel", folio_i18n::tr!("common-cancel"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.show_mode(Mode::Password, cx))),
                    );
                col.into_any_element()
            }
        };
        let body = slide_in(
            div().w_full().child(body),
            replay_id("lock-mode", self.mode_epoch),
            &t,
            Edge::Bottom,
            px(6.),
            t.motion_slow,
        );
        let card = div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .w(px(408.))
            .max_w(gpui::relative(0.94))
            .p(t.space_6)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .child(head)
            .child(body)
            .child(
                div()
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .text_center()
                    .child(folio_i18n::tr!("data-security-lock-footer")),
            );
        let card = fade_in(card, "lock-card", &t);

        let mut root = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .bg(t.bg_window)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .child(top)
            .child(div().flex_1().flex().items_center().justify_center().child(card));
        let _ = window;
        if self.menu_open {
            let mut menu = Menu::new().width(t.menu_width);
            for (id, name) in self.others.iter().cloned() {
                menu = menu.entry(
                    MenuItem::new(name)
                        .id(SharedString::from(format!("lock-nb-{id}")))
                        .icon(IconName::BookOpen)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = false;
                            cx.emit(LockEvent::SwitchNotebook(id.clone()));
                            cx.notify();
                        })),
                );
            }
            menu = menu.entry(MenuItem::new(folio_i18n::tr!("data-security-lock-new-notebook")).id("lock-nb-new").icon(IconName::Plus).on_click(cx.listener(
                |this, _, _, cx| {
                    this.menu_open = false;
                    cx.emit(LockEvent::NewNotebook);
                    cx.notify();
                },
            )));
            let at = gpui::point(window.viewport_size().width - t.menu_width - px(24.), px(64.));
            let me = cx.entity();
            root = root.child(folio_ui::overlays::floating(at, menu, move |_, cx| {
                me.update(cx, |this, cx| {
                    this.menu_open = false;
                    cx.notify();
                });
            }, cx));
        }
        root
    }
}

// ---------------------------------------------------------------------------------------------
// The app side: locking and unlocking
// ---------------------------------------------------------------------------------------------

/// Developer trace of a lock event (reason only, never anything typed).
pub fn trace_lock(reason: &str) {
    crate::trace!("lock: {reason}");
}
