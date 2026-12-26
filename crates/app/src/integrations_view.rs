//! Ajustes › Integraciones (mockup `crates/ui/mockup/integraciones`, frame 1): the services grouped
//! in cards (iCloud, CalDAV, Microsoft and Google «Próximamente», Suscripciones ICS), the connected
//! accounts of the open notebook with how they stand, and the way to every dialog of an account
//! (`cal_account_dialog.rs`). «Desconectar» is deferred: the account leaves the list at once and
//! is only forgotten after a few seconds, while «Deshacer» is offered.
//!
//! The entity lives as long as the notebook is open (the app keeps it, Ajustes shows it), so a
//! deferred disconnection or a sync that is running finish even when Ajustes is closed. The
//! dialogs draw over the whole window: Ajustes puts [`IntegrationsView::overlays`] in its root.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::Duration;

use folio_core::calendar::{AccountStatus, Source};
use folio_store::StoredAccount;
use folio_ui::motion::{Edge, Presence, blend, replay_id, slide_in, tween_bool};
use folio_ui::motion::stagger;
use folio_ui::prelude::*;
use folio_ui::surfaces::{CalloutTone, EmptyState};
use folio_ui::{Tokens, tokens};
use gpui::{AnyElement, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div, prelude::*, px};

use crate::cal_account_dialog::{
    AccountCtx, AccountDialogEvent, AccountRow, AcctHealth, CalAccountDialog, UNDO_DISCONNECT, account_health, calendars_text, load_accounts, open_privacy_page, privacy_page_offered,
    provider_name, provider_tile, status_el, sync_account,
};
use crate::cal_connect::{ConnectDialog, ConnectEvent};
use crate::clock::Clock;

/// What the pane tells the app.
pub enum IntegrationsEvent {
    /// Accounts or calendars changed: open calendar screens reload.
    Changed,
}

/// A disconnection waiting for its «Deshacer» time to run out.
struct Pending {
    stored: StoredAccount,
    cancel: Arc<AtomicBool>,
    epoch: usize,
}

/// Services that do not exist yet («Más adelante»).
const LATER: [(&str, IconName); 1] = [
    ("Spotify", IconName::Music),
];

pub struct IntegrationsView {
    ctx: Option<AccountCtx>,
    rows: Vec<AccountRow>,
    ics: Vec<Source>,
    ics_counts: HashMap<String, i64>,
    loaded: bool,
    load_error: Option<String>,
    rev: u64,
    load_task: Option<Task<()>>,
    dialog: Option<Entity<CalAccountDialog>>,
    dialog_sub: Option<Subscription>,
    ics_dialog: Option<Entity<ConnectDialog>>,
    ics_presence: Presence,
    ics_subs: Vec<Subscription>,
    ics_refreshing: HashSet<String>,
    syncing: HashSet<String>,
    pending: Option<Pending>,
    fresh: Option<String>,
    notice: Option<(String, IconName, bool)>,
    notice_epoch: usize,
    later: bool,
    later_epoch: usize,
    first_paint: usize,
    /// «Tareas» and «Avisos» (`links/cards.rs`).
    links: Option<(Entity<crate::links::cards::LinkCards>, Subscription)>,
}

impl EventEmitter<IntegrationsEvent> for IntegrationsView {}

impl IntegrationsView {
    pub fn new(ctx: Option<AccountCtx>, cx: &mut Context<Self>) -> Self {
        let mut me = Self {
            ctx,
            rows: Vec::new(),
            ics: Vec::new(),
            ics_counts: HashMap::new(),
            loaded: false,
            load_error: None,
            rev: 0,
            load_task: None,
            dialog: None,
            dialog_sub: None,
            ics_dialog: None,
            ics_presence: Presence::new(false),
            ics_subs: Vec::new(),
            ics_refreshing: HashSet::new(),
            syncing: HashSet::new(),
            pending: None,
            fresh: None,
            notice: None,
            notice_epoch: 0,
            later: false,
            later_epoch: 0,
            first_paint: 0,
            links: None,
        };
        me.make_links(cx);
        me.reload(cx);
        me
    }

    /// The notebook the pane is about (`None`: no notebook open).
    pub fn db(&self) -> Option<&std::path::Path> {
        self.ctx.as_ref().map(|c| c.db.as_path())
    }

    /// Another notebook (or none) is open now: what was pending for the old one is done first. The
    /// same one: Ajustes opens again, and what is shown is read again.
    pub fn set_ctx(&mut self, ctx: Option<AccountCtx>, cx: &mut Context<Self>) {
        let same = match (&self.ctx, &ctx) {
            (Some(a), Some(b)) => a.db == b.db && a.encrypted == b.encrypted,
            (None, None) => true,
            _ => false,
        };
        if same {
            // Ajustes opens again: what the background sync did meanwhile (a permission taken away,
            // a calendar back to normal) shows at once.
            self.reload(cx);
            if let Some((l, _)) = &self.links {
                l.update(cx, |l, cx| l.reload(cx));
            }
            return;
        }
        self.flush(cx);
        self.ctx = ctx;
        self.make_links(cx);
        self.rows.clear();
        self.ics.clear();
        self.loaded = false;
        self.dialog = None;
        self.dialog_sub = None;
        self.ics_dialog = None;
        self.ics_subs.clear();
        self.ics_presence = Presence::new(false);
        self.syncing.clear();
        self.reload(cx);
    }

    fn make_links(&mut self, cx: &mut Context<Self>) {
        self.links = self.ctx.as_ref().map(|c| crate::links::Ctx { db: c.db.clone(), writer: c.writer.clone(), encrypted: c.encrypted }).map(|c| {
            let v = cx.new(|cx| crate::links::cards::LinkCards::new(c, cx));
            let sub = cx.observe(&v, |_, _, cx| cx.notify());
            (v, sub)
        });
    }

    /// Forget a disconnected account now instead of after «Deshacer» (the notebook is closing).
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pending.take() else { return };
        p.cancel.store(true, Ordering::SeqCst);
        if let Some(c) = &self.ctx {
            if let Err(e) = crate::cal_accounts::delete_account(&c.writer, &c.db, &p.stored.account) {
                let _ = e;
                crate::diag::warn("accounts: calendar account not forgotten", &[]);
            }
            cx.emit(IntegrationsEvent::Changed);
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &self.ctx else {
            self.loaded = true;
            cx.notify();
            return;
        };
        self.rev += 1;
        let rev = self.rev;
        let db = c.db.clone();
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let rows = load_accounts(&db)?;
                    let r = crate::opener::open_reader(&db)?;
                    let ics: Vec<Source> = r.cal_sources()?.into_iter().filter(|s| s.provider == "ics").collect();
                    let counts: HashMap<String, i64> = r.cal_source_item_counts()?.into_iter().collect();
                    anyhow::Ok((rows, ics, counts))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.rev != rev {
                    return;
                }
                if !this.loaded {
                    this.first_paint += 1;
                }
                this.loaded = true;
                match res {
                    Ok((rows, ics, counts)) => {
                        this.rows = rows;
                        this.ics = ics;
                        this.ics_counts = counts;
                        this.load_error = None;
                    }
                    Err(e) => this.load_error = Some(format!("{e:#}")),
                }
                this.push_to_dialogs(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn push_to_dialogs(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.dialog.clone() {
            let id = d.read(cx).account_id();
            if let Some(row) = id.and_then(|id| self.rows.iter().find(|r| r.id() == id)).cloned() {
                let syncing = self.syncing.contains(row.id());
                d.update(cx, |d, cx| {
                    d.set_account(row, cx);
                    d.set_syncing(syncing, cx);
                });
            }
        }
        self.sync_ics_dialog(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        cx.emit(IntegrationsEvent::Changed);
    }

    /// A short floating line at the foot of the window saying how something went; it leaves on
    /// its own after a few seconds.
    fn say(&mut self, text: impl Into<String>, icon: IconName, bad: bool, cx: &mut Context<Self>) {
        self.notice = Some((text.into(), icon, bad));
        self.notice_epoch += 1;
        let epoch = self.notice_epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            this.update(cx, |this, cx| {
                if this.notice_epoch == epoch {
                    this.notice = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ------------------------------------------------------------ dialogs

    fn show_dialog(&mut self, d: Entity<CalAccountDialog>, cx: &mut Context<Self>) {
        self.dialog_sub = Some(cx.subscribe(&d, |this, d, ev: &AccountDialogEvent, cx| match ev {
            AccountDialogEvent::Closed => {
                if this.dialog.as_ref().is_some_and(|x| *x == d) {
                    this.dialog = None;
                    this.dialog_sub = None;
                }
                cx.notify();
            }
            AccountDialogEvent::Changed => this.changed(cx),
            AccountDialogEvent::Connected { account_id, message } => {
                this.fresh = Some(account_id.clone());
                this.say(message.clone(), IconName::CircleCheck, false, cx);
                this.changed(cx);
                this.sync(account_id.clone(), false, cx);
            }
            AccountDialogEvent::SignedIn { account_id, message } => {
                this.say(message.clone(), IconName::CircleCheck, false, cx);
                this.changed(cx);
                this.sync(account_id.clone(), false, cx);
            }
            AccountDialogEvent::SyncNow(id) => this.sync(id.clone(), true, cx),
            AccountDialogEvent::Disconnect(stored) => this.disconnect(stored.clone(), cx),
        }));
        self.dialog = Some(d);
        cx.notify();
    }

    pub fn open_connect(&mut self, provider: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let d = cx.new(|cx| CalAccountDialog::connect(ctx, provider, window, cx));
        self.show_dialog(d, cx);
    }

    fn open_reauth(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ctx), Some(row)) = (self.ctx.clone(), self.rows.iter().find(|r| r.id() == id).cloned()) else { return };
        let d = cx.new(|cx| CalAccountDialog::reauth(ctx, row.stored, window, cx));
        self.show_dialog(d, cx);
    }

    fn open_configure(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ctx), Some(row)) = (self.ctx.clone(), self.rows.iter().find(|r| r.id() == id).cloned()) else { return };
        let syncing = self.syncing.contains(id);
        let d = cx.new(|cx| {
            let mut d = CalAccountDialog::configure(ctx, row, window, cx);
            d.set_syncing(syncing, cx);
            d
        });
        self.show_dialog(d, cx);
    }

    /// Sync an account now; `tell`: say how it went (from «Sincronizar ahora»).
    fn sync(&mut self, id: String, tell: bool, cx: &mut Context<Self>) {
        let Some(c) = self.ctx.clone() else { return };
        if !self.syncing.insert(id.clone()) {
            return;
        }
        self.push_to_dialogs(cx);
        cx.notify();
        let display = self.rows.iter().find(|r| r.id() == id).map(|r| r.display().to_string()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let aid = id.clone();
            let res = cx.background_spawn(async move { sync_account(&c.registry, &c.writer, &c.db, &aid) }).await;
            this.update(cx, |this, cx| {
                this.syncing.remove(&id);
                match res {
                    Ok(_) if tell => this.say(folio_i18n::tr!("cal-integ-synced", name = display.as_str()), IconName::CircleCheck, false, cx),
                    Ok(_) => {}
                    Err(e) => this.say(folio_i18n::tr!("cal-integ-sync-failed", name = display.as_str(), err = e.to_string()), IconName::CircleAlert, true, cx),
                }
                this.changed(cx);
            })
            .ok();
        })
        .detach();
    }

    /// «Desconectar»: hide the account now, forget it after [`UNDO_DISCONNECT`] unless «Deshacer».
    fn disconnect(&mut self, stored: StoredAccount, cx: &mut Context<Self>) {
        self.flush(cx);
        let Some(c) = self.ctx.clone() else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        let epoch = self.notice_epoch + 1;
        self.pending = Some(Pending { stored: stored.clone(), cancel: cancel.clone(), epoch });
        self.notice = None;
        self.notice_epoch = epoch;
        cx.notify();
        // Detached: it runs out even if Ajustes is closed meanwhile.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_DISCONNECT).await;
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let account = stored.account.clone();
            let gone = cancel.clone();
            let res = cx
                .background_spawn(async move {
                    if gone.swap(true, Ordering::SeqCst) {
                        return Ok(false);
                    }
                    crate::cal_accounts::delete_account(&c.writer, &c.db, &account).map(|_| true).map_err(|e| format!("{e:#}"))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.pending.as_ref().is_some_and(|p| p.stored.account.id == stored.account.id) {
                    this.pending = None;
                }
                match res {
                    Ok(true) => this.changed(cx),
                    Ok(false) => {}
                    Err(e) => this.say(folio_i18n::tr!("cal-integ-disconnect-failed", err = e.to_string()), IconName::CircleAlert, true, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn undo_disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pending.take() else { return };
        if p.cancel.swap(true, Ordering::SeqCst) {
            // Too late: it was being forgotten already.
            return;
        }
        self.fresh = Some(p.stored.account.id.clone());
        self.say(folio_i18n::tr!("cal-integ-reconnected", name = p.stored.account.display.as_str()), IconName::Undo2, false, cx);
    }

    // ------------------------------------------------------------ ICS subscriptions

    fn open_ics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.ctx.clone() else { return };
        let d = cx.new(|cx| ConnectDialog::for_settings(c.clone(), window, cx));
        self.ics_subs = vec![cx.subscribe(&d, |this, _, ev: &ConnectEvent, cx| match ev {
            ConnectEvent::Close => {
                let hold = tokens(cx).motion_base;
                this.ics_presence.set(false, hold, cx);
                this.sync_ics_dialog(cx);
            }
            ConnectEvent::Changed => this.changed(cx),
            ConnectEvent::Refresh(id) => this.refresh_ics(id.clone(), cx),
            ConnectEvent::Export { .. } => {}
            ConnectEvent::Info(m) => this.say(m.clone(), IconName::CircleCheck, false, cx),
            ConnectEvent::Error(m) => this.say(m.clone(), IconName::CircleAlert, true, cx),
        })];
        self.ics_dialog = Some(d);
        let hold = tokens(cx).motion_base;
        self.ics_presence.set(true, hold, cx);
        self.sync_ics_dialog(cx);
    }

    fn sync_ics_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.ics_dialog.clone() else { return };
        let (leaving, epoch) = (!self.ics_presence.is_open(), self.ics_presence.epoch());
        let (sources, counts, refreshing) = (self.ics.clone(), self.ics_counts.clone(), self.ics_refreshing.clone());
        d.update(cx, |d, cx| {
            d.set_sources(sources, counts, refreshing, cx);
            d.set_presence(leaving, epoch, cx);
        });
    }

    fn refresh_ics(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(c) = self.ctx.clone() else { return };
        let Some(src) = self.ics.iter().find(|s| s.id == id).cloned() else { return };
        self.ics_refreshing.insert(id.clone());
        self.sync_ics_dialog(cx);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::cal_accounts::refresh(&c.registry, &c.writer, &c.db, &src, Clock::now().now_ms) }).await;
            this.update(cx, |this, cx| {
                this.ics_refreshing.remove(&id);
                if let Err(e) = res {
                    this.say(e.message, IconName::CircleAlert, true, cx);
                }
                this.changed(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The dialogs, to be drawn over the whole window by Ajustes.
    /// What «Integraciones» shows over Ajustes: the floating notice and «Deshacer» strip at the
    /// foot of the window (they never move the cards, and stay in sight wherever the pane is
    /// scrolled), then its dialogs.
    pub fn overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx).clone();
        let mut out = Vec::new();
        let notice = self.notice_el(&t);
        let undo = self.undo_strip(&t, cx);
        if notice.is_some() || undo.is_some() {
            out.push(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .pb(t.space_8)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(t.space_2)
                    .children(notice.map(|n| div().w(px(460.)).max_w_full().occlude().child(n)))
                    .children(undo.map(|u| div().w(px(460.)).max_w_full().occlude().child(u)))
                    .into_any_element(),
            );
        }
        if self.ics_presence.mounted()
            && let Some(d) = self.ics_dialog.clone()
        {
            out.push(div().absolute().top_0().left_0().size_full().child(d).into_any_element());
        }
        if let Some(d) = self.dialog.clone() {
            out.push(d.into_any_element());
        }
        out
    }
}

// ------------------------------------------------------------------------------ rendering

impl IntegrationsView {
    fn chip(t: &Tokens, text: impl Into<SharedString>, tone: Option<gpui::Hsla>) -> gpui::Div {
        let (fg, bg, border) = match tone {
            Some(c) => (c, c.opacity(0.12), c.opacity(0.3)),
            None => (t.text_muted, t.chip, t.border_subtle),
        };
        div()
            .flex_none()
            .px(t.space_2)
            .py(px(1.))
            .rounded(t.radius_full)
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_size(t.text_xs)
            .text_color(fg)
            .child(text.into())
    }

    /// «Abrir ajustes de privacidad» from a row: when the system has no such page the button goes away.
    fn open_privacy(&mut self, cx: &mut Context<Self>) {
        let task = open_privacy_page(cx);
        cx.spawn(async move |this, cx| {
            let opened = task.await;
            this.update(cx, |this, cx| {
                if !opened {
                    this.say(folio_i18n::tr_static!("cal-integ-no-privacy"), IconName::Info, false, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn account_row(&self, t: &Tokens, row: &AccountRow, cx: &mut Context<Self>) -> AnyElement {
        let now = Clock::now().now_ms;
        let id = row.id().to_string();
        let (health, text, detail) = account_health(row, self.syncing.contains(&id), now);
        let far = crate::syscal::is_far(row.provider());
        let system = crate::syscal::is_system(row.provider());
        let no_access = health == AcctHealth::NoAccess;
        let warn = health == AcctHealth::Reauth || no_access;
        // The system calendar's card already names it: its row says what it shows.
        let title = if far { folio_i18n::tr!("cal-integ-far", name = row.display()) } else if system { calendars_text(row.sources.iter().filter(|s| s.visible).count()) } else { row.display().to_string() };
        let bad = health == AcctHealth::Error;
        let cid = id.clone();
        let mut r = div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .p(t.space_2_5)
            .rounded(t.radius_md)
            .border_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                    .children((system || far).then(|| {
                        div().flex().flex_none().items_center().gap(t.space_1).text_size(t.text_xs).text_color(t.text_muted).child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint)).child(folio_i18n::tr_static!("cal-acct-readonly"))
                    }))
                    .child(
                        Button::new(SharedString::from(format!("integ-cfg-{id}")), folio_i18n::tr_static!("cal-integ-configure"))
                            .outline()
                            .sm()
                            .on_click(cx.listener(move |this, _, window, cx| this.open_configure(&cid, window, cx))),
                    ),
            )
            .child(status_el(t, health, text, SharedString::from(format!("integ-st-{id}"))));
        if bad {
            let rid = id.clone();
            r = r.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .children(detail.clone().map(|d| div().flex_1().min_w_0().text_size(t.text_xs).text_color(t.text_muted).child(d)))
                    .child(Button::new(SharedString::from(format!("integ-retry-{id}")), folio_i18n::tr_static!("cal-integ-retry")).ghost().sm().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.sync(rid.clone(), true, cx)))),
            );
        }
        if no_access {
            let rid = id.clone();
            let syncing = self.syncing.contains(&id);
            r = r.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .children(detail.clone().map(|d| div().text_size(t.text_xs).text_color(t.text_muted).child(d)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.space_2)
                            .children(privacy_page_offered().then(|| {
                                Button::new(SharedString::from(format!("integ-privacy-{id}")), folio_i18n::tr_static!("cal-acct-open-privacy"))
                                    .sm()
                                    .icon(IconName::ExternalLink)
                                    .brand(t.warning)
                                    .on_click(cx.listener(|this, _, _, cx| this.open_privacy(cx)))
                            }))
                            .child(
                                Button::new(SharedString::from(format!("integ-recheck-{id}")), folio_i18n::tr_static!("cal-acct-recheck"))
                                    .outline()
                                    .sm()
                                    .icon(IconName::RefreshCw)
                                    .disabled(syncing)
                                    .on_click(cx.listener(move |this, _, _, cx| this.sync(rid.clone(), true, cx))),
                            ),
                    ),
            );
        } else if warn {
            let rid = id.clone();
            r = r.child(
                div().child(
                    Button::new(SharedString::from(format!("integ-reauth-{id}")), folio_i18n::tr_static!("cal-acct-sign-in-again"))
                        .sm()
                        .icon(IconName::LogIn)
                        .brand(t.warning)
                        .on_click(cx.listener(move |this, _, window, cx| this.open_reauth(&rid, window, cx))),
                ),
            );
        }
        let (rest_b, rest_bg) = (t.border_subtle, t.surface_sunken);
        let (warn_b, warn_bg) = (t.warning_border, t.warning_soft);
        let (bad_b, bad_bg) = (t.danger_border, t.danger_soft);
        let tone = if warn { 1. } else if bad { 2. } else { 0. };
        let r = folio_ui::motion::tween(r, SharedString::from(format!("integ-tone-{id}")), t, tone, t.motion_base, 0., move |d, v: f32| {
            let (b, bg) = if v <= 1. { (blend(rest_b, warn_b, v), blend(rest_bg, warn_bg, v)) } else { (blend(warn_b, bad_b, v - 1.), blend(warn_bg, bad_bg, v - 1.)) };
            d.border_color(b).bg(bg)
        });
        if self.fresh.as_deref() == Some(id.as_str()) {
            slide_in(div().child(r), replay_id(format!("integ-fresh-{id}"), 0), t, Edge::Top, px(6.), t.motion_slow).into_any_element()
        } else {
            div().child(r).into_any_element()
        }
    }

    fn card(&self, t: &Tokens, provider: &'static str, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let soon = matches!(provider, "google");
        let (name, desc) = match provider {
            "icloud" => ("iCloud", folio_i18n::tr_static!("cal-integ-icloud-desc")),
            "caldav" => ("CalDAV", folio_i18n::tr_static!("cal-integ-caldav-desc")),
            "microsoft" => ("Microsoft", folio_i18n::tr_static!("cal-integ-microsoft-desc")),
            "google" => ("Google", folio_i18n::tr_static!("cal-integ-google-desc")),
            crate::syscal::PROVIDER => (crate::wording::system_calendar_name(), crate::wording::system_calendar_desc()),
            _ => (folio_i18n::tr_static!("cal-acct-name-ics"), folio_i18n::tr_static!("cal-integ-ics-desc")),
        };
        let pending = self.pending.as_ref().map(|p| p.stored.account.id.clone());
        let accounts: Vec<&AccountRow> = self.rows.iter().filter(|r| crate::syscal::everywhere(r.provider()) == provider && Some(r.id()) != pending.as_deref()).collect();
        let bad = accounts.iter().any(|r| r.stored.status != AccountStatus::Ok || matches!(account_health(r, false, 0).0, AcctHealth::Error | AcctHealth::NoAccess));
        let system = crate::syscal::is_system(provider);
        let connect = |cx: &mut Context<Self>| {
            div()
                .flex()
                .justify_end()
                .child(
                    Button::new(SharedString::from(format!("integ-conn-{provider}")), folio_i18n::tr_static!("cal-acct-connect"))
                        .primary()
                        .sm()
                        .on_click(cx.listener(move |this, _, window, cx| this.open_connect(provider, window, cx))),
                )
                .into_any_element()
        };
        let (chip, mid, foot): (Option<gpui::Div>, Option<AnyElement>, AnyElement) = if soon {
            let note = if provider == "google" { folio_i18n::tr_static!("cal-integ-google-soon") } else { folio_i18n::tr_static!("cal-integ-ms-soon") };
            (
                Some(Self::chip(t, folio_i18n::tr_static!("cal-integ-soon"), Some(t.warning))),
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().flex_1().min_w_0().text_size(t.text_xs).text_color(t.text_faint).child(note))
                    .child(Button::new(SharedString::from(format!("integ-conn-{provider}")), folio_i18n::tr_static!("cal-acct-connect")).outline().sm().disabled(true))
                    .into_any_element(),
            )
        } else if provider == "ics" {
            let n = self.ics.len();
            let names = if n == 0 { folio_i18n::tr_static!("cal-integ-no-subs").to_string() } else { self.ics.iter().map(|s| s.name.clone()).collect::<Vec<_>>().join(" · ") };
            (
                (n > 0).then(|| Self::chip(t, folio_i18n::tr!("cal-integ-subs", n = n), None)),
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .p(t.space_2_5)
                        .rounded(t.radius_md)
                        .border_1()
                        .border_color(t.border_subtle)
                        .bg(t.surface_sunken)
                        .child(div().overflow_hidden().whitespace_nowrap().text_size(t.text_sm).text_color(if n == 0 { t.text_muted } else { t.text_strong }).child(names))
                        .child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_muted).child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint)).child(folio_i18n::tr_static!("cal-acct-readonly")))
                        .into_any_element(),
                ),
                div().flex().justify_end().child(Button::new("integ-ics", folio_i18n::tr_static!("cal-integ-manage")).outline().sm().on_click(cx.listener(|this, _, window, cx| this.open_ics(window, cx)))).into_any_element(),
            )
        } else if !accounts.is_empty() {
            let n = accounts.len();
            let mut col = div().flex().flex_col().gap(t.space_2);
            for r in &accounts {
                col = col.child(self.account_row(t, r, cx));
            }
            let chip = if system { Self::chip(t, folio_i18n::tr_static!("cal-integ-connected"), Some(t.accent_text)) } else { Self::chip(t, folio_i18n::tr!("cal-integ-accounts", n = n), None) };
            // There is one system calendar: nothing to add once it is connected.
            let foot = if system && !accounts.iter().any(|r| r.provider() == provider) {
                connect(cx)
            } else if system {
                div().into_any_element()
            } else {
                div()
                    .child(
                        Button::new(SharedString::from(format!("integ-add-{provider}")), folio_i18n::tr_static!("cal-integ-add-another"))
                            .ghost()
                            .sm()
                            .icon(IconName::Plus)
                            .on_click(cx.listener(move |this, _, window, cx| this.open_connect(provider, window, cx))),
                    )
                    .into_any_element()
            };
            (Some(chip), Some(col.into_any_element()), foot)
        } else {
            (
                Some(Self::chip(t, folio_i18n::tr_static!("cal-integ-not-connected"), None)),
                None,
                connect(cx),
            )
        };
        let top = div()
            .flex()
            .items_start()
            .gap(t.space_3)
            .when(soon, |d| d.opacity(0.6))
            .child(provider_tile(t, provider, px(38.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name))
                    .child(div().text_size(t.text_xs).line_height(gpui::relative(t.line_normal)).text_color(t.text_muted).child(desc)),
            )
            .children(chip);
        let card = div()
            .id(SharedString::from(format!("integ-card-{provider}")))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .border_1()
            .bg(if soon { t.surface_sunken } else { t.surface })
            .child(top)
            .children(mid)
            .child(div().flex_1())
            .child(foot);
        let (rest, warn) = (if soon { t.border_subtle } else { t.border }, t.warning_border);
        let card = tween_bool(card, SharedString::from(format!("integ-card-tone-{provider}")), t, bad, t.motion_base, 0., move |d, v| d.border_color(blend(rest, warn, v)));
        stagger(div().flex_1().min_w_0().flex().child(card), replay_id(format!("integ-card-in-{provider}"), self.first_paint), t, index, Duration::from_millis(50), t.motion_slow).into_any_element()
    }

    fn undo_strip(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pending.as_ref()?;
        let n = provider_name(&p.stored.account.provider);
        let strip = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_3_5)
            .py(t.space_2_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .child(Icon::new(IconName::Unlink).size(t.icon_md).color(t.text_muted))
            .child(div().flex_1().min_w_0().text_size(t.text_sm).text_color(t.text_strong).child(if p.stored.account.display == n { format!("{n} desconectado") } else { format!("{n} desconectado: {}", p.stored.account.display) }))
            .child(Button::new("integ-undo", folio_i18n::tr_static!("cal-integ-undo")).outline().sm().icon(IconName::Undo2).on_click(cx.listener(|this, _, _, cx| this.undo_disconnect(cx))));
        Some(slide_in(strip, replay_id("integ-undo", p.epoch), t, Edge::Bottom, px(8.), t.motion_slow).into_any_element())
    }

    fn notice_el(&self, t: &Tokens) -> Option<AnyElement> {
        let (text, icon, bad) = self.notice.clone()?;
        let color = if bad { t.danger } else { t.accent_text };
        let el = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_3_5)
            .py(t.space_2_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(if bad { t.danger_border } else { t.border_strong })
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .text_size(t.text_sm)
            .text_color(if bad { t.danger_text } else { t.text_strong })
            .child(Icon::new(icon).size(t.icon_sm).color(color))
            .child(div().flex_1().min_w_0().child(text));
        Some(slide_in(el, replay_id("integ-notice", self.notice_epoch), t, Edge::Bottom, px(8.), t.motion_base).into_any_element())
    }

    fn later_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let open = self.later;
        let muted = t.text_muted;
        let size = t.icon_sm;
        // The chevron turns as the list opens (a quarter of a turn each way).
        let chevron = tween_bool(div().flex_none(), "integ-later-chev", t, open, t.motion_base, 0., move |d, v| {
            d.child(Icon::new(IconName::ChevronDown).size(size).color(muted).rotate(0.5 * v))
        });
        let head = div()
            .id("integ-later")
            .flex()
            .items_center()
            .gap(t.space_2)
            .py(t.space_2)
            .cursor_pointer()
            .child(div().text_size(t.text_sm).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-integ-later")))
            .child(div().flex_1().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("cal-integ-later-count", n = LATER.len())))
            .child(chevron)
            .on_click(cx.listener(|this, _, _, cx| {
                this.later = !this.later;
                this.later_epoch += 1;
                cx.notify();
            }));
        let mut col = div().flex().flex_col().child(head);
        if open {
            let mut grid = div().flex().flex_wrap().gap(t.space_2);
            for (i, (n, icon)) in LATER.iter().enumerate() {
                let item = div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_2_5)
                    .py(t.space_1_5)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(t.border_subtle)
                    .bg(t.surface_sunken)
                    .opacity(0.7)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(*icon).size(t.icon_sm).color(t.text_faint))
                    .child(*n);
                grid = grid.child(stagger(item, replay_id(format!("integ-later-{i}"), self.later_epoch), t, i, Duration::from_millis(30), t.motion_base));
            }
            col = col.child(grid).child(div().pt(t.space_2).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("cal-integ-later-note")));
        }
        col.into_any_element()
    }
}

impl Render for IntegrationsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.ctx.is_none() {
            return EmptyState::new(IconName::Link, folio_i18n::tr_static!("cal-integ-no-notebook"))
                .description(folio_i18n::tr_static!("cal-integ-no-notebook-desc"))
                .into_any_element();
        }
        // The page of a channel is only it.
        if let Some((l, _)) = self.links.as_ref().filter(|(l, _)| l.read(cx).in_page()) {
            return l.clone().into_any_element();
        }
        let lead = div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr_static!("cal-integ-lead"));
        let vault = Callout::new().tone(CalloutTone::Info).icon(IconName::Lock).child(
            div()
                .text_size(t.text_sm)
                .text_color(t.text_secondary)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-integ-per-notebook")))
                .child(folio_i18n::tr_static!("cal-integ-per-notebook-desc")),
        );
        let mut col = div().flex().flex_col().gap(t.space_4).child(lead).child(vault);
        if let Some(e) = &self.load_error {
            col = col.child(Callout::new().tone(CalloutTone::Danger).icon(IconName::CircleAlert).text(folio_i18n::tr!("cal-integ-read-failed", err = e.to_string())));
        }
        let group_head = div()
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("cal-integ-calendars")))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr_static!("cal-integ-calendars-desc")));
        let mut grid = div().flex().flex_col().gap(t.space_3);
        if self.loaded {
            // The two read-only kinds share the last row.
            let pairs: [(&'static str, Option<&'static str>); 3] = [("icloud", Some("caldav")), ("microsoft", Some("google")), (crate::syscal::PROVIDER, Some("ics"))];
            for (i, (a, b)) in pairs.into_iter().enumerate() {
                // (a phone has no room for two)
                let one = t.phone.is_some();
                let mut row = div().flex().when(one, |d| d.flex_col()).items_stretch().gap(t.space_3).child(self.card(&t, a, i * 2, cx));
                row = match b {
                    None if one => row,
                    Some(b) => row.child(self.card(&t, b, i * 2 + 1, cx)),
                    None => row.child(div().flex_1()),
                };
                grid = grid.child(row);
            }
        } else {
            grid = grid.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_muted).spin(true))
                    .child(folio_i18n::tr_static!("cal-integ-reading")),
            );
        }
        col = col.child(div().flex().flex_col().gap(t.space_3).child(group_head).child(grid));
        col = col.children(self.links.as_ref().map(|(l, _)| l.clone())).child(div().h(px(1.)).bg(t.border_subtle)).child(self.later_el(&t, cx));
        folio_ui::forms::SettingsSection::new(folio_i18n::tr_static!("cal-integ-title")).child(col).into_any_element()
    }
}
