//! Calendars of accounts (iCloud, CalDAV, Microsoft, Google) and subscriptions on the phone. `folio_accounts` does the
//! work, as on a computer; the access to each account is in the phone's Keystore and nowhere else. What talks to another
//! machine takes a while: never in the row where the rest of the phone waits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Result as Res, bail, ensure};
use folio_accounts as fa;
use folio_accounts::conflict;
use folio_accounts::due::{self, Which};
use folio_accounts::oauth::{self, Loopback, Pkce, Service, SignInError};
use folio_accounts::subs;
use folio_core::calendar::model::{PALETTE, palette_key};
use folio_core::calendar::{Account, ExternalItem, FetchErrorKind, ItemData, SeriesScope, Source, Wall, WriteOp};
use folio_core::calendar::provider::normalize_url;
use folio_i18n::{tr, tr_static};
use folio_interop::cal;
use folio_secrets::{Place as Where, SecretStore};
use folio_store::roles::Action;
use folio_store::{CAL_JOINT, CAL_SYSTEM_FAR, Store};
use zeroize::Zeroizing;

use crate::calendar::offset_at;
use crate::notebook::{Notebook, now_ms};
use crate::{Problem, Result, lock};

/// A subscription is read again every hour until told otherwise.
const SUB_EVERY: u32 = 60;

struct Here<'a> {
    of: &'a Notebook,
    secrets: Arc<dyn SecretStore>,
}

impl fa::Room for Here<'_> {
    fn id(&self) -> String {
        self.of.id()
    }
    fn read(&self) -> Res<Store> {
        self.of.open_store("folio-phone")
    }
    fn write(&self, f: Box<dyn FnOnce(&mut Store) -> Res<()> + Send>) -> Res<()> {
        self.of.write(f).map_err(anyhow::Error::from)
    }
    /// There is one place here: another device's «cifrada en la libreta» stays its own.
    fn secrets(&self, _: Where) -> Arc<dyn SecretStore> {
        self.secrets.clone()
    }
    fn best_place(&self) -> Where {
        Where::Keyring
    }
}

fn room(n: &Notebook) -> Result<Here<'_>> {
    let secrets = n.folio().ok_or_else(Problem::again)?.place.secrets.clone();
    Ok(Here { of: n, secrets })
}

fn said(text: String) -> Problem {
    Problem::Other { text }
}

/// Another device disconnected these: what opened them goes from this phone too.
pub(crate) fn forget(n: &Notebook, gone: impl IntoIterator<Item = String>) {
    if let Ok(room) = room(n) {
        gone.into_iter().for_each(|a| fa::forget_secret(&room, &a, "keyring"));
    }
}

/// Change an event of an account: it is seen at once, and goes to its server with the next reading of that calendar.
pub(crate) fn change(n: &Notebook, calendar: &str, op: WriteOp) -> Result<()> {
    fa::local_change(&room(n)?, calendar, op)?;
    Ok(())
}

/// The same with one time of a series, those that follow or all of it. `to`: `None`, out.
pub(crate) fn change_part(n: &Notebook, calendar: &str, e: &ExternalItem, occ: Wall, to: Option<ItemData>, scope: SeriesScope) -> Result<()> {
    let id = e.external_id.clone();
    if e.data.rrule.is_some() {
        fa::change_series(&room(n)?, calendar, &id, occ, to, scope, &offset_at)?;
        return Ok(());
    }
    let all = SeriesScope::All;
    change(n, calendar, match to {
        Some(data) => WriteOp::Update { id, etag: None, data, scope: all },
        None => WriteOp::Delete { id, etag: None, scope: all },
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CalHealth {
    Good,
    Never,
    SignIn,
    Failed,
}

impl From<fa::State> for CalHealth {
    fn from(s: fa::State) -> Self {
        match s {
            fa::State::Ok => CalHealth::Good,
            fa::State::Never => CalHealth::Never,
            fa::State::Reauth => CalHealth::SignIn,
            fa::State::Error => CalHealth::Failed,
        }
    }
}

/// A calendar of an account.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalPart {
    pub id: String,
    pub name: String,
    pub color: String,
    pub shown: bool,
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalAccount {
    pub id: String,
    /// `icloud`, `caldav`, `microsoft` or `google`.
    pub kind: String,
    /// «iCloud».
    pub kind_name: String,
    pub name: String,
    pub user: String,
    pub server: String,
    pub health: CalHealth,
    /// How it stands, in words, and what went wrong.
    pub line: String,
    pub error: Option<String>,
    pub calendars: Vec<CalPart>,
    /// Where new events go.
    pub into: Option<String>,
    pub minutes: u32,
    /// Whether its new events get a meeting (Teams, Meet). `None`: it has none.
    pub meets: Option<bool>,
}

/// A calendar at a web address, read only.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalSub {
    pub id: String,
    pub name: String,
    pub color: String,
    pub shown: bool,
    pub address: String,
    /// 0: only by hand.
    pub minutes: u32,
    pub health: CalHealth,
    pub line: String,
    pub error: Option<String>,
}

/// How often something may be read again.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalEvery {
    pub minutes: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalLinks {
    pub accounts: Vec<CalAccount>,
    pub subs: Vec<CalSub>,
    /// The kinds that can be connected now, with their names.
    pub kinds: Vec<CalKind>,
    pub account_every: Vec<CalEvery>,
    pub sub_every: Vec<CalEvery>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalKind {
    pub id: String,
    pub name: String,
    pub note: String,
    /// Signs in on its own page, in the browser.
    pub browser: bool,
}

/// A change of an account's event that its server did not take.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalClash {
    pub id: i64,
    pub calendar: String,
    pub text: String,
    /// What putting it again is called.
    pub again: String,
    pub mine: String,
    /// «En iCloud ahora», and what is there.
    pub there: String,
    pub theirs: String,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CalWhich {
    /// The notebook was just opened.
    Opening,
    /// What is due.
    Due,
    /// Those that are seen: asked by hand.
    Shown,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalRead {
    /// How many there were to read.
    pub count: u32,
    pub ok: bool,
    /// What to say of it when it was asked by hand.
    pub text: String,
}

/// A calendar at an address, read once and not kept yet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalLook {
    pub address: String,
    pub name: String,
    pub color: String,
    /// «12 eventos».
    pub events: String,
}

/// A calendar an account has, to choose.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalOffer {
    pub id: String,
    pub name: String,
    pub color: String,
    pub writable: bool,
    pub shown: bool,
}

/// An account that let Folio in and is not kept yet.
#[derive(uniffi::Object)]
pub struct CalFound {
    of: Arc<Notebook>,
    found: Mutex<Option<fa::Found>>,
    name: String,
    offers: Vec<CalOffer>,
    into: Option<String>,
}

#[derive(uniffi::Enum)]
pub enum CalSigned {
    Stopped,
    /// The same account as before, that is fine again.
    Again,
    /// Whoever manages the organisation has to approve Folio, at this address.
    Admin { address: String },
    Found { found: Arc<CalFound> },
}

/// A sign-in on the page of the service.
#[derive(uniffi::Object)]
pub struct CalSign {
    of: Arc<Notebook>,
    again: Option<Account>,
    service: Service,
    provider: String,
    address: String,
    state: String,
    redirect: String,
    pkce: Pkce,
    waiting: Mutex<Option<Loopback>>,
    stop: AtomicBool,
}

fn kind_name(kind: &str) -> String {
    match kind {
        "icloud" => "iCloud".into(),
        "microsoft" => "Microsoft".into(),
        "google" => "Google Calendar".into(),
        _ => "CalDAV".into(),
    }
}

fn kinds() -> Vec<CalKind> {
    let kind = |id: &str, note: &str, browser| CalKind { id: id.into(), name: kind_name(id), note: note.into(), browser };
    let mut all = vec![
        kind("icloud", tr_static!("cal-integ-icloud-desc"), false),
        kind("caldav", tr_static!("cal-integ-caldav-desc"), false),
    ];
    if Service::Microsoft.ready() {
        all.push(kind("microsoft", tr_static!("cal-integ-microsoft-desc"), true));
    }
    if Service::Google.ready() {
        all.push(kind("google", tr_static!("cal-integ-google-desc"), true));
    }
    all
}

fn sources_of(s: &Store, account: &str) -> Res<Vec<Source>> {
    Ok(s.cal_account_sources(account)?.into_iter().map(|(c, _)| c).collect())
}

fn find(s: &Store, account: &str) -> Res<folio_store::StoredAccount> {
    match s.cal_account(account)? {
        Some(a) => Ok(a),
        None => bail!(tr!("cal-accounts-account-gone")),
    }
}

/// The subscriptions: what is of no account, nobody else's and not a calendar of a system.
fn subs_of(s: &Store) -> Res<Vec<Source>> {
    Ok(s.cal_sources()?.into_iter().filter(|c| c.provider == "ics").collect())
}

fn when(d: &ItemData) -> String {
    let hm = |m: u32| format!("{:02}:{:02}", m / 60, m % 60);
    let a = d.start.to_wall(&offset_at);
    let on = cal::date_label(a.day);
    if d.start.is_date() {
        return on;
    }
    match d.end.map(|e| e.to_wall(&offset_at)) {
        Some(e) if e.day == a.day => format!("{on} · {}–{}", hm(a.min), hm(e.min)),
        Some(e) => format!("{on} {} – {} {}", hm(a.min), cal::date_label(e.day), hm(e.min)),
        None => format!("{on} · {}", hm(a.min)),
    }
}

/// What Folio made of a sign-in, unless it is an account that is here already.
fn offer(of: Arc<Notebook>, found: fa::Found) -> Result<Arc<CalFound>> {
    let (have, used) = of.read(|s| {
        Ok((s.cal_accounts()?.into_iter().map(|a| a.account).collect::<Vec<_>>(), s.cal_calendars()?.into_iter().map(|c| c.color).chain(s.cal_sources()?.into_iter().map(|c| c.color)).collect::<Vec<_>>()))
    })?;
    if fa::already_connected(&have, &found.account) {
        oauth::forget_access(&found.account.id);
        return Err(said(tr!("cal-acct-err-already")));
    }
    let colors = fa::colors_for(&found.calendars, &used);
    let offers: Vec<CalOffer> =
        found.calendars.iter().zip(colors).map(|(c, k)| CalOffer { id: c.id.clone(), name: c.name.clone(), color: k.into(), writable: c.writable, shown: true }).collect();
    let into = fa::default_pick(&found.calendars.iter().map(|c| (true, c.writable, c.is_primary)).collect::<Vec<_>>()).map(|i| offers[i].id.clone());
    Ok(Arc::new(CalFound { name: found.account.display.clone(), found: Mutex::new(Some(found)), offers, into, of }))
}

#[uniffi::export]
impl CalFound {
    pub fn name(&self) -> String {
        self.name.clone()
    }

    pub fn offers(&self) -> Vec<CalOffer> {
        self.offers.clone()
    }

    /// Where new events would go.
    pub fn new_events(&self) -> Option<String> {
        self.into.clone()
    }

    /// Keep the account, with its calendars as the person left them. Its events come with the next reading.
    pub fn keep(&self, calendars: Vec<CalOffer>, into: Option<String>) -> Result<String> {
        let mut slot = lock(&self.found);
        let Some(found) = slot.take() else { return Err(Problem::again()) };
        // To try again if it cannot be kept.
        let back = fa::Found { account: found.account.clone(), calendars: found.calendars.clone(), password: found.password.clone() };
        let chosen = found
            .calendars
            .iter()
            .filter_map(|c| {
                let o = calendars.iter().find(|o| o.id == c.id)?;
                let name = o.name.trim();
                Some(fa::Chosen { remote: c.clone(), name: if name.is_empty() { c.name.clone() } else { name.into() }, color: palette_key(&o.color).into(), visible: o.shown })
            })
            .collect();
        let kept = (|| -> Res<String> {
            let sort = self.of.read(|s| Ok(s.cal_accounts()?.iter().map(|a| a.sort + 1).max().unwrap_or(0)))?;
            fa::save_account(&room(&self.of)?, Where::Keyring, found, chosen, into, sort)
        })();
        kept.map_err(|e| {
            *slot = Some(back);
            said(tr!("cal-acct-err-save-account", err = format!("{e:#}")))
        })
    }
}

#[uniffi::export]
impl CalSign {
    pub fn address(&self) -> String {
        self.address.clone()
    }

    /// Until it is done in the browser, it is stopped or nobody answers.
    pub fn finish(&self) -> Result<CalSigned> {
        let Some(l) = lock(&self.waiting).take() else { return Ok(CalSigned::Stopped) };
        let code = match l.wait(self.service, &self.state, &self.stop, oauth::WAIT) {
            Ok(c) => c,
            Err(SignInError::Stopped) => return Ok(CalSigned::Stopped),
            Err(SignInError::AdminApproval) => return Ok(CalSigned::Admin { address: oauth::admin_consent_url() }),
            Err(e) => return Err(said(e.message(self.service))),
        };
        let why = |e| said(fa::sign_in_message(&self.provider, &e));
        let tokens = oauth::exchange_code(self.service, fa::http(), &code, &self.pkce.verifier, &self.redirect, now_ms()).map_err(why)?;
        let reg = fa::registry();
        if let Some(a) = &self.again {
            fa::reauth_oauth(&reg, &room(&self.of)?, a, tokens).map_err(why)?;
            return Ok(CalSigned::Again);
        }
        Ok(CalSigned::Found { found: offer(self.of.clone(), fa::sign_in_oauth(&reg, &self.provider, tokens).map_err(why)?)? })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Notebook {
    /// Whether this person may have calendars of their own here.
    fn may_have(&self) -> bool {
        self.read(|s| Ok(s.may(Action::OwnCalendars))).unwrap_or(false)
    }

    fn edit_account(&self, id: &str, f: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) -> Result<()> {
        self.write(|s| {
            let mut a = find(s, id)?;
            if let Some(o) = a.account.config.as_object_mut() {
                f(o);
            }
            s.cal_put_account(&a.account, a.sort)
        })
    }

    fn edit_source(&self, id: &str, f: impl FnOnce(&mut Source)) -> Result<()> {
        self.write(|s| {
            let Some(mut c) = s.cal_sources()?.into_iter().find(|c| c.id == id) else { bail!(tr!("cal-sync-gone")) };
            ensure!(c.provider != CAL_JOINT, "it is somebody else's");
            f(&mut c);
            s.cal_put_source(&c)
        })
    }

    /// Read some of them again, one after another.
    fn read_calendars(&self, which: Which) -> Result<CalRead> {
        let all = if self.may_have() { self.read(|s| s.cal_sources())? } else { Vec::new() };
        let now = now_ms();
        // What the phone's own calendars say is read with Android's (`device_events`).
        let list: Vec<Source> = all.into_iter().filter(|c| c.provider != fa::SYSTEM && due::pick(&which, c, now)).collect();
        if list.is_empty() {
            let text = if matches!(which, Which::One(_)) { tr!("cal-sync-gone") } else { tr!("cal-sync-nothing") };
            return Ok(CalRead { count: 0, ok: false, text });
        }
        let (reg, room) = (fa::registry(), room(self)?);
        let mut failed = Vec::new();
        for c in &list {
            if let Err(e) = fa::refresh(&reg, &room, c, now_ms()) {
                failed.push((c.name.clone(), e.message));
            }
        }
        let one = if matches!(which, Which::One(_)) { list.first().map(|c| c.name.as_str()) } else { None };
        let (ok, text) = due::report(one, &failed);
        Ok(CalRead { count: list.len() as u32, ok, text })
    }
}

#[uniffi::export]
impl Notebook {
    /// Whether this person may connect calendars here: not in a notebook somebody shares where it is not allowed.
    pub fn cal_may_link(&self) -> bool {
        self.may_have()
    }

    /// The accounts and the subscriptions of this notebook.
    pub fn cal_links(&self) -> Result<CalLinks> {
        let now = now_ms();
        let (accounts, subs) = self.read(|s| {
            let mut accounts = Vec::new();
            for a in s.cal_accounts()? {
                let kind = a.account.provider.clone();
                if kind == fa::SYSTEM || kind == CAL_SYSTEM_FAR {
                    continue;
                }
                let parts = sources_of(s, &a.account.id)?;
                let (mut health, mut line, error) = fa::state(&a, &parts, now);
                // It was connected on another device: here it still has to be let in.
                if a.account.config.get("secret").is_none() {
                    (health, line) = (fa::State::Reauth, tr!("cal-acct-reauth"));
                }
                accounts.push(CalAccount {
                    kind_name: kind_name(&kind),
                    name: a.account.display.clone(),
                    user: fa::account_user(&a.account),
                    server: a.account.config["url"].as_str().unwrap_or_default().into(),
                    health: health.into(),
                    line,
                    error,
                    minutes: parts.first().map_or(fa::default_interval(&kind), |c| c.interval_min),
                    into: fa::default_source(&a.account).filter(|d| parts.iter().any(|c| c.id == *d)),
                    meets: fa::is_oauth(&kind).then(|| a.account.config["teams"].as_bool() == Some(true)),
                    calendars: parts.into_iter().map(|c| CalPart { writable: fa::writable(&c), color: palette_key(&c.color).into(), id: c.id, name: c.name, shown: c.visible }).collect(),
                    kind,
                    id: a.account.id,
                });
            }
            let counts: std::collections::HashMap<String, i64> = s.cal_source_item_counts()?.into_iter().collect();
            let subs = subs_of(s)?
                .into_iter()
                .map(|c| {
                    let (health, line, error) = subs::status_line(&c, counts.get(&c.id).copied().unwrap_or(0), false, now);
                    CalSub {
                        health: match health {
                            subs::Health::Failed => CalHealth::Failed,
                            _ if c.last_ok_ms.is_none() => CalHealth::Never,
                            _ => CalHealth::Good,
                        },
                        address: subs::short_url(c.config["url"].as_str().unwrap_or_default(), 42),
                        line,
                        error,
                        minutes: c.interval_min,
                        shown: c.visible,
                        color: palette_key(&c.color).into(),
                        name: c.name,
                        id: c.id,
                    }
                })
                .collect();
            Ok((accounts, subs))
        })?;
        let every = |all: [(u32, &str); 4]| all.into_iter().map(|(minutes, name)| CalEvery { minutes, name: name.into() }).collect();
        Ok(CalLinks {
            accounts,
            subs,
            kinds: kinds(),
            account_every: every([(5, tr_static!("cal-acct-every-5")), (15, tr_static!("cal-acct-every-15")), (30, tr_static!("cal-acct-every-30")), (60, tr_static!("cal-acct-every-60"))]),
            sub_every: every([(30, tr_static!("cal-connect-interval-30")), (60, tr_static!("cal-connect-interval-60")), (360, tr_static!("cal-connect-interval-360")), (0, tr_static!("cal-connect-interval-manual"))]),
        })
    }

    /// Read calendars again (takes a while).
    pub fn cal_read(&self, which: CalWhich) -> Result<CalRead> {
        self.read_calendars(match which {
            CalWhich::Opening => Which::Opening,
            CalWhich::Due => Which::Due,
            CalWhich::Shown => Which::Shown,
        })
    }

    /// One of them, with what was changed here (takes a while).
    pub fn cal_read_one(&self, id: String) -> Result<CalRead> {
        self.read_calendars(Which::One(id))
    }

    /// All those of an account (takes a while).
    pub fn cal_read_account(&self, id: String) -> Result<CalRead> {
        let parts = self.read(|s| sources_of(s, &id))?;
        let mut last = CalRead { count: 0, ok: true, text: tr!("cal-sync-up-to-date") };
        for c in parts.into_iter().filter(|c| c.visible) {
            let r = self.read_calendars(Which::One(c.id))?;
            last.count += 1;
            if !r.ok && last.ok {
                (last.ok, last.text) = (false, r.text);
            }
        }
        Ok(last)
    }

    /// Let Folio in with a password: `icloud` or `caldav` (takes a while).
    pub fn cal_sign_in(self: Arc<Self>, kind: String, server: String, user: String, password: String) -> Result<Arc<CalFound>> {
        let password = Zeroizing::new(password);
        check(&kind, &server, &user, &password)?;
        let found = fa::sign_in(&fa::registry(), &kind, &server, &user, password).map_err(|e| said(fa::sign_in_message(&kind, &e)))?;
        offer(self, found)
    }

    /// The new password of an account that is here already (takes a while).
    pub fn cal_sign_in_again(&self, id: String, password: String) -> Result<()> {
        let a = self.read(|s| find(s, &id))?.account;
        let password = Zeroizing::new(password);
        let (server, user) = (a.config["url"].as_str().unwrap_or_default().to_string(), fa::account_user(&a));
        check(&a.provider, &server, &user, &password)?;
        let found = fa::sign_in(&fa::registry(), &a.provider, &server, &user, password).map_err(|e| said(fa::sign_in_message(&a.provider, &e)))?;
        fa::update_secret(&room(self)?, &a, &found.password).map_err(|e| said(tr!("cal-acct-err-save-access", err = format!("{e:#}"))))
    }

    /// Sign in on the page of the service. `again`: the account that has to come in again.
    pub fn cal_browser(self: Arc<Self>, kind: String, again: Option<String>) -> Result<Arc<CalSign>> {
        let Some(service) = Service::of(&kind).filter(|s| s.ready()) else { return Err(said(tr!("cal-accounts-no-account-type"))) };
        let again = again.map(|id| self.read(|s| find(s, &id))).transpose()?.map(|a| a.account);
        let l = Loopback::bind().map_err(|e| said(tr!("cal-acct-err-prepare", err = e.to_string())))?;
        let (redirect, pkce, state) = (l.redirect_uri(service), Pkce::new(), oauth::random_state());
        let hint = again.as_ref().map(fa::account_user);
        let address = oauth::authorize_url(service, &redirect, &state, &pkce.challenge, hint.as_deref());
        Ok(Arc::new(CalSign { of: self, again, service, provider: kind, address, state, redirect, pkce, waiting: Mutex::new(Some(l)), stop: AtomicBool::new(false) }))
    }

    /// Forget an account here, with its calendars. Nothing is deleted on its server.
    pub fn cal_forget(&self, id: String) -> Result<()> {
        let a = self.read(|s| find(s, &id))?.account;
        Ok(fa::delete_account(&room(self)?, &a)?)
    }

    /// Where the new events of an account go.
    pub fn cal_into(&self, account: String, calendar: String) -> Result<()> {
        self.edit_account(&account, |o| {
            o.insert("default_source".into(), calendar.into());
        })
    }

    /// Whether the new events of an account get a meeting.
    pub fn cal_meets(&self, account: String, on: bool) -> Result<()> {
        self.edit_account(&account, |o| {
            o.insert("teams".into(), on.into());
        })
    }

    /// How often all the calendars of an account are read.
    pub fn cal_account_every(&self, account: String, minutes: u32) -> Result<()> {
        self.write(|s| {
            for mut c in sources_of(s, &account)? {
                c.interval_min = minutes;
                s.cal_put_source(&c)?;
            }
            Ok(())
        })
    }

    /// The name and the colour a calendar of an account or a subscription has here, and how often it is read.
    pub fn cal_change(&self, id: String, name: String, color: String, minutes: u32) -> Result<()> {
        self.edit_source(&id, |c| {
            if !name.trim().is_empty() {
                c.name = name.trim().into();
            }
            c.color = palette_key(&color).into();
            c.interval_min = minutes;
        })
    }

    /// What there is at an address (takes a while).
    pub fn cal_look(&self, address: String) -> Result<CalLook> {
        if address.trim().is_empty() {
            return Err(said(tr!("cal-connect-paste-url")));
        }
        let url = normalize_url(&address).map_err(|e| said(e.message))?;
        let have = self.read(|s| s.cal_sources())?;
        if let Some(s) = subs::already_connected(&have, &url) {
            return Err(said(tr!("cal-connect-already", name = s.name.as_str())));
        }
        let p = fa::registry().get("ics").ok_or_else(Problem::again)?;
        let carrier = fa::new_source("ics", &subs::host_of(&url), serde_json::json!({ "url": url }), PALETTE[0], SUB_EVERY, 0);
        p.validate(&carrier.config).map_err(|e| said(e.message))?;
        let f = p.fetch(&carrier).map_err(|e| said(if e.kind == FetchErrorKind::BadData || !e.message.is_empty() { e.message } else { tr!("cal-accounts-offline") }))?;
        Ok(CalLook { name: subs::default_name(f.name.as_deref(), &url), color: subs::next_color(&have).into(), events: subs::events_text(f.items.len() as i64), address: url })
    }

    /// Keep a calendar at an address, and read it (takes a while). Says its id.
    pub fn cal_subscribe(&self, look: CalLook, minutes: u32) -> Result<String> {
        let name = look.name.trim();
        let name = if name.is_empty() { subs::host_of(&look.address) } else { name.into() };
        let id = self.write(|s| {
            let have = s.cal_sources()?;
            if let Some(s) = subs::already_connected(&have, &look.address) {
                bail!(tr!("cal-connect-already", name = s.name.as_str()));
            }
            let sort = have.iter().map(|c| c.sort + 1).max().unwrap_or(0);
            let c = fa::new_source("ics", &name, serde_json::json!({ "url": look.address }), palette_key(&look.color), minutes, sort);
            s.cal_put_source(&c)?;
            Ok(c.id)
        })?;
        self.read_calendars(Which::One(id.clone()))?;
        Ok(id)
    }

    /// Stop seeing a subscription.
    pub fn cal_unsubscribe(&self, id: String) -> Result<()> {
        self.write(|s| {
            ensure!(subs_of(s)?.iter().any(|c| c.id == id), "it is not a subscription");
            s.cal_delete_source(&id)
        })
    }

    /// Changes made here that a server did not take, the oldest first.
    pub fn cal_clashes(&self) -> Result<Vec<CalClash>> {
        self.read(|s| {
            Ok(conflict::load(s)?
                .into_iter()
                .map(|c| CalClash {
                    id: c.seq,
                    text: c.said(),
                    again: c.recover(),
                    mine: conflict::version_text(c.mine.as_ref(), c.server.as_ref(), &when),
                    there: tr!("cal-conflict-now-on", service = c.service.as_str()),
                    theirs: conflict::version_text(c.server.as_ref(), c.mine.as_ref(), &when),
                    note: tr!("cal-conflict-wins", of = conflict::of_service(&c.service)),
                    calendar: c.source_id,
                })
                .collect())
        })
    }

    /// Put it again on top of what the server has, or leave what the server has.
    pub fn cal_settle(&self, id: i64, again: bool) -> Result<()> {
        self.write(|s| if again { s.cal_conflict_reapply(id, &folio_cloud_proto::Uuid::new_v4().to_string()).map(|_| ()) } else { s.cal_conflict_dismiss(id) })
    }
}

fn check(kind: &str, server: &str, user: &str, password: &str) -> Result<()> {
    let apple = kind == "icloud";
    let wrong = if user.trim().is_empty() {
        if apple { tr!("cal-acct-err-apple-id") } else { tr!("cal-acct-err-user") }
    } else if apple && !user.contains('@') {
        tr!("cal-acct-err-not-email")
    } else if !apple && server.trim().is_empty() {
        tr!("cal-acct-err-server")
    } else if password.is_empty() {
        if apple { tr!("cal-acct-err-app-password") } else { tr!("cal-acct-err-password") }
    } else {
        return Ok(());
    };
    Err(said(wrong))
}
