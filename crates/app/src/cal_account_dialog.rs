//! The dialogs of a calendar account (mockup `crates/ui/mockup/integraciones`, frames 2, 3, 5 and 6):
//! connecting an iCloud or CalDAV account (the form, the check against the server, «Elige qué
//! calendarios ver»), connecting Microsoft in the browser (frame 4: «Continúa en el navegador», «Tu
//! organización tiene que aprobar Folio»), signing in again when the server closed the session, and «Configurar» (show
//! or hide, colour and name of each calendar, where new events go, how often it syncs, where the
//! access is kept, «Sincronizar ahora» and «Desconectar cuenta»).
//!
//! One entity for all of them, used from Ajustes › Integraciones and from the calendar's «Conectar
//! calendarios». The service layer is `cal_accounts`; nothing here talks to a server itself.
//! The password lives in the secret field (a zeroizing buffer) and, after a successful check, in
//! `Found` until «Listo» stores it; both are dropped as soon as they are not needed. It is never
//! logged, never shown and never put in an event.

use folio_i18n::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::Duration;

use folio_core::calendar::{Account, AccountStatus, FetchError, FetchErrorKind, Registry, RemoteCalendar, Source};
use folio_core::calendar::model::PALETTE;
use folio_secrets::Place;
use folio_store::StoredAccount;
use folio_ui::forms::Segmented;
use folio_ui::motion::{Edge, Presence, fade_in, replay_id, slide_in, tween_bool};
use folio_ui::motion::stagger;
use folio_ui::prelude::*;
use folio_ui::surfaces::CalloutTone;
use folio_ui::{Tokens, tokens};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, IntoElement, KeyDownEvent, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window, div, prelude::*, px,
};
use zeroize::Zeroizing;

use crate::acct_secrets;
use crate::cal_accounts::{self, Chosen, Found};
use crate::cal_connect::color_name;
use crate::cal_model::{age_text, unpack_error};
use crate::calendar_view::cal_color;
use crate::clock::Clock;
use crate::field::{FieldEvent, TextField};
use crate::writer::WriterHandle;

// ------------------------------------------------------------------------------ pure logic

/// «Sincronizar cada»: minutes and label.
pub fn every_options() -> [(u32, &'static str); 4] {
    use folio_i18n::tr_static;
    [(5, tr_static!("cal-acct-every-5")), (15, tr_static!("cal-acct-every-15")), (30, tr_static!("cal-acct-every-30")), (60, tr_static!("cal-acct-every-60"))]
}
/// How long «Deshacer» is offered after «Desconectar cuenta».
pub const UNDO_DISCONNECT: Duration = Duration::from_secs(8);

/// The name of a kind of account as the screens say it.
pub fn provider_name(p: &str) -> &'static str {
    match p {
        "icloud" => "iCloud",
        "caldav" => "CalDAV",
        "microsoft" => "Microsoft",
        "google" => "Google",
        "ics" => folio_i18n::tr_static!("cal-acct-name-ics"),
        crate::syscal::PROVIDER => crate::wording::system_calendar_name(),
        crate::syscal::FAR => folio_i18n::tr_static!("cal-acct-far-name"),
        _ => folio_i18n::tr_static!("cal-acct-name-default"),
    }
}

/// Where the account's calendars live, for «en … no se toca nada».
pub fn provider_where(p: &str) -> &'static str {
    match p {
        "icloud" => "iCloud",
        "microsoft" => "Microsoft",
        "google" => "Google",
        crate::syscal::PROVIDER => folio_i18n::tr_static!("cal-acct-where-system"),
        crate::syscal::FAR => folio_i18n::tr_static!("cal-acct-where-far"),
        _ => folio_i18n::tr_static!("cal-acct-where-server"),
    }
}

/// The glyph of a kind of account (own drawings, not the services' logos).
pub fn provider_icon(p: &str) -> IconName {
    match p {
        "icloud" => IconName::BrandIcloud,
        "caldav" => IconName::BrandCaldav,
        "microsoft" => IconName::BrandMicrosoft,
        "google" => IconName::BrandGoogle,
        "ics" => IconName::Link,
        crate::syscal::PROVIDER | crate::syscal::FAR => IconName::Monitor,
        _ => IconName::Calendar,
    }
}

/// The tint of a kind of account's tile.
pub fn provider_tint(t: &Tokens, p: &str) -> Hsla {
    match p {
        "icloud" | "microsoft" => t.info,
        "caldav" => t.success,
        "google" => t.danger,
        "ics" => t.warning,
        crate::syscal::PROVIDER | crate::syscal::FAR => t.violet,
        _ => t.text_muted,
    }
}

/// «Se guarda …»: where a new account's access will be kept.
pub fn place_phrase(p: Place) -> &'static str {
    match p {
        Place::Keyring => folio_i18n::tr_static!("cal-acct-place-keyring"),
        Place::Notebook => folio_i18n::tr_static!("cal-acct-place-notebook"),
        Place::Session => folio_i18n::tr_static!("cal-acct-place-session"),
    }
}

/// «Crear reunión de Teams en los eventos nuevos» (Microsoft accounts; off unless turned on).
pub fn teams_on(a: &Account) -> bool {
    a.config.get("teams").and_then(|v| v.as_bool()) == Some(true)
}

/// A loose check that an Apple ID looks like an e-mail address.
pub fn looks_like_email(s: &str) -> bool {
    let s = s.trim();
    let Some((user, host)) = s.split_once('@') else { return false };
    !user.is_empty() && !s.contains(char::is_whitespace) && host.contains('.') && !host.starts_with('.') && !host.ends_with('.')
}

/// Which field of the form is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormField {
    Server,
    User,
    Password,
}

/// Check the form before anything is sent: the first empty or wrong field and what to say.
pub fn validate_form(provider: &str, server: &str, user: &str, password_empty: bool) -> Result<(), (FormField, &'static str)> {
    if provider == "icloud" {
        if user.trim().is_empty() {
            return Err((FormField::User, folio_i18n::tr_static!("cal-acct-err-apple-id")));
        }
        if !looks_like_email(user) {
            return Err((FormField::User, folio_i18n::tr_static!("cal-acct-err-not-email")));
        }
        if password_empty {
            return Err((FormField::Password, folio_i18n::tr_static!("cal-acct-err-app-password")));
        }
        return Ok(());
    }
    if server.trim().is_empty() {
        return Err((FormField::Server, folio_i18n::tr_static!("cal-acct-err-server")));
    }
    if user.trim().is_empty() {
        return Err((FormField::User, folio_i18n::tr_static!("cal-acct-err-user")));
    }
    if password_empty {
        return Err((FormField::Password, folio_i18n::tr_static!("cal-acct-err-password")));
    }
    Ok(())
}

/// The steps of the check that a CalDAV sign-in shows, and which one an error belongs to.
pub fn check_steps() -> [&'static str; 3] {
    use folio_i18n::tr_static;
    [tr_static!("cal-acct-step-address"), tr_static!("cal-acct-step-sign-in"), tr_static!("cal-acct-step-calendars")]
}

pub fn failed_step(kind: FetchErrorKind) -> usize {
    match kind {
        FetchErrorKind::Offline | FetchErrorKind::Config | FetchErrorKind::NotFound => 0,
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired => 1,
        _ => 2,
    }
}

/// The calendar new events go to at first: the server's main one, else the first that can be
/// written to, among those that are shown.
pub fn default_pick(cals: &[(bool, bool, bool)]) -> Option<usize> {
    // (shown, writable, primary)
    cals.iter().position(|&(on, w, p)| on && w && p).or_else(|| cals.iter().position(|&(on, w, _)| on && w))
}

/// "1 calendario" / "N calendarios".
pub fn calendars_text(n: usize) -> String {
    tr!("cal-acct-calendars", n = n)
}

/// Index in [`every_options`] of a stored interval (the nearest one).
pub fn every_index(min: u32) -> usize {
    every_options().iter().enumerate().min_by_key(|(_, (m, _))| (i64::from(*m) - i64::from(min)).abs()).map(|(i, _)| i).unwrap_or(1)
}

/// An account with its calendars, as the screens show it.
#[derive(Clone, Debug)]
pub struct AccountRow {
    pub stored: StoredAccount,
    pub sources: Vec<Source>,
    pub counts: HashMap<String, i64>,
}

impl AccountRow {
    pub fn id(&self) -> &str {
        &self.stored.account.id
    }
    pub fn provider(&self) -> &str {
        &self.stored.account.provider
    }
    pub fn display(&self) -> &str {
        &self.stored.account.display
    }
}

/// How an account stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcctHealth {
    Ok,
    Never,
    Syncing,
    Reauth,
    Error,
    /// The system calendar without the system's permission (it comes back from the system's
    /// settings, not from a new sign-in).
    NoAccess,
}

/// The title of a system calendar that cannot be read for lack of permission.
pub fn no_access_title() -> &'static str {
    folio_i18n::tr_static!("cal-acct-no-access-title")
}

/// The permission error of a system calendar, as its account shows it: the text under the status
/// line. `None`: it is not a system calendar or it has the permission.
pub fn no_access_detail(row: &AccountRow) -> Option<String> {
    if !crate::syscal::is_system(row.provider()) {
        return None;
    }
    let (kind, msg) = row.sources.iter().filter(|s| s.visible).find_map(|s| s.last_error.as_deref()).map(unpack_error)?;
    if kind != "auth" {
        return None;
    }
    Some(if crate::syscal::is_no_access(msg) { crate::wording::system_calendar_where_to_allow().to_string() } else { format!("{msg}.") })
}

/// The status line of an account: its state, the line, and the error (for «No se pudo sincronizar»).
pub fn account_health(row: &AccountRow, syncing: bool, now: i64) -> (AcctHealth, String, Option<String>) {
    if syncing {
        return (AcctHealth::Syncing, tr!("cal-acct-syncing"), None);
    }
    if row.stored.status == AccountStatus::Reauth {
        return (AcctHealth::Reauth, tr!("cal-acct-reauth"), None);
    }
    if let Some(d) = no_access_detail(row) {
        return (AcctHealth::NoAccess, no_access_title().into(), Some(d));
    }
    let last_ok = row.sources.iter().filter_map(|s| s.last_ok_ms).max();
    let err = row
        .sources
        .iter()
        .filter(|s| s.visible)
        .find_map(|s| s.last_error.as_deref())
        .map(|e| unpack_error(e).1.to_string())
        .or_else(|| (row.stored.status == AccountStatus::Error).then(|| row.stored.last_error.clone().unwrap_or_default()));
    if let Some(e) = err {
        let when = row.sources.iter().filter_map(|s| s.last_attempt_ms).max().map(|a| format!(" · {}", age_text(now - a))).unwrap_or_default();
        return (AcctHealth::Error, tr!("cal-acct-sync-failed", when = when.as_str()), Some(e).filter(|e| !e.is_empty()));
    }
    match last_ok {
        Some(ok) => (AcctHealth::Ok, tr!("cal-acct-up-to-date", age = age_text(now - ok)), None),
        // Its computer has to be on to read it.
        None if crate::syscal::is_far(row.provider()) => (AcctHealth::Never, tr!("cal-view-web-waits"), None),
        None => (AcctHealth::Never, tr!("cal-acct-never"), None),
    }
}

/// Whether `new` (just signed in) is an account this notebook already has: the same kind of
/// account, the same user and the same server address. Connecting it twice would show every
/// event twice.
pub fn already_connected(existing: &[Account], new: &Account) -> bool {
    if crate::syscal::is_system(&new.provider) {
        // There is one system: connecting it twice would show every event twice.
        return existing.iter().any(|a| crate::syscal::is_system(&a.provider));
    }
    let key = |a: &Account| {
        let url = a.config.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().trim_end_matches('/').to_lowercase();
        (a.provider.clone(), cal_accounts::account_user(a).trim().to_lowercase(), url)
    };
    let k = key(new);
    existing.iter().any(|a| key(a) == k)
}

/// Why the system calendar could not be read when connecting it (or checking it again).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SysProblem {
    /// The permission was refused (or taken away): the system's privacy settings give it back.
    Denied,
    /// A policy (MDM, parental controls, a group policy) does not let the user give it.
    Restricted(String),
    /// This system has nothing to read (or its calendar service is missing).
    Unavailable(String),
}

/// What a failed connection of the system calendar means for the dialog. `None`: an ordinary error.
pub fn sys_problem(e: &FetchError) -> Option<SysProblem> {
    match e.kind {
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired if crate::syscal::is_no_access(&e.message) => Some(SysProblem::Denied),
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired => Some(SysProblem::Restricted(e.message.clone())),
        FetchErrorKind::Config => Some(SysProblem::Unavailable(e.message.clone())),
        _ => None,
    }
}

/// Set once the system said it has no privacy page to open: the button is not offered again.
static NO_PRIVACY_PAGE: AtomicBool = AtomicBool::new(false);

/// Whether «Abrir ajustes de privacidad» is offered.
pub fn privacy_page_offered() -> bool {
    !NO_PRIVACY_PAGE.load(Ordering::Relaxed)
}

/// Open the system's privacy settings for calendars, off the UI thread. The answer is whether the
/// system has such a page (when not, the button is not offered any more).
pub fn open_privacy_page(cx: &gpui::App) -> Task<bool> {
    cx.background_spawn(async move {
        let ok = crate::syscal::backend().open_settings();
        if !ok {
            NO_PRIVACY_PAGE.store(true, Ordering::Relaxed);
        }
        ok
    })
}

/// Every account of a notebook with its calendars. Blocking.
pub fn load_accounts(db: &Path) -> anyhow::Result<Vec<AccountRow>> {
    let r = crate::opener::open_reader(db)?;
    let counts: HashMap<String, i64> = r.cal_source_item_counts()?.into_iter().collect();
    let mut out = Vec::new();
    for stored in r.cal_accounts()? {
        let sources: Vec<Source> = r.cal_account_sources(&stored.account.id)?.into_iter().map(|(s, _)| s).collect();
        let counts = sources.iter().map(|s| (s.id.clone(), counts.get(&s.id).copied().unwrap_or(0))).collect();
        out.push(AccountRow { stored, sources, counts });
    }
    Ok(out)
}

/// Sync every calendar of an account (first what changed here, then the server's). Blocking.
/// `Err` with the first problem; a closed session stops at once (the account asks to sign in).
pub fn sync_account(reg: &Registry, writer: &WriterHandle, db: &Path, account_id: &str) -> Result<usize, String> {
    let sources: Vec<Source> = {
        let r = crate::opener::open_reader(db).map_err(|e| format!("{e:#}"))?;
        r.cal_account_sources(account_id).map_err(|e| format!("{e:#}"))?.into_iter().map(|(s, _)| s).collect()
    };
    let now = Clock::now().now_ms;
    let mut first_err = None;
    let mut done = 0;
    for s in &sources {
        match cal_accounts::sync_source(reg, writer, db, s, now) {
            Ok(_) => done += 1,
            Err(e) if matches!(e.kind, FetchErrorKind::Auth | FetchErrorKind::AuthExpired) => return Err(e.message),
            Err(e) => {
                first_err.get_or_insert(e.message);
            }
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(done),
    }
}

fn write_job(writer: &WriterHandle, f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<()> + Send + 'static) -> Result<(), String> {
    writer.run_job_now("account", f).recv_timeout(Duration::from_secs(20)).map_err(|_| tr!("cal-acct-no-answer"))?
}

// ------------------------------------------------------------------------------ state

/// What the dialog needs of the open notebook.
#[derive(Clone)]
pub struct AccountCtx {
    pub db: PathBuf,
    pub writer: WriterHandle,
    pub encrypted: bool,
    pub registry: Arc<Registry>,
}

/// Colours already on screen (the accent, own calendars, other sources), so new calendars
/// without a colour of their own get one nobody else has.
fn used_colors(db: &std::path::Path) -> Vec<String> {
    let mut used = vec!["accent".to_string()];
    if let Ok(r) = crate::opener::open_reader(db) {
        used.extend(r.cal_calendars().unwrap_or_default().into_iter().map(|c| c.color));
        used.extend(r.cal_sources().unwrap_or_default().into_iter().map(|s| s.color));
    }
    used
}

/// What the dialog tells its host.
pub enum AccountDialogEvent {
    /// It left the screen (after its animation): drop it.
    Closed,
    /// Something stored changed: reload what is shown.
    Changed,
    /// A new account was stored; the host syncs it and says `message`.
    Connected { account_id: String, message: String },
    /// «Volver a iniciar sesión» worked; the host syncs the account and says `message`.
    SignedIn { account_id: String, message: String },
    /// «Sincronizar ahora» in «Configurar».
    SyncNow(String),
    /// «Desconectar» was confirmed: the host forgets the account after a while with «Deshacer».
    Disconnect(StoredAccount),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Form,
    Checking,
    /// Microsoft: the sign-in page is open in the browser.
    Browser,
    /// Microsoft: the user's organisation must approve Folio first.
    Admin,
    Pick,
    Saving,
    Done,
    Configure,
}

enum Purpose {
    Connect,
    Reauth(StoredAccount),
    Configure,
}

struct PickRow {
    remote: RemoteCalendar,
    name: Entity<TextField>,
    color: &'static str,
    on: bool,
}

pub struct CalAccountDialog {
    ctx: AccountCtx,
    provider: String,
    purpose: Purpose,
    focus: FocusHandle,
    presence: Presence,
    step: Step,
    step_epoch: usize,
    back: bool,
    // form
    server: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    error: Option<String>,
    error_epoch: usize,
    failed_at: Option<usize>,
    token: u64,
    found: Option<Found>,
    place: Place,
    // pick
    rows: Vec<PickRow>,
    palette: Option<usize>,
    default_row: Option<usize>,
    choosing: bool,
    choose_epoch: usize,
    save_error: Option<String>,
    // configure
    account: Option<AccountRow>,
    names: Vec<(String, Entity<TextField>)>,
    cfg_palette: Option<String>,
    syncing: bool,
    confirm: Presence,
    renames: HashMap<String, Task<()>>,
    // Microsoft
    ms_stop: Option<Arc<AtomicBool>>,
    ms_url: Option<String>,
    copied: bool,
    // system calendar
    sys_problem: Option<SysProblem>,
    sys_epoch: usize,
    _subs: Vec<Subscription>,
    row_subs: Vec<Subscription>,
}

impl EventEmitter<AccountDialogEvent> for CalAccountDialog {}

impl Focusable for CalAccountDialog {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CalAccountDialog {
    fn base(ctx: AccountCtx, provider: &str, purpose: Purpose, step: Step, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let icloud = provider == "icloud";
        let server = cx.new(|cx| TextField::plain("acct-server", folio_i18n::tr_static!("cal-acct-server-placeholder"), cx).icon(IconName::Link).max_chars(400));
        let user = cx.new(|cx| TextField::plain("acct-user", if icloud { "you@icloud.com" } else { "ana" }, cx).max_chars(200));
        let password = cx.new(|cx| TextField::secret("acct-password", &if icloud { "xxxx-xxxx-xxxx-xxxx".to_string() } else { tr!("cal-acct-password-placeholder") }, cx));
        let mut subs = Vec::new();
        for f in [&server, &user, &password] {
            subs.push(cx.subscribe_in(f, window, |this, _, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Submit => this.submit(window, cx),
                FieldEvent::Escape => this.escape(cx),
                FieldEvent::Changed => {
                    if this.error.is_some() && this.step == Step::Form {
                        // The message stays until the next attempt; only the red border goes.
                    }
                }
            }));
        }
        let mut presence = Presence::new(false);
        let hold = tokens(cx).motion_base;
        presence.set(true, hold, cx);
        // The keyring is asked once per run, off this thread; until then the text says the safe fallback.
        let encrypted = ctx.encrypted;
        cx.spawn(async move |this, cx| {
            let place = cx.background_spawn(async move {
                acct_secrets::probe_keyring();
                acct_secrets::best_place(encrypted)
            })
            .await;
            this.update(cx, |this, cx| {
                this.place = place;
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            place: acct_secrets::best_place(ctx.encrypted),
            ctx,
            provider: provider.to_string(),
            purpose,
            focus: cx.focus_handle(),
            presence,
            step,
            step_epoch: 0,
            back: false,
            server,
            user,
            password,
            error: None,
            error_epoch: 0,
            failed_at: None,
            token: 0,
            found: None,
            rows: Vec::new(),
            palette: None,
            default_row: None,
            choosing: false,
            choose_epoch: 0,
            save_error: None,
            account: None,
            names: Vec::new(),
            cfg_palette: None,
            syncing: false,
            confirm: Presence::new(false),
            renames: HashMap::new(),
            ms_stop: None,
            ms_url: None,
            copied: false,
            sys_problem: None,
            sys_epoch: 0,
            _subs: subs,
            row_subs: Vec::new(),
        }
    }

    /// «Conectar iCloud» / «Conectar CalDAV».
    pub fn connect(ctx: AccountCtx, provider: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = Self::base(ctx, provider, Purpose::Connect, Step::Form, window, cx);
        if cal_accounts::is_oauth(provider) || crate::syscal::is_system(provider) {
            window.focus(&me.focus, cx);
            return me;
        }
        let first = if provider == "icloud" { &me.user } else { &me.server };
        first.update(cx, |f, cx| f.focus(window, cx));
        me
    }

    /// «Volver a iniciar sesión»: the address and the user stay as they were.
    pub fn reauth(ctx: AccountCtx, stored: StoredAccount, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let provider = stored.account.provider.clone();
        let user = cal_accounts::account_user(&stored.account);
        let server = stored.account.config.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let me = Self::base(ctx, &provider, Purpose::Reauth(stored), Step::Form, window, cx);
        me.user.update(cx, |f, cx| {
            f.set_value(&user, cx);
            f.set_disabled(true, cx);
        });
        me.server.update(cx, |f, cx| {
            f.set_value(&server, cx);
            f.set_disabled(true, cx);
        });
        if cal_accounts::is_oauth(&provider) {
            window.focus(&me.focus, cx);
        } else {
            me.password.update(cx, |f, cx| f.focus(window, cx));
        }
        me
    }

    /// «Configurar» an account.
    pub fn configure(ctx: AccountCtx, row: AccountRow, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let provider = row.provider().to_string();
        let mut me = Self::base(ctx, &provider, Purpose::Configure, Step::Configure, window, cx);
        me.set_account(row, cx);
        window.focus(&me.focus, cx);
        me
    }

    /// The account of «Configurar» as stored now (the host calls this after every load).
    pub fn set_account(&mut self, row: AccountRow, cx: &mut Context<Self>) {
        if !matches!(self.purpose, Purpose::Configure) {
            return;
        }
        // One name field per calendar, made once; a field being edited keeps what is typed.
        for s in &row.sources {
            if !self.names.iter().any(|(id, _)| id == &s.id) {
                let field = cx.new(|cx| TextField::plain(&format!("acct-name-{}", s.id), folio_i18n::tr_static!("cal-acct-name"), cx).max_chars(60));
                field.update(cx, |f, cx| f.set_value(&s.name, cx));
                let sid = s.id.clone();
                self.row_subs.push(cx.subscribe(&field, move |this, field, ev: &FieldEvent, cx| match ev {
                    FieldEvent::Changed => this.schedule_rename(&sid, field.read(cx).value().to_string(), cx),
                    FieldEvent::Submit => {
                        let v = field.read(cx).value().to_string();
                        this.rename_now(&sid, v, cx);
                    }
                    FieldEvent::Escape => this.escape(cx),
                }));
                self.names.push((s.id.clone(), field));
            }
        }
        self.account = Some(row);
        cx.notify();
    }

    /// The host started or finished «Sincronizar ahora».
    pub fn set_syncing(&mut self, on: bool, cx: &mut Context<Self>) {
        self.syncing = on;
        cx.notify();
    }

    /// The account this dialog configures or signs in again, if any.
    pub fn account_id(&self) -> Option<String> {
        match &self.purpose {
            Purpose::Reauth(s) => Some(s.account.id.clone()),
            Purpose::Configure => self.account.as_ref().map(|a| a.id().to_string()),
            Purpose::Connect => None,
        }
    }

    // ------------------------------------------------------------ flow

    fn go(&mut self, step: Step, back: bool, cx: &mut Context<Self>) {
        self.step = step;
        self.back = back;
        self.step_epoch += 1;
        self.palette = None;
        self.choosing = false;
        cx.notify();
    }

    /// Close the dialog (and forget what was typed).
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.token += 1;
        self.stop_browser();
        self.found = None;
        self.password.update(cx, |f, cx| f.clear(cx));
        self.flush_renames(cx);
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.confirm.set(false, hold, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(AccountDialogEvent::Closed)).ok();
        })
        .detach();
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.confirm.is_open() {
            let hold = tokens(cx).motion_base;
            self.confirm.set(false, hold, cx);
        } else if self.choosing || self.palette.is_some() || self.cfg_palette.is_some() {
            self.choosing = false;
            self.palette = None;
            self.cfg_palette = None;
            cx.notify();
        } else if matches!(self.step, Step::Checking | Step::Browser | Step::Admin) {
            self.cancel_check(cx);
        } else {
            self.close(cx);
        }
    }

    fn cancel_check(&mut self, cx: &mut Context<Self>) {
        self.token += 1;
        self.stop_browser();
        self.go(Step::Form, true, cx);
    }

    fn stop_browser(&mut self) {
        if let Some(stop) = self.ms_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.ms_url = None;
    }

    /// «Iniciar sesión con Microsoft»: listen on a loopback address, open Microsoft's page in the
    /// browser and wait for it in the background; then list the calendars (or, when signing in
    /// again, keep the new session of the same account).
    fn ms_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_browser();
        self.error = None;
        self.failed_at = None;
        self.token += 1;
        let token = self.token;
        let lb = match crate::ms_oauth::Loopback::bind() {
            Ok(lb) => lb,
            Err(e) => {
                crate::diag::error("accounts: could not open the local port for sign-in", &[("error", crate::diag::err(&e))]);
                self.error = Some(tr!("cal-acct-err-prepare", err = e.to_string()));
                self.error_epoch += 1;
                cx.notify();
                return;
            }
        };
        let hint = match &self.purpose {
            Purpose::Reauth(s) => Some(cal_accounts::account_user(&s.account)),
            _ => None,
        };
        let reauth_flag = hint.is_some();
        let redirect = lb.redirect_uri();
        let pkce = crate::ms_oauth::Pkce::new();
        let state = crate::ms_oauth::random_state();
        let url = crate::ms_oauth::authorize_url(&redirect, &state, &pkce.challenge, hint.as_deref());
        crate::diag::info("accounts: opening the browser to sign in to Microsoft", &[("reauthenticating", reauth_flag.into())]);
        crate::kinds::open_url(cx, &url);
        self.ms_url = Some(url);
        let stop = Arc::new(AtomicBool::new(false));
        self.ms_stop = Some(stop.clone());
        self.go(Step::Browser, false, cx);
        window.focus(&self.focus, cx);
        let (reg, provider, db, writer) = (self.ctx.registry.clone(), self.provider.clone(), self.ctx.db.clone(), self.ctx.writer.clone());
        let reauth = match &self.purpose {
            Purpose::Reauth(s) => Some(s.account.clone()),
            _ => None,
        };
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    use crate::ms_oauth::SignInError as E;
                    let code = lb.wait(&state, &stop, crate::ms_oauth::WAIT)?;
                    let now = Clock::now().now_ms;
                    let tokens = crate::ms_oauth::exchange_code(cal_accounts::http(), &code, &pkce.verifier, &redirect, now)
                        .map_err(|e| E::Failed(cal_accounts::sign_in_message(&provider, &e)))?;
                    if let Some(account) = reauth {
                        cal_accounts::reauth_oauth(&reg, &writer, &db, &account, tokens).map_err(|e| E::Failed(cal_accounts::sign_in_message(&provider, &e)))?;
                        return Ok(None);
                    }
                    let found = cal_accounts::sign_in_oauth(&reg, &provider, tokens).map_err(|e| E::Failed(cal_accounts::sign_in_message(&provider, &e)))?;
                    let existing: Vec<Account> = crate::opener::open_reader(&db).ok().and_then(|r| r.cal_accounts().ok()).unwrap_or_default().into_iter().map(|s| s.account).collect();
                    Ok(Some((found, used_colors(&db), existing)))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.token != token {
                    return;
                }
                this.ms_stop = None;
                match &res {
                    Ok(None) => crate::diag::info("accounts: Microsoft session renewed", &[]),
                    Ok(Some((f, _, _))) => crate::diag::info("accounts: Microsoft session started", &[("calendars", f.calendars.len().into())]),
                    Err(e) => crate::diag::debug("accounts: the Microsoft flow ended without a session", &[("result", crate::diag::text(format!("{e:?}")))]),
                }
                match res {
                    Ok(None) => this.reauth_done(cx),
                    Ok(Some((found, _, existing))) if already_connected(&existing, &found.account) => {
                        crate::ms_oauth::forget_access(&found.account.id);
                        drop(found);
                        this.error = Some(tr!("cal-acct-err-already"));
                        this.error_epoch += 1;
                        this.go(Step::Form, true, cx);
                    }
                    Ok(Some((found, used, _))) => this.signed_in(found, used, cx),
                    Err(crate::ms_oauth::SignInError::AdminApproval) => {
                        this.copied = false;
                        this.go(Step::Admin, false, cx);
                    }
                    Err(crate::ms_oauth::SignInError::Stopped) => this.go(Step::Form, true, cx),
                    Err(e) => {
                        this.error = Some(e.message());
                        this.error_epoch += 1;
                        this.go(Step::Form, true, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.step {
            Step::Form if self.is_system() => self.sys_go(window, cx),
            Step::Form if cal_accounts::is_oauth(&self.provider) => self.ms_go(window, cx),
            Step::Form => self.check(window, cx),
            Step::Pick => self.save(cx),
            _ => {}
        }
    }

    fn is_system(&self) -> bool {
        crate::syscal::is_system(&self.provider)
    }

    fn is_far(&self) -> bool {
        crate::syscal::is_far(&self.provider)
    }

    /// «Dar acceso» / «Volver a comprobar»: ask the system for the permission (it may show its own
    /// prompt; this waits for the answer in the background) and list its calendars.
    fn sys_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.token += 1;
        let token = self.token;
        self.go(Step::Checking, false, cx);
        window.focus(&self.focus, cx);
        let (reg, db) = (self.ctx.registry.clone(), self.ctx.db.clone());
        cx.spawn(async move |this, cx| {
            // `Err(None)`: this notebook has it already.
            let res: Result<(Found, Vec<String>), Option<FetchError>> = cx
                .background_spawn(async move {
                    let existing: Vec<Account> = crate::opener::open_reader(&db).ok().and_then(|r| r.cal_accounts().ok()).unwrap_or_default().into_iter().map(|s| s.account).collect();
                    let draft = Account { id: String::new(), provider: crate::syscal::PROVIDER.into(), display: String::new(), config: serde_json::json!({}) };
                    if already_connected(&existing, &draft) {
                        return Err(None);
                    }
                    let found = cal_accounts::sign_in_system(&reg).map_err(Some)?;
                    Ok((found, used_colors(&db)))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.token != token {
                    return;
                }
                match res {
                    Ok((found, _)) if found.calendars.is_empty() => {
                        this.sys_problem = None;
                        this.error = Some(tr!("cal-acct-err-no-sys-cal"));
                        this.error_epoch += 1;
                        this.go(Step::Form, true, cx);
                    }
                    Ok((found, used)) => {
                        this.sys_problem = None;
                        this.signed_in(found, used, cx);
                    }
                    Err(None) => {
                        this.sys_problem = None;
                        this.error = Some(tr!("cal-acct-err-sys-already"));
                        this.error_epoch += 1;
                        this.go(Step::Form, true, cx);
                    }
                    Err(Some(e)) => {
                        match sys_problem(&e) {
                            Some(p) => {
                                this.sys_problem = Some(p);
                                this.sys_epoch += 1;
                            }
                            None => {
                                this.sys_problem = None;
                                this.error = Some(e.message);
                                this.error_epoch += 1;
                            }
                        }
                        this.go(Step::Form, true, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// «Abrir ajustes de privacidad»: when the system has no such page, the button goes away and
    /// the text already says where to look.
    fn open_privacy(&mut self, cx: &mut Context<Self>) {
        let task = open_privacy_page(cx);
        cx.spawn(async move |this, cx| {
            let _ = task.await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    fn field(&self, f: FormField) -> &Entity<TextField> {
        match f {
            FormField::Server => &self.server,
            FormField::User => &self.user,
            FormField::Password => &self.password,
        }
    }

    /// Validate the form, then check the sign-in with the server in the background.
    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let server = if self.provider == "icloud" { String::new() } else { self.server.read(cx).value().trim().to_string() };
        let user = self.user.read(cx).value().trim().to_string();
        let empty = self.password.read(cx).is_empty();
        if let Err((which, msg)) = validate_form(&self.provider, &server, &user, empty) {
            self.error = Some(msg.into());
            self.error_epoch += 1;
            self.failed_at = None;
            let f = self.field(which).clone();
            f.update(cx, |f, cx| {
                f.fail(cx);
                f.focus(window, cx);
            });
            cx.notify();
            return;
        }
        let password = Zeroizing::new(self.password.read(cx).value().to_string());
        self.error = None;
        self.failed_at = None;
        self.token += 1;
        let token = self.token;
        self.go(Step::Checking, false, cx);
        window.focus(&self.focus, cx);
        let (reg, provider, db) = (self.ctx.registry.clone(), self.provider.clone(), self.ctx.db.clone());
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let found = cal_accounts::sign_in(&reg, &provider, &server, &user, password)?;
                    let existing: Vec<Account> = crate::opener::open_reader(&db).ok().and_then(|r| r.cal_accounts().ok()).unwrap_or_default().into_iter().map(|s| s.account).collect();
                    Ok((found, used_colors(&db), existing))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.token != token {
                    return;
                }
                match res {
                    Ok((found, _, existing)) if matches!(this.purpose, Purpose::Connect) && already_connected(&existing, &found.account) => {
                        drop(found);
                        this.password.update(cx, |f, cx| f.clear(cx));
                        this.error = Some(tr!("cal-acct-err-already"));
                        this.error_epoch += 1;
                        this.failed_at = None;
                        this.go(Step::Form, true, cx);
                    }
                    Ok((found, used, _)) => this.signed_in(found, used, cx),
                    Err(e) => {
                        this.error = Some(cal_accounts::sign_in_message(&this.provider, &e));
                        this.error_epoch += 1;
                        this.failed_at = Some(failed_step(e.kind));
                        let f = if failed_step(e.kind) == 1 { this.password.clone() } else if this.provider == "icloud" { this.user.clone() } else { this.server.clone() };
                        f.update(cx, |f, cx| f.fail(cx));
                        this.go(Step::Form, true, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn signed_in(&mut self, found: Found, used: Vec<String>, cx: &mut Context<Self>) {
        if let Purpose::Reauth(stored) = &self.purpose {
            // Only the new secret is stored: the calendars stay as they were.
            let (writer, db, account) = (self.ctx.writer.clone(), self.ctx.db.clone(), stored.account.clone());
            let token = self.token;
            self.go(Step::Saving, false, cx);
            cx.spawn(async move |this, cx| {
                let res = cx.background_spawn(async move { cal_accounts::update_secret(&writer, &db, &account, &found.password).map_err(|e| format!("{e:#}")) }).await;
                this.update(cx, |this, cx| {
                    if this.token != token {
                        return;
                    }
                    match res {
                        Ok(()) => this.reauth_done(cx),
                        Err(e) => {
                            this.error = Some(tr!("cal-acct-err-save-access", err = e.to_string()));
                            this.error_epoch += 1;
                            this.go(Step::Form, true, cx);
                        }
                    }
                })
                .ok();
            })
            .detach();
            return;
        }
        self.password.update(cx, |f, cx| f.clear(cx));
        let colors = cal_accounts::colors_for(&found.calendars, &used);
        self.rows.clear();
        self.row_subs.clear();
        for (i, (c, color)) in found.calendars.iter().zip(colors).enumerate() {
            let name = cx.new(|cx| TextField::plain(&format!("acct-pick-{i}"), folio_i18n::tr_static!("cal-acct-name"), cx).max_chars(60));
            name.update(cx, |f, cx| f.set_value(&c.name, cx));
            self.row_subs.push(cx.subscribe(&name, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.save(cx),
                FieldEvent::Escape => this.escape(cx),
                FieldEvent::Changed => cx.notify(),
            }));
            self.rows.push(PickRow { remote: c.clone(), name, color, on: true });
        }
        self.default_row = default_pick(&self.pick_flags());
        self.found = Some(found);
        self.save_error = None;
        self.go(Step::Pick, false, cx);
    }

    fn reauth_done(&mut self, cx: &mut Context<Self>) {
        let Purpose::Reauth(stored) = &self.purpose else { return };
        let (id, display) = (stored.account.id.clone(), stored.account.display.clone());
        self.go(Step::Done, false, cx);
        let wait = if tokens(cx).reduce_motion { Duration::from_millis(400) } else { Duration::from_millis(1100) };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                cx.emit(AccountDialogEvent::SignedIn { account_id: id, message: tr!("cal-acct-signed-in-again", name = display.as_str()) });
                this.close(cx);
            })
            .ok();
        })
        .detach();
    }

    fn pick_flags(&self) -> Vec<(bool, bool, bool)> {
        self.rows.iter().map(|r| (r.on, r.remote.writable, r.remote.is_primary)).collect()
    }

    fn toggle_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(r) = self.rows.get_mut(i) else { return };
        r.on = !r.on;
        if self.default_row.is_none_or(|d| !self.rows[d].on) {
            self.default_row = default_pick(&self.pick_flags());
        }
        cx.notify();
    }

    /// «Listo»: store the account, its calendars and its access.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.step != Step::Pick || !self.rows.iter().any(|r| r.on) {
            return;
        }
        let Some(found) = self.found.take() else { return };
        let chosen: Vec<Chosen> = self
            .rows
            .iter()
            .map(|r| {
                let typed = r.name.read(cx).value().trim().to_string();
                Chosen { remote: r.remote.clone(), name: if typed.is_empty() { r.remote.name.clone() } else { typed }, color: r.color.to_string(), visible: r.on }
            })
            .collect();
        let shown = chosen.iter().filter(|c| c.visible).count();
        let default_remote = self.default_row.and_then(|i| self.rows.get(i)).map(|r| r.remote.id.clone());
        let (writer, db, encrypted) = (self.ctx.writer.clone(), self.ctx.db.clone(), self.ctx.encrypted);
        let provider = self.provider.clone();
        self.save_error = None;
        self.go(Step::Saving, false, cx);
        let token = self.token;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    acct_secrets::probe_keyring();
                    let place = acct_secrets::best_place(encrypted);
                    let sort = crate::opener::open_reader(&db).ok().and_then(|r| r.cal_accounts().ok()).map(|a| a.len() as i64).unwrap_or(0);
                    cal_accounts::save_account(&writer, &db, place, found, chosen, default_remote, sort).map_err(|e| format!("{e:#}"))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.token != token {
                    return;
                }
                match res {
                    Ok(id) => {
                        let message = tr!("cal-acct-connected", provider = provider_name(&provider), calendars = calendars_text(shown));
                        cx.emit(AccountDialogEvent::Connected { account_id: id, message });
                        this.close(cx);
                    }
                    Err(e) => {
                        // The sign-in was used up: ask for it again.
                        this.error = Some(tr!("cal-acct-err-save-account", err = e.to_string()));
                        this.error_epoch += 1;
                        this.go(Step::Form, true, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ configure

    fn edit_source(&mut self, sid: &str, edit: impl FnOnce(&mut Source), cx: &mut Context<Self>) {
        let Some(row) = self.account.as_mut() else { return };
        let Some(s) = row.sources.iter_mut().find(|s| s.id == sid) else { return };
        edit(s);
        let s = s.clone();
        self.store(move |st| st.cal_put_source(&s), cx);
        cx.notify();
    }

    fn store(&mut self, f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<()> + Send + 'static, cx: &mut Context<Self>) {
        let writer = self.ctx.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { write_job(&writer, f) }).await;
            this.update(cx, |this, cx| {
                if let Err(e) = res {
                    this.save_error = Some(tr!("cal-acct-err-save", err = e.to_string()));
                }
                cx.emit(AccountDialogEvent::Changed);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn schedule_rename(&mut self, sid: &str, text: String, cx: &mut Context<Self>) {
        let id = sid.to_string();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            this.update(cx, |this, cx| this.rename_now(&id, text, cx)).ok();
        });
        self.renames.insert(sid.to_string(), task);
    }

    fn rename_now(&mut self, sid: &str, text: String, cx: &mut Context<Self>) {
        self.renames.remove(sid);
        let text = text.trim().to_string();
        let same = self.account.as_ref().and_then(|a| a.sources.iter().find(|s| s.id == sid)).is_some_and(|s| s.name == text);
        if text.is_empty() || same {
            return;
        }
        self.edit_source(sid, |s| s.name = text, cx);
    }

    /// «Volver a iniciar sesión» from «Configurar»: the same dialog turns into the sign-in form.
    fn sign_in_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(stored) = self.account.as_ref().map(|a| a.stored.clone()) else { return };
        self.flush_renames(cx);
        *self = Self::reauth(self.ctx.clone(), stored, window, cx);
        cx.notify();
    }

    fn flush_renames(&mut self, cx: &mut Context<Self>) {
        let pending: Vec<String> = self.renames.keys().cloned().collect();
        for sid in pending {
            if let Some((_, f)) = self.names.iter().find(|(id, _)| *id == sid) {
                let v = f.read(cx).value().to_string();
                self.rename_now(&sid, v, cx);
            }
        }
    }

    fn set_default(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.choosing = false;
        let Some(row) = self.account.as_mut() else { return };
        if let Some(obj) = row.stored.account.config.as_object_mut() {
            obj.insert("default_source".into(), serde_json::json!(sid));
        }
        let (account, sort) = (row.stored.account.clone(), row.stored.sort);
        self.store(move |st| st.cal_put_account(&account, sort), cx);
        cx.notify();
    }

    /// «Ver también en mis otros equipos» of the system's calendar.
    fn set_share(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(row) = self.account.as_mut() else { return };
        if let Some(obj) = row.stored.account.config.as_object_mut() {
            obj.insert("share".into(), serde_json::json!(on));
        }
        let id = row.stored.account.id.clone();
        self.store(move |st| st.cal_account_share(&id, on), cx);
        cx.notify();
    }

    fn set_teams(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(row) = self.account.as_mut() else { return };
        if let Some(obj) = row.stored.account.config.as_object_mut() {
            obj.insert("teams".into(), serde_json::json!(on));
        }
        let (account, sort) = (row.stored.account.clone(), row.stored.sort);
        self.store(move |st| st.cal_put_account(&account, sort), cx);
        cx.notify();
    }

    fn set_every(&mut self, i: usize, cx: &mut Context<Self>) {
        let min = every_options()[i.min(every_options().len() - 1)].0;
        let Some(row) = self.account.as_mut() else { return };
        for s in &mut row.sources {
            s.interval_min = min;
        }
        let sources = row.sources.clone();
        self.store(
            move |st| {
                for s in &sources {
                    st.cal_put_source(s)?;
                }
                Ok(())
            },
            cx,
        );
        cx.notify();
    }

    fn confirm_disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(row) = &self.account else { return };
        cx.emit(AccountDialogEvent::Disconnect(row.stored.clone()));
        self.close(cx);
    }
}

// ------------------------------------------------------------------------------ rendering

fn label(t: &Tokens, s: impl Into<SharedString>) -> gpui::Div {
    div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).pb(t.space_1).child(s.into())
}

fn hint(t: &Tokens, s: impl Into<SharedString>) -> gpui::Div {
    div().pt(t.space_1).text_size(t.text_xs).line_height(gpui::relative(t.line_normal)).text_color(t.text_faint).child(s.into())
}

/// A round colour choice; the selected one wears a ring.
fn swatch(t: &Tokens, id: SharedString, key: &str, on: bool) -> folio_ui::Tap {
    let c = cal_color(t, key);
    folio_ui::tap(id)
        .flex_none()
        .size(px(22.))
        .rounded(t.radius_full)
        .border_2()
        .border_color(if on { t.text_strong } else { gpui::transparent_black() })
        .p(px(2.))
        .cursor_pointer()
        .hover(|d| d.opacity(0.8))
        .child(div().size_full().rounded(t.radius_full).bg(c))
}

/// The coloured square of a calendar that opens its palette.
fn color_button(t: &Tokens, id: SharedString, key: &str) -> folio_ui::Tap {
    let color = cal_color(t, key);
    folio_ui::tap(id)
        .flex_none()
        .size(px(26.))
        .rounded(t.radius_md)
        .bg(color.opacity(0.22))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|d| d.opacity(0.8))
        .child(div().size(px(12.)).rounded(t.radius_full).bg(color))
}

/// The tinted tile of a kind of account.
pub fn provider_tile(t: &Tokens, provider: &str, size: gpui::Pixels) -> gpui::Div {
    let tint = provider_tint(t, provider);
    div()
        .flex_none()
        .size(size)
        .rounded(t.radius_md)
        .bg(tint.opacity(0.14))
        .border_1()
        .border_color(tint.opacity(0.28))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(provider_icon(provider)).size(size * 0.5).color(tint))
}

/// A status line of an account (used by the card and by «Configurar»).
pub fn status_el(t: &Tokens, health: AcctHealth, text: String, id: SharedString) -> AnyElement {
    let (icon, color) = match health {
        AcctHealth::Syncing => (Icon::new(IconName::RefreshCw).size(t.icon_xs).color(t.info).spin(true), t.text_muted),
        AcctHealth::Reauth => (Icon::new(IconName::TriangleAlert).size(t.icon_xs).color(t.warning), t.warning),
        AcctHealth::NoAccess => (Icon::new(IconName::Lock).size(t.icon_xs).color(t.warning), t.warning),
        AcctHealth::Error => (Icon::new(IconName::CircleAlert).size(t.icon_xs).color(t.danger), t.danger_text),
        AcctHealth::Ok => (Icon::new(IconName::CircleCheck).size(t.icon_xs).color(t.accent_text), t.text_muted),
        AcctHealth::Never => (Icon::new(IconName::Clock).size(t.icon_xs).color(t.text_faint), t.text_muted),
    };
    let el = div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(color).child(icon).child(div().min_w_0().child(text));
    // Replays when the state changes (syncing → al día).
    fade_in(el, replay_id(id, health as usize), t).into_any_element()
}

impl CalAccountDialog {
    fn title(&self) -> String {
        let n = provider_name(&self.provider);
        match (&self.purpose, self.step) {
            (Purpose::Configure, _) => self.account.as_ref().map(|a| a.display().to_string()).unwrap_or_else(|| n.into()),
            (Purpose::Reauth(_), _) => tr!("cal-acct-title-reauth", name = n),
            (_, Step::Pick | Step::Saving) => tr!("cal-acct-title-pick"),
            _ => tr!("cal-acct-title-connect", name = n),
        }
    }

    fn subtitle(&self) -> String {
        match (&self.purpose, self.step) {
            (Purpose::Configure, _) if self.is_system() => tr!("cal-acct-sub-system-config"),
            (Purpose::Configure, _) => provider_name(&self.provider).into(),
            (_, Step::Pick | Step::Saving) if self.is_system() => tr!("cal-acct-sub-system-pick", provider = provider_name(&self.provider)),
            (Purpose::Reauth(_), _) if self.provider == "icloud" => tr!("cal-acct-sub-icloud-reauth"),
            (Purpose::Reauth(s), _) if self.provider == "microsoft" => s.account.display.clone(),
            (Purpose::Reauth(_), _) => tr!("cal-acct-sub-server-reauth"),
            (_, Step::Pick | Step::Saving) => {
                let who = self.found.as_ref().map(|f| f.account.display.clone()).unwrap_or_default();
                tr!("cal-acct-sub-who", who = who.as_str(), provider = provider_name(&self.provider))
            }
            _ if self.provider == "icloud" => tr!("cal-acct-sub-icloud"),
            _ if self.provider == "microsoft" => tr!("cal-acct-sub-microsoft"),
            _ if self.is_system() => tr!("cal-acct-readonly"),
            _ => tr!("cal-acct-sub-caldav"),
        }
    }

    fn error_note(&self, t: &Tokens) -> Option<AnyElement> {
        let e = self.error.clone()?;
        let note = Callout::new().tone(CalloutTone::Danger).icon(IconName::CircleAlert).text(e);
        Some(slide_in(div().child(note), replay_id("acct-err", self.error_epoch), t, Edge::Top, px(4.), t.motion_base).into_any_element())
    }

    /// Microsoft, frame 4: what Folio will be allowed to do and the button that opens the browser.
    fn render_ms_start(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let reauth = matches!(self.purpose, Purpose::Reauth(_));
        let mut col = div().flex().flex_col().gap(t.space_3);
        if reauth {
            col = col.child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(
                folio_i18n::tr_static!("cal-acct-ms-reauth"),
            ));
        }
        col = col.child(
            div()
                .text_size(t.text_sm)
                .text_color(t.text_secondary)
                .child(folio_i18n::tr_static!("cal-acct-ms-intro")),
        );
        let perms = [
            tr!("cal-acct-ms-perm-read"),
            tr!("cal-acct-ms-perm-write"),
        ];
        let mut ul = div().flex().flex_col().gap(t.space_1_5);
        let keep = tr!("cal-acct-ms-perm-keep", place = place_phrase(self.place));
        for (i, text) in perms.iter().map(|s| s.to_string()).chain(std::iter::once(keep)).enumerate() {
            let li = div()
                .flex()
                .items_start()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .text_color(t.text_secondary)
                .child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text))
                .child(div().min_w_0().child(text));
            ul = ul.child(stagger(li, replay_id(format!("acct-perm-{i}"), self.step_epoch), t, i, Duration::from_millis(60), t.motion_base));
        }
        let go = Button::new("acct-ms-go", if reauth { folio_i18n::tr_static!("cal-acct-ms-go-reauth") } else { folio_i18n::tr_static!("cal-acct-ms-go") })
            .primary()
            .icon(IconName::BrandMicrosoft)
            .on_click(cx.listener(|this, _, window, cx| this.ms_go(window, cx)));
        col.child(ul).child(div().pt(t.space_1).flex().justify_center().child(go)).children(self.error_note(t)).into_any_element()
    }

    /// The system calendar, first step: what Folio will read and that the system asks; or, after a
    /// refusal, why it cannot read and what to do.
    fn render_sys_start(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if let Some(p) = &self.sys_problem {
            let (icon, tint, title, text): (IconName, Hsla, &str, String) = match p {
                SysProblem::Denied => (IconName::Lock, t.warning, no_access_title(), tr!("cal-acct-sys-denied", r#where = crate::wording::system_calendar_where_to_allow())),
                SysProblem::Restricted(m) => (IconName::ShieldCheck, t.warning, folio_i18n::tr_static!("cal-acct-sys-restricted-title"), tr!("cal-acct-sys-restricted", msg = m.as_str())),
                SysProblem::Unavailable(m) => (IconName::CircleAlert, t.text_muted, folio_i18n::tr_static!("cal-acct-sys-unavailable-title"), tr!("cal-acct-sys-unavailable", msg = m.as_str())),
            };
            let ring = div().size(px(52.)).rounded(t.radius_full).bg(tint.opacity(0.14)).flex().items_center().justify_center().child(Icon::new(icon).size(px(24.)).color(tint));
            let col = div()
                .flex()
                .flex_col()
                .items_center()
                .gap(t.space_2)
                .py(t.space_3)
                .child(ring)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
                .child(div().text_size(t.text_sm).text_color(t.text_muted).max_w(px(400.)).text_center().child(text))
                .children((*p == SysProblem::Denied && privacy_page_offered()).then(|| {
                    div().pt(t.space_2).child(
                        Button::new("acct-sys-privacy", folio_i18n::tr_static!("cal-acct-open-privacy")).outline().icon(IconName::ExternalLink).on_click(cx.listener(|this, _, _, cx| this.open_privacy(cx))),
                    )
                }));
            // Replays at every new answer («Volver a comprobar» that is still refused shakes it in again).
            return div()
                .flex()
                .flex_col()
                .gap(t.space_3)
                .child(slide_in(col, replay_id("acct-sys-problem", self.sys_epoch), t, Edge::Top, px(6.), t.motion_slow))
                .children(self.error_note(t))
                .into_any_element();
        }
        let mut col = div().flex().flex_col().gap(t.space_3).child(div().text_size(t.text_sm).text_color(t.text_secondary).child(
            folio_i18n::tr_static!("cal-acct-sys-intro"),
        ));
        let points = [
            (IconName::Eye, folio_i18n::tr_static!("cal-acct-sys-pt-readonly")),
            (IconName::Lock, folio_i18n::tr_static!("cal-acct-sys-pt-local")),
            (IconName::RefreshCw, folio_i18n::tr_static!("cal-acct-sys-pt-auto")),
        ];
        let mut ul = div().flex().flex_col().gap(t.space_1_5);
        for (i, (icon, text)) in points.into_iter().enumerate() {
            let li = div()
                .flex()
                .items_start()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .text_color(t.text_secondary)
                .child(Icon::new(icon).size(t.icon_sm).color(t.accent_text))
                .child(div().min_w_0().child(text));
            ul = ul.child(stagger(li, replay_id(format!("acct-sys-pt-{i}"), self.step_epoch), t, i, Duration::from_millis(60), t.motion_base));
        }
        col = col.child(ul);
        let prompt = crate::wording::system_calendar_prompt();
        if !prompt.is_empty() {
            col = col.child(fade_in(Callout::new().tone(CalloutTone::Info).icon(IconName::Info).text(prompt), replay_id("acct-sys-prompt", self.step_epoch), t));
        }
        col.children(self.error_note(t)).into_any_element()
    }

    /// Microsoft: «Tu organización tiene que aprobar Folio».
    fn render_admin(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ring = div()
            .size(px(52.))
            .rounded(t.radius_full)
            .bg(t.warning.opacity(0.14))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::ShieldCheck).size(px(24.)).color(t.warning));
        let copy = Button::new("acct-ms-copy", if self.copied { folio_i18n::tr_static!("cal-acct-admin-copied") } else { folio_i18n::tr_static!("cal-acct-admin-copy") })
            .variant(if self.copied { ButtonVariant::Primary } else { ButtonVariant::Outline })
            .icon(if self.copied { IconName::Check } else { IconName::Copy })
            .on_click(cx.listener(|this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::ms_oauth::admin_consent_url()));
                this.copied = true;
                cx.notify();
            }));
        let note = if self.copied {
            folio_i18n::tr_static!("cal-acct-admin-note-copied")
        } else {
            folio_i18n::tr_static!("cal-acct-admin-note")
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_2)
            .py(t.space_3)
            .child(ring)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-acct-admin-title")))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).max_w(px(400.)).text_center().child(
                folio_i18n::tr_static!("cal-acct-admin-text"),
            ))
            .child(div().pt(t.space_2).flex().justify_center().child(copy))
            .child(fade_in(div().text_size(t.text_xs).text_color(t.text_faint).text_center().child(note), replay_id("acct-ms-note", self.copied as usize), t))
            .into_any_element()
    }

    fn render_form(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if cal_accounts::is_oauth(&self.provider) {
            return self.render_ms_start(t, cx);
        }
        if self.is_system() {
            return self.render_sys_start(t, cx);
        }
        let reauth = matches!(self.purpose, Purpose::Reauth(_));
        let mut col = div().flex().flex_col().gap(t.space_3);
        if reauth {
            let text = if self.provider == "icloud" {
                folio_i18n::tr_static!("cal-acct-reauth-icloud")
            } else {
                folio_i18n::tr_static!("cal-acct-reauth-server")
            };
            col = col.child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(text));
        }
        if self.provider == "icloud" {
            let mut user = div().child(label(t, folio_i18n::tr_static!("cal-acct-apple-id"))).child(self.user.clone());
            if reauth {
                user = user.child(hint(t, folio_i18n::tr_static!("cal-acct-apple-id-fixed")));
            }
            col = col.child(user).child(div().child(label(t, folio_i18n::tr_static!("cal-acct-app-password"))).child(self.password.clone()));
            let link = folio_ui::tap("acct-apple-link")
                .flex()
                .items_center()
                .gap(t.space_1)
                .text_color(t.accent_text)
                .cursor_pointer()
                .hover(|d| d.underline())
                .child(folio_i18n::tr_static!("cal-acct-create-app-password"))
                .child(Icon::new(IconName::ExternalLink).size(t.icon_xs).color(t.accent_text))
                .on_click(|_, _, cx| cx.open_url("https://account.apple.com/account/manage"));
            col = col.child(
                Callout::new().tone(CalloutTone::Info).icon(IconName::Info).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .text_size(t.text_sm)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-acct-apple-no-normal")))
                        .child(div().text_color(t.text_secondary).child(
                            folio_i18n::tr_static!("cal-acct-apple-specific"),
                        ))
                        .child(link)
                        .child(div().text_xs().text_color(t.text_faint).child(folio_i18n::tr_static!("cal-acct-apple-path"))),
                ),
            );
        } else {
            col = col
                .child(div().child(label(t, folio_i18n::tr_static!("cal-acct-server-address"))).child(self.server.clone()).child(hint(t, folio_i18n::tr_static!("cal-acct-server-hint"))))
                .child(div().child(label(t, folio_i18n::tr_static!("cal-acct-username"))).child(self.user.clone()))
                .child(
                    div()
                        .child(label(t, folio_i18n::tr_static!("cal-acct-password")))
                        .child(self.password.clone())
                        .child(hint(t, folio_i18n::tr_static!("cal-acct-two-step"))),
                );
            if let Some(at) = self.failed_at {
                col = col.child(self.render_steps(t, Some(at)));
            }
        }
        let _ = cx;
        col.children(self.error_note(t)).into_any_element()
    }

    /// The steps of the check: all waiting while it runs, or done up to the one that failed.
    fn render_steps(&self, t: &Tokens, failed: Option<usize>) -> AnyElement {
        let mut ul = div().flex().flex_col().gap(t.space_1_5);
        for (i, s) in check_steps().iter().enumerate() {
            let state = match failed {
                Some(f) if i < f => 1,
                Some(f) if i == f => 2,
                Some(_) => 3,
                None => 0,
            };
            let (bg, border, glyph) = match state {
                1 => (t.accent, t.accent, Some(Icon::new(IconName::Check).size(t.icon_xs).color(t.on_accent))),
                2 => (t.danger, t.danger, Some(Icon::new(IconName::X).size(t.icon_xs).color(t.on_accent))),
                _ => (gpui::transparent_black(), t.border_strong, None),
            };
            let li = div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .text_color(match state {
                    2 => t.danger_text,
                    3 => t.text_faint,
                    _ => t.text_secondary,
                })
                .child(div().flex_none().size(px(18.)).rounded(t.radius_full).border_1().border_color(border).bg(bg).flex().items_center().justify_center().children(glyph))
                .child(*s);
            ul = ul.child(stagger(li, replay_id(format!("acct-step-{i}"), self.step_epoch), t, i, Duration::from_millis(60), t.motion_base));
        }
        ul.into_any_element()
    }

    fn render_wait(&self, t: &Tokens) -> AnyElement {
        let (icon, tint, title, text): (IconName, Hsla, String, String) = match self.step {
            Step::Done => {
                let who = match &self.purpose {
                    Purpose::Reauth(s) => s.account.display.clone(),
                    _ => String::new(),
                };
                (IconName::Check, t.accent_text, tr!("cal-acct-done-title"), tr!("cal-acct-done-text", who = who.as_str()))
            }
            Step::Saving => (IconName::RefreshCw, t.info, tr!("cal-acct-saving"), tr!("cal-acct-saving-text", place = place_phrase(self.place))),
            Step::Browser => (
                IconName::RefreshCw,
                t.info,
                tr!("cal-acct-browser-title"),
                tr!("cal-acct-browser-text"),
            ),
            _ if self.is_system() && !crate::wording::system_calendar_prompt().is_empty() => (
                IconName::RefreshCw,
                t.info,
                tr!("cal-acct-perm-title"),
                tr!("cal-acct-perm-text"),
            ),
            _ if self.is_system() => (IconName::RefreshCw, t.info, tr!("cal-acct-find-title"), tr!("cal-acct-find-text")),
            _ if self.provider == "icloud" => (
                IconName::RefreshCw,
                t.info,
                tr!("cal-acct-icloud-title"),
                tr!("cal-acct-icloud-text", place = place_phrase(self.place)),
            ),
            _ => (IconName::RefreshCw, t.info, tr!("cal-acct-server-title"), tr!("cal-acct-server-text")),
        };
        let spin = icon == IconName::RefreshCw;
        let ring = div()
            .size(px(52.))
            .rounded(t.radius_full)
            .bg(tint.opacity(0.14))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).size(px(24.)).color(tint).spin(spin));
        let ring = if self.step == Step::Done { tween_bool(ring, "acct-done-ring", t, true, t.motion_slow, 0.35, |d, v| d.opacity(v.clamp(0., 1.))).into_any_element() } else { ring.into_any_element() };
        let mut col = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_2)
            .py(t.space_4)
            .child(ring)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).max_w(px(380.)).text_center().child(text));
        if self.step == Step::Checking && self.provider != "icloud" && !self.is_system() {
            col = col.child(div().pt(t.space_2).child(self.render_steps(t, None)));
        }
        col.into_any_element()
    }

    fn render_select(&self, t: &Tokens, id: &str, current: String, open: bool, options: Vec<(String, String, bool)>, cx: &mut Context<Self>, pick: impl Fn(&mut Self, String, &mut Context<Self>) + Clone + 'static) -> AnyElement {
        let me = cx.entity();
        let button = Button::new(SharedString::from(format!("{id}-btn")), current)
            .outline()
            .sm()
            .icon(IconName::Calendar)
            .trailing_icon(if open { IconName::ChevronUp } else { IconName::ChevronDown })
            .on_click({
                let me = me.clone();
                move |_, _, cx| {
                    me.update(cx, |this, cx| {
                        this.choosing = !this.choosing;
                        this.choose_epoch += 1;
                        cx.notify();
                    })
                }
            });
        let mut col = div().flex().flex_col().items_end().gap(t.space_1).child(button);
        if open {
            let mut list = div().flex().flex_col().w(px(260.)).p(t.space_1).rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface_raised).shadow(t.shadow_raised());
            for (i, (key, name, on)) in options.into_iter().enumerate() {
                let (me, pick) = (me.clone(), pick.clone());
                list = list.child(
                    folio_ui::tap(SharedString::from(format!("{id}-opt-{i}")))
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .h(t.control_md)
                        .px(t.space_2)
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .text_size(t.text_sm)
                        .text_color(if on { t.text_strong } else { t.text })
                        .hover(|d| d.bg(t.surface_hover))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(name))
                        .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text)))
                        .on_click(move |_, _, cx| me.update(cx, |this, cx| pick(this, key.clone(), cx))),
                );
            }
            col = col.child(slide_in(list, replay_id(format!("{id}-list"), self.choose_epoch), t, Edge::Top, px(4.), t.motion_base));
        }
        col.into_any_element()
    }

    fn render_pick(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let n = self.rows.len();
        let mut list = div().flex().flex_col().gap(t.space_1_5);
        for (i, r) in self.rows.iter().enumerate() {
            let check = Checkbox::new(SharedString::from(format!("acct-pick-on-{i}")), r.on).on_change({
                let me = cx.entity();
                move |_, _, cx| me.update(cx, |this, cx| this.toggle_row(i, cx))
            });
            let sw = color_button(t, SharedString::from(format!("acct-pick-sw-{i}")), r.color).on_click(cx.listener(move |this, _, _, cx| {
                this.palette = if this.palette == Some(i) { None } else { Some(i) };
                cx.notify();
            }));
            let mut row = div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .p(t.space_2)
                .rounded(t.radius_md)
                .border_1()
                .border_color(t.border_subtle)
                .bg(t.surface_sunken)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2_5)
                        .child(check)
                        .child(sw)
                        .child(div().flex_1().min_w_0().when(!r.on, |d| d.opacity(0.55)).child(r.name.clone()))
                        .children((!r.remote.writable).then(|| Chip::new(folio_i18n::tr_static!("cal-acct-readonly")).icon(IconName::Lock))),
                );
            if self.palette == Some(i) {
                let mut sws = div().flex().flex_wrap().items_center().gap(t.space_2);
                for key in PALETTE {
                    sws = sws.child(swatch(t, SharedString::from(format!("acct-pick-pal-{i}-{key}")), key, r.color == key).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(r) = this.rows.get_mut(i) {
                            r.color = key;
                        }
                        this.palette = None;
                        cx.notify();
                    })));
                }
                row = row.child(fade_in(
                    div().flex().items_center().gap(t.space_3).pl(px(36.)).child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-acct-color", name = color_name(r.color)))).child(sws),
                    replay_id(format!("acct-pick-pal-{i}"), 0),
                    t,
                ));
            }
            let row = tween_bool(row, SharedString::from(format!("acct-pick-tone-{i}")), t, r.on, t.motion_base, 0., |d, v| d.opacity(0.7 + 0.3 * v));
            list = list.child(stagger(div().child(row), replay_id(format!("acct-pick-row-{i}"), self.step_epoch), t, i, Duration::from_millis(45), t.motion_slow));
        }
        let shown: Vec<(String, String, bool)> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.on && r.remote.writable)
            .map(|(i, r)| (i.to_string(), r.name.read(cx).value().to_string(), self.default_row == Some(i)))
            .collect();
        let current = self.default_row.and_then(|i| self.rows.get(i)).map(|r| r.name.read(cx).value().to_string()).unwrap_or_else(|| tr!("cal-acct-none"));
        let select = self.render_select(t, "acct-pick-default", current, self.choosing, shown, cx, |this, key, cx| {
            this.default_row = key.parse().ok();
            this.choosing = false;
            cx.notify();
        });
        let default = div()
            .flex()
            .items_start()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-acct-new-events")))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr_static!("cal-acct-new-events-desc"))),
            )
            .child(select);
        let any_writable = self.rows.iter().any(|r| r.remote.writable);
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(div().text_size(t.text_sm).child(tr!("cal-acct-found", calendars = calendars_text(n))))
            .child(list)
            // Read-only calendars only (the system's): new events cannot go to any of them.
            .when(any_writable, |d| d.child(default))
            .children(self.error_note(t))
            .into_any_element()
    }

    fn render_configure(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = &self.account else { return div().into_any_element() };
        let now = Clock::now().now_ms;
        let (health, text, detail) = account_health(row, self.syncing, now);
        let sync = Button::new("acct-sync", folio_i18n::tr_static!("cal-acct-sync-now"))
            .outline()
            .sm()
            .icon(IconName::RefreshCw)
            .disabled(self.syncing || health == AcctHealth::Reauth)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(id) = this.account.as_ref().map(|a| a.id().to_string()) {
                    this.syncing = true;
                    cx.emit(AccountDialogEvent::SyncNow(id));
                    cx.notify();
                }
            }));
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(status_el(t, health, text, "acct-cfg-status".into()))
                    .children(detail.map(|d| div().text_size(t.text_xs).text_color(t.text_muted).child(d))),
            )
            .child(if health == AcctHealth::NoAccess {
                // The permission comes back from the system's settings; then check again here.
                let again = Button::new("acct-cfg-recheck", folio_i18n::tr_static!("cal-acct-recheck")).sm().icon(IconName::RefreshCw).disabled(self.syncing).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(id) = this.account.as_ref().map(|a| a.id().to_string()) {
                        this.syncing = true;
                        cx.emit(AccountDialogEvent::SyncNow(id));
                        cx.notify();
                    }
                }));
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .children(privacy_page_offered().then(|| {
                        Button::new("acct-cfg-privacy", folio_i18n::tr_static!("cal-acct-open-privacy")).outline().sm().icon(IconName::ExternalLink).on_click(cx.listener(|this, _, _, cx| this.open_privacy(cx)))
                    }))
                    .child(again)
                    .into_any_element()
            } else if health == AcctHealth::Reauth {
                // The account needs a new password: offer it right here, in place of syncing.
                Button::new("acct-cfg-signin", folio_i18n::tr_static!("cal-acct-sign-in-again"))
                    .sm()
                    .icon(IconName::LogIn)
                    .on_click(cx.listener(|this, _, window, cx| this.sign_in_again(window, cx)))
                    .into_any_element()
            } else if self.is_far() {
                div().into_any_element()
            } else {
                sync.into_any_element()
            });

        let section = |title: SharedString, trailing: Option<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .pt(t.space_2)
                .text_size(t.text_xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_faint)
                .child(title)
                .children(trailing)
        };

        let mut list = div().flex().flex_col().gap(t.space_1_5);
        for (i, s) in row.sources.iter().enumerate() {
            let sid = s.id.clone();
            let vis = Switch::new(SharedString::from(format!("acct-vis-{i}")), s.visible).on_change({
                let me = cx.entity();
                let sid = sid.clone();
                move |v, _, cx| me.update(cx, |this, cx| this.edit_source(&sid, |s| s.visible = v, cx))
            });
            let psid = sid.clone();
            let sw = color_button(t, SharedString::from(format!("acct-sw-{i}")), &s.color).on_click(cx.listener(move |this, _, _, cx| {
                this.cfg_palette = if this.cfg_palette.as_deref() == Some(psid.as_str()) { None } else { Some(psid.clone()) };
                cx.notify();
            }));
            let name = self.names.iter().find(|(id, _)| *id == s.id).map(|(_, f)| f.clone());
            let count = row.counts.get(&s.id).copied().unwrap_or(0);
            let mut r = div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .p(t.space_2)
                .rounded(t.radius_md)
                .border_1()
                .border_color(t.border_subtle)
                .bg(t.surface_sunken)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2_5)
                        .child(vis)
                        .child(sw)
                        .child(div().flex_1().min_w_0().when(!s.visible, |d| d.opacity(0.55)).children(name))
                        .children((!cal_accounts::writable(s)).then(|| Chip::new(folio_i18n::tr_static!("cal-acct-readonly")).icon(IconName::Lock)))
                        .child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(crate::cal_connect::events_text(count))),
                );
            if self.cfg_palette.as_deref() == Some(s.id.as_str()) {
                let mut sws = div().flex().flex_wrap().items_center().gap(t.space_2);
                for key in PALETTE {
                    let sid = sid.clone();
                    sws = sws.child(swatch(t, SharedString::from(format!("acct-pal-{i}-{key}")), key, s.color == key).on_click(cx.listener(move |this, _, _, cx| {
                        this.cfg_palette = None;
                        this.edit_source(&sid, |s| s.color = key.to_string(), cx);
                    })));
                }
                r = r.child(fade_in(
                    div().flex().items_center().gap(t.space_3).pl(px(48.)).child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-acct-color", name = color_name(&s.color)))).child(sws),
                    replay_id(format!("acct-pal-{i}"), 0),
                    t,
                ));
            }
            let on = s.visible;
            list = list.child(tween_bool(r, SharedString::from(format!("acct-vis-tone-{i}")), t, on, t.motion_base, 0., |d, v| d.opacity(0.7 + 0.3 * v)));
        }

        let default_id = cal_accounts::default_source(&row.stored.account);
        let options: Vec<(String, String, bool)> = row.sources.iter().map(|s| (s.id.clone(), s.name.clone(), default_id.as_deref() == Some(s.id.as_str()))).collect();
        let current = default_id.as_ref().and_then(|d| row.sources.iter().find(|s| &s.id == d)).map(|s| s.name.clone()).unwrap_or_else(|| tr!("cal-acct-none"));
        let select = self.render_select(t, "acct-default", current, self.choosing, options, cx, |this, key, cx| this.set_default(&key, cx));
        let every = row.sources.first().map(|s| s.interval_min).unwrap_or(15);
        let seg = Segmented::new("acct-every", every_options().iter().map(|(_, l)| (SharedString::from(*l), None)).collect(), every_index(every)).on_select({
            let me = cx.entity();
            move |i, _, cx| me.update(cx, |this, cx| this.set_every(i, cx))
        });
        let setting = |title: &'static str, desc: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_start()
                .gap(t.space_3)
                .p(t.space_3)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(desc)),
                )
                .child(control)
        };
        let any_writable = row.sources.iter().any(cal_accounts::writable);
        let every_desc = if self.is_system() { folio_i18n::tr_static!("cal-acct-every-system") } else { folio_i18n::tr_static!("cal-acct-every-remote") };
        let settings = div()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            // Read-only calendars only (the system's): new events cannot go to any of them.
            .when(any_writable, |d| d.child(setting(folio_i18n::tr_static!("cal-acct-new-events"), folio_i18n::tr_static!("cal-acct-new-events-desc"), select)).child(div().h(px(1.)).bg(t.border_subtle)))
            .child(setting(folio_i18n::tr_static!("cal-acct-sync-every"), every_desc, seg.into_any_element()))
            .when(self.is_system(), |d| {
                let on = row.stored.account.config.get("share").and_then(|v| v.as_bool()) == Some(true);
                let me = cx.entity();
                let sw = Switch::new("acct-share", on).on_change(move |v, _, cx| me.update(cx, |this, cx| this.set_share(v, cx)));
                d.child(div().h(px(1.)).bg(t.border_subtle)).child(setting(folio_i18n::tr_static!("cal-acct-share"), folio_i18n::tr_static!("cal-acct-share-desc"), sw.into_any_element()))
            })
            .when(self.provider == "microsoft", |d| {
                let on = teams_on(&row.stored.account);
                let me = cx.entity();
                let check = Checkbox::new("acct-teams", on).on_change(move |v, _, cx| me.update(cx, |this, cx| this.set_teams(v, cx)));
                d.child(div().h(px(1.)).bg(t.border_subtle)).child(setting(
                    folio_i18n::tr_static!("cal-acct-teams"),
                    folio_i18n::tr_static!("cal-acct-teams-desc"),
                    check.into_any_element(),
                ))
            });

        let place = cal_accounts::account_place(&row.stored.account);
        let shared = row.stored.account.config.get("share").and_then(|v| v.as_bool()) == Some(true);
        let (ptitle, ptext) = if self.is_system() {
            (tr!("cal-acct-no-password"), if shared { tr!("cal-acct-no-password-shared") } else { tr!("cal-acct-no-password-text") })
        } else {
            let (a, b) = acct_secrets::place_text(place);
            (a.to_string(), b.to_string())
        };
        let (tone, picon) = match place {
            _ if self.is_system() => (CalloutTone::Accent, IconName::ShieldCheck),
            Place::Keyring => (CalloutTone::Accent, IconName::KeyRound),
            Place::Notebook => (CalloutTone::Accent, IconName::Lock),
            Place::Session => (CalloutTone::Warning, IconName::TriangleAlert),
        };
        let store = Callout::new().tone(tone).icon(picon).child(
            div()
                .flex()
                .flex_col()
                .text_size(t.text_sm)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(ptitle))
                .child(div().text_color(t.text_secondary).child(ptext)),
        );

        let where_ = provider_where(&self.provider);
        let danger = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.danger_border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-acct-disconnect")))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(if self.is_far() { tr!("cal-acct-far-disconnect") } else { tr!("cal-acct-disconnect-desc", r#where = where_) })),
            )
            .child(Button::new("acct-disconnect", folio_i18n::tr_static!("cal-acct-disconnect")).danger().sm().icon(IconName::Unlink).on_click(cx.listener(|this, _, _, cx| {
                let hold = tokens(cx).motion_base;
                this.confirm.set(true, hold, cx);
            })));

        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(head)
            .child(section(SharedString::from("CALENDARIOS"), Some(Counter::new(row.sources.len()).into_any_element())))
            .child(list)
            .child(hint(t, tr!("cal-acct-local-only", r#where = where_)))
            // Of another computer: how it is read is said there.
            .when(!self.is_far(), |d| {
                d.child(section(tr!("cal-acct-sec-settings").into(), None))
                    .child(settings)
                    .child(section(if self.is_system() { tr!("cal-acct-sec-access").into() } else { tr!("cal-acct-sec-access-where").into() }, None))
                    .child(store)
            })
            .child(section(tr!("cal-acct-sec-danger").into(), None))
            .child(danger)
            .children(self.save_error.clone().map(|e| div().text_size(t.text_xs).text_color(t.danger_text).child(e)))
            .into_any_element()
    }

    fn render_confirm(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm.mounted() {
            return None;
        }
        let row = self.account.as_ref()?;
        let n = provider_name(row.provider());
        let where_ = provider_where(row.provider());
        let d = Dialog::new(folio_i18n::tr!("cal-accounts-disconnect-title", name = n.to_string()))
            .subtitle(row.display().to_string())
            .icon(IconName::Unlink, true)
            .layer(true)
            .leaving(!self.confirm.is_open())
            .epoch(self.confirm.epoch())
            .width(px(420.))
            .on_backdrop_click(cx.listener(|this, _, _, cx| {
                let hold = tokens(cx).motion_base;
                this.confirm.set(false, hold, cx);
            }))
            .child(div().text_size(t.text_sm).child(tr!("cal-acct-disc-text", r#where = where_)))
            .action(Button::new("acct-disc-no", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| {
                let hold = tokens(cx).motion_base;
                this.confirm.set(false, hold, cx);
            })))
            .action(Button::new("acct-disc-yes", folio_i18n::tr_static!("cal-acct-disc-yes")).danger().on_click(cx.listener(|this, _, _, cx| this.confirm_disconnect(cx))));
        Some(d.into_any_element())
    }

    fn footer_note(&self, t: &Tokens) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .child(div().flex_none().child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint)))
            .child(div().flex_1().min_w_0().child(tr!("cal-acct-stored", place = place_phrase(self.place))))
            .into_any_element()
    }
}

impl Render for CalAccountDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let body = match self.step {
            Step::Form => self.render_form(&t, cx),
            Step::Checking | Step::Done | Step::Browser => self.render_wait(&t),
            Step::Admin => self.render_admin(&t, cx),
            Step::Saving if matches!(self.purpose, Purpose::Reauth(_)) => self.render_wait(&t),
            Step::Pick | Step::Saving => self.render_pick(&t, cx),
            Step::Configure => self.render_configure(&t, cx),
        };
        let edge = if self.back { Edge::Left } else { Edge::Right };
        let body = slide_in(div().flex().flex_col().child(body), replay_id("acct-step", self.step_epoch), &t, edge, px(8.), t.motion_slow);
        let max_h = (f32::from(window.viewport_size().height) - 260.).max(240.);
        let body = div().id("acct-scroll").flex().flex_col().flex_none().max_h(px(max_h)).overflow_y_scroll().child(body);

        let reauth = matches!(self.purpose, Purpose::Reauth(_));
        let mut dlg = Dialog::new(self.title())
            .subtitle(self.subtitle())
            .layer(true)
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch())
            .width(px(if self.step == Step::Configure { 600. } else { 520. }))
            .on_backdrop_click(cx.listener(|this, _, _, cx| {
                if this.step != Step::Saving {
                    this.close(cx)
                }
            }))
            .child(body);
        let oauth = cal_accounts::is_oauth(&self.provider);
        let system = self.is_system();
        dlg = match self.step {
            Step::Form if system => match &self.sys_problem {
                None => dlg
                    .action(div().flex_1())
                    .action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .action(Button::new("acct-sys-go", crate::wording::system_calendar_go()).primary().on_click(cx.listener(|this, _, window, cx| this.sys_go(window, cx)))),
                Some(SysProblem::Unavailable(_)) => dlg.action(div().flex_1()).action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-close")).primary().on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
                Some(p) => {
                    let _ = p;
                    dlg.action(div().flex_1())
                    .action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .action(Button::new("acct-sys-again", folio_i18n::tr_static!("cal-acct-recheck")).primary().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, window, cx| this.sys_go(window, cx))))
                }
            },
            Step::Form if oauth => dlg
                .action(div().flex_1())
                .action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
            Step::Browser => dlg
                .action(
                    Button::new("acct-ms-again", folio_i18n::tr_static!("cal-acct-open-again")).outline().icon(IconName::ExternalLink).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(url) = this.ms_url.clone() {
                            crate::kinds::open_url(cx, &url);
                        }
                    })),
                )
                .action(div().flex_1())
                .action(Button::new("acct-stop", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.cancel_check(cx)))),
            Step::Admin => dlg
                .action(div().flex_1())
                .action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(Button::new("acct-ms-retry", folio_i18n::tr_static!("cal-acct-try-again")).primary().on_click(cx.listener(|this, _, window, cx| this.ms_go(window, cx)))),
            Step::Form => dlg
                .action(self.footer_note(&t))
                .action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(Button::new("acct-go", if reauth { folio_i18n::tr_static!("cal-acct-sign-in") } else { folio_i18n::tr_static!("cal-acct-connect") }).primary().on_click(cx.listener(|this, _, window, cx| this.check(window, cx)))),
            Step::Checking => dlg.action(div().flex_1()).action(Button::new("acct-stop", folio_i18n::tr_static!("cal-acct-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.cancel_check(cx)))),
            Step::Pick | Step::Saving if !reauth => {
                let n = self.rows.iter().filter(|r| r.on).count();
                let count = if n == 0 { tr!("cal-acct-pick-none") } else { tr!("cal-acct-pick-count", n = n, total = calendars_text(self.rows.len())) };
                let saving = self.step == Step::Saving;
                dlg.action(div().flex_1().flex().items_center().text_size(t.text_xs).text_color(if n == 0 { t.warning } else { t.text_faint }).child(count))
                    .action(Button::new("acct-cancel", folio_i18n::tr_static!("cal-acct-cancel")).outline().disabled(saving).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .action(Button::new("acct-ok", if saving { folio_i18n::tr_static!("cal-acct-saving") } else { folio_i18n::tr_static!("cal-acct-ok") }).primary().disabled(n == 0 || saving).on_click(cx.listener(|this, _, _, cx| this.save(cx))))
            }
            Step::Configure => dlg.action(div().flex_1()).action(Button::new("acct-done", folio_i18n::tr_static!("cal-acct-done")).primary().on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
            _ => dlg,
        };
        let icon = provider_icon(&self.provider);
        let dlg = dlg.icon(icon, false);
        let confirm = self.render_confirm(&t, cx);
        div()
            .id("acct-dialog")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                "escape" => {
                    this.escape(cx);
                    cx.stop_propagation();
                }
                "tab" if this.step == Step::Form => {
                    // Move between the fields of the form (Shift+Tab backwards).
                    let mut fields: Vec<Entity<TextField>> = Vec::new();
                    if this.provider != "icloud" {
                        fields.push(this.server.clone());
                    }
                    fields.push(this.user.clone());
                    fields.push(this.password.clone());
                    let at = fields.iter().position(|f| f.read(cx).focus_handle(cx).contains_focused(window, cx));
                    let n = fields.len();
                    let next = match at {
                        Some(i) if ev.keystroke.modifiers.shift => (i + n - 1) % n,
                        Some(i) => (i + 1) % n,
                        None => 0,
                    };
                    fields[next].update(cx, |f, cx| f.focus(window, cx));
                    cx.stop_propagation();
                }
                // «Dar acceso» / «Volver a comprobar» (not «Cerrar»: nothing to retry there).
                "enter" if this.step == Step::Form && this.is_system() && !matches!(this.sys_problem, Some(SysProblem::Unavailable(_))) => {
                    this.sys_go(window, cx);
                    cx.stop_propagation();
                }
                "enter" if this.step == Step::Pick => {
                    this.save(cx);
                    cx.stop_propagation();
                }
                _ => {}
            }))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(dlg)
            .children(confirm)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integ_the_same_account_is_not_connected_twice() {
        let acct = |provider: &str, user: &str, url: Option<&str>| {
            let mut cfg = serde_json::Map::new();
            cfg.insert("user".into(), serde_json::json!(user));
            if let Some(u) = url {
                cfg.insert("url".into(), serde_json::json!(u));
            }
            Account { id: "x".into(), provider: provider.into(), display: user.into(), config: serde_json::Value::Object(cfg) }
        };
        let have = vec![acct("caldav", "ana", Some("https://dav.ejemplo.com/")), acct("icloud", "ana@icloud.com", None)];
        assert!(already_connected(&have, &acct("caldav", "Ana", Some("https://dav.ejemplo.com"))));
        assert!(already_connected(&have, &acct("icloud", "ana@icloud.com", None)));
        assert!(!already_connected(&have, &acct("caldav", "ana", Some("https://otro.ejemplo.com/"))));
        assert!(!already_connected(&have, &acct("caldav", "luis", Some("https://dav.ejemplo.com/"))));
        assert!(!already_connected(&have, &acct("icloud", "luis@icloud.com", None)));
    }

    #[test]
    fn integ_forms_say_which_field_is_missing() {
        assert_eq!(validate_form("icloud", "", "", false), Err((FormField::User, folio_i18n::tr_static!("cal-acct-err-apple-id"))));
        assert_eq!(validate_form("icloud", "", "ana", false), Err((FormField::User, folio_i18n::tr_static!("cal-acct-err-not-email"))));
        assert_eq!(validate_form("icloud", "", "ana@icloud.com", true), Err((FormField::Password, folio_i18n::tr_static!("cal-acct-err-app-password"))));
        assert_eq!(validate_form("icloud", "", " ana@icloud.com ", false), Ok(()));
        assert_eq!(validate_form("caldav", " ", "ana", false).unwrap_err().0, FormField::Server);
        assert_eq!(validate_form("caldav", "dav.example.org", "", false).unwrap_err().0, FormField::User);
        assert_eq!(validate_form("caldav", "dav.example.org", "ana", true).unwrap_err().0, FormField::Password);
        assert_eq!(validate_form("caldav", "dav.example.org", "ana", false), Ok(()));
        assert!(looks_like_email("a@b.co"));
        assert!(!looks_like_email("a@b"));
        assert!(!looks_like_email("a b@c.com"));
        assert!(!looks_like_email("@c.com"));
    }

    #[test]
    fn integ_errors_point_at_their_step_and_places_are_worded() {
        assert_eq!(failed_step(FetchErrorKind::Offline), 0);
        assert_eq!(failed_step(FetchErrorKind::NotFound), 0);
        assert_eq!(failed_step(FetchErrorKind::Auth), 1);
        assert_eq!(failed_step(FetchErrorKind::BadData), 2);
        assert_eq!(place_phrase(Place::Keyring), "en el llavero del sistema");
        assert_eq!(place_phrase(Place::Session), "solo mientras Folio esté abierto");
        assert_eq!(provider_name("icloud"), "iCloud");
        assert_eq!(provider_where("caldav"), "el servidor");
    }

    #[test]
    fn integ_new_events_go_to_a_shown_writable_calendar() {
        // (shown, writable, primary)
        assert_eq!(default_pick(&[(true, false, false), (true, true, false), (true, true, true)]), Some(2));
        assert_eq!(default_pick(&[(true, false, false), (true, true, false)]), Some(1));
        assert_eq!(default_pick(&[(false, true, true), (true, true, false)]), Some(1));
        assert_eq!(default_pick(&[(true, false, false)]), None);
        assert_eq!(calendars_text(1), "1 calendario");
        assert_eq!(calendars_text(3), "3 calendarios");
        assert_eq!(every_index(5), 0);
        assert_eq!(every_index(15), 1);
        assert_eq!(every_index(60), 3);
        assert_eq!(every_index(45), 2);
        assert_eq!(every_index(600), 3);
    }

    fn row(status: AccountStatus, sources: Vec<Source>) -> AccountRow {
        let account = folio_core::calendar::Account { id: "a".into(), provider: "caldav".into(), display: "ana".into(), config: serde_json::json!({}) };
        AccountRow { stored: StoredAccount { account, status, last_error: None, sort: 0 }, sources, counts: HashMap::new() }
    }

    #[test]
    fn integ_account_status_covers_every_state() {
        let now = 10_000_000;
        let mut s = crate::cal_data::new_source("caldav", "Trabajo", serde_json::json!({}), "info", 15, 0);
        assert_eq!(account_health(&row(AccountStatus::Ok, vec![s.clone()]), false, now).0, AcctHealth::Never);
        assert_eq!(account_health(&row(AccountStatus::Ok, vec![s.clone()]), true, now).0, AcctHealth::Syncing);
        s.last_ok_ms = Some(now - 3 * 60_000);
        assert_eq!(account_health(&row(AccountStatus::Ok, vec![s.clone()]), false, now), (AcctHealth::Ok, "Al día · hace 3 min".into(), None));
        assert_eq!(account_health(&row(AccountStatus::Reauth, vec![s.clone()]), false, now).0, AcctHealth::Reauth);
        s.last_error = Some("offline|No hay conexión con el servidor".into());
        s.last_attempt_ms = Some(now - 60_000);
        let (h, text, detail) = account_health(&row(AccountStatus::Ok, vec![s.clone()]), false, now);
        assert_eq!(h, AcctHealth::Error);
        assert_eq!(text, "No se pudo sincronizar · hace 1 min");
        assert_eq!(detail.as_deref(), Some("No hay conexión con el servidor"));
        // A hidden calendar that fails does not mark the account.
        s.visible = false;
        assert_eq!(account_health(&row(AccountStatus::Ok, vec![s]), false, now).0, AcctHealth::Ok);
    }

    fn system_row(sources: Vec<Source>) -> AccountRow {
        let account = Account { id: "s".into(), provider: crate::syscal::PROVIDER.into(), display: crate::wording::system_calendar_name().into(), config: serde_json::json!({}) };
        AccountRow { stored: StoredAccount { account, status: AccountStatus::Ok, last_error: None, sort: 0 }, sources, counts: HashMap::new() }
    }

    #[test]
    fn integ_a_system_calendar_without_permission_says_so_and_never_asks_to_sign_in() {
        let now = 10_000_000;
        let mut s = crate::cal_data::new_source(crate::syscal::PROVIDER, "Trabajo", serde_json::json!({"writable": false}), "info", 5, 0);
        s.last_error = Some(crate::cal_model::pack_error(FetchErrorKind::Auth, crate::syscal::no_access().as_str()));
        s.last_attempt_ms = Some(now - 60_000);
        let (h, text, detail) = account_health(&system_row(vec![s.clone()]), false, now);
        assert_eq!(h, AcctHealth::NoAccess);
        assert_eq!(text, no_access_title());
        assert_eq!(detail.as_deref(), Some(crate::wording::system_calendar_where_to_allow()));
        // A policy: its own words.
        s.last_error = Some(crate::cal_model::pack_error(FetchErrorKind::Auth, "Una directiva de este equipo no deja dar acceso al calendario"));
        assert_eq!(account_health(&system_row(vec![s.clone()]), false, now).2.as_deref(), Some("Una directiva de este equipo no deja dar acceso al calendario."));
        // Any other error of the system calendar is an ordinary «No se pudo sincronizar».
        s.last_error = Some(crate::cal_model::pack_error(FetchErrorKind::Config, "No hay calendario del sistema en este equipo"));
        assert_eq!(account_health(&system_row(vec![s.clone()]), false, now).0, AcctHealth::Error);
        // A permission error of another kind of account is not this.
        let mut c = s.clone();
        c.last_error = Some(crate::cal_model::pack_error(FetchErrorKind::Auth, crate::syscal::no_access().as_str()));
        assert_eq!(account_health(&row(AccountStatus::Ok, vec![c]), false, now).0, AcctHealth::Error);
        // Back to normal after a good sync.
        s.last_error = None;
        s.last_ok_ms = Some(now);
        assert_eq!(account_health(&system_row(vec![s]), false, now).0, AcctHealth::Ok);
    }

    #[test]
    fn integ_the_system_calendar_is_connected_once_and_named_by_the_system() {
        let sys = |id: &str| Account { id: id.into(), provider: crate::syscal::PROVIDER.into(), display: String::new(), config: serde_json::json!({}) };
        let caldav = Account { id: "c".into(), provider: "caldav".into(), display: "ana".into(), config: serde_json::json!({"user": "ana"}) };
        assert!(!already_connected(std::slice::from_ref(&caldav), &sys("new")));
        assert!(already_connected(&[caldav, sys("old")], &sys("new")));
        assert_eq!(provider_name(crate::syscal::PROVIDER), crate::wording::system_calendar_name());
        assert_eq!(provider_where(crate::syscal::PROVIDER), "el calendario del sistema");
        assert_eq!(crate::cal_data::account_heading(crate::syscal::PROVIDER, "Calendario de macOS"), "Calendario de macOS");
        assert_eq!(crate::cal_data::account_heading("icloud", "ana@icloud.com"), "ana@icloud.com · iCloud");
    }

    #[test]
    fn integ_system_errors_map_to_what_the_dialog_offers() {
        use folio_core::calendar::FetchError as E;
        assert_eq!(sys_problem(&E::new(FetchErrorKind::Auth, crate::syscal::no_access().as_str())), Some(SysProblem::Denied));
        assert_eq!(sys_problem(&E::new(FetchErrorKind::Auth, "directiva")), Some(SysProblem::Restricted("directiva".into())));
        assert_eq!(sys_problem(&E::new(FetchErrorKind::Config, "nada")), Some(SysProblem::Unavailable("nada".into())));
        assert_eq!(sys_problem(&E::new(FetchErrorKind::Other, "x")), None);
        for (access, want) in [("denied", Some(SysProblem::Denied)), ("restricted", Some(SysProblem::Restricted(String::new()))), ("unavailable", Some(SysProblem::Unavailable(String::new())))] {
            let reg = Registry::new().with(Arc::new(crate::syscal::SystemProvider::new(Arc::new(crate::syscal::Fake::new(crate::syscal::FakeFile { access: access.into(), calendars: vec![] })))));
            let got = cal_accounts::sign_in_system(&reg).err().and_then(|e| sys_problem(&e));
            let same = match (&got, &want) {
                (Some(SysProblem::Restricted(_)), Some(SysProblem::Restricted(_))) | (Some(SysProblem::Unavailable(_)), Some(SysProblem::Unavailable(_))) => true,
                (a, b) => a == b,
            };
            assert!(same, "{access}: {got:?}");
        }
    }
}
