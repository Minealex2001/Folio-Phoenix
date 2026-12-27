//! The app side of security: window-level state (`Security`), locking and unlocking the open
//! notebook, auto-lock and lock-on-minimise, and showing the settings, dialogs and create flow.
//! The views themselves live in `lock.rs`, `settings_view.rs`, `sec_dialogs.rs` and `onboarding.rs`.

use web_time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, IntoElement, Subscription, Window};

use crate::app::FolioApp;
use crate::keys;
use crate::lock::{self, IdleTracker, LockEvent, LockNow, LockView, OpenOutcome, OpenSettings, timeout_from_minutes};
use crate::notebooks::{self, NotebookInfo};
use crate::first_run::{Resume, Start};
use crate::onboarding::{Mode, Onboarding, OnboardingEvent};
use crate::prefs::FirstRunMark;
use crate::opener::{OpenedNotebook, Source, Startup};
use crate::screens::MainView;
use crate::sec_dialogs::{DialogEvent, DialogKind, SecDialog};
use crate::settings_view::{NotebookSecurity, SettingsEvent, SettingsView};
use crate::tabs::Tabs;

/// The pages open when the notebook was locked, so unlocking brings them back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedSession {
    pub tabs: Vec<String>,
    pub active: Option<usize>,
    /// Where Ajustes was, when the notebook is only opened again (`remember_session`), not after locking it.
    settings: Option<crate::settings_view::Place>,
}

impl SavedSession {
    /// Remember the tabs (page ids only: titles are read again after unlocking).
    pub fn of(tabs: &Tabs) -> Self {
        Self { tabs: tabs.iter().map(|t| t.page_id.clone()).collect(), active: tabs.active_index(), settings: None }
    }
}

/// Security-related state of the window.
pub struct Security {
    pub lock: Option<Entity<LockView>>,
    lock_sub: Option<Subscription>,
    pub idle: IdleTracker,
    pub saved: Option<SavedSession>,
    pub settings: Option<Entity<SettingsView>>,
    pub(crate) settings_sub: Option<Subscription>,
    pub dialog: Option<Entity<SecDialog>>,
    dialog_sub: Option<Subscription>,
    pub onboarding: Option<Entity<Onboarding>>,
    onboarding_sub: Option<Subscription>,
    /// «Mover a Aplicaciones» / «Añadir a las aplicaciones» over the window at startup (`relocate_ui.rs`).
    pub relocate: Option<Entity<crate::relocate_ui::RelocateView>>,
    pub(crate) relocate_sub: Option<Subscription>,
    /// This copy is out of its place (`relocate::candidate`): Ajustes › Actualizaciones offers the move again.
    pub relocate_candidate: Option<crate::relocate::Candidate>,
    /// «Primera semana» (see `first_week.rs`).
    pub first_week: crate::first_week::FirstWeek,
    /// Event reminders (see `cal_alarms.rs`).
    pub alarms: crate::cal_alarms::Alarms,
    /// Ajustes › Integraciones of the open notebook. Kept while the notebook is open so a deferred
    /// «Desconectar» or a sync finish with Ajustes closed.
    pub integ: Option<Entity<crate::integrations_view::IntegrationsView>>,
    integ_sub: Option<Subscription>,
    vis_registered: bool,
    /// A conversion or a similar long job runs: never lock under it.
    pub busy: bool,
    /// What the calendar knew when the notebook locked (busy slots and reminder times, no content),
    /// in memory only. Dropped when the notebook is unlocked or another one opens.
    pub snapshot: Option<std::sync::Arc<crate::cal_snapshot::BusySnapshot>>,
    /// The «libre/ocupado» calendar shown over the unlock screen.
    pub peek: Option<Entity<crate::cal_locked::LockedCalendar>>,
    peek_sub: Option<Subscription>,
    /// «Desbloqueo rápido» of the open notebook, as last read (None while reading).
    pub quick: Option<(String, crate::quick_unlock::QuickState)>,
}

impl Security {
    /// Fresh state: auto-lock after the default 15 minutes.
    pub fn new() -> Self {
        Self {
            lock: None,
            lock_sub: None,
            idle: IdleTracker::new(timeout_from_minutes(Some(15)), Instant::now()),
            saved: None,
            settings: None,
            settings_sub: None,
            dialog: None,
            dialog_sub: None,
            onboarding: None,
            onboarding_sub: None,
            relocate: None,
            relocate_sub: None,
            relocate_candidate: None,
            first_week: Default::default(),
            alarms: Default::default(),
            integ: None,
            integ_sub: None,
            vis_registered: false,
            busy: false,
            snapshot: None,
            peek: None,
            peek_sub: None,
            quick: None,
        }
    }

    /// Input happened now.
    pub fn touch(&mut self) {
        self.idle.touch(Instant::now());
    }
}

impl Default for Security {
    fn default() -> Self {
        Self::new()
    }
}

impl FolioApp {
    /// Whether the open notebook is encrypted (so locking means something).
    pub(crate) fn current_is_encrypted(&self) -> bool {
        !self.in_memory && self.db.as_deref().is_some_and(keys::is_encrypted)
    }

    /// Whether the unlock screen covers the window.
    pub(crate) fn is_locked(&self) -> bool {
        self.sec.lock.is_some()
    }

    fn info_for_db(&self, db: &std::path::Path) -> Option<NotebookInfo> {
        notebooks::list(&self.data_dir_for_menu()?).into_iter().find(|n| n.db == db)
    }

    /// Handle the outcome of opening a notebook (startup, switcher, `--notebook` flags).
    pub(crate) fn notebook_open_result(&mut self, opened: Result<OpenedNotebook, OpenOutcome>, cx: &mut Context<Self>) {
        // From now on a backup file given at start may show its restore flow (never over the unlock screen).
        self.bk.settled = true;
        // The first use is on screen: what opens comes from it (an import or a restore made there).
        if let Some(view) = self.first_run_view(cx) {
            match opened {
                Ok(n) => {
                    let info = n.info.clone();
                    self.drop_lock_view(cx);
                    self.notebook_opened(Ok(n), cx);
                    self.apply_lock_prefs(cx);
                    view.update(cx, |v, cx| v.notebook_ready(info, cx));
                }
                // No unlock screen over the first use: it asks when entering Folio.
                Err(OpenOutcome::NeedsPassword(info)) => view.update(cx, |v, cx| v.notebook_ready(info, cx)),
                Err(OpenOutcome::NoNotebooks) => {}
                Err(OpenOutcome::Failed(e)) => view.update(cx, |v, cx| v.show_error(e, cx)),
                Err(OpenOutcome::Damaged) => view.update(cx, |v, cx| v.show_error(folio_i18n::tr!("data-rescue-damaged"), cx)),
            }
            return;
        }
        // Which moment this is: a mark per installation, never whether notebooks exist (first_run.rs).
        let mark = self.settings.first_run.clone();
        let has = !matches!(opened, Err(OpenOutcome::NoNotebooks));
        let mark_nb = self.data_dir_for_menu().and_then(|d| crate::onboarding::mark_notebook(&d, mark.as_ref()));
        match crate::first_run::decide(mark.as_ref(), has, mark_nb.is_some()) {
            Start::Legacy => {
                // Installed before the first use existed: never show it to this person.
                self.settings.first_run = Some(FirstRunMark { done: true, step: "done".into(), at_ms: keys::now_ms(), ..Default::default() });
                self.save_settings_file();
            }
            Start::FirstRun(resume) => {
                self.notebook_name = "".into();
                self.sidebar_message = None;
                self.show_first_run(mark, resume, cx);
                if let Ok(n) = opened {
                    // Open underneath (a plain notebook): Folio is there when the first use ends.
                    self.notebook_opened(Ok(n), cx);
                }
                return;
            }
            Start::Normal | Start::NewNotebook => {}
        }
        match opened {
            Ok(n) => {
                self.drop_lock_view(cx);
                self.notebook_opened(Ok(n), cx);
                self.restore_session(cx);
                self.apply_lock_prefs(cx);
                self.refresh_settings_view(cx);
                self.cloud_sync_wanted(cx);
            }
            Err(OpenOutcome::NeedsPassword(info)) => self.show_lock(info, cx),
            Err(OpenOutcome::NoNotebooks) => {
                self.notebook_name = "".into();
                self.sidebar_message = None;
                self.show_onboarding(true, cx);
            }
            Err(OpenOutcome::Damaged) => {
                self.drop_lock_view(cx);
                self.notebook_opened(Err(folio_i18n::tr!("data-rescue-damaged")), cx);
                self.rescue_open_failed(true, cx);
            }
            Err(OpenOutcome::Failed(e)) => {
                self.drop_lock_view(cx);
                self.notebook_opened(Err(e), cx);
                self.rescue_open_failed(false, cx);
            }
        }
    }

    /// Forget the locked calendar's snapshot and close its view (the notebook is open again or gone).
    pub(crate) fn drop_snapshot(&mut self, cx: &mut Context<Self>) {
        self.close_peek(cx);
        self.sec.snapshot = None;
    }

    fn close_peek(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.sec.peek.take() {
            p.update(cx, |p, cx| p.wipe(cx));
        }
        self.sec.peek_sub = None;
    }

    /// «Ver calendario (solo ocupado)» on the unlock screen.
    fn open_peek(&mut self, cx: &mut Context<Self>) {
        let Some(snap) = self.sec.snapshot.clone() else { return };
        let week_start = self.settings.week_start;
        let view = cx.new(|cx| crate::cal_locked::LockedCalendar::new(snap, week_start, cx));
        self.sec.peek_sub = Some(cx.subscribe(&view, |this, _, ev: &crate::cal_locked::LockedCalEvent, cx| match ev {
            crate::cal_locked::LockedCalEvent::Unlock => {
                this.close_peek(cx);
                // «Desbloquear»: the password field takes the keyboard again.
                if let Some(l) = this.sec.lock.clone() {
                    l.update(cx, |l, cx| l.refocus(cx));
                }
                cx.notify();
            }
        }));
        self.sec.peek = Some(view);
        cx.notify();
    }

    fn drop_lock_view(&mut self, cx: &mut Context<Self>) {
        self.close_peek(cx);
        if let Some(l) = self.sec.lock.take() {
            l.update(cx, |l, cx| l.wipe(cx));
        }
        self.sec.lock_sub = None;
    }

    /// Show the unlock screen for `info` over the window.
    pub(crate) fn show_lock(&mut self, info: NotebookInfo, cx: &mut Context<Self>) {
        self.drop_lock_view(cx);
        let others: Vec<(String, String)> = self
            .data_dir_for_menu()
            .map(|d| notebooks::list(&d))
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.id != info.id)
            .map(|n| (n.id, n.name))
            .collect();
        let peek = self.sec.snapshot.as_ref().is_some_and(|s| s.notebook_id == info.id);
        let view = cx.new(|cx| {
            let mut v = LockView::new(&info, others, cx);
            v.set_peek(peek);
            v
        });
        self.sec.lock_sub = Some(cx.subscribe(&view, |this, _, ev: &LockEvent, cx| match ev {
            LockEvent::Unlocked => this.unlock_finished(cx),
            LockEvent::Typed(pw) => {
                if let Some(db) = this.sec.lock.as_ref().map(|l| l.read(cx).db().to_path_buf()) {
                    this.cloud.update(cx, |c, cx| c.password_typed(&db, pw.clone(), cx));
                }
            }
            LockEvent::SwitchNotebook(id) => {
                let id = id.clone();
                this.switch_notebook(&id, cx);
            }
            LockEvent::NewNotebook => this.show_onboarding(false, cx),
            LockEvent::PeekCalendar => this.open_peek(cx),
        }));
        self.sec.lock = Some(view);
        self.notebook_name = info.name.clone().into();
        self.sidebar_message = None;
        self.close_settings_and_dialogs(cx);
        cx.notify();
    }

    /// The key is registered: open the notebook for real (the unlock screen leaves when it is open).
    fn unlock_finished(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.sec.lock.as_ref().map(|l| l.read(cx).db().to_path_buf()) else { return };
        let Some(info) = self.info_for_db(&db) else { return };
        let startup = Startup { source: Source::Notebook(info.id), open_largest: false, data_dir: self.data_dir.clone() };
        self.start_notebook(startup, cx);
    }

    /// Lock now ("Bloquear ahora", Ctrl+L, auto-lock, minimise): write what is pending, close every
    /// connection, forget the key, empty the window, and ask for the password again.
    pub(crate) fn lock_now(&mut self, cx: &mut Context<Self>) {
        if self.is_locked() || self.sec.busy || !self.current_is_encrypted() {
            return;
        }
        let Some(db) = self.db.clone() else { return };
        let Some(info) = self.info_for_db(&db) else { return };
        crate::diag::info("unlock: locking notebook", &[("id", crate::diag::text(&info.id))]);
        self.sec.saved = Some(SavedSession::of(&self.tabs));
        // The open rows are already stored; nothing is written while locked.
        self.expanded_stored = None;
        // A disconnected account waiting for «Deshacer» is forgotten while the notebook is still open.
        self.integrations_leave(cx);
        // The key is copied for a backup that is due: it runs after the notebook is closed.
        let leaving = self.backup_target();
        // Pending edits are on disk before the connection closes.
        self.release_connections(cx);
        self.bk.prefs = None;
        self.close_settings_and_dialogs(cx);
        self.leave_screens(cx);
        self.trash_count = 0;
        self.rows.clear();
        self.expanded.clear();
        self.selected = None;
        self.tabs.clear();
        self.notebook_id = None;
        self.db = None;
        self.search = None;
        self.screens_reset(cx);
        self.meet_reset(cx);
        self.page.update(cx, |p, cx| {
            p.set_loading("".into(), None, None, cx);
            p.set_empty("", cx);
        });
        self.rows_changed();
        // The calendar's busy slots and reminder times, in memory only, while the key is still known.
        let clock = crate::clock::Clock::now();
        self.sec.snapshot = match crate::cal_snapshot::BusySnapshot::capture(&db, &info.id, clock.today(), clock.now_ms) {
            Ok(s) => Some(std::sync::Arc::new(s)),
            Err(e) => {
                crate::diag::warn("notebook: could not save the free/busy view on lock", &[("error", crate::diag::err(&e))]);
                None
            }
        };
        // What it still had to send, sealed («Sincronizar con la libreta bloqueada»).
        self.cloud.update(cx, |c, _| {
            c.forget_typed();
            c.box_up(&db)
        });
        keys::forget(&db);
        self.cloud.update(cx, |c, cx| c.deliver_now(cx));
        self.show_lock(info, cx);
        self.backup_on_leave(leaving, cx);
    }

    /// Write everything queued, then close the writer and the read connection (the key stays).
    pub(crate) fn release_connections(&mut self, cx: &mut Context<Self>) {
        self.cloud.update(cx, |c, _| c.release());
        if let Some(w) = self.writer_global.borrow_mut().take() {
            w.shutdown(Duration::from_secs(15));
        }
        self.history.update(cx, |h, cx| {
            h.set_context(None, None);
            h.show_page(None, cx);
        });
        // The Enlaces panel keeps a writer handle and builds its index in the background.
        self.links.update(cx, |l, cx| l.set_context(None, None, cx));
        self.writer = None;
        self.reader = None;
        self.load_task = None;
        self.op_task = None;
        self.page.update(cx, |p, _| p.set_writer(None));
    }

    /// After unlocking: bring the pages that were open back.
    fn restore_session(&mut self, cx: &mut Context<Self>) {
        let Some(mut saved) = self.sec.saved.take() else { return };
        let settings = saved.settings.take();
        self.restore_tabs(saved, cx);
        if let Some(place) = settings {
            self.open_settings(cx);
            if let Some(v) = self.sec.settings.clone() {
                v.update(cx, |v, cx| v.go_to(place, cx));
            }
        }
    }

    /// The notebook is about to be closed and opened again by something asked in the window: what is open now.
    pub(crate) fn remember_session(&mut self, cx: &mut Context<Self>) {
        let mut s = SavedSession::of(&self.tabs);
        if self.screens.main == MainView::Settings {
            s.settings = self.sec.settings.as_ref().map(|v| v.read(cx).place(cx));
        }
        self.sec.saved = Some(s);
    }

    fn restore_tabs(&mut self, saved: SavedSession, cx: &mut Context<Self>) {
        let ids: Vec<String> = saved.tabs.iter().filter(|id| self.rows.iter().any(|r| &r.id == *id)).cloned().collect();
        if ids.is_empty() {
            return;
        }
        let active_id = saved.active.and_then(|i| saved.tabs.get(i)).cloned();
        self.tabs.clear();
        for id in &ids {
            let title = self.rows.iter().find(|r| &r.id == id).map(|r| r.display_title()).unwrap_or_default();
            self.tabs.open_new(id, &title);
        }
        let ix = active_id.and_then(|a| ids.iter().position(|i| *i == a)).unwrap_or(0);
        self.tabs.activate(ix);
        self.show_active_tab(cx);
    }

    /// Re-read what the settings say about locking and put it to work.
    pub(crate) fn apply_lock_prefs(&mut self, _cx: &mut Context<Self>) {
        let timeout = timeout_from_minutes(self.settings.auto_lock_minutes);
        self.sec.idle.set_timeout(timeout);
        self.sec.touch();
    }

    /// Every 120 ms: lock when the idle time ran out.
    pub(crate) fn security_tick(&mut self, cx: &mut Context<Self>) {
        self.first_week_tick(cx);
        self.alarms_tick(cx);
        self.cal_meet_tick(cx);
        self.call_tick(cx);
        // A meeting being recorded or processed is stored in this notebook when it ends: locking under it would lose it.
        if self.current_is_encrypted() && !self.is_locked() && !self.meet.busy() && self.sec.idle.is_due(Instant::now()) {
            lock::trace_lock("idle");
            self.lock_now(cx);
        }
    }

    /// The window was minimised, hidden or moved off-screen.
    pub(crate) fn window_hidden(&mut self, cx: &mut Context<Self>) {
        // Hidden to the tray counts too (the window is hidden either way); not under a meeting (see above).
        if self.settings.lock_on_minimize && !self.meet.busy() {
            self.lock_now(cx);
        }
    }

    /// Register window-level hooks once (needs the window).
    pub(crate) fn register_window_hooks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sec.vis_registered {
            return;
        }
        self.sec.vis_registered = true;
        let me = cx.entity();
        window
            .observe_window_visibility(move |vis, _, cx| {
                if !vis.is_visible() {
                    me.update(cx, |this, cx| this.window_hidden(cx));
                }
            })
            .detach();
        // What had the keys left the screen (a menu, a dialog): without this no shortcut nor Escape arrives.
        cx.on_focus_lost(window, |this, window, cx| {
            let cal = this.screens.calendar.clone().filter(|_| this.screens.main == MainView::Calendar);
            match cal {
                Some(c) => c.update(cx, |c, cx| c.take_keys(window, cx)),
                None => window.focus(&this.keys_focus, cx),
            }
        })
        .detach();
    }

    // -- the other security screens ---------------------------------------------------------------

    fn close_settings_and_dialogs(&mut self, cx: &mut Context<Self>) {
        self.cloud_dialogs_leave(cx);
        self.screens.before_settings = MainView::Page;
        self.close_settings_tab(cx);
        self.sec.dialog = None;
        self.sec.dialog_sub = None;
    }

    /// What Ajustes shows about the open notebook.
    fn notebook_security(&self) -> NotebookSecurity {
        let db = self.db.clone();
        NotebookSecurity {
            encrypted: self.current_is_encrypted(),
            recovery_ms: db.as_deref().and_then(keys::recovery_created_ms),
            name: self.notebook_name.to_string(),
            has_notebook: db.is_some() && !self.in_memory,
            panel_open: self.panel.is_open(),
            quick: self.sec.quick.clone().filter(|(id, _)| self.notebook_id.as_ref() == Some(id)).map(|(_, q)| q),
        }
    }

    /// Read «Desbloqueo rápido» for the open notebook again (background: the keyring is over D-Bus), then
    /// show it in Ajustes.
    pub(crate) fn refresh_quick(&mut self, cx: &mut Context<Self>) {
        let (Some(db), Some(id)) = (self.db.clone(), self.notebook_id.clone()) else { return };
        if !self.current_is_encrypted() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let id2 = id.clone();
            let st = cx.background_spawn(async move { crate::quick_unlock::state(crate::quick_unlock::system(), &db, &id2) }).await;
            this.update(cx, |this, cx| {
                this.sec.quick = Some((id, st));
                this.refresh_settings_view(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The switch in Ajustes was turned off: remove the slot and the system's entry.
    fn quick_off(&mut self, cx: &mut Context<Self>) {
        let (Some(db), Some(id)) = (self.db.clone(), self.notebook_id.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::quick_unlock::disable(crate::quick_unlock::system(), &db, &id) }).await;
            this.update(cx, |this, cx| {
                if let Err(e) = res {
                    crate::diag::warn("unlock: could not disable quick unlock", &[("error", crate::diag::err(&e))]);
                    this.toast_error(folio_i18n::tr!("data-security-quick-disable-failed", error = format!("{e:#}").as_str()), cx);
                }
                this.refresh_quick(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn refresh_settings_view(&mut self, cx: &mut Context<Self>) {
        let nb = self.notebook_security();
        let integ = self.integrations(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| {
                v.set_notebook(nb, cx);
                v.set_integrations(integ, cx);
            });
        }
    }

    /// What «Integraciones» needs of the open notebook (`None`: none open, or one only in memory).
    pub(crate) fn integrations_ctx(&self) -> Option<crate::cal_account_dialog::AccountCtx> {
        if self.in_memory {
            return None;
        }
        let (db, writer) = (self.db.clone()?, self.writer.clone()?);
        let encrypted = self.current_is_encrypted();
        Some(crate::cal_account_dialog::AccountCtx { db, writer, encrypted, registry: std::sync::Arc::new(crate::cal_data::registry()) })
    }

    /// The «Integraciones» pane for the open notebook, made the first time it is needed.
    fn integrations(&mut self, cx: &mut Context<Self>) -> Option<Entity<crate::integrations_view::IntegrationsView>> {
        let ctx = self.integrations_ctx();
        match self.sec.integ.clone() {
            Some(i) => i.update(cx, |i, cx| i.set_ctx(ctx, cx)),
            None => {
                let ctx = ctx?;
                let view = cx.new(|cx| crate::integrations_view::IntegrationsView::new(Some(ctx), cx));
                self.sec.integ_sub = Some(cx.subscribe(&view, |this, _, ev: &crate::integrations_view::IntegrationsEvent, cx| match ev {
                    crate::integrations_view::IntegrationsEvent::Changed => {
                        if let Some(c) = this.screens.calendar.clone() {
                            c.update(cx, |c, cx| c.reload(cx));
                        }
                    }
                }));
                self.sec.integ = Some(view);
            }
        }
        self.sec.integ.clone().filter(|i| i.read(cx).db().is_some())
    }

    /// The notebook is closing: finish what «Integraciones» had pending and let it go.
    pub(crate) fn integrations_leave(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.sec.integ.clone() {
            i.update(cx, |i, cx| i.set_ctx(None, cx));
        }
    }

    /// The × of the tab of Ajustes, or its notebook closed: what was there before comes back.
    pub(crate) fn close_settings_tab(&mut self, cx: &mut Context<Self>) {
        if self.sec.settings.take().is_none() {
            return;
        }
        self.sec.settings_sub = None;
        if self.screens.main == MainView::Settings {
            let gone = match self.screens.before_settings {
                MainView::Notebooks => self.screens.notebooks.is_none(),
                MainView::Templates => self.screens.templates.is_none(),
                MainView::Music => self.screens.music.is_none(),
                _ => false,
            };
            self.show_main(if gone { MainView::Page } else { self.screens.before_settings }, cx);
        }
        cx.notify();
    }

    /// Open Ajustes (sidebar foot, Ctrl+,).
    pub(crate) fn open_integrations(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
        if let Some(s) = self.sec.settings.clone() {
            s.update(cx, |s, cx| s.show_integrations(cx));
        }
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.is_locked() || self.sec.onboarding.is_some() {
            return;
        }
        if folio_ui::tokens(cx).phone.is_some() {
            self.phone_put_away(cx);
        }
        // The registry is the truth for autostart (it may have been changed outside Folio).
        let autostart = crate::autostart::is_enabled(self.data_dir.as_deref());
        let integ = self.integrations(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| {
                v.set_autostart(autostart, cx);
                v.set_integrations(integ, cx);
                v.reopen(cx)
            });
            self.show_main(MainView::Settings, cx);
            return;
        }
        let (settings, nb) = (self.settings.clone(), self.notebook_security());
        let (app, cloud) = (cx.weak_entity(), self.cloud.clone());
        let cloud = cx.new(|cx| crate::cloud::settings_ui::CloudSettings::new(app, cloud, cx));
        let data = self.data_dir_for_menu();
        let view = cx.new(|cx| SettingsView::new(settings, nb, cx));
        view.update(cx, |v, cx| {
            v.set_autostart(autostart, cx);
            v.set_integrations(integ, cx);
            v.set_cloud(cloud, cx);
            if let Some(d) = data {
                v.set_pictures(crate::attach::remote_cache(&d), cx);
            }
        });
        self.sec.settings_sub = Some(cx.subscribe(&view, |this, view, ev: &SettingsEvent, cx| match ev {
            SettingsEvent::Changed(s, sys) => this.settings_changed(s.clone(), *sys, cx),
            SettingsEvent::Autostart(on) => {
                let now = crate::autostart::set_enabled(*on, this.data_dir.as_deref());
                view.update(cx, |v, cx| v.set_autostart(now, cx));
            }
            SettingsEvent::LockNow => this.lock_now(cx),
            SettingsEvent::QuickOff => this.quick_off(cx),
            SettingsEvent::Dialog(kind) => this.open_dialog(*kind, cx),
            SettingsEvent::PanelOpen(open) => this.set_panel(*open, cx),
            SettingsEvent::Backup(a) => this.backup_action(a.clone(), cx),
            SettingsEvent::Update(a) => this.update_action(a.clone(), cx),
            SettingsEvent::CustomiseHome => this.customise_home(cx),
            SettingsEvent::ReplayWelcome => {
                this.show_flow(Mode::Replay, true, cx);
            }
        }));
        self.sec.settings = Some(view);
        self.show_main(MainView::Settings, cx);
        self.refresh_quick(cx);
        self.push_backup_pane(cx);
        self.push_update_pane(cx);
        cx.notify();
    }

    fn settings_changed(&mut self, mut s: crate::prefs::Settings, system: folio_ui::Appearance, cx: &mut Context<Self>) {
        // Ajustes holds a copy from when it opened; the tray notice may have been shown since.
        s.tray_notice_shown |= self.settings.tray_notice_shown;
        // (and the head of Home is changed in Home)
        s.home = self.settings.home.clone();
        if s.cloud_copies && !self.settings.cloud_copies {
            self.backup_check_now();
        }
        self.apply_settings(s, system, cx);
        self.apply_lock_prefs(cx);
    }

    /// Open one of the password dialogs.
    pub(crate) fn open_dialog(&mut self, kind: DialogKind, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let name = self.notebook_name.to_string();
        let dir = self.info_for_db(&db).map(|i| i.dir);
        let view = cx.new(|cx| SecDialog::new(kind, db, name, dir, cx));
        if let Some(q) = self.notebook_security().quick {
            view.update(cx, |v, _| v.set_quick_method(q.availability.method()));
        }
        let synced = self.cloud.read(cx).syncs_open();
        view.update(cx, |v, _| v.set_synced(synced));
        self.sec.dialog_sub = Some(cx.subscribe(&view, |this, dlg, ev: &DialogEvent, cx| match ev {
            DialogEvent::ReleaseConnections => {
                this.sec.busy = true;
                this.release_connections(cx);
                dlg.update(cx, |d, cx| d.run_exclusive(cx));
            }
            DialogEvent::Reopen => {
                // The notebook changed on disk (encrypted or decrypted): open it again, same pages.
                this.remember_session(cx);
                this.sec.busy = false;
                this.reopen_converted(cx);
            }
            DialogEvent::PasswordSet(new) => {
                if let Some(db) = this.db.clone() {
                    this.cloud.update(cx, |c, cx| c.password_typed(&db, new.clone(), cx));
                }
            }
            DialogEvent::RecoveryKey(key) => {
                if let Some(db) = this.db.clone() {
                    this.cloud.update(cx, |c, cx| c.recovery_made(&db, key, cx));
                }
            }
            DialogEvent::Changed => {
                this.refresh_settings_view(cx);
                this.refresh_quick(cx);
            }
            DialogEvent::OpenDialog(k) => {
                let k = *k;
                this.sec.dialog = None;
                this.sec.dialog_sub = None;
                this.open_dialog(k, cx);
            }
            DialogEvent::Closed => {
                this.sec.busy = false;
                this.sec.dialog = None;
                this.sec.dialog_sub = None;
                this.refresh_settings_view(cx);
                cx.notify();
            }
        }));
        self.sec.dialog = Some(view);
        cx.notify();
    }

    /// Open the current notebook again from disk (after an in-place conversion).
    pub(crate) fn reopen_converted(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.notebook_id.clone() else { return };
        self.notebook_id = None;
        self.switch_notebook(&id, cx);
    }

    /// Show the create-notebook flow. `first_run`: nothing exists yet, so it cannot be cancelled.
    pub(crate) fn show_onboarding(&mut self, first_run: bool, cx: &mut Context<Self>) {
        self.show_flow(Mode::NewNotebook, !first_run, cx);
    }

    /// The first use of this installation, from the start or resumed from its mark.
    fn show_first_run(&mut self, mark: Option<FirstRunMark>, resume: Option<Resume>, cx: &mut Context<Self>) {
        self.show_flow(Mode::FirstRun, false, cx);
        if let (Some(v), Some(m)) = (self.sec.onboarding.clone(), mark) {
            v.update(cx, |v, cx| v.resume_from(&m, resume, cx));
        }
    }

    /// The first use while it is on screen (not while it leaves).
    fn first_run_view(&self, cx: &gpui::App) -> Option<Entity<Onboarding>> {
        self.sec.onboarding.clone().filter(|v| v.read(cx).mode() == Mode::FirstRun && v.read(cx).is_live())
    }

    fn save_settings_file(&self) {
        if let Some(dir) = &self.settings_dir
            && let Err(e) = self.settings.save(dir)
        {
            crate::diag::warn("settings: could not save settings", &[("error", crate::diag::err(&e))]);
        }
    }

    fn show_flow(&mut self, mode: Mode, can_cancel: bool, cx: &mut Context<Self>) {
        if self.sec.onboarding.is_some() {
            return;
        }
        let Some(data) = self.data_dir_for_menu() else { return };
        let autostart = crate::autostart::is_enabled(self.data_dir.as_deref());
        let settings = self.settings.clone();
        let (hub, cloud) = (self.quill.hub.clone(), self.cloud.clone());
        let view = cx.new(|cx| Onboarding::new(mode, can_cancel, data, settings, autostart, hub, cloud, cx));
        if mode == Mode::Replay {
            let info = self.db.clone().filter(|_| !self.in_memory).and_then(|db| self.info_for_db(&db));
            view.update(cx, |v, cx| v.for_notebook(info, cx));
        }
        self.sec.onboarding_sub = Some(cx.subscribe(&view, |this, view, ev: &OnboardingEvent, cx| match ev {
            OnboardingEvent::Closed => {
                this.sec.onboarding = None;
                this.sec.onboarding_sub = None;
                this.cloud_sync_wanted(cx);
                cx.notify();
            }
            OnboardingEvent::Account(flow) => this.open_cloud_account_in_flow(*flow, cx),
            OnboardingEvent::CloudNotebooks => this.open_cloud_notebooks(cx),
            OnboardingEvent::Sync(id) => this.cloud_ui.sync_when_open = id.clone().or_else(|| this.notebook_id.clone()),
            OnboardingEvent::Open(id) => {
                let id = id.clone();
                this.notebook_id = None;
                this.drop_lock_view(cx);
                this.switch_notebook(&id, cx);
            }
            OnboardingEvent::Enter(id) => {
                // The hand-off: the flow fades out over Folio, which opens this notebook (unlocked
                // already when it was made here; a restored encrypted one asks for its password).
                let id = id.clone();
                this.drop_lock_view(cx);
                this.switch_notebook(&id, cx);
            }
            OnboardingEvent::RestoreBackup => this.pick_backup_file(cx),
            OnboardingEvent::NotebookTrash => this.open_notebook_trash(cx),
            OnboardingEvent::Import => this.open_import_new(cx),
            OnboardingEvent::ImportOld { dirs, select } => this.open_import_old(dirs.clone(), select.clone(), cx),
            OnboardingEvent::Settings(s) => {
                let system = view.read(cx).system;
                // («Hazlo tuyo» chooses the head of Home too)
                this.settings.home = s.home.clone();
                this.settings_changed(s.clone(), system, cx);
            }
            OnboardingEvent::Autostart(on) => {
                let now = crate::autostart::set_enabled(*on, this.data_dir.as_deref());
                view.update(cx, |v, cx| v.set_autostart(now, cx));
            }
            OnboardingEvent::BackupChanged => {
                if this.bk.prefs.is_some() {
                    this.backup_notebook_opened(cx);
                }
            }
        }));
        self.sec.onboarding = Some(view);
        cx.notify();
    }

    /// Close the create-notebook flow (a restored or recovered notebook opens instead). The first
    /// use stays: the notebook that opens is handed to it and it goes on to its settings screens.
    pub(crate) fn leave_create_flow(&mut self, cx: &mut Context<Self>) {
        if self.first_run_view(cx).is_some() {
            return;
        }
        self.sec.onboarding = None;
        self.sec.onboarding_sub = None;
        cx.notify();
    }

    /// The security overlays, bottom to top (each draws itself over the whole window). The backup and
    /// notebook-trash dialogs sit above Ajustes and the create flow, but under the unlock screen.
    pub(crate) fn security_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        if let Some(v) = &self.sec.dialog {
            out.push(v.clone().into_any_element());
        }
        let handing = self.sec.onboarding.as_ref().is_some_and(|v| v.read(cx).is_handing_over());
        if let Some(v) = self.sec.onboarding.as_ref().filter(|_| !handing) {
            out.push(v.clone().into_any_element());
        }
        // (over the first use, which opens them too)
        out.extend(self.cloud_overlays(cx));
        out.extend(self.backup_overlays(cx));
        out.extend(self.impex_overlay());
        out.extend(self.tpl_overlay(cx));
        out.extend(self.link_panel.as_ref().map(|(p, _)| p.clone().into_any_element()));
        out.extend(self.desktop_only_overlay());
        if let Some(v) = &self.sec.lock {
            out.push(v.clone().into_any_element());
        }
        // A new computer asking for its code: over the lock too.
        out.extend(self.render_sticky_toasts(cx));
        out.extend(self.cloud_help_overlay());
        // The end of the first use leaves over what it opened.
        if let Some(v) = self.sec.onboarding.as_ref().filter(|_| handing) {
            out.push(v.clone().into_any_element());
        }
        if let Some(v) = &self.sec.peek {
            out.push(v.clone().into_any_element());
        }
        // The screens of a move (macOS, Linux) come before everything else at startup and cover the window.
        if let Some(v) = &self.sec.relocate {
            out.push(v.clone().into_any_element());
        }
        // Over everything: it says nothing about the notebook, so it may show over the lock screen.
        if let Some((v, _)) = &self.crash {
            out.push(v.clone().into_any_element());
        }
        out
    }

    pub(crate) fn lock_action(&mut self, _: &LockNow, cx: &mut Context<Self>) {
        self.lock_now(cx);
    }

    pub(crate) fn settings_action(&mut self, _: &OpenSettings, cx: &mut Context<Self>) {
        self.open_settings(cx);
    }
}
