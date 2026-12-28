//! Glue between the app and the two screens built on top of the notebook:
//! which one the main area shows, loading their data on the background
//! executor (debounced, dropped when stale), and carrying out the writes they
//! ask for (toggle a task, quick-capture a task) through the normal writer path.

use web_time::Duration;

use folio_core::Block;
use folio_store::{BlockPatch, TaskItem, TaskKind};
use folio_ui::motion::{Edge, slide_in};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Subscription, Task, div};
use serde_json::Value;

use crate::app::{Dest, FolioApp};
use crate::clock::Clock;
use crate::edit::BlockOp;
use crate::graph_view::{GraphEvent, GraphScreen};
use crate::calendar_view::{CalEvent, CalUndo, CalendarScreen};
use crate::home::{HomeEvent, HomeView};
use crate::opener::open_reader;
use crate::overview::{self, Overview, Request};
use crate::tasks::{TasksEvent, TasksView};

/// Title of the page that collects tasks captured from Home.
pub fn inbox_title() -> String {
    folio_i18n::tr!("shell-misc-inbox-title")
}

/// The title the inbox page has in each language Folio ships: a page made in Spanish is still the inbox
/// when the interface is English.
pub(crate) fn inbox_titles() -> Vec<String> {
    let mut v = vec![inbox_title()];
    for lang in folio_i18n::Lang::ALL {
        let t = folio_i18n::tr_in(lang, "shell-misc-inbox-title", None);
        if !v.contains(&t) {
            v.push(t);
        }
    }
    v
}

/// What the main area shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainView {
    /// The page editor with the tab strip's pages.
    Page,
    Home,
    Tasks,
    /// The trash screen (`side_screens.rs`).
    Trash,
    /// The notebook graph (`graph_view.rs`).
    Graph,
    /// The calendar (`calendar_view.rs`).
    Calendar,
    /// Read-only preview of a page version, with the page's tab and the right panel kept.
    Preview,
    /// The meetings hub (`meetings_hub.rs`).
    Meetings,
    /// A meeting's own page (`meeting_page.rs`), with the page's tab kept.
    Meeting,
    /// Quill full screen (`quill/screen.rs`).
    Quill,
    /// «Libretas» (`cloud/notebooks_page.rs`): a tab until it is closed.
    Notebooks,
    /// The templates (`templates/`), the same.
    Templates,
    /// Music (`music/`), the same.
    Music,
    /// Ajustes (`settings_view.rs`), the same. Its view is `sec.settings`.
    Settings,
}

pub struct Screens {
    pub main: MainView,
    /// Screen to show once the notebook has opened (test hook, see `FOLIO_START_VIEW`).
    start: Option<MainView>,
    pub home: Entity<HomeView>,
    pub tasks: Entity<TasksView>,
    /// The notebook graph, alive only while it is shown.
    pub graph: Option<Entity<GraphScreen>>,
    graph_sub: Option<Subscription>,
    /// «Libretas», while its tab is open.
    pub notebooks: Option<Entity<crate::cloud::notebooks_page::NotebooksPage>>,
    /// The templates, while their tab is open.
    pub templates: Option<Entity<crate::templates::TemplatesPage>>,
    pub music: Option<Entity<crate::music::MusicPage>>,
    /// The calendar, alive only while it is shown.
    pub calendar: Option<Entity<CalendarScreen>>,
    calendar_sub: Option<Subscription>,
    /// Keeps the calendars of accounts and subscriptions up to date while a notebook is open.
    pub cal_sync: Entity<crate::cal_sync::CalSync>,
    /// The "Grafo" tab of the right panel.
    /// Open tasks for the sidebar counter (None until first loaded).
    pub open_tasks: Option<i64>,
    refresh: Option<Task<()>>,
    /// Bumped by local writes: a load that started before one is stale.
    local_gen: u64,
    /// Bumped on every screen change (restarts the entrance animation).
    epoch: usize,
    /// What was shown before Quill took the whole area: leaving full size goes back there.
    pub before_quill: MainView,
    /// The same for Ajustes, when its tab is closed.
    pub before_settings: MainView,
    /// Tabs just closed, while they shrink in the strip.
    pub closing: Vec<ClosingTab>,
    _subs: Vec<Subscription>,
}

/// A closed tab on its way out of the strip.
pub struct ClosingTab {
    pub at: usize,
    pub uid: u64,
    pub title: String,
    pub emoji: Option<gpui::SharedString>,
}

impl Screens {
    /// Another number each time another screen is shown.
    pub(crate) fn epoch(&self) -> usize {
        self.epoch
    }

    pub fn new(cx: &mut Context<FolioApp>, week_start: u32) -> Self {
        let home = cx.new(HomeView::new);
        home.update(cx, |h, _| h.start_week_on(week_start));
        let tasks = cx.new(TasksView::new);
        let cal_sync = cx.new(crate::cal_sync::CalSync::new);
        // `FOLIO_START_VIEW=home|tasks` opens that screen first (handy for tests).
        let start = match std::env::var("FOLIO_START_VIEW").as_deref() {
            Ok("home") => Some(MainView::Home),
            Ok("tasks") => Some(MainView::Tasks),
            Ok("graph") => Some(MainView::Graph),
            Ok("meetings") => Some(MainView::Meetings),
            Ok("calendar") => Some(MainView::Calendar),
            Ok("quill") => Some(MainView::Quill),
            _ => None,
        };
        let subs = vec![
            cx.subscribe(&home, |this, _, ev: &HomeEvent, cx| this.on_home_event(ev, cx)),
            cx.subscribe(&tasks, |this, _, ev: &TasksEvent, cx| this.on_tasks_event(ev, cx)),
            cx.subscribe(&cal_sync, |this, _, ev: &crate::cal_sync::CalSyncEvent, cx| match ev {
                crate::cal_sync::CalSyncEvent::Report { ok: true, message } => this.toast_info(message.clone(), cx),
                crate::cal_sync::CalSyncEvent::Report { ok: false, message } => this.toast_error(message.clone(), cx),
                crate::cal_sync::CalSyncEvent::Changed => {
                    // New or changed events of an account or a subscription: Home's agenda follows.
                    if this.screens.main == MainView::Home {
                        this.refresh_screens(Duration::ZERO, cx);
                    }
                }
            }),
        ];
        Self { main: MainView::Page, start, home, tasks, graph: None, graph_sub: None, notebooks: None, templates: None, music: None, calendar: None, calendar_sub: None, cal_sync, open_tasks: None, refresh: None, local_gen: 0, epoch: 0, before_quill: MainView::Home, before_settings: MainView::Home, closing: Vec::new(), _subs: subs }
    }
}

/// New status text of a `task` block's JSON, keeping every other field.
pub fn task_json_with_status(raw: &str, done: bool) -> Option<String> {
    let mut v: Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object_mut()?;
    obj.insert("status".into(), Value::String(if done { "done" } else { "todo" }.into()));
    // Kanban columns follow the status when they are the default ones.
    if let Some(Value::String(col)) = obj.get("columnId")
        && matches!(col.as_str(), "col_todo" | "col_doing" | "col_done")
    {
        obj.insert("columnId".into(), Value::String(if done { "col_done" } else { "col_todo" }.into()));
    }
    serde_json::to_string(&v).ok()
}

impl FolioApp {
    /// «La semana empieza en» changed: Home's minicalendar and the open calendar follow.
    pub(crate) fn push_week_start(&mut self, first: u32, cx: &mut Context<Self>) {
        self.screens.home.update(cx, |h, cx| h.set_week_start(first, cx));
        if let Some(c) = &self.screens.calendar {
            c.update(cx, |c, cx| c.set_week_start(first, cx));
        }
    }

    // -- which screen ----------------------------------------------------------------------

    pub(crate) fn show_main(&mut self, view: MainView, cx: &mut Context<Self>) {
        // There is no page to go back to: Home, never an empty page.
        let view = if view == MainView::Page && self.db.is_some() && self.tabs.active().is_none() { MainView::Home } else { view };
        if self.screens.main == view {
            return;
        }
        if view == MainView::Settings {
            if self.sec.settings.is_none() {
                self.open_settings(cx); // (back to it once its tab was closed: made again, and here)
                return;
            }
            self.screens.before_settings = match self.screens.main {
                MainView::Preview | MainView::Graph | MainView::Trash => MainView::Page,
                m => m,
            };
        }
        if view == MainView::Quill {
            // (a preview or the graph are rebuilt when shown: the page is where they came from)
            self.screens.before_quill = match self.screens.main {
                MainView::Preview | MainView::Graph | MainView::Trash => MainView::Page,
                m => m,
            };
        }
        self.screens.main = view;
        self.screens.epoch += 1;
        // The page goes out of sight (or comes back): an edit left open keeps a text editor that never
        // gets the focus again, and clicks on that block's text are then ignored.
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        // One switch for the whole content area: leaving Trash or Preview drops their views.
        if view != MainView::Trash {
            self.trash_view = None;
            self.trash_sub = None;
        }
        if view != MainView::Graph {
            self.screens.graph = None;
            self.screens.graph_sub = None;
        }
        if view != MainView::Calendar {
            self.screens.calendar = None;
            self.screens.calendar_sub = None;
        }
        if view != MainView::Preview && self.preview.take().is_some() {
            self.preview_sub = None;
            self.history.update(cx, |h, cx| h.set_selected(None, cx));
        }
        match view {
            MainView::Home => self.screens.home.update(cx, |h, cx| h.show_again(cx)),
            _ => {}
        }
        if view == MainView::Graph {
            self.open_graph_view(cx);
        }
        if view == MainView::Notebooks {
            self.open_notebooks_view(cx);
        }
        if view == MainView::Templates {
            self.open_templates_view(cx);
        }
        self.music_seen(view == MainView::Music, cx);
        if view == MainView::Music {
            self.open_music_view(cx);
        }
        if view == MainView::Meetings {
            self.meet_load(cx);
        }
        if view == MainView::Calendar {
            self.open_calendar_view(cx);
        }
        if view == MainView::Quill {
            self.quill.hub.update(cx, |h, cx| {
                h.set_full(true, cx);
                h.opened_from_menu(cx);
            });
        }
        if matches!(view, MainView::Home | MainView::Tasks) {
            self.refresh_screens(Duration::ZERO, cx);
        }
        // Quill's button follows at once (the tick would move it a moment later).
        self.quill_tick(cx);
        self.nav_note(cx);
        cx.notify();
    }

    /// Called once the notebook is open: show the screen asked for by `FOLIO_START_VIEW`.
    pub(crate) fn apply_start_view(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.screens.start.take() {
            self.show_main(v, cx);
        }
    }

    /// A page was opened (or a tab picked): the editor takes the main area back.
    pub(crate) fn show_page_view(&mut self, cx: &mut Context<Self>) {
        self.show_main(MainView::Page, cx);
    }

    /// The Home or Tasks element for the main area (None while pages are shown).
    pub(crate) fn render_screen(&self, area: gpui::Size<gpui::Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx).clone();
        let (child, name): (AnyElement, &str) = match self.screens.main {
            MainView::Page => return None,
            MainView::Home => (self.screens.home.clone().into_any_element(), "home"),
            MainView::Tasks => (self.screens.tasks.clone().into_any_element(), "tasks"),
            MainView::Trash => (self.trash_view.clone()?.into_any_element(), "trash"),
            MainView::Graph => (self.screens.graph.clone()?.into_any_element(), "graph"),
            MainView::Calendar => (self.screens.calendar.clone()?.into_any_element(), "calendar"),
            MainView::Preview => (self.preview.clone()?.into_any_element(), "preview"),
            MainView::Meetings => (
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .children(self.meet_notices(cx).into_iter().map(|n| div().w_full().px(t.space_6).pt(t.space_3).child(n)))
                    .child(div().flex_1().min_h_0().child(self.meet.hub.clone()))
                    .into_any_element(),
                "meetings",
            ),
            MainView::Meeting => (self.meet.page.clone().into_any_element(), "meeting"),
            MainView::Quill => (self.quill.full.clone().into_any_element(), "quill"),
            MainView::Notebooks => (self.screens.notebooks.clone()?.into_any_element(), "notebooks"),
            MainView::Templates => (self.screens.templates.clone()?.into_any_element(), "templates"),
            MainView::Music => (self.screens.music.clone()?.into_any_element(), "music"),
            MainView::Settings => {
                let v = self.sec.settings.clone()?;
                let beside = if self.panel.is_open() && self.side_panel_shown() { t.side_panel } else { gpui::px(0.) };
                v.update(cx, |v, _| v.follow(&self.settings, self.panel.is_open(), area.width - beside));
                (v.into_any_element(), "settings")
            }
        };
        // (on a phone it has no corner to grow from)
        if self.screens.main == MainView::Quill && t.phone.is_none() {
            // The same conversation growing from its corner until it fills the area (laid out at its final
            // size from the start: only the frame around it grows).
            let (w, h) = (area.width, area.height);
            let (w0, h0) = (gpui::px(crate::quill::corner::CHAT_W), gpui::px(crate::quill::corner::CHAT_H));
            let inner = div().absolute().right_0().bottom_0().w(w).h(h).child(child);
            let still = t.reduce_motion;
            let frame = div().absolute().right_0().bottom_0().overflow_hidden().bg(t.bg_content).child(inner);
            let frame = gpui::AnimationExt::with_animation(
                frame,
                SharedString::from(format!("screen-quill-{}", self.screens.epoch)),
                folio_ui::motion::anim(&t, t.motion_slower, t.ease_out),
                move |e, v| {
                    let k = if still { 1. } else { v };
                    e.w(w0 + (w - w0) * k).h(h0 + (h - h0) * k).rounded(gpui::px(16. * (1. - k))).opacity((v * 2.5).clamp(0., 1.))
                },
            );
            return Some(div().relative().flex_1().min_h_0().w_full().overflow_hidden().child(frame).into_any_element());
        }
        // Screen switch: a short fade and rise; it replays on every change of screen.
        Some(
            slide_in(
                div().flex_1().min_h_0().w_full().child(child),
                SharedString::from(format!("screen-{name}-{}", self.screens.epoch)),
                &t,
                Edge::Bottom,
                t.space_2,
                t.motion_slow,
            )
            .into_any_element(),
        )
    }

    // -- loading ---------------------------------------------------------------------------

    /// Something may have changed in the notebook: reload soon (debounced).
    pub(crate) fn screens_dirty(&mut self, cx: &mut Context<Self>) {
        self.refresh_screens(Duration::from_millis(350), cx);
        self.connect.update(cx, |l, cx| l.changed(cx));
    }

    /// Forget everything (another notebook is opening).
    pub(crate) fn screens_reset(&mut self, cx: &mut Context<Self>) {
        self.screens.refresh = None;
        self.screens.open_tasks = None;
        self.screens.home.update(cx, |h, cx| h.reset(cx));
        self.screens.tasks.update(cx, |t, cx| t.reset(cx));
        self.screens.calendar = None;
        self.screens.calendar_sub = None;
        self.close_notebooks_tab(cx);
        self.close_templates_tab(cx);
        self.cloud_share_close(cx);
        self.screens.cal_sync.update(cx, |s, cx| s.stop(cx));
        self.connect.update(cx, |l, cx| l.stop(cx));
        self.link_panel = None;
        // Back and forward start again with the next notebook (or after unlocking).
        self.nav.clear();
    }

    /// The notebook is open: its calendars of accounts and subscriptions sync from now on.
    pub(crate) fn start_cal_sync(&mut self, cx: &mut Context<Self>) {
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else { return };
        self.screens.cal_sync.update(cx, |s, cx| s.start(db, writer, cx));
        if let Some(ctx) = self.links_ctx() {
            self.connect.update(cx, |l, cx| l.start(ctx, cx));
        }
    }

    /// Load what is on screen (always the counter) after `delay`. A newer request
    /// replaces a pending one; results for another notebook or older than a local
    /// write are dropped.
    pub(crate) fn refresh_screens(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let main = self.screens.main;
        let req = Request {
            clock: Clock::now(),
            home: (main == MainView::Home).then(|| self.screens.home.read(cx).request(cx)),
            tasks: main == MainView::Tasks,
        };
        let gen_at_start = self.screens.local_gen;
        let clock = req.clock;
        self.screens.refresh = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let db_bg = db.clone();
            let result: Result<Overview, String> = cx
                .background_spawn(async move { overview::load(&db_bg, &req).map_err(|e| format!("{e:#}")) })
                .await;
            this.update(cx, |this, cx| {
                // The calendar reads tasks too: whatever made the other screens reload (a task written
                // and flushed, an edit elsewhere) is new for it as well.
                if this.db.as_ref() == Some(&db)
                    && let Some(c) = this.screens.calendar.clone()
                {
                    c.update(cx, |c, cx| c.reload(cx));
                }
                if this.db.as_ref() != Some(&db) || this.screens.local_gen != gen_at_start {
                    return;
                }
                match result {
                    Ok(o) => this.apply_overview(o, clock, cx),
                    Err(e) => crate::diag::warn("notebook: could not load the Home and Tasks data", &[("error", crate::diag::err(&e))]),
                }
            })
            .ok();
        }));
    }

    fn apply_overview(&mut self, o: Overview, clock: Clock, cx: &mut Context<Self>) {
        let changed = self.screens.open_tasks != Some(o.open_tasks);
        self.screens.open_tasks = Some(o.open_tasks);
        if let Some(h) = o.home {
            let shelf = self.home_shelf(cx);
            self.screens.home.update(cx, |v, cx| {
                v.set_shelf(shelf, cx);
                v.set_data(h, o.open_tasks, clock, cx)
            });
        }
        if let Some(t) = o.tasks {
            self.screens.tasks.update(cx, |v, cx| {
                v.set_board_config(o.tasks_board, cx);
                v.set_items(t, clock, cx)
            });
        }
        if changed {
            cx.notify();
        }
    }

    // -- the graph ---------------------------------------------------------------------------

    /// Show the notebook graph (from the toolbar, the command palette or `FOLIO_START_VIEW=graph`).
    pub(crate) fn open_graph(&mut self, cx: &mut Context<Self>) {
        if self.db.is_none() {
            return;
        }
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        if self.screens.main == MainView::Graph {
            return;
        }
        self.show_main(MainView::Graph, cx);
    }

    /// Build the graph screen (called by `show_main`; it reads and lays out the graph in the background).
    fn open_graph_view(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else {
            self.screens.main = MainView::Page;
            return;
        };
        let view = cx.new(|cx| GraphScreen::new(db, cx));
        self.screens.graph_sub = Some(cx.subscribe(&view, |this, _, ev: &GraphEvent, cx| match ev {
            GraphEvent::Open { page_id } => this.go_to(page_id, Dest::Current, None, false, cx),
            GraphEvent::Close => this.show_main(MainView::Page, cx),
        }));
        self.screens.graph = Some(view);
    }

    // -- the calendar ------------------------------------------------------------------------

    /// Build the calendar screen (called by `show_main`; it loads in the background).
    fn open_calendar_view(&mut self, cx: &mut Context<Self>) {
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else {
            self.screens.main = MainView::Page;
            return;
        };
        let week_start = self.settings.week_start;
        let sync = self.screens.cal_sync.clone();
        let view = cx.new(|cx| CalendarScreen::new(db, writer, sync, cx));
        view.update(cx, |c, cx| c.set_week_start(week_start, cx));
        if let Ok(v) = std::env::var("FOLIO_CAL_VIEW") {
            let v = match v.as_str() {
                "week" => Some(crate::cal_model::View::Week),
                "day" => Some(crate::cal_model::View::Day),
                "agenda" => Some(crate::cal_model::View::Agenda),
                _ => None,
            };
            if let Some(v) = v {
                view.update(cx, |c, cx| c.set_view(v, cx));
            }
        }
        let people = self.cloud_people_names();
        view.update(cx, |c, cx| c.set_people(people, cx));
        self.screens.calendar_sub = Some(cx.subscribe(&view, |this, _, ev: &CalEvent, cx| this.on_calendar_event(ev, cx)));
        self.screens.calendar = Some(view);
    }

    /// Show the calendar on `day` with the detail card of the item `key` open (from Home and the search).
    pub(crate) fn open_calendar_at(&mut self, day: i64, key: String, cx: &mut Context<Self>) {
        self.show_main(MainView::Calendar, cx);
        if let Some(c) = self.screens.calendar.clone() {
            c.update(cx, |c, cx| c.show_item(day, key, cx));
        }
    }

    /// The quick-capture «Evento» of Home: put it on the first visible own calendar (made on first use),
    /// say so with «Deshacer», and refresh what is on screen.
    fn quick_add_event(&mut self, mut draft: crate::cal_composer::EventDraft, cx: &mut Context<Self>) {
        let (Some(writer), Some(db)) = (self.writer.clone(), self.db.clone()) else { return };
        let title = draft.title.clone();
        let task = cx.background_spawn(async move {
            crate::cal_data::ensure_defaults(&writer)?;
            let cals = open_reader(&db)?.cal_calendars()?;
            let cal = cals.iter().find(|c| c.visible).or(cals.first()).ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("shell-misc-no-calendar")))?;
            draft.calendar_id = cal.id.clone();
            let ev = folio_core::calendar::OwnEvent {
                id: format!("ev_{}", crate::ids::uuid_v4()),
                calendar_id: draft.calendar_id,
                data: folio_core::calendar::ItemData::new(draft.title, draft.start, draft.end),
            };
            let id = ev.id.clone();
            crate::cal_data::put_event(&writer, ev)?;
            Ok::<_, anyhow::Error>((id, cal.name.clone()))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok((id, cal)) => {
                    let undo = CalUndo::Events { put: vec![], remove: vec![id] };
                    this.toast(
                        folio_i18n::tr!("shell-misc-event-created", title = title.as_str(), calendar = cal.as_str()),
                        folio_ui::overlays::ToastTone::Neutral,
                        Some((folio_i18n::tr_static!("common-undo"), std::rc::Rc::new(move |app: &mut FolioApp, cx: &mut Context<FolioApp>| app.undo_calendar(undo.clone(), cx)))),
                        cx,
                    );
                    this.refresh_screens(Duration::ZERO, cx);
                }
                Err(e) => this.toast_error(folio_i18n::tr!("shell-misc-event-create-failed", error = format!("{e:#}")), cx),
            })
            .ok();
        })
        .detach();
    }

    fn on_calendar_event(&mut self, ev: &CalEvent, cx: &mut Context<Self>) {
        match ev {
            CalEvent::OpenPage { page_id, block_id } => self.go_to(page_id, Dest::Current, Some(block_id.clone()), false, cx),
            // The calendar says so itself, with its «Deshacer».
            CalEvent::ToggleTask(item) => _ = self.toggle_task(item, cx),
            CalEvent::TaskTexts(list) => self.write_task_texts(list.clone(), cx),
            CalEvent::CreateTask(t) => self.quick_add_task(t.clone(), cx),
            CalEvent::DesktopOnly => self.desktop_only(crate::desktop_only::DesktopOnly::Calendars, cx),
            CalEvent::Info(m) => self.toast_info(m.clone(), cx),
            CalEvent::Error(m) => self.toast_error(m.clone(), cx),
            CalEvent::PrepareMeeting { event } => self.cal_meet_prepare(event, cx),
            CalEvent::RecordMeeting { event, join } => self.cal_meet_record(event.clone(), *join, cx),
            CalEvent::MeetingNotes(ev) => self.cal_meet_make_note(ev.clone(), true, cx),
            CalEvent::OpenMeetingNotes { page_id } => self.cal_meet_open_note(&page_id.clone(), cx),
            CalEvent::Undoable { message, undo } => {
                // an event changed: the meetings from the calendar look at it again soon
                self.cal_meet_refresh();
                let undo = undo.clone();
                self.toast(
                    message.clone(),
                    folio_ui::overlays::ToastTone::Neutral,
                    Some((folio_i18n::tr_static!("common-undo"), std::rc::Rc::new(move |app: &mut FolioApp, cx: &mut Context<FolioApp>| app.undo_calendar(undo.clone(), cx)))),
                    cx,
                );
            }
        }
    }

    /// New texts for task blocks (page, block, text), written and flushed; the screens reload after.
    fn write_task_texts(&mut self, list: Vec<(String, String, String)>, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        if list.is_empty() {
            return;
        }
        for (page, block, text) in list {
            writer.send_ops(&page, vec![BlockOp::Text { id: block, text, base: None }]);
        }
        self.screens.local_gen += 1;
        let rx = writer.flush_async();
        self.screens.refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(10)).ok() }).await;
            this.update(cx, |this, cx| this.refresh_screens(Duration::from_millis(60), cx)).ok();
        }));
    }

    /// Undo a change made on the calendar (the toast's «Deshacer»). Works whether or not the calendar is
    /// still open.
    pub(crate) fn undo_calendar(&mut self, undo: CalUndo, cx: &mut Context<Self>) {
        match undo.clone() {
            CalUndo::Tasks(list) => self.write_task_texts(list, cx),
            // As it was, with its date: completing a repeating task moved it on.
            CalUndo::Toggle(TaskItem { kind: TaskKind::Task, raw: Some(raw), page_id, block_id, .. }) => self.write_task_texts(vec![(page_id, block_id, raw)], cx),
            CalUndo::Toggle(item) => _ = self.toggle_task(&item, cx),
            CalUndo::Account { source, ops } => {
                let Some(writer) = self.writer.clone() else { return };
                let src = source.clone();
                let task = cx.background_spawn(async move { crate::cal_accounts::undo_changes(&writer, &src, ops) });
                cx.spawn(async move |this, cx| {
                    let res = task.await;
                    this.update(cx, |this, cx| {
                        if let Err(e) = res {
                            this.toast_error(folio_i18n::tr!("shell-misc-undo-failed", error = format!("{e:#}")), cx);
                        }
                        if let Some(c) = this.screens.calendar.clone() {
                            c.update(cx, |c, cx| c.reload(cx));
                        }
                        // Sent now, with the calendar open or not.
                        this.screens.cal_sync.update(cx, |s, cx| s.send_now(source, cx));
                    })
                    .ok();
                })
                .detach();
            }
            CalUndo::Events { .. } | CalUndo::Calendars { .. } => {
                let Some(writer) = self.writer.clone() else { return };
                let task = cx.background_spawn(async move {
                    match undo {
                        CalUndo::Events { put, remove } => crate::cal_data::restore_events(&writer, put, remove),
                        CalUndo::Calendars { put, events, remove } => crate::cal_data::restore_calendars(&writer, put, events, remove),
                        _ => Ok(()),
                    }
                });
                cx.spawn(async move |this, cx| {
                    let res = task.await;
                    this.update(cx, |this, cx| {
                        if let Err(e) = res {
                            this.toast_error(folio_i18n::tr!("shell-misc-undo-failed", error = format!("{e:#}")), cx);
                        }
                        if let Some(c) = this.screens.calendar.clone() {
                            c.update(cx, |c, cx| c.reload(cx));
                        }
                        // Home's agenda and the dots of its minicalendar follow.
                        this.refresh_screens(Duration::ZERO, cx);
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    // -- what the screens ask for ----------------------------------------------------------

    fn on_home_event(&mut self, ev: &HomeEvent, cx: &mut Context<Self>) {
        match ev {
            HomeEvent::OpenPage { page_id, new_tab, block } => {
                self.go_to(page_id, if *new_tab { Dest::NewTab } else { Dest::Current }, block.clone(), false, cx)
            }
            HomeEvent::NewNote => self.new_page(None, Dest::NewTab, cx),
            HomeEvent::ToggleTask(item) => {
                let moved = self.toggle_task(item, cx);
                self.say_next_date(item, moved, cx);
            }
            HomeEvent::AddTask(task) => self.quick_add_task(task.clone(), cx),
            HomeEvent::Refresh => self.refresh_screens(Duration::ZERO, cx),
            HomeEvent::Header(h) => self.save_home_header(h.clone(), cx),
            HomeEvent::Parts(p) => {
                self.save_home_parts(p.clone(), cx);
                self.refresh_screens(Duration::ZERO, cx);
            }
            HomeEvent::Weather(w) => {
                self.settings.home_weather = w.clone();
                self.save_home_prefs(cx);
                self.screens.home.update(cx, |_, cx| cx.notify());
            }
            HomeEvent::Look(l) => self.save_home_look(*l, cx),
            HomeEvent::Go(what) => self.home_go(what.clone(), cx),
            HomeEvent::HeaderFailed(message) => self.toast_error(*message, cx),
            HomeEvent::ShowTasks => self.show_main(MainView::Tasks, cx),
            HomeEvent::ShowMeetings => self.show_meetings(cx),
            HomeEvent::ShowCalendar => self.show_main(MainView::Calendar, cx),
            HomeEvent::OpenEvent { day, key } => self.open_calendar_at(*day, key.clone(), cx),
            HomeEvent::AddEvent(draft) => self.quick_add_event(draft.clone(), cx),
        }
    }

    fn on_tasks_event(&mut self, ev: &TasksEvent, cx: &mut Context<Self>) {
        match ev {
            TasksEvent::Toggle(item) => {
                let moved = self.toggle_task(item, cx);
                self.say_next_date(item, moved, cx);
            }
            TasksEvent::Move(item) => self.open_move_task(item.page_id.clone(), item.block_id.clone(), item.text.clone(), cx),
            TasksEvent::Edit { item, edits } => self.edit_task_item(item, edits, cx),
            TasksEvent::BoardConfig(raw) => self.save_tasks_board(raw.clone(), cx),
            TasksEvent::Open { page_id, block_id } => self.go_to(page_id, Dest::Current, Some(block_id.clone()), false, cx),
            TasksEvent::AddTask(task) => self.quick_add_task(task.clone(), cx),
        }
    }

    /// Write the new state of a task (`item.done` is the state to store) through the
    /// writer, then reload once it is durable. The new day, when it was a repeating task that moved on.
    fn toggle_task(&mut self, item: &TaskItem, cx: &mut Context<Self>) -> Option<i64> {
        let writer = self.writer.clone()?;
        let mut moved = None;
        let op = match item.kind {
            TaskKind::Todo => {
                BlockOp::Fields { id: item.block_id.clone(), patch: BlockPatch { checked: Some(Some(item.done)), ..Default::default() }, base: None }
            }
            TaskKind::Task => {
                let raw = item.raw.as_deref()?;
                let mut text = task_json_with_status(raw, item.done)?;
                if let Some(next) = crate::task_block::rolled(raw, &text, Clock::now().today()) {
                    moved = Some(next.day);
                    text = next.text;
                }
                BlockOp::Text { id: item.block_id.clone(), text, base: item.raw.clone() }
            }
        };
        self.send_task_op(writer, &item.page_id, op, cx);
        moved
    }

    /// «La próxima, el …», with «Deshacer»: a repeating task was completed and `day` is its new date.
    fn say_next_date(&mut self, item: &TaskItem, day: Option<i64>, cx: &mut Context<Self>) {
        let (Some(day), Some(raw)) = (day, item.raw.clone()) else { return };
        let old = (item.page_id.clone(), item.block_id.clone(), raw);
        let undo: crate::toasts::ToastFn = std::rc::Rc::new(move |app: &mut FolioApp, cx: &mut Context<FolioApp>| app.write_task_texts(vec![old.clone()], cx));
        self.toast(crate::clock::next_date_text(day), folio_ui::overlays::ToastTone::Neutral, Some((folio_i18n::tr_static!("common-undo"), undo)), cx);
    }

    /// The Tasks board changed `edits` of a task block (a drop, a quick complete, the sheet).
    fn edit_task_item(&mut self, item: &TaskItem, edits: &[crate::task_block::Edit], cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let Some(raw) = item.raw.as_deref() else { return };
        let Some(mut text) = crate::kanban_view::apply_edits(raw, edits) else { return };
        let next = crate::task_block::rolled(raw, &text, Clock::now().today());
        let day = next.as_ref().map(|n| n.day);
        if let Some(n) = next {
            text = n.text;
        }
        self.send_task_op(writer, &item.page_id, BlockOp::Text { id: item.block_id.clone(), text, base: item.raw.clone() }, cx);
        self.say_next_date(item, day, cx);
    }

    /// The Tasks board's settings, remembered per notebook (off the UI thread).
    fn save_tasks_board(&mut self, raw: String, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        cx.background_spawn(async move {
            let _ = (|| -> anyhow::Result<()> {
                let mut s = open_reader(&db)?;
                s.kv_set(overview::TASKS_BOARD_KEY, raw.as_bytes())?;
                Ok(())
            })();
        })
        .detach();
    }

    fn send_task_op(&mut self, writer: crate::writer::WriterHandle, page_id: &str, op: BlockOp, cx: &mut Context<Self>) {
        writer.send_ops(page_id, vec![op]);
        self.screens.local_gen += 1;
        self.reread_page(page_id, cx);
        let rx = writer.flush_async();
        self.screens.refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(10)).ok() }).await;
            this.update(cx, |this, cx| this.refresh_screens(Duration::from_millis(60), cx)).ok();
        }));
    }

    /// A block of this page was written from another screen. The page behind it keeps its own copy of the
    /// blocks, which would show the old text and could write it back: read it again where it was.
    fn reread_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if self.current_page_id() != Some(page_id) {
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == page_id) else { return };
        let scroll = self.page.read(cx).scroll_state();
        self.open_row(ix, None, false, scroll, cx);
    }

    /// Append a to-do (or `task` block) to its page, or to the "Bandeja de entrada", creating it on first use.
    fn quick_add_task(&mut self, task: crate::capture::NewTask, cx: &mut Context<Self>) {
        let crate::capture::NewTask { kind, text, page } = task;
        // Gone since it was chosen: the inbox.
        let page = page.filter(|p| self.rows.iter().any(|r| r.id == *p));
        let checked = (kind == "todo").then_some(false);
        let (Some(writer), Some(db)) = (self.writer.clone(), self.db.clone()) else { return };
        self.screens.local_gen += 1;
        self.screens.refresh = Some(cx.spawn(async move |this, cx| {
            let result: Result<(String, bool, String), String> = cx
                .background_spawn(async move {
                    let found = match page {
                        Some(p) => Some(p),
                        None => open_reader(&db)
                        .and_then(|s| {
                            for t in inbox_titles() {
                                if let Some(p) = s.find_root_page_by_title(&t)? {
                                    return Ok(Some(p));
                                }
                            }
                            Ok(None)
                        })
                        .map_err(|e| format!("{e:#}"))?,
                    };
                    let (page, first_block) = match found {
                        Some(p) => (p, None),
                        None => {
                            let meta = writer
                                .create_page(None, &inbox_title())
                                .recv_timeout(Duration::from_secs(20))
                                .map_err(|e| e.to_string())??;
                            let b0 = format!("{}_b0", meta.id);
                            (meta.id, Some(b0))
                        }
                    };
                    let fresh = crate::ids::new_block_id(&page);
                    let ops = match &first_block {
                        // A new page starts with one empty paragraph: it becomes the to-do.
                        Some(b0) => vec![
                            BlockOp::Text { id: b0.clone(), text, base: None },
                            BlockOp::Fields {
                                id: b0.clone(),
                                patch: BlockPatch { kind: Some(kind.into()), checked: Some(checked), ..Default::default() },
                                base: None,
                            },
                        ],
                        None => vec![BlockOp::Insert {
                            prev: None,
                            next: None,
                            block: Block {
                                id: fresh.clone(),
                                kind: kind.into(),
                                text,
                                depth: 0,
                                checked,
                                extra: Default::default(),
                            },
                        }],
                    };
                    writer.send_ops(&page, ops);
                    writer.flush(Duration::from_secs(10));
                    Ok((page, first_block.is_some(), first_block.unwrap_or(fresh)))
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok((page, created, block)) => {
                    if created {
                        this.reload_tree(None, cx);
                    }
                    this.reread_page(&page, cx);
                    this.refresh_screens(Duration::ZERO, cx);
                    // In Tareas it is already in sight.
                    if this.screens.main != MainView::Tasks {
                        let name = this.rows.iter().find(|r| r.id == page).map(|r| r.display_title().to_string()).unwrap_or_else(inbox_title);
                        let open: crate::toasts::ToastFn = std::rc::Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| this.go_to(&page, Dest::Current, Some(block.clone()), false, cx));
                        this.toast(folio_i18n::tr!("views-tasks-added", page = name.as_str()), folio_ui::overlays::ToastTone::Neutral, Some((folio_i18n::tr_static!("common-open"), open)), cx);
                    }
                }
                Err(e) => this.sidebar_message = Some((folio_i18n::tr!("shell-misc-task-add-failed", error = e.to_string()).into(), true)),
            })
            .ok();
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_status_rewrite_keeps_other_fields() {
        let raw = r#"{"columnId":"col_doing","dueDate":"2026-12-10","status":"in_progress","tags":["a"],"title":"Hacer"}"#;
        let done = task_json_with_status(raw, true).unwrap();
        let v: Value = serde_json::from_str(&done).unwrap();
        assert_eq!(v["status"], "done");
        assert_eq!(v["columnId"], "col_done");
        assert_eq!(v["dueDate"], "2026-12-10");
        assert_eq!(v["tags"][0], "a");
        let back = task_json_with_status(&done, false).unwrap();
        let v: Value = serde_json::from_str(&back).unwrap();
        assert_eq!((v["status"].as_str(), v["columnId"].as_str()), (Some("todo"), Some("col_todo")));
        // a custom Kanban column is left alone
        let custom = task_json_with_status(r#"{"columnId":"mine","status":"todo","title":"x"}"#, true).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&custom).unwrap()["columnId"], "mine");
        assert!(task_json_with_status("not json", true).is_none());
        // Same result as the task sheet's own edit.
        use crate::task_block::{Edit, Status, apply};
        for done in [true, false] {
            assert_eq!(task_json_with_status(raw, done), apply(raw, &Edit::Status(if done { Status::Done } else { Status::Todo })));
        }
    }
}
