//! «Conectar calendarios» of the calendar screen (mockup `integraciones`, frame 8): first a chooser
//! (iCloud, CalDAV, Microsoft and Google «Próximamente», a subscription by address) whose accounts open
//! the same dialog as Ajustes › Integraciones (`cal_account_dialog.rs`); the calendars of accounts are
//! listed under their account and changed only from Ajustes, never edited here as subscriptions.
//!
//! Then the "Calendarios" dialog of the ICS subscriptions (also opened from Ajustes › Integraciones,
//! without the export): the connected subscriptions (colour, name,
//! status, refresh, visibility, frequency, removal), adding one by its `.ics` address with a visible
//! check (address, download, reading) before anything is stored, exporting, and a note on where the
//! data lives. Mockup: section 5 of `crates/ui/mockup/calendario/index.html` (`F.manageCal`).
//!
//! The dialog is an entity of its own. It reads nothing from the store: the screen hands it the
//! sources after every load (`set_sources`). Network and writes run on the background executor; what
//! only the screen can do (reload, refresh a source, export, toasts) leaves as a [`ConnectEvent`].
//!
//! Nothing is half-saved: a new subscription is downloaded and read first, and only the "Añadir"
//! button stores the source together with the items that were already fetched, in one writer job.

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use folio_core::calendar::model::PALETTE;
use folio_core::calendar::provider::normalize_url;
use folio_core::calendar::{ExternalItem, FetchErrorKind, Registry, Source};
use folio_ui::forms::Segmented;
use folio_ui::motion::{Edge, blend, fade_in, leave, replay_id, slide_in, tween_bool};
use folio_ui::primitives::{Counter, SectionLabel};
use folio_ui::prelude::*;
use folio_ui::{Tokens, tokens};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, KeyDownEvent, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div, prelude::*, px,
};

use crate::cal_account_dialog::{AccountCtx, AccountDialogEvent, AccountRow, CalAccountDialog, load_accounts, provider_icon, provider_name, provider_tile, sync_account};
use crate::cal_data;
use crate::calendar_view::cal_color;
use crate::cal_model::{age_text, unpack_error};
use crate::clock::Clock;
use crate::field::{FieldEvent, TextField};

/// What the dialog asks of the calendar screen.
pub enum ConnectEvent {
    Close,
    /// A source was added, removed, renamed, recoloured or changed: the screen reloads.
    Changed,
    /// Refresh this source now (the screen runs `refresh_sources(Some(id))`).
    Refresh(String),
    /// Save the own events (`tasks == false`) or the dated tasks as an `.ics` file.
    Export { tasks: bool },
    Info(String),
    Error(String),
}

/// Choices of "Actualizar cada": minutes (0 = only by hand) and their label.
fn intervals() -> [(u32, &'static str); 4] {
    use folio_i18n::tr_static;
    [(30, tr_static!("cal-connect-interval-30")), (60, tr_static!("cal-connect-interval-60")), (360, tr_static!("cal-connect-interval-360")), (0, tr_static!("cal-connect-interval-manual"))]
}
/// Interval a new subscription starts with.
const DEFAULT_INTERVAL: u32 = 60;
/// Longest address shown in a row, in characters.
const SHORT_URL: usize = 52;

// ------------------------------------------------------------------------------ pure logic

/// Host part of an address ("calendar.google.com"), or "Calendario" when there is none.
pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).filter(|h| !h.is_empty()).map(str::to_string).unwrap_or_else(|| tr!("cal-connect-default-host"))
}

/// The address as shown in a row: without the scheme, and when long reduced to host, `/…/` and the
/// last path segment (so a secret in the middle of an address is not laid open). A dropped query
/// string leaves `?…`.
pub fn short_url(url: &str, max: usize) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    if rest.chars().count() <= max {
        return rest.to_string();
    }
    let (path_part, query) = match rest.split_once('?') {
        Some((p, _)) => (p, true),
        None => (rest, false),
    };
    let mut parts = path_part.split('/').filter(|s| !s.is_empty());
    let host = parts.next().unwrap_or(path_part);
    let segments: Vec<&str> = parts.collect();
    let mut out = match segments.last() {
        Some(last) if segments.len() > 1 => format!("{host}/…/{last}"),
        Some(last) => format!("{host}/{last}"),
        None => host.to_string(),
    };
    if query {
        out.push_str("?…");
    }
    if out.chars().count() > max {
        let keep: String = out.chars().take(max.saturating_sub(1)).collect();
        out = format!("{keep}…");
    }
    out
}

/// The name a new subscription starts with: the calendar's own name, else the host of its address.
pub fn default_name(calendar_name: Option<&str>, url: &str) -> String {
    match calendar_name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.chars().take(60).collect(),
        None => host_of(url),
    }
}

/// "1 evento" / "N eventos".
pub fn events_text(n: i64) -> String {
    tr!("cal-connect-events", n = n)
}

/// The source that already has this address (compared without case, scheme or a trailing slash).
pub fn already_connected<'a>(sources: &'a [Source], url: &str) -> Option<&'a Source> {
    let key = |u: &str| u.split_once("://").map(|(_, r)| r).unwrap_or(u).trim_end_matches('/').to_ascii_lowercase();
    let wanted = key(url);
    sources.iter().find(|s| s.config.get("url").and_then(|v| v.as_str()).is_some_and(|u| key(u) == wanted))
}

/// A palette key for a new subscription: the first not used yet, else round the list.
pub fn next_color(sources: &[Source]) -> &'static str {
    PALETTE.iter().copied().find(|c| !sources.iter().any(|s| s.color == *c)).unwrap_or(PALETTE[sources.len() % PALETTE.len()])
}

/// Spanish name of a palette key.
pub fn color_name(key: &str) -> &'static str {
    use folio_i18n::tr_static;
    match key {
        "info" => tr_static!("cal-own-color-info"),
        "warning" => tr_static!("cal-own-color-warning"),
        "danger" => tr_static!("cal-own-color-danger"),
        "violet" => tr_static!("cal-own-color-violet"),
        "success" => tr_static!("cal-own-color-success"),
        "neutral" => tr_static!("cal-own-color-neutral"),
        _ => tr_static!("cal-own-color-moss"),
    }
}

/// Index in [`INTERVALS`] of a stored interval; an unusual one shows as the nearest choice.
pub fn interval_index(min: u32) -> usize {
    if let Some(i) = intervals().iter().position(|(m, _)| *m == min) {
        return i;
    }
    intervals()
        .iter()
        .enumerate()
        .filter(|(_, (m, _))| *m != 0)
        .min_by_key(|(_, (m, _))| (i64::from(*m) - i64::from(min)).abs())
        .map(|(i, _)| i)
        .unwrap_or(1)
}

/// What a row says about its subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Syncing,
    Failed,
    Synced,
    Never,
}

/// The status of a row: its state, the line shown, and an extra line (what stays after a failure).
pub fn status_line(s: &Source, count: i64, refreshing: bool, now: i64) -> (Health, String, Option<String>) {
    if refreshing {
        return (Health::Syncing, tr!("cal-connect-syncing"), None);
    }
    match (&s.last_error, s.last_ok_ms) {
        (Some(e), ok) => {
            let msg = unpack_error(e).1.to_string();
            let keep = ok.map(|ok| tr!("cal-connect-keep-copy", events = events_text(count), age = age_text(now - ok)));
            (Health::Failed, msg, keep)
        }
        (None, Some(ok)) => (Health::Synced, tr!("cal-connect-synced", age = age_text(now - ok)), None),
        (None, None) => (Health::Never, tr!("cal-connect-never"), None),
    }
}

// ------------------------------------------------------------------------------ state

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepState {
    Run,
    Ok,
    Bad,
}

struct Step {
    text: String,
    state: StepState,
}

/// A subscription that was downloaded and read and waits for "Añadir".
struct Ready {
    url: String,
    items: Vec<ExternalItem>,
}

/// What the dialog shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// «Conectar calendarios»: what kind of calendar to connect.
    Chooser,
    /// The ICS subscriptions.
    Ics,
}

pub struct ConnectDialog {
    writer: crate::writer::WriterHandle,
    registry: Arc<Registry>,
    focus: FocusHandle,
    mode: Mode,
    mode_epoch: usize,
    /// Opened from Ajustes: no chooser and no export (the calendar screen does those).
    in_settings: bool,
    acct: Option<AccountCtx>,
    accounts: Vec<AccountRow>,
    account_dialog: Option<Entity<CalAccountDialog>>,
    account_sub: Option<Subscription>,
    leaving: bool,
    epoch: usize,
    sources: Vec<Source>,
    counts: HashMap<String, i64>,
    refreshing: HashSet<String>,
    // rows
    renaming: Option<(String, Entity<TextField>)>,
    palette_open: Option<String>,
    confirm_remove: Option<String>,
    removing: HashSet<String>,
    fresh: Option<String>,
    // adding
    url: Entity<TextField>,
    name: Entity<TextField>,
    steps: Vec<Step>,
    checking: bool,
    failed: bool,
    token: u64,
    check_epoch: usize,
    ready: Option<Ready>,
    color: &'static str,
    interval: u32,
    adding: bool,
    add_error: Option<String>,
    _subs: Vec<Subscription>,
    rename_sub: Option<Subscription>,
}

impl EventEmitter<ConnectEvent> for ConnectDialog {}

impl Focusable for ConnectDialog {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ConnectDialog {
    /// From the calendar screen: starts on the chooser.
    pub fn new(writer: crate::writer::WriterHandle, registry: Arc<Registry>, db: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let encrypted = crate::keys::is_encrypted(&db);
        let acct = AccountCtx { db, writer: writer.clone(), encrypted, registry: registry.clone() };
        let mut me = Self::build(writer, registry, Mode::Chooser, false, Some(acct), window, cx);
        window.focus(&me.focus, cx);
        me.load_accounts(cx);
        me
    }

    /// From Ajustes › Integraciones: the subscriptions only.
    pub fn for_settings(ctx: AccountCtx, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = Self::build(ctx.writer.clone(), ctx.registry.clone(), Mode::Ics, true, None, window, cx);
        me.url.update(cx, |f, cx| f.focus(window, cx));
        me
    }

    fn build(
        writer: crate::writer::WriterHandle,
        registry: Arc<Registry>,
        mode: Mode,
        in_settings: bool,
        acct: Option<AccountCtx>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url = cx.new(|cx| TextField::plain("cx-url", folio_i18n::tr_static!("cal-connect-url-placeholder"), cx).icon(IconName::Link).max_chars(600));
        let name = cx.new(|cx| TextField::plain("cx-name", folio_i18n::tr_static!("cal-connect-name-placeholder"), cx).max_chars(60));
        let subs = vec![
            cx.subscribe(&url, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.check(cx),
                FieldEvent::Escape => cx.emit(ConnectEvent::Close),
                FieldEvent::Changed => this.address_edited(cx),
            }),
            cx.subscribe(&name, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.add(cx),
                FieldEvent::Escape => cx.emit(ConnectEvent::Close),
                FieldEvent::Changed => {}
            }),
        ];
        let _ = window;
        Self {
            writer,
            registry,
            focus: cx.focus_handle(),
            mode,
            mode_epoch: 0,
            in_settings,
            acct,
            accounts: Vec::new(),
            account_dialog: None,
            account_sub: None,
            leaving: false,
            epoch: 0,
            sources: Vec::new(),
            counts: HashMap::new(),
            refreshing: HashSet::new(),
            renaming: None,
            palette_open: None,
            confirm_remove: None,
            removing: HashSet::new(),
            fresh: None,
            url,
            name,
            steps: Vec::new(),
            checking: false,
            failed: false,
            token: 0,
            check_epoch: 0,
            ready: None,
            color: PALETTE[0],
            interval: DEFAULT_INTERVAL,
            adding: false,
            add_error: None,
            _subs: subs,
            rename_sub: None,
        }
    }

    /// The screen calls this after every load.
    pub fn set_sources(&mut self, sources: Vec<Source>, counts: HashMap<String, i64>, refreshing: HashSet<String>, cx: &mut Context<Self>) {
        self.sources = sources;
        self.counts = counts;
        self.refreshing = refreshing;
        self.removing.retain(|id| self.sources.iter().any(|s| &s.id == id));
        if self.confirm_remove.as_ref().is_some_and(|id| !self.sources.iter().any(|s| &s.id == id)) {
            self.confirm_remove = None;
        }
        if self.palette_open.as_ref().is_some_and(|id| !self.sources.iter().any(|s| &s.id == id)) {
            self.palette_open = None;
        }
        cx.notify();
    }

    /// Entrance and exit animation, driven by the screen's `Presence`.
    pub fn set_presence(&mut self, leaving: bool, epoch: usize, cx: &mut Context<Self>) {
        self.leaving = leaving;
        self.epoch = epoch;
        cx.notify();
    }

    // ------------------------------------------------------------ chooser and accounts

    fn load_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.acct.as_ref().map(|a| a.db.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let rows = cx.background_spawn(async move { load_accounts(&db) }).await;
            this.update(cx, |this, cx| {
                if let Ok(rows) = rows {
                    this.accounts = rows;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The ICS subscriptions among the sources (the calendars of accounts are not edited here).
    fn ics_sources(&self) -> Vec<&Source> {
        self.sources.iter().filter(|s| s.provider == "ics").collect()
    }

    fn show_ics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Ics;
        self.mode_epoch += 1;
        self.url.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    fn show_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Chooser;
        self.mode_epoch += 1;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// iCloud or CalDAV: the same dialog as Ajustes › Integraciones, over this one.
    fn connect_account(&mut self, provider: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ctx) = self.acct.clone() else { return };
        let d = cx.new(|cx| CalAccountDialog::connect(ctx.clone(), provider, window, cx));
        self.account_sub = Some(cx.subscribe_in(&d, window, move |this, _, ev: &AccountDialogEvent, window, cx| match ev {
            AccountDialogEvent::Closed => {
                this.account_dialog = None;
                this.account_sub = None;
                this.mode_epoch += 1;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            AccountDialogEvent::Connected { account_id, message } => {
                cx.emit(ConnectEvent::Changed);
                cx.emit(ConnectEvent::Info(message.clone()));
                // The first sync of the new calendars; the screen reloads when it is done.
                let (ctx, id) = (ctx.clone(), account_id.clone());
                cx.spawn(async move |this, cx| {
                    let res = cx.background_spawn(async move { sync_account(&ctx.registry, &ctx.writer, &ctx.db, &id) }).await;
                    this.update(cx, |this, cx| {
                        if let Err(e) = res {
                            cx.emit(ConnectEvent::Error(tr!("cal-connect-account-sync-failed", detail = e.to_string())));
                        }
                        cx.emit(ConnectEvent::Changed);
                        this.load_accounts(cx);
                    })
                    .ok();
                })
                .detach();
                cx.emit(ConnectEvent::Close);
            }
            AccountDialogEvent::Changed => cx.emit(ConnectEvent::Changed),
            AccountDialogEvent::SignedIn { .. } | AccountDialogEvent::SyncNow(_) | AccountDialogEvent::Disconnect(_) => {}
        }));
        self.account_dialog = Some(d);
        cx.notify();
    }

    // ------------------------------------------------------------ rows

    /// Change a source on screen at once and store it in the background.
    fn save_source(&mut self, id: &str, edit: impl FnOnce(&mut Source), cx: &mut Context<Self>) {
        let Some(s) = self.sources.iter_mut().find(|s| s.id == id) else { return };
        edit(s);
        let s = s.clone();
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { cal_data::put_source(&writer, s) }).await;
            this.update(cx, |_, cx| match res {
                Ok(()) => cx.emit(ConnectEvent::Changed),
                Err(e) => cx.emit(ConnectEvent::Error(tr!("cal-connect-save-failed", detail = format!("{e:#}")))),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn set_interval(&mut self, id: &str, choice: usize, cx: &mut Context<Self>) {
        let min = intervals()[choice.min(intervals().len() - 1)].0;
        self.save_source(id, |s| s.interval_min = min, cx);
    }

    fn pick_color(&mut self, id: &str, key: &'static str, cx: &mut Context<Self>) {
        self.palette_open = None;
        self.save_source(id, |s| s.color = key.to_string(), cx);
    }

    fn toggle_visible(&mut self, id: &str, cx: &mut Context<Self>) {
        self.save_source(id, |s| s.visible = !s.visible, cx);
    }

    fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.sources.iter().find(|s| s.id == id).map(|s| s.name.clone()) else { return };
        let field = cx.new(|cx| TextField::plain("cx-rename", folio_i18n::tr_static!("cal-connect-rename-placeholder"), cx).max_chars(60));
        field.update(cx, |f, cx| {
            f.set_value(&current, cx);
            f.focus(window, cx);
        });
        let target = id.to_string();
        self.rename_sub = Some(cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit => {
                let text = field.read(cx).value().trim().to_string();
                this.end_rename(window, cx);
                if !text.is_empty() {
                    this.save_source(&target, |s| s.name = text, cx);
                }
            }
            FieldEvent::Escape => this.end_rename(window, cx),
            FieldEvent::Changed => {}
        }));
        self.renaming = Some((id.to_string(), field));
        cx.notify();
    }

    fn end_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        self.rename_sub = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn refresh(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.refreshing.insert(id.to_string()) {
            cx.emit(ConnectEvent::Refresh(id.to_string()));
            cx.notify();
        }
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(name) = self.sources.iter().find(|s| s.id == id).map(|s| s.name.clone()) else { return };
        self.confirm_remove = None;
        self.removing.insert(id.to_string());
        let (writer, sid) = (self.writer.clone(), id.to_string());
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { cal_data::delete_source(&writer, sid) }).await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(()) => {
                        cx.emit(ConnectEvent::Changed);
                        cx.emit(ConnectEvent::Info(tr!("cal-connect-removed", name = name.as_str())));
                    }
                    Err(e) => {
                        this.removing.clear();
                        cx.emit(ConnectEvent::Error(tr!("cal-connect-remove-failed", detail = format!("{e:#}"))));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ------------------------------------------------------------ adding

    /// The address changed: whatever was checked no longer applies.
    fn address_edited(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.ready.is_some() || !self.steps.is_empty() {
            self.token += 1;
            self.checking = false;
            self.failed = false;
            self.ready = None;
            self.steps.clear();
            self.add_error = None;
            cx.notify();
        }
    }

    fn fail_check(&mut self, text: String, cx: &mut Context<Self>) {
        self.steps = vec![Step { text, state: StepState::Bad }];
        self.failed = true;
        self.check_epoch += 1;
        self.url.update(cx, |f, cx| f.fail(cx));
        cx.notify();
    }

    /// Validate the address, then download and read it in the background without storing anything.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.adding {
            return;
        }
        let raw = self.url.read(cx).value().to_string();
        self.token += 1;
        let token = self.token;
        self.ready = None;
        self.failed = false;
        self.add_error = None;
        if raw.trim().is_empty() {
            return self.fail_check(tr!("cal-connect-paste-url"), cx);
        }
        let url = match normalize_url(&raw) {
            Ok(u) => u,
            Err(e) => return self.fail_check(e.message, cx),
        };
        let Some(provider) = self.registry.get("ics") else { return self.fail_check(tr!("cal-connect-no-provider"), cx) };
        let config = serde_json::json!({ "url": url });
        if let Err(e) = provider.validate(&config) {
            return self.fail_check(e.message, cx);
        }
        if let Some(s) = already_connected(&self.sources, &url) {
            let msg = tr!("cal-connect-already", name = s.name.as_str());
            return self.fail_check(msg, cx);
        }
        let host = host_of(&url);
        self.check_epoch += 1;
        self.checking = true;
        self.steps = vec![
            Step { text: tr!("cal-connect-step-valid"), state: StepState::Ok },
            Step { text: tr!("cal-connect-step-downloading", host = host.as_str()), state: StepState::Run },
        ];
        let carrier = cal_data::new_source("ics", &host, config, PALETTE[0], DEFAULT_INTERVAL, 0);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { provider.fetch(&carrier) }).await;
            this.update(cx, |this, cx| {
                if this.token != token {
                    return;
                }
                this.checking = false;
                this.check_epoch += 1;
                let valid = Step { text: tr!("cal-connect-step-valid"), state: StepState::Ok };
                match res {
                    Ok(f) => {
                        let n = f.items.len() as i64;
                        let mut read = tr!("cal-connect-step-reading", events = events_text(n));
                        if !f.warnings.is_empty() {
                            read.push_str(&format!(" · {}", tr!("cal-connect-step-approx", count = f.warnings.len())));
                        }
                        this.steps = vec![
                            valid,
                            Step { text: tr!("cal-connect-step-downloaded", host = host.as_str()), state: StepState::Ok },
                            Step { text: read, state: StepState::Ok },
                        ];
                        let name = default_name(f.name.as_deref(), &url);
                        this.name.update(cx, |nf, cx| nf.set_value(&name, cx));
                        this.color = next_color(&this.sources);
                        this.interval = DEFAULT_INTERVAL;
                        this.ready = Some(Ready { url, items: f.items });
                    }
                    Err(e) => {
                        // A file that arrived but is not a calendar fails at reading, the rest at downloading.
                        this.steps = if e.kind == FetchErrorKind::BadData {
                            vec![valid, Step { text: tr!("cal-connect-step-downloaded", host = host.as_str()), state: StepState::Ok }, Step { text: e.message, state: StepState::Bad }]
                        } else {
                            vec![valid, Step { text: e.message, state: StepState::Bad }]
                        };
                        this.failed = true;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Store the checked subscription together with the items already downloaded.
    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(r) = &self.ready else { return };
        if self.adding {
            return;
        }
        let typed = self.name.read(cx).value().trim().to_string();
        let label = if typed.is_empty() { host_of(&r.url) } else { typed };
        let sort = self.sources.len() as i64;
        let mut src = cal_data::new_source("ics", &label, serde_json::json!({ "url": r.url }), self.color, self.interval, sort);
        let items = r.items.clone();
        let count = items.len() as i64;
        let now = Clock::now().now_ms;
        self.adding = true;
        self.add_error = None;
        let writer = self.writer.clone();
        let stored = src.clone();
        cx.spawn(async move |this, cx| {
            let res: Result<(), String> = cx
                .background_spawn(async move {
                    writer
                        .run_job_now("calendar", move |s| {
                            let id = stored.id.clone();
                            let put = (|| {
                                s.cal_put_source(&stored)?;
                                s.cal_replace_items(&id, &items)?;
                                s.cal_set_source_status(&id, now, Some(now), None)
                            })();
                            if put.is_err() {
                                // Never leave a source without its copy.
                                let _ = s.cal_delete_source(&id);
                            }
                            put
                        })
                        .recv_timeout(web_time::Duration::from_secs(30))
                        .map_err(|_| tr!("cal-connect-timeout"))?
                })
                .await;
            this.update(cx, |this, cx| {
                this.adding = false;
                match res {
                    Ok(()) => {
                        src.last_ok_ms = Some(now);
                        src.last_attempt_ms = Some(now);
                        this.fresh = Some(src.id.clone());
                        this.counts.insert(src.id.clone(), count);
                        let label = src.name.clone();
                        this.sources.push(src);
                        this.token += 1;
                        this.ready = None;
                        this.failed = false;
                        this.steps.clear();
                        this.name.update(cx, |f, cx| f.clear(cx));
                        this.url.update(cx, |f, cx| f.clear(cx));
                        cx.emit(ConnectEvent::Changed);
                        cx.emit(ConnectEvent::Info(tr!("cal-connect-connected", name = label.as_str())));
                    }
                    Err(e) => this.add_error = Some(tr!("cal-connect-add-failed", detail = e.to_string())),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

// ------------------------------------------------------------------------------ rendering

impl ConnectDialog {
    fn render_row(&self, s: &Source, idx: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let now = Clock::now().now_ms;
        let count = self.counts.get(&s.id).copied().unwrap_or(0);
        let syncing = self.refreshing.contains(&s.id);
        let (health, text, keep) = status_line(s, count, syncing, now);
        let bad = health == Health::Failed;
        let color = cal_color(t, &s.color);
        let id = s.id.clone();

        // Swatch: opens the palette.
        let sid = id.clone();
        let swatch = folio_ui::tap(SharedString::from(format!("cx-sw-{}", s.id)))
            .flex_none()
            .size(px(28.))
            .rounded(t.radius_md)
            .bg(color.opacity(0.24))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|d| d.opacity(0.8))
            .child(div().size(px(12.)).rounded(t.radius_full).bg(color))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.palette_open = if this.palette_open.as_deref() == Some(sid.as_str()) { None } else { Some(sid.clone()) };
                cx.notify();
            }));

        // Name: plain text (click to rename) or the rename field.
        let name_el = match &self.renaming {
            Some((rid, field)) if rid == &s.id => div().w_full().child(field.clone()).into_any_element(),
            _ => {
                let sid = id.clone();
                div()
                    .id(SharedString::from(format!("cx-name-{}", s.id)))
                    .cursor_text()
                    .text_size(t.text_lg)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if s.visible { t.text_strong } else { t.text_muted })
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(s.name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.start_rename(&sid, window, cx)))
                    .into_any_element()
            }
        };

        let status_color = match health {
            Health::Failed => t.danger_text,
            Health::Synced => t.accent_text,
            _ => t.text_muted,
        };
        let status_icon = match health {
            Health::Syncing => Icon::new(IconName::LoaderCircle).size(t.icon_xs).color(t.info).spin(true),
            Health::Failed => Icon::new(IconName::TriangleAlert).size(t.icon_xs).color(t.danger),
            Health::Synced => Icon::new(IconName::Check).size(t.icon_xs).color(t.accent_text),
            Health::Never => Icon::new(IconName::Clock).size(t.icon_xs).color(t.text_faint),
        };
        let status = div()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .text_size(t.text_xs)
            .text_color(status_color)
            .child(status_icon)
            .child(div().min_w_0().child(text));
        // The status line replays its entrance when the state changes (syncing, failed, synced).
        let status = fade_in(status, replay_id(format!("cx-status-{}-{}", s.id, health as usize), 0), t);

        let sid = id.clone();
        let interval = Segmented::new(
            SharedString::from(format!("cx-int-{}", s.id)),
            intervals().iter().map(|(_, l)| (SharedString::from(*l), None)).collect(),
            interval_index(s.interval_min),
        )
        .on_select({
            let me = cx.entity();
            move |i, _, cx| me.update(cx, |this, cx| this.set_interval(&sid, i, cx))
        });

        let main = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .child(name_el)
            .child(
                div()
                    .font_family(t.mono.clone())
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(short_url(s.config.get("url").and_then(|v| v.as_str()).unwrap_or(""), SHORT_URL)),
            )
            .child(status)
            .children(keep.map(|k| div().text_size(t.text_xs).text_color(t.text_muted).child(k)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .pt(t.space_1_5)
                    .child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-connect-refresh-every")))
                    .child(interval),
            );

        let rid = id.clone();
        let refresh = if bad {
            Button::new(SharedString::from(format!("cx-retry-{}", s.id)), tr!("cal-connect-retry"))
                .outline()
                .sm()
                .icon(IconName::RefreshCw)
                .disabled(syncing)
                .on_click(cx.listener(move |this, _, _, cx| this.refresh(&rid, cx)))
                .into_any_element()
        } else {
            IconButton::new(SharedString::from(format!("cx-refresh-{}", s.id)), IconName::RefreshCw)
                .sm()
                .tooltip(tr!("cal-connect-refresh-now"))
                .disabled(syncing)
                .on_click(cx.listener(move |this, _, _, cx| this.refresh(&rid, cx)))
                .into_any_element()
        };
        let (pid, vid, did) = (id.clone(), id.clone(), id.clone());
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_0_5)
            .child(refresh)
            .child(
                IconButton::new(SharedString::from(format!("cx-edit-{}", s.id)), IconName::Pencil)
                    .sm()
                    .tooltip(tr!("cal-connect-rename"))
                    .on_click(cx.listener(move |this, _, window, cx| this.start_rename(&pid, window, cx))),
            )
            .child(
                IconButton::new(SharedString::from(format!("cx-eye-{}", s.id)), IconName::Eye)
                    .sm()
                    .selected(s.visible)
                    .tooltip(if s.visible { tr!("cal-connect-hide") } else { tr!("cal-connect-show") })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_visible(&vid, cx))),
            )
            .child(
                IconButton::new(SharedString::from(format!("cx-del-{}", s.id)), IconName::Trash2)
                    .sm()
                    .tooltip(tr!("cal-connect-remove"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_remove = Some(did.clone());
                        cx.notify();
                    })),
            );

        let mut row = div()
            .id(SharedString::from(format!("cx-row-{}", s.id)))
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .child(div().flex().items_start().gap(t.space_3).child(swatch).child(main).child(actions));

        if self.palette_open.as_deref() == Some(s.id.as_str()) {
            let mut sw = div().flex().flex_wrap().items_center().gap(t.space_2);
            for key in PALETTE {
                let (sid, on) = (id.clone(), s.color == key);
                sw = sw.child(self.swatch_button(SharedString::from(format!("cx-pal-{}-{key}", s.id)), key, on, t).on_click(
                    cx.listener(move |this, _, _, cx| this.pick_color(&sid, key, cx)),
                ));
            }
            row = row.child(fade_in(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .pl(px(40.))
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-connect-color-of", name = s.name.as_str())))
                    .child(sw),
                replay_id(format!("cx-palette-{}", s.id), 0),
                t,
            ));
        }
        if self.confirm_remove.as_deref() == Some(s.id.as_str()) {
            let (yes, no) = (id.clone(), id.clone());
            row = row.child(slide_in(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .pl(px(40.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.text_sm)
                            .text_color(t.text_strong)
                            .child(tr!("cal-connect-confirm-remove", name = s.name.as_str())),
                    )
                    .child(
                        Button::new(SharedString::from(format!("cx-yes-{}", s.id)), tr!("cal-connect-remove"))
                            .danger()
                            .sm()
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(&yes, cx))),
                    )
                    .child(Button::new(SharedString::from(format!("cx-no-{}", s.id)), tr!("common-cancel")).outline().sm().on_click(cx.listener(
                        move |this, _, _, cx| {
                            if this.confirm_remove.as_deref() == Some(no.as_str()) {
                                this.confirm_remove = None;
                            }
                            cx.notify();
                        },
                    ))),
                replay_id(format!("cx-confirm-{}", s.id), 0),
                t,
                Edge::Top,
                px(4.),
                t.motion_base,
            ));
        }

        let (rest_border, rest_bg) = (t.border, t.surface_sunken);
        let (bad_border, bad_bg) = (t.danger_border, t.danger_soft);
        let row = tween_bool(row, SharedString::from(format!("cx-tone-{}", s.id)), t, bad, t.motion_base, 0., move |d, v| {
            d.border_color(blend(rest_border, bad_border, v)).bg(blend(rest_bg, bad_bg, v))
        });
        let outer = div().child(row);
        if self.removing.contains(&s.id) {
            leave(outer, replay_id(format!("cx-leave-{}", s.id), 0), t, Edge::Right, px(16.)).into_any_element()
        } else if self.fresh.as_deref() == Some(s.id.as_str()) {
            slide_in(outer, replay_id(format!("cx-fresh-{}", s.id), idx), t, Edge::Top, px(6.), t.motion_slow).into_any_element()
        } else {
            outer.into_any_element()
        }
    }

    /// A round colour choice; the selected one wears a ring.
    fn swatch_button(&self, id: SharedString, key: &str, on: bool, t: &Tokens) -> folio_ui::Tap {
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

    fn render_steps(&self, t: &Tokens) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_1_5).mx(t.space_0_5).mt(t.space_1_5);
        for (i, st) in self.steps.iter().enumerate() {
            let (bg, border, fg) = match st.state {
                StepState::Run => (gpui::transparent_black(), gpui::transparent_black(), t.info),
                StepState::Ok => (t.accent, t.accent, t.on_accent),
                StepState::Bad => (t.danger, t.danger, t.on_accent),
            };
            let glyph = match st.state {
                StepState::Run => Icon::new(IconName::LoaderCircle).size(t.icon_xs).color(fg).spin(true),
                StepState::Ok => Icon::new(IconName::Check).size(t.icon_xs).color(fg),
                StepState::Bad => Icon::new(IconName::X).size(t.icon_xs).color(fg),
            };
            let li = div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .text_color(if st.state == StepState::Bad { t.danger_text } else { t.text_secondary })
                .child(
                    div().flex_none().size(px(18.)).rounded(t.radius_full).border_1().border_color(border).bg(bg).flex().items_center().justify_center().child(glyph),
                )
                .child(div().flex_1().min_w_0().child(st.text.clone()));
            col = col.child(slide_in(
                li,
                replay_id(format!("cx-step-{i}-{}", st.state as usize), self.check_epoch),
                t,
                Edge::Top,
                px(4.),
                t.motion_base,
            ));
        }
        col.into_any_element()
    }

    fn render_config(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.ready.as_ref()?;
        let label = |s: String| div().flex_none().min_w(px(84.)).text_size(t.text_sm).text_color(t.text_muted).child(s);
        let mut swatches = div().flex().flex_wrap().items_center().gap(t.space_2);
        for key in PALETTE {
            let on = self.color == key;
            swatches = swatches.child(self.swatch_button(SharedString::from(format!("cx-new-{key}")), key, on, t).on_click(cx.listener(move |this, _, _, cx| {
                this.color = key;
                cx.notify();
            })));
        }
        let interval = Segmented::new(
            "cx-new-interval",
            intervals().iter().map(|(_, l)| (SharedString::from(*l), None)).collect(),
            interval_index(self.interval),
        )
        .on_select({
            let me = cx.entity();
            move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.interval = intervals()[i.min(intervals().len() - 1)].0;
                    cx.notify();
                })
            }
        });
        let panel = div()
            .mt(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(div().flex().items_center().gap(t.space_3).child(label(tr!("cal-connect-label-name"))).child(div().flex_1().child(self.name.clone())))
            .child(div().flex().items_center().gap(t.space_3).child(label(tr!("cal-connect-label-color"))).child(swatches).child(div().text_size(t.text_xs).text_color(t.text_faint).child(color_name(self.color))))
            .child(div().flex().items_center().gap(t.space_3).child(label(tr!("cal-connect-label-refresh"))).child(interval))
            .children(self.add_error.as_ref().map(|e| {
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.danger_text)
                    .child(Icon::new(IconName::Info).size(t.icon_xs).color(t.danger))
                    .child(e.clone())
            }))
            .child(
                div().flex().justify_end().child(
                    Button::new("cx-add", if self.adding { tr!("cal-connect-adding") } else { tr!("cal-connect-add") })
                        .primary()
                        .icon(IconName::Plus)
                        .disabled(self.adding)
                        .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                ),
            );
        Some(slide_in(panel, replay_id("cx-config", self.check_epoch), t, Edge::Top, px(6.), t.motion_slow).into_any_element())
    }

    fn render_body(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().gap(t.space_2);
        let ics = self.ics_sources();
        if ics.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .p(t.space_4)
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border_strong)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::Calendar).size(t.icon_xl).color(t.text_faint))
                    .child(tr!("cal-connect-none-yet")),
            );
        }
        for (i, s) in ics.iter().enumerate() {
            list = list.child(self.render_row(s, i, t, cx));
        }

        let check_label = if self.checking {
            tr!("cal-connect-checking")
        } else if self.failed {
            tr!("cal-connect-check-retry")
        } else {
            tr!("cal-connect-check")
        };
        let add = div()
            .flex()
            .flex_col()
            .child(SectionLabel::new(tr!("cal-connect-add-by-url")))
            .child(
                div().flex().items_center().gap(t.space_2).child(div().flex_1().min_w_0().child(self.url.clone())).child(
                    Button::new("cx-check", check_label).primary().sm().disabled(self.checking || self.adding).on_click(cx.listener(|this, _, _, cx| this.check(cx))),
                ),
            )
            .child(
                div()
                    .mx(t.space_0_5)
                    .my(t.space_2)
                    .text_size(t.text_meta)
                    .line_height(gpui::relative(t.line_normal))
                    .text_color(t.text_muted)
                    .child(tr!("cal-connect-url-help")),
            )
            .child(self.render_steps(t))
            .children(self.render_config(t, cx));

        let export = div()
            .flex()
            .flex_col()
            .child(SectionLabel::new(tr!("cal-connect-export")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .p(t.space_3)
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.text_meta)
                            .text_color(t.text_muted)
                            .child(tr!("cal-connect-export-help")),
                    )
                    .child(
                        Button::new("cx-exp-ev", tr!("cal-connect-export-events"))
                            .outline()
                            .sm()
                            .icon(IconName::Download)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Export { tasks: false }))),
                    )
                    .child(
                        Button::new("cx-exp-tk", tr!("cal-connect-export-tasks"))
                            .outline()
                            .sm()
                            .icon(IconName::Download)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Export { tasks: true }))),
                    ),
            );

        let note = div()
            .flex()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .bg(t.info_soft)
            .border_1()
            .border_color(t.info_border)
            .text_size(t.text_meta)
            .line_height(gpui::relative(t.line_relaxed))
            .text_color(t.text_secondary)
            .child(div().flex_none().pt(px(2.)).child(Icon::new(IconName::Info).size(t.icon_lg).color(t.info)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("cal-connect-stored-title")))
                    .child(tr!("cal-connect-stored-note")),
            );

        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(SectionLabel::new(tr!("cal-connect-connected-header")).trailing(Counter::new(ics.len())))
                    .child(list),
            )
            .child(add)
            .children((!self.in_settings).then_some(export))
            .child(note)
            .into_any_element()
    }
}

impl ConnectDialog {
    /// One choice of «Conectar calendarios».
    fn choice(&self, t: &Tokens, provider: &'static str, sub: String, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let soon = crate::cal_oauth::Service::of(provider).is_some_and(|s| !s.ready());
        let count = match provider {
            "ics" => self.ics_sources().len(),
            p => self.accounts.iter().filter(|a| a.provider() == p).count(),
        };
        let chip: Option<AnyElement> = if soon {
            Some(Chip::new(tr!("cal-connect-soon")).into_any_element())
        } else if count > 0 {
            let text = match (provider, count) {
                ("ics", n) => tr!("cal-connect-count-subscriptions", n = n),
                (_, n) => tr!("cal-connect-count-accounts", n = n),
            };
            Some(Chip::new(text).selected(true).into_any_element())
        } else {
            None
        };
        let name = if provider == "ics" { tr!("cal-connect-ics-name") } else { provider_name(provider).to_string() };
        let mut row = div()
            .id(SharedString::from(format!("cx-choose-{provider}")))
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2_5)
            .py(t.space_2)
            .rounded(t.radius_md)
            .child(provider_tile(t, provider, px(34.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(sub)),
            )
            .children(chip);
        if soon {
            row = row.opacity(0.55);
        } else {
            row = row
                .cursor_pointer()
                .hover(|d| d.bg(t.surface_hover))
                .child(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint))
                .on_click(cx.listener(move |this, _, window, cx| match provider {
                    "ics" => this.show_ics(window, cx),
                    p => this.connect_account(p, window, cx),
                }));
        }
        folio_ui::motion::stagger(row, replay_id(format!("cx-choice-{provider}"), self.mode_epoch), t, index, web_time::Duration::from_millis(35), t.motion_base)
            .into_any_element()
    }

    fn render_chooser(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .child(self.choice(t, "icloud", tr!("cal-connect-sub-icloud"), 0, cx))
            .child(self.choice(t, "caldav", tr!("cal-connect-sub-caldav"), 1, cx))
            .child(self.choice(t, "microsoft", tr!("cal-connect-sub-microsoft"), 2, cx))
            .child(self.choice(t, "google", if crate::cal_oauth::Service::Google.ready() { tr!("cal-connect-sub-google-ready") } else { tr!("cal-connect-sub-google") }, 3, cx))
            .child(div().my(t.space_1).h(px(1.)).bg(t.border_subtle))
            .child(self.choice(t, crate::syscal::PROVIDER, tr!("cal-connect-sub-system"), 4, cx))
            .child(self.choice(t, "ics", tr!("cal-connect-sub-ics"), 5, cx));
        if !self.accounts.is_empty() {
            let mut list = div().flex().flex_col().gap(t.space_2);
            for a in &self.accounts {
                let mut cals = div().flex().flex_wrap().gap(t.space_2);
                for s in &a.sources {
                    cals = cals.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(if s.visible { t.text_secondary } else { t.text_faint })
                            .child(div().size(px(8.)).rounded(t.radius_full).bg(cal_color(t, &s.color)))
                            .child(s.name.clone()),
                    );
                }
                list = list.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_2_5)
                        .p(t.space_2_5)
                        .rounded(t.radius_md)
                        .border_1()
                        .border_color(t.border_subtle)
                        .bg(t.surface_sunken)
                        .child(Icon::new(provider_icon(a.provider())).size(t.icon_md).color(t.text_muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(t.space_1)
                                .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(crate::cal_data::account_heading(a.provider(), a.display())))
                                .child(cals),
                        ),
                );
            }
            col = col.child(
                div()
                    .pt(t.space_3)
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(SectionLabel::new(tr!("cal-connect-accounts-header")).trailing(Counter::new(self.accounts.len())))
                    .child(list)
                    .child(
                        div()
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(tr!("cal-connect-accounts-note")),
                    ),
            );
        }
        col.into_any_element()
    }
}

impl Render for ConnectDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let wrap = div()
            .id("cal-connect-dialog")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    if this.mode == Mode::Ics && !this.in_settings {
                        this.show_chooser(window, cx);
                    } else {
                        cx.emit(ConnectEvent::Close);
                    }
                    cx.stop_propagation();
                }
            }))
            .absolute()
            .top_0()
            .left_0()
            .size_full();
        // An account being connected: only its dialog (one backdrop at a time).
        if let Some(d) = self.account_dialog.clone() {
            return wrap.child(d);
        }
        let max_h = (f32::from(window.viewport_size().height) - 250.).max(240.);
        if self.mode == Mode::Chooser {
            let body = div().id("cx-choose-scroll").flex().flex_col().flex_none().max_h(px(max_h)).overflow_y_scroll().child(self.render_chooser(&t, cx));
            let dlg = Dialog::new(tr!("cal-connect-connect-title"))
                .subtitle(tr!("cal-connect-connect-sub"))
                .icon(IconName::Calendar, false)
                .layer(true)
                .leaving(self.leaving)
                .epoch(self.epoch)
                .width(t.dialog_width + px(20.))
                .side(t.space_2, t.space_2)
                .on_backdrop_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Close)))
                .child(body)
                .action(div().flex_1())
                .action(Button::new("cx-choose-close", tr!("common-close")).outline().on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Close))));
            return wrap.child(dlg);
        }
        let now = Clock::now().now_ms;
        let last = self.ics_sources().iter().filter_map(|s| s.last_ok_ms).max();
        let foot = match last {
            Some(ok) => tr!("cal-connect-last-sync", age = age_text(now - ok)),
            None => String::new(),
        };
        // The card has no scroll of its own: the body scrolls inside a height that fits the window.
        let body = div().id("cx-scroll").flex().flex_col().flex_none().max_h(px(max_h)).overflow_y_scroll().child(self.render_body(&t, cx));
        let body = slide_in(div().flex().flex_col().child(body), replay_id("cx-ics-in", self.mode_epoch), &t, Edge::Right, px(8.), t.motion_slow);
        let mut dlg = Dialog::new(tr!("cal-connect-ics-title"))
            .subtitle(tr!("cal-connect-ics-sub"))
            .icon(IconName::Link, false)
            .layer(true)
            .leaving(self.leaving)
            .epoch(self.epoch)
            .width(t.dialog_width + px(60.))
            .side(t.space_2, t.space_2)
            .on_backdrop_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Close)))
            .child(body);
        if !self.in_settings {
            dlg = dlg.action(Button::new("cx-back", tr!("cal-connect-back")).ghost().icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, window, cx| this.show_chooser(window, cx))));
        }
        let dlg = dlg
            .action(div().flex_1().flex().items_center().text_size(t.text_xs).text_color(t.text_faint).child(foot))
            .action(Button::new("cx-close", tr!("common-done")).outline().on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectEvent::Close))));
        wrap.child(dlg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(url: &str, color: &str) -> Source {
        let mut s = cal_data::new_source("ics", "X", serde_json::json!({ "url": url }), color, 60, 0);
        s.last_ok_ms = None;
        s
    }

    #[test]
    fn cal_connect_short_url_keeps_short_addresses_and_trims_long_ones() {
        assert_eq!(short_url("https://example.org/a.ics", 52), "example.org/a.ics");
        let long = "https://calendar.google.com/calendar/ical/someone%40gmail.com/private-0123456789abcdef0123456789abcdef/basic.ics";
        assert_eq!(short_url(long, 52), "calendar.google.com/…/basic.ics");
        assert_eq!(short_url("https://cal.example.org/feeds/with/many/segments/and/more/stuff/x.ics?token=abcdef0123456789", 40), "cal.example.org/…/x.ics?…");
        // never longer than asked
        let huge = format!("https://h.org/{}", "a".repeat(200));
        assert!(short_url(&huge, 30).chars().count() <= 30);
    }

    #[test]
    fn cal_connect_default_name_prefers_the_calendars_own_name() {
        assert_eq!(default_name(Some("  Liga de pádel "), "https://a.org/x.ics"), "Liga de pádel");
        assert_eq!(default_name(Some("   "), "https://a.org/x.ics"), "a.org");
        assert_eq!(default_name(None, "https://cal.a.org/x/y.ics?z=1"), "cal.a.org");
        assert_eq!(default_name(None, "nonsense"), "Calendario");
        assert_eq!(default_name(Some(&"n".repeat(100)), "https://a.org/").chars().count(), 60);
    }

    #[test]
    fn cal_connect_status_line_covers_every_state() {
        let now = 10_000_000;
        let mut s = src("https://a.org/x.ics", "info");
        assert_eq!(status_line(&s, 0, false, now), (Health::Never, "Sin sincronizar".into(), None));
        s.last_ok_ms = Some(now - 3 * 3_600_000);
        let (h, text, keep) = status_line(&s, 4, false, now);
        assert_eq!((h, text.as_str(), keep), (Health::Synced, "Sincronizado hace 3 h", None));
        s.last_error = Some("notfound|Error 404: la dirección ya no existe".into());
        let (h, text, keep) = status_line(&s, 48, false, now);
        assert_eq!(h, Health::Failed);
        assert_eq!(text, "Error 404: la dirección ya no existe");
        assert_eq!(keep.unwrap(), "Se conservan 48 eventos de la última copia buena (hace 3 h).");
        s.last_ok_ms = None;
        assert_eq!(status_line(&s, 0, false, now).2, None);
        assert_eq!(status_line(&s, 0, true, now), (Health::Syncing, "Sincronizando…".into(), None));
    }

    #[test]
    fn cal_connect_plural_and_intervals() {
        assert_eq!(events_text(1), "1 evento");
        assert_eq!(events_text(0), "0 eventos");
        assert_eq!(events_text(48), "48 eventos");
        assert_eq!(interval_index(30), 0);
        assert_eq!(interval_index(60), 1);
        assert_eq!(interval_index(360), 2);
        assert_eq!(interval_index(0), 3);
        assert_eq!(interval_index(15), 0);
        assert_eq!(interval_index(720), 2);
    }

    #[test]
    fn cal_connect_detects_the_same_address_and_picks_free_colours() {
        let list = vec![src("https://Cal.example.org/a.ics", "accent"), src("https://b.org/b.ics", "info")];
        assert!(already_connected(&list, "http://cal.example.org/a.ics/").is_some());
        assert!(already_connected(&list, "https://cal.example.org/other.ics").is_none());
        assert_eq!(next_color(&list), "warning");
        assert_eq!(next_color(&[]), "accent");
        let all: Vec<Source> = PALETTE.iter().map(|c| src("https://x.org/", c)).collect();
        assert!(PALETTE.contains(&next_color(&all)));
        assert_eq!(color_name("violet"), "Violeta");
    }
}
