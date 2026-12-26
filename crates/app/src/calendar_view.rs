//! The Calendar screen: month, week, day and agenda views over the notebook's tasks, own events and
//! external subscriptions, a collapsible side column, the new-event card, a detail card and the
//! "Conectar calendarios" dialog.
//!
//! Reading and refreshing happen on the background executor (`cal_data`); the UI thread only
//! lays out what was loaded. Writes of own events go through the writer thread; changes to tasks
//! are asked of the app (`CalEvent`), which owns the page writer.

use folio_i18n::tr;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use folio_core::calendar::{self as fc, Calendar, OwnEvent, Source, Wall, When};
use folio_store::TaskItem;
use folio_ui::motion::{Edge, Presence, fade_in, replay_id, slide_in};
use folio_ui::overlays::floating_presence;
use folio_ui::prelude::*;
use folio_ui::forms::Segmented;
use folio_ui::surfaces::EmptyState;
use folio_ui::{Tokens, mix, tokens};
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollHandle, SharedString, Styled, Subscription, Task,
    Window, canvas, div, point, prelude::*, px,
};

use crate::cal_connect::{ConnectDialog, ConnectEvent};
use crate::cal_composer::{Composer, ComposerEvent, EventDraft, Mode};
use crate::cal_data::{self, CalData};
use crate::cal_sync::{CalSync, CalSyncEvent};
use crate::cal_model::{
    self as m, AgendaRow, CalItem, MIN_EVENT_MIN, Origin, SNAP_MIN, View, age_text, agenda_rows, bucket_days, busy_view,
    day_short, day_title, hm, month_overflow, now_next, place_columns, range_of, resize_end, snap, step_anchor, title,
};
/// Most lanes of multi-day bars a month row or the all-day strip draws; the rest count in "+N más".
const MAX_LANES: usize = 3;
/// Height of a multi-day bar and the pitch of the lanes.
const BAR_H: f32 = 20.;
const LANE_PX: f32 = 22.;

use crate::capture::NewTask;
use crate::clock::Clock;

/// Height of one hour in the time grid.
const HOUR_PX: f32 = 48.;
/// How much wider than the sidebar the side column is.
const SIDE_MORE: f32 = 20.;
/// Window width under which the side column folds away on its own.
const NARROW: f32 = 900.;
/// Pointer travel before a press becomes a drag.
const DRAG_PX: f32 = 4.;
/// Window width from which the agenda shows the chosen day beside the list.
const SPLIT_W: f32 = 1180.;
/// Where the time grid opens when today is not on screen.
const OPEN_MIN: i64 = 7 * 60;

/// What the screen asks its owner for.
pub enum CalEvent {
    OpenPage { page_id: String, block_id: String },
    ToggleTask(TaskItem),
    /// New texts for task blocks: (page, block, text).
    TaskTexts(Vec<(String, String, String)>),
    CreateTask(NewTask),
    /// Accounts and addresses of calendars are connected in a computer.
    DesktopOnly,
    Info(String),
    Error(String),
    /// A change that can be taken back: the app shows `message` with «Deshacer».
    Undoable { message: String, undo: CalUndo },
    /// «Unirse y grabar» (`join`) or «Grabar reunión» on an event (`cal_meet.rs`).
    RecordMeeting { event: crate::cal_meet::EventRef, join: bool },
    /// «Preparar con Quill».
    PrepareMeeting { event: crate::cal_meet::EventRef },
    /// «Crear reunión desde este evento»: its note, opened.
    MeetingNotes(crate::cal_meet::EventRef),
    /// «Abrir notas de la reunión».
    OpenMeetingNotes { page_id: String },
}

/// How to take a calendar change back. The app applies it (the calendar may be closed by then).
#[derive(Clone, Debug)]
pub enum CalUndo {
    /// Put these own events back as they were and remove these ids (a creation).
    Events { put: Vec<OwnEvent>, remove: Vec<String> },
    /// Put these texts back on task blocks: (page, block, text).
    Tasks(Vec<(String, String, String)>),
    /// Toggle this task again (its `done` is the state to store).
    Toggle(TaskItem),
    /// Put own calendars (and their events) back as they were; remove this calendar (a creation).
    Calendars { put: Vec<Calendar>, events: Vec<OwnEvent>, remove: Option<String> },
    /// Queue these changes to events of an account's calendar (see `cal_accounts::local_change`).
    Account { source: String, ops: Vec<folio_core::calendar::WriteOp> },
}

/// A calendar of an account, as the event sheet and the composer list calendars.
pub(crate) fn source_as_calendar(s: &Source) -> Calendar {
    Calendar { id: s.id.clone(), name: s.name.clone(), color: s.color.clone(), visible: s.visible, sort: 1_000_000 + s.sort }
}

/// The colour of a palette key.
pub fn cal_color(t: &Tokens, key: &str) -> Hsla {
    match key {
        "info" => t.info,
        "warning" => t.warning,
        "danger" => t.danger,
        "violet" => t.violet,
        "success" => t.success,
        "neutral" => t.text_faint,
        _ => t.accent,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragKind {
    Move,
    /// The bottom edge of a block in the time grid.
    Resize,
    /// A multi-day bar (month, «Todo el día» strip): moved by days.
    BarMove,
    /// The left or right edge of a multi-day bar: the first or the last day changes.
    BarStart,
    BarEnd,
}

impl DragKind {
    fn bar(self) -> Option<m::BarDrag> {
        match self {
            DragKind::BarMove => Some(m::BarDrag::Move),
            DragKind::BarStart => Some(m::BarDrag::Start),
            DragKind::BarEnd => Some(m::BarDrag::End),
            _ => None,
        }
    }
}

struct Drag {
    item: CalItem,
    kind: DragKind,
    down: Point<Pixels>,
    pos: Point<Pixels>,
    moved: bool,
    /// Minutes between the item's start and where it was grabbed (time grid).
    grab_min: i64,
    /// The day under the pointer when it was pressed (multi-day bars move by the distance from it).
    grab_day: i64,
}

#[path = "cal_own.rs"]
mod own;
#[path = "cal_edit.rs"]
mod edit;
#[path = "cal_conflict.rs"]
pub(crate) mod conflict;

pub struct CalendarScreen {
    db: PathBuf,
    writer: crate::writer::WriterHandle,
    registry: Arc<folio_core::calendar::Registry>,
    view: View,
    anchor: i64,
    /// Who the others in the notebook are, by account.
    people: std::collections::HashMap<String, String>,
    /// Weekday the weeks start on (0 Monday, 5 Saturday, 6 Sunday): the «La semana empieza en» setting.
    week_start: u32,
    data: Option<CalData>,
    error: Option<String>,
    loading: bool,
    rev: u64,
    task: Option<Task<()>>,
    /// The notebook's calendar sync (`cal_sync.rs`, owned by the app; it runs with the screen closed too).
    sync: Entity<CalSync>,
    /// The calendars it is syncing now (copied from it on every change).
    refreshing: HashSet<String>,
    /// Changes the server refused (the notice above the grid).
    conflicts: conflict::ConflictUi,
    show_tasks: bool,
    side_open: bool,
    locked: bool,
    /// A new event asked for before the calendars were read: it opens once they are.
    pending_compose: Option<(i64, Option<u32>, Point<Pixels>, Mode)>,
    /// The notebook is locked: the busy slots come from this in-memory snapshot, never from the disk.
    snapshot: Option<Arc<crate::cal_snapshot::BusySnapshot>>,
    composer: Option<Entity<Composer>>,
    composer_sub: Option<Subscription>,
    composer_pos: Point<Pixels>,
    composer_presence: Presence,
    detail: Option<CalItem>,
    /// An item to open the detail card of as soon as the data that holds it has loaded (Home, search).
    pending_open: Option<String>,
    detail_pos: Point<Pixels>,
    detail_presence: Presence,
    connect: Option<Entity<ConnectDialog>>,
    connect_presence: Presence,
    connect_subs: Vec<Subscription>,
    drag: Option<Drag>,
    grid: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    scrolled: bool,
    focus: FocusHandle,
    first_load: bool,
    /// The window is narrow: no side column, and a month with little in each day.
    narrow: bool,
    /// The day the agenda shows in a grid beside the list.
    agenda_sel: i64,
    /// Days `[from, to)` of the time grid on screen (week, day or the agenda's day).
    grid_days: Cell<(i64, i64)>,
    /// Bumped on every change of view or period: the body replays its entrance.
    epoch: usize,
    /// Direction of the last period change (-1 back, 1 forward, 0 a change of view).
    dir: i64,
    /// An item just moved, resized or added (its id) and when: it settles into place.
    settled: Option<(String, usize)>,
    settle_epoch: usize,
    /// The open overdue list shows everything, not only the first few.
    overdue_all: bool,
    /// Minute the "now" line was last drawn at: a tick redraws it.
    _tick: Option<Task<()>>,
    /// The «Propios» section: create, rename, colour, delete (`cal_own.rs`).
    own: own::Own,
    /// The event sheet and the series scope question (`cal_edit.rs`).
    edit: edit::Edit,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CalEvent> for CalendarScreen {}

impl Focusable for CalendarScreen {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CalendarScreen {
    pub fn new(db: PathBuf, writer: crate::writer::WriterHandle, sync: Entity<CalSync>, cx: &mut Context<Self>) -> Self {
        Self::build(db, writer, sync, None, cx)
    }

    /// The «libre/ocupado» calendar of a locked notebook: it reads the snapshot only, has no writer and
    /// syncs nothing; every control that would create, edit or open a detail is off.
    pub fn locked(snapshot: Arc<crate::cal_snapshot::BusySnapshot>, cx: &mut Context<Self>) -> Self {
        let sync = cx.new(CalSync::new);
        Self::build(snapshot.db.clone(), crate::writer::WriterHandle::detached(), sync, Some(snapshot), cx)
    }

    fn build(db: PathBuf, writer: crate::writer::WriterHandle, sync: Entity<CalSync>, snapshot: Option<Arc<crate::cal_snapshot::BusySnapshot>>, cx: &mut Context<Self>) -> Self {
        let today = Clock::now().today();
        let mut s = Self {
            db,
            writer,
            registry: Arc::new(cal_data::registry()),
            view: View::Month,
            anchor: today,
            people: std::collections::HashMap::new(),
            week_start: 0,
            data: None,
            error: None,
            loading: true,
            rev: 0,
            task: None,
            refreshing: sync.read(cx).running().clone(),
            sync: sync.clone(),
            conflicts: Default::default(),
            show_tasks: true,
            side_open: true,
            locked: snapshot.is_some(),
            pending_compose: None,
            snapshot,
            composer: None,
            composer_sub: None,
            composer_pos: point(px(0.), px(0.)),
            composer_presence: Presence::new(false),
            detail: None,
            pending_open: None,
            detail_pos: point(px(0.), px(0.)),
            detail_presence: Presence::new(false),
            connect: None,
            connect_presence: Presence::new(false),
            own: Default::default(),
            edit: Default::default(),
            connect_subs: Vec::new(),
            drag: None,
            grid: Rc::new(Cell::new(Bounds::default())),
            scroll: ScrollHandle::new(),
            scrolled: false,
            focus: cx.focus_handle(),
            first_load: true,
            narrow: false,
            agenda_sel: today,
            grid_days: Cell::new((today, today + 1)),
            epoch: 0,
            dir: 0,
            settled: None,
            settle_epoch: 0,
            overdue_all: false,
            _tick: None,
            _subs: Vec::new(),
        };
        s._subs.push(cx.subscribe(&sync, |this, _, ev: &CalSyncEvent, cx| {
            if let CalSyncEvent::Changed = ev {
                this.reload(cx);
            }
        }));
        s._subs.push(cx.observe(&sync, |this, sync, cx| {
            this.refreshing = sync.read(cx).running().clone();
            this.sync_connect(cx);
            cx.notify();
        }));
        s._tick = Some(cx.spawn(async move |this, cx| {
            // Redraw every half minute (the "now" line, "Ahora / Siguiente").
            loop {
                cx.background_executor().timer(web_time::Duration::from_secs(30)).await;
                let alive = this.update(cx, |_, cx| cx.notify()).is_ok();
                if !alive {
                    break;
                }
            }
        }));
        s.reload(cx);
        s
    }

    /// Start the entrance of a new view or period (`dir`: -1 back, 1 forward, 0 another view).
    fn bump(&mut self, dir: i64) {
        self.epoch += 1;
        self.dir = dir;
        // A new period has its own bounds: the time grid must scroll again and nothing is under a drag.
        self.grid.set(Bounds::default());
        self.scrolled = false;
    }

    /// Mark an item (by id) to settle into place on the next draw.
    fn settle(&mut self, id: String) {
        self.settle_epoch += 1;
        self.settled = Some((id, self.settle_epoch));
    }

    /// The start view of the screen, for tests (`FOLIO_CAL_VIEW=week`).
    pub fn with_view(mut self, v: View, cx: &mut Context<Self>) -> Self {
        self.view = v;
        self.reload(cx);
        self
    }

    /// «La semana empieza en» changed (or is being set at opening): the periods move with it.
    pub fn set_week_start(&mut self, first: u32, cx: &mut Context<Self>) {
        if self.week_start != first {
            self.week_start = first;
            self.bump(0);
            self.reload(cx);
            cx.notify();
        }
    }

    /// The locked calendar goes away: forget what it holds.
    pub fn wipe_locked(&mut self, cx: &mut Context<Self>) {
        self.snapshot = None;
        self.data = None;
        cx.notify();
    }

    // ---------------------------------------------------------------- loading

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let (from, to) = range_of(self.view, self.anchor, self.week_start);
        if let Some(snap) = &self.snapshot {
            // Locked: the slots come from memory, at once.
            let clock = Clock::now();
            self.rev += 1;
            self.loading = false;
            self.error = None;
            let items = snap.busy_items(from, to, &cal_data::offset_at);
            self.data = Some(CalData { from, to, today: clock.today(), items, loaded_ms: clock.now_ms, ..Default::default() });
            cx.notify();
            return;
        }
        self.rev += 1;
        let rev = self.rev;
        self.loading = true;
        let db = self.db.clone();
        let writer = self.writer.clone();
        let first = std::mem::replace(&mut self.first_load, false);
        self.task = Some(cx.spawn(async move |this, cx| {
            let clock = Clock::now();
            let res = cx
                .background_spawn(async move {
                    if first {
                        let _ = cal_data::ensure_defaults(&writer);
                    }
                    cal_data::load(&db, from, to, &clock, &cal_data::offset_at)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.rev != rev {
                    return;
                }
                this.loading = false;
                match res {
                    Ok(d) => {
                        this.set_conflicts(d.conflicts.clone(), cx);
                        this.data = Some(d);
                        this.error = None;
                        this.open_pending(cx);
                        if let Some((day, slot, at, mode)) = this.pending_compose.take() {
                            this.open_composer(day, slot, at, mode, cx);
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
                this.sync_connect(cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Show `day` and open the detail card of the item `key` there (what Home and the search ask for).
    /// The card opens once the period has loaded; if the item is gone by then, the day is simply shown.
    pub fn show_item(&mut self, day: i64, key: String, cx: &mut Context<Self>) {
        self.anchor = day;
        self.agenda_sel = day;
        self.pending_open = Some(key);
        self.close_detail(cx);
        self.bump(0);
        self.reload(cx);
        cx.notify();
    }

    fn open_pending(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.pending_open.take() else { return };
        let Some(item) = self.data.as_ref().and_then(|d| d.items.iter().find(|i| i.key == key)).cloned() else { return };
        // Next to the middle of the screen: the card snaps inside the window.
        self.open_detail(item, point(px(560.), px(240.)), cx);
    }

    /// Refresh one calendar now, by hand (with a message).
    pub fn refresh_sources(&mut self, id: String, cx: &mut Context<Self>) {
        self.sync.update(cx, |s, cx| s.sync_one(id, cx));
    }

    /// Send a calendar's queued changes now, without a message (after a change made here).
    pub fn sync_now(&mut self, id: String, cx: &mut Context<Self>) {
        self.sync.update(cx, |s, cx| s.send_now(id, cx));
    }

    /// Run a write on the writer thread, then reload. `done` is the message shown on failure.
    fn write(&mut self, f: impl FnOnce(&crate::writer::WriterHandle) -> anyhow::Result<()> + Send + 'static, cx: &mut Context<Self>) {
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { f(&writer) }).await;
            this.update(cx, |this, cx| {
                if let Err(e) = res {
                    cx.emit(CalEvent::Error(tr!("cal-view-save-failed", detail = format!("{e:#}"))));
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The calendar of an account with this source id, when events can be written to it.
    /// The event a meeting can come from (own events and every calendar of a source alike).
    pub(crate) fn event_ref(&self, it: &CalItem) -> Option<crate::cal_meet::EventRef> {
        let d = self.data.as_ref()?;
        let (provider, calendar_name) = match it.origin {
            Origin::Task => return None,
            Origin::Event => (crate::cal_meet::PROVIDER_OWN.to_string(), d.calendars.iter().find(|c| c.id == it.group).map(|c| c.name.clone()).unwrap_or_default()),
            Origin::External => {
                let s = d.sources.iter().find(|s| s.id == it.group)?;
                (crate::syscal::everywhere(&s.provider).to_string(), s.name.clone())
            }
        };
        Some(crate::cal_meet::EventRef {
            provider,
            calendar: it.group.clone(),
            calendar_name,
            id: it.id.clone(),
            title: it.title.clone(),
            start: it.start,
            end: it.end,
            all_day: it.all_day,
            recurring: it.recurring,
            location: it.location.clone(),
            notes: it.notes.clone(),
            join: it.join.clone(),
        })
    }

    pub(super) fn account_source(&self, id: &str) -> Option<Source> {
        self.data.as_ref()?.sources.iter().find(|s| s.id == id && crate::cal_accounts::writable(s)).cloned()
    }

    /// Where a new event can go: own calendars, then the calendars of accounts that accept events.
    pub(super) fn target_calendars(&self) -> Vec<Calendar> {
        let Some(d) = &self.data else { return Vec::new() };
        let mut out = d.calendars.clone();
        let writable: Vec<&Source> = d.sources.iter().filter(|s| crate::cal_accounts::writable(s)).collect();
        for s in &writable {
            let mut c = source_as_calendar(s);
            // Two «Trabajo» (an own one and the account's) are told apart by the account.
            let clash = d.calendars.iter().any(|o| o.name == s.name) || writable.iter().any(|o| o.id != s.id && o.name == s.name);
            if clash && let Some((head, _)) = d.accounts.iter().find(|(_, ids)| ids.contains(&s.id)) {
                let account = head.split(" · ").next().unwrap_or(head);
                c.name = format!("{} ({account})", s.name);
            }
            out.push(c);
        }
        out
    }

    /// Queue changes to events of an account's calendar (`f` runs on the background executor and
    /// returns what undoes them), offer «Deshacer», and send them to the server now.
    pub(super) fn change_account(
        &mut self,
        source: String,
        message: String,
        f: impl FnOnce(&crate::writer::WriterHandle) -> anyhow::Result<Vec<folio_core::calendar::WriteOp>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { f(&writer) }).await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(ops) if !ops.is_empty() => cx.emit(CalEvent::Undoable { message, undo: CalUndo::Account { source: source.clone(), ops } }),
                    Ok(_) => {}
                    Err(e) => cx.emit(CalEvent::Error(tr!("cal-view-save-failed", detail = format!("{e:#}")))),
                }
                this.reload(cx);
                this.sync_now(source, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Move or resize an event of an account (not a series: see `CalItem::movable`).
    fn change_account_item(&mut self, it: &CalItem, message: String, f: impl FnOnce(&folio_core::calendar::ItemData) -> Option<folio_core::calendar::ItemData> + Send + 'static, cx: &mut Context<Self>) {
        let (db, src, id) = (self.db.clone(), it.group.clone(), it.id.clone());
        self.change_account(
            it.group.clone(),
            message,
            move |w| {
                let Some(before) = crate::cal_accounts::cached_item(&db, &src, &id)? else { return Ok(vec![]) };
                let Some(data) = f(&before.data) else { return Ok(vec![]) };
                crate::cal_accounts::local_change(w, &src, folio_core::calendar::WriteOp::Update { id, etag: None, data, scope: folio_core::calendar::SeriesScope::All })
            },
            cx,
        );
    }

    // ---------------------------------------------------------------- navigation

    fn go(&mut self, dir: i64, cx: &mut Context<Self>) {
        self.anchor = step_anchor(self.view, self.anchor, dir);
        self.agenda_sel = self.anchor;
        self.bump(dir.signum());
        self.close_detail(cx);
        self.reload(cx);
    }

    fn today_clicked(&mut self, cx: &mut Context<Self>) {
        let today = Clock::now().today();
        let (from, to) = range_of(self.view, self.anchor, self.week_start);
        let dir = if today < from { -1 } else if today >= to { 1 } else { 0 };
        self.anchor = today;
        self.agenda_sel = today;
        if dir != 0 {
            self.bump(dir);
        }
        self.reload(cx);
    }

    pub fn set_view(&mut self, v: View, cx: &mut Context<Self>) {
        if self.view != v {
            self.set_view_force(v, cx);
        }
    }

    fn open_day(&mut self, day: i64, cx: &mut Context<Self>) {
        self.anchor = day;
        self.agenda_sel = day;
        self.set_view_force(View::Day, cx);
    }

    fn set_view_force(&mut self, v: View, cx: &mut Context<Self>) {
        // The agenda is "what comes next": it starts today when today was on screen.
        let today = Clock::now().today();
        let (from, to) = range_of(self.view, self.anchor, self.week_start);
        if v == View::Agenda && (from..to).contains(&today) {
            self.anchor = today;
            self.agenda_sel = today;
        }
        self.view = v;
        self.bump(0);
        self.close_detail(cx);
        self.reload(cx);
    }

    /// Show `day` (the mini calendar): the period changes only if the day is outside it.
    fn jump_to(&mut self, day: i64, cx: &mut Context<Self>) {
        let (from, to) = range_of(self.view, self.anchor, self.week_start);
        self.agenda_sel = day;
        // The agenda's period starts at its anchor: inside it, only the chosen day changes.
        if self.view != View::Agenda || day < from || day >= to {
            self.anchor = day;
        }
        if day < from || day >= to {
            self.bump(if day < from { -1 } else { 1 });
            self.reload(cx);
        } else {
            cx.notify();
        }
    }

    /// One day earlier or later (↑ ↓): the period follows when the day leaves it.
    fn step_day(&mut self, delta: i64, cx: &mut Context<Self>) {
        let v = self.view;
        let cur = if v == View::Agenda { self.agenda_sel } else { self.anchor };
        let day = cur + delta;
        let (from, to) = range_of(v, self.anchor, self.week_start);
        self.agenda_sel = day;
        if day < from || day >= to {
            self.anchor = day;
            self.bump(delta.signum());
            self.reload(cx);
        } else {
            if v != View::Agenda {
                self.anchor = day;
            }
            cx.notify();
        }
    }

    fn key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = ev.keystroke.key.as_str();
        if k == "escape" && (self.edit_escape(window, cx) || self.own_escape(window, cx)) {
            return;
        }
        if k == "escape" {
            // One thing at a time, the innermost first.
            if self.drag.take().is_some() {
                cx.notify();
            } else if self.composer_presence.is_open() {
                self.close_composer(cx);
            } else {
                self.close_detail(cx);
            }
            return;
        }
        if self.composer_presence.is_open() || self.connect_presence.is_open() || self.own.busy() || self.edit.busy() {
            return;
        }
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return;
        }
        match k {
            "left" => self.go(-1, cx),
            "right" => self.go(1, cx),
            "up" => self.step_day(-1, cx),
            "down" => self.step_day(1, cx),
            "t" => self.today_clicked(cx),
            "m" => self.set_view(View::Month, cx),
            "s" | "w" => self.set_view(View::Week, cx),
            "d" => self.set_view(View::Day, cx),
            "a" => self.set_view(View::Agenda, cx),
            "n" => self.open_composer(self.anchor, None, point(px(520.), px(180.)), Mode::Event, cx),
            _ => {}
        }
    }

    // ---------------------------------------------------------------- overlays

    /// A new event, from outside the calendar.
    pub(crate) fn compose_event(&mut self, cx: &mut Context<Self>) {
        self.open_composer(self.anchor, None, point(px(12.), px(180.)), Mode::Event, cx);
    }

    fn open_composer(&mut self, day: i64, slot: Option<u32>, at: Point<Pixels>, mode: Mode, cx: &mut Context<Self>) {
        if self.locked {
            return;
        }
        if self.data.is_none() {
            // Without its calendar the event would be saved where nothing shows it.
            self.pending_compose = Some((day, slot, at, mode));
            return;
        }
        let calendars: Vec<Calendar> = self.target_calendars();
        self.close_detail(cx);
        self.composer_pos = at;
        let c = cx.new(|cx| Composer::new(day, slot, calendars, mode, cx));
        self.attach_composer(c, cx);
    }

    fn attach_composer(&mut self, c: Entity<Composer>, cx: &mut Context<Self>) {
        self.composer_sub = Some(cx.subscribe(&c, |this, _, ev: &ComposerEvent, cx| match ev {
            ComposerEvent::Close => this.close_composer(cx),
            ComposerEvent::Create(d) => {
                this.create_event(d.clone(), cx);
                this.close_composer(cx);
            }
            ComposerEvent::Update(id, d) => {
                this.update_event(id.clone(), d.clone(), cx);
                this.close_composer(cx);
            }
            ComposerEvent::More(d) => {
                let data = folio_core::calendar::ItemData::new(d.title.clone(), d.start, d.end);
                this.edit.queued = Some((data, d.calendar_id.clone()));
                cx.notify();
            }
            ComposerEvent::CreateTask(t) => {
                // The app writes it and reloads the calendar once it is stored.
                cx.emit(CalEvent::CreateTask(t.clone()));
                this.close_composer(cx);
            }
        }));
        let again = c.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(web_time::Duration::from_millis(60)).await;
            again.update(cx, |c, cx| c.refocus(cx));
        })
        .detach();
        self.composer = Some(c);
        let hold = tokens(cx).motion_base;
        self.composer_presence.set(true, hold, cx);
    }

    fn close_composer(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.composer_presence.set(false, hold, cx);
    }

    fn close_detail(&mut self, cx: &mut Context<Self>) {
        if self.detail_presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.detail_presence.set(false, hold, cx);
        }
    }

    fn open_detail(&mut self, item: CalItem, at: Point<Pixels>, cx: &mut Context<Self>) {
        // One thing at a time: the sheet of another event goes (with changes in it, it asks first).
        if !self.sheet_free(cx) {
            return;
        }
        self.leave_sheet(cx);
        self.detail = Some(item);
        self.detail_pos = at;
        let hold = tokens(cx).motion_base;
        self.detail_presence.set(true, hold, cx);
    }

    fn open_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_arch = "wasm32") {
            return cx.emit(CalEvent::DesktopOnly);
        }
        if self.data.as_ref().is_some_and(|d| !d.may_own) {
            return cx.emit(CalEvent::Info(tr!("cal-joint-not-here")));
        }
        let d = cx.new(|cx| ConnectDialog::new(self.writer.clone(), self.registry.clone(), self.db.clone(), window, cx));
        self.connect_subs = vec![cx.subscribe(&d, |this, _, ev: &ConnectEvent, cx| match ev {
            ConnectEvent::Close => this.close_connect(cx),
            ConnectEvent::Changed => this.reload(cx),
            ConnectEvent::Refresh(id) => this.refresh_sources(id.clone(), cx),
            ConnectEvent::Export { tasks } => this.export(*tasks, cx),
            ConnectEvent::Info(m) => cx.emit(CalEvent::Info(m.clone())),
            ConnectEvent::Error(m) => cx.emit(CalEvent::Error(m.clone())),
        })];
        self.connect = Some(d);
        self.sync_connect(cx);
        let hold = tokens(cx).motion_base;
        self.connect_presence.set(true, hold, cx);
        self.sync_connect(cx);
    }

    /// Hand the dialog the loaded sources and where its animation stands.
    fn sync_connect(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.connect.clone() else { return };
        let (leaving, epoch) = (!self.connect_presence.is_open(), self.connect_presence.epoch());
        let loaded = self.data.as_ref().map(|c| (c.sources.clone(), c.source_counts.clone()));
        let refreshing = self.refreshing.clone();
        d.update(cx, |d, cx| {
            if let Some((sources, counts)) = loaded {
                d.set_sources(sources, counts, refreshing, cx);
            }
            d.set_presence(leaving, epoch, cx);
        });
    }

    /// Save the own events (`tasks == false`) or the dated tasks as an `.ics` file. Debug builds write to
    /// `FOLIO_CAL_EXPORT_DIR` instead of asking where (automated runs).
    fn export(&mut self, tasks: bool, cx: &mut Context<Self>) {
        let name = if tasks { "folio-tareas.ics" } else { "folio-calendario.ics" };
        let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_CAL_EXPORT_DIR").map(|d| PathBuf::from(d).join(name)) } else { None };
        let dir = cal_data::export_dir();
        let ask = forced.is_none().then(|| crate::picker::new_path(cx, &dir, Some(name)));
        let db = self.db.clone();
        cx.spawn(async move |this, cx| {
            let path = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(path) = path else { return };
            let target = path.clone();
            let res: Result<usize, String> = cx
                .background_spawn(async move {
                    let store = crate::opener::open_reader(&db).map_err(|e| format!("{e:#}"))?;
                    let now = Clock::now();
                    let (text, n) = if tasks {
                        let all = store.tasks(folio_store::TaskFilter::All, &now.today_iso(), None).map_err(|e| format!("{e:#}"))?;
                        let n = all.iter().filter(|t| t.raw.is_some()).count();
                        (cal_data::export_tasks(&all, now.now_ms), n)
                    } else {
                        let ev = store.cal_all_events().map_err(|e| format!("{e:#}"))?;
                        let cals = store.cal_calendars().map_err(|e| format!("{e:#}"))?;
                        (cal_data::export_events(&ev, &cals, now.now_ms), ev.len())
                    };
                    folio_store::fs::write(&target, text).map_err(|e| format!("{e}"))?;
                    Ok(n)
                })
                .await;
            this.update(cx, |_, cx| match res {
                Ok(_) => cx.emit(CalEvent::Info(tr!("cal-view-saved-to", path = path.display().to_string()))),
                Err(e) => cx.emit(CalEvent::Error(tr!("cal-view-export-failed", detail = e.to_string()))),
            })
            .ok();
        })
        .detach();
    }

    fn close_connect(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.connect_presence.set(false, hold, cx);
        self.sync_connect(cx);
    }

    // ---------------------------------------------------------------- own events

    /// Run a change of own events on the writer thread. On success it offers «Deshacer» with
    /// `message` (when the change returns how to undo it) and settles `settle` into place.
    fn write_undoable(
        &mut self,
        message: String,
        settle: Option<String>,
        f: impl FnOnce(&crate::writer::WriterHandle) -> anyhow::Result<Option<CalUndo>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { f(&writer) }).await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(Some(undo)) => {
                        if let Some(id) = settle {
                            this.settle(id);
                        }
                        cx.emit(CalEvent::Undoable { message, undo });
                    }
                    Ok(None) => {}
                    Err(e) => cx.emit(CalEvent::Error(tr!("cal-view-save-failed", detail = format!("{e:#}")))),
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Change one own event; «Deshacer» puts it back as it was.
    fn change_event(&mut self, id: String, message: String, f: impl FnOnce(&OwnEvent) -> Option<OwnEvent> + Send + 'static, cx: &mut Context<Self>) {
        let settle = Some(id.clone());
        self.write_undoable(
            message,
            settle,
            move |w| Ok(cal_data::change_event(w, id, f)?.map(|before| CalUndo::Events { put: vec![before], remove: vec![] })),
            cx,
        );
    }

    fn create_event(&mut self, d: EventDraft, cx: &mut Context<Self>) {
        if self.account_source(&d.calendar_id).is_some() {
            let data = folio_core::calendar::ItemData::new(d.title, d.start, d.end);
            let (src, msg) = (d.calendar_id.clone(), tr!("cal-edit-created", title = data.title.as_str()));
            self.change_account(src.clone(), msg, move |w| crate::cal_accounts::local_change(w, &src, folio_core::calendar::WriteOp::Create { id: crate::ids::uuid_v4(), data }), cx);
            return;
        }
        let ev = OwnEvent {
            id: format!("ev_{}", crate::ids::uuid_v4()),
            calendar_id: d.calendar_id,
            data: folio_core::calendar::ItemData::new(d.title, d.start, d.end),
        };
        let (id, title) = (ev.id.clone(), ev.data.title.clone());
        self.write_undoable(
            tr!("cal-edit-created", title = title.as_str()),
            Some(id.clone()),
            move |w| {
                cal_data::put_event(w, ev)?;
                Ok(Some(CalUndo::Events { put: vec![], remove: vec![id] }))
            },
            cx,
        );
    }

    fn update_event(&mut self, id: String, d: EventDraft, cx: &mut Context<Self>) {
        let msg = tr!("cal-edit-saved", title = d.title.as_str());
        self.change_event(
            id,
            msg,
            move |e| {
                let mut e = e.clone();
                e.data.title = d.title;
                e.calendar_id = d.calendar_id;
                if let Some(nd) = cal_data::move_data(&e.data, day_of(d.start), min_of(d.start)) {
                    e.data = nd;
                }
                Some(e)
            },
            cx,
        );
    }

    fn delete_event(&mut self, id: String, cx: &mut Context<Self>) {
        self.close_detail(cx);
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    writer
                        .run_job_now("calendar", move |s| {
                            let e = s.cal_get_event(&id)?;
                            s.cal_delete_event(&id)?;
                            Ok(e)
                        })
                        .recv_timeout(web_time::Duration::from_secs(20))
                        .map_err(|_| tr!("cal-conflict-timeout"))?
                })
                .await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(Some(event)) => cx.emit(CalEvent::Undoable {
                        message: tr!("cal-view-deleted-event", title = event.data.title.as_str()),
                        undo: CalUndo::Events { put: vec![event], remove: vec![] },
                    }),
                    Ok(None) => {}
                    Err(e) => cx.emit(CalEvent::Error(tr!("cal-view-delete-failed", detail = e.to_string()))),
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Change the due dates of tasks: (page, block, new text, old text). «Deshacer» puts the old ones back.
    fn retime_tasks(&mut self, list: Vec<(String, String, String, String)>, message: String, cx: &mut Context<Self>) {
        if list.is_empty() {
            return;
        }
        if let Some((_, block, _, _)) = list.first() {
            self.settle(block.clone());
        }
        let undo = CalUndo::Tasks(list.iter().map(|(p, b, _, old)| (p.clone(), b.clone(), old.clone())).collect());
        cx.emit(CalEvent::TaskTexts(list.into_iter().map(|(p, b, new, _)| (p, b, new)).collect()));
        cx.emit(CalEvent::Undoable { message, undo });
    }

    /// «Reprogramar a hoy»: every open overdue task moves to today.
    fn reschedule_overdue(&mut self, cx: &mut Context<Self>) {
        let items = self.visible_items();
        let list = cal_data::reschedule_to(&items, Clock::now().today());
        let n = list.len();
        let msg = tr!("cal-view-tasks-today", n = n);
        self.retime_tasks(list, msg, cx);
    }

    fn toggle_calendar(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(d) = &mut self.data else { return };
        if let Some(c) = d.calendars.iter_mut().find(|c| c.id == id) {
            c.visible = !c.visible;
            let c = c.clone();
            self.write(move |w| cal_data::put_calendar(w, c), cx);
        }
    }

    fn toggle_source(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(d) = &mut self.data else { return };
        if let Some(s) = d.sources.iter_mut().find(|s| s.id == id) {
            s.visible = !s.visible;
            let s = s.clone();
            self.write(move |w| cal_data::put_source(w, s), cx);
        }
    }

    /// Show a calendar of this person to the others in the notebook, or stop.
    fn show_to_all(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((mine, name)) = self.data.as_mut().and_then(|d| Some((d.joint.as_mut()?, d.sources.iter().find(|s| s.id == id)?.name.clone()))) else { return };
        let on = !mine.remove(id);
        if on {
            mine.insert(id.to_string());
        }
        cx.emit(CalEvent::Info(if on { tr!("cal-joint-now", name = name.as_str()) } else { tr!("cal-joint-no-more", name = name.as_str()) }));
        let id = id.to_string();
        self.write(move |w| cal_data::show_source(w, id, on), cx);
    }

    pub(crate) fn set_people(&mut self, people: std::collections::HashMap<String, String>, cx: &mut Context<Self>) {
        if self.people != people {
            self.people = people;
            cx.notify();
        }
    }

    fn remove_source(&mut self, id: String, cx: &mut Context<Self>) {
        self.write(move |w| cal_data::delete_source(w, id), cx);
    }

    // ---------------------------------------------------------------- dragging

    fn press(&mut self, item: CalItem, kind: DragKind, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let b = self.grid.get();
        let grab_min = if self.view != View::Month && b.size.height > px(1.) {
            let y = f32::from(ev.position.y - b.origin.y);
            (y / HOUR_PX * 60.) as i64 - if kind == DragKind::Resize { i64::from(item.end.min) } else { i64::from(item.start.min) }
        } else {
            0
        };
        let grab_day = self.target(ev.position, 0).map(|(d, _)| d).unwrap_or(item.start.day);
        self.drag = Some(Drag { item, kind, down: ev.position, pos: ev.position, moved: false, grab_min, grab_day });
        cx.notify();
    }

    fn drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(d) = &mut self.drag else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.notify();
            return;
        }
        d.pos = ev.position;
        let far = f32::from((ev.position.x - d.down.x).abs()).max(f32::from((ev.position.y - d.down.y).abs())) > DRAG_PX;
        if far && (d.item.movable() || matches!(d.kind, DragKind::Resize | DragKind::BarStart | DragKind::BarEnd)) {
            d.moved = true;
        }
        if d.moved {
            cx.notify();
        }
    }

    /// The day (and snapped minute, in a time grid) under `p`.
    fn target(&self, p: Point<Pixels>, grab_min: i64) -> Option<(i64, Option<i64>)> {
        let b = self.grid.get();
        if b.size.width <= px(1.) {
            return None;
        }
        let x = f32::from(p.x - b.origin.x).clamp(0., f32::from(b.size.width) - 1.);
        let y = f32::from(p.y - b.origin.y);
        match self.view {
            View::Month => {
                let (from, to) = range_of(View::Month, self.anchor, self.week_start);
                let rows = ((to - from) / 7).max(1) as f32;
                let col = (x / (f32::from(b.size.width) / 7.)) as i64;
                let row = (y.clamp(0., f32::from(b.size.height) - 1.) / (f32::from(b.size.height) / rows)) as i64;
                Some((from + row * 7 + col.min(6), None))
            }
            View::Week | View::Day | View::Agenda => {
                let (from, to) = self.grid_days.get();
                let n = (to - from).max(1);
                let col = ((x / (f32::from(b.size.width) / n as f32)) as i64).min(n - 1);
                let min = snap((y / HOUR_PX * 60.) as i64 - grab_min, SNAP_MIN).clamp(0, 24 * 60 - SNAP_MIN);
                Some((from + col, Some(min)))
            }
        }
    }

    fn drag_end(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.drag.take() else { return };
        cx.notify();
        if !d.moved {
            if ev.click_count >= 2 && matches!(d.item.origin, Origin::Event | Origin::External) && d.item.editable {
                // Double click: the whole sheet.
                self.open_sheet_for(&d.item, window, cx);
            } else {
                // A click without dragging opens the card, also on the resize edge (on a short
                // event the edge covers most of the block).
                self.open_detail(d.item, ev.position, cx);
            }
            return;
        }
        let Some((day, min)) = self.target(ev.position, d.grab_min) else { return };
        let it = d.item;
        match (d.kind, it.origin) {
            (DragKind::Move, Origin::Event | Origin::External) if it.movable() => {
                let min = if it.all_day { None } else { min.map(|v| v as u32) };
                // A drop on the very slot it came from changes nothing.
                if day == it.start.day && min.is_none_or(|m| m == it.start.min) {
                    return;
                }
                let start = Wall::new(day, min.unwrap_or(it.start.min));
                let end = start.plus_minutes(it.end.minutes_since(it.start));
                let when = match min {
                    Some(m) => format!("{} · {}", day_short(day), hm(m)),
                    None => day_short(day),
                };
                let (title, msg) = (tr!("cal-view-move-title", title = it.title.as_str()), tr!("cal-view-moved-to", title = it.title.as_str(), when = when.as_str()));
                self.commit_drag(it, start, end, true, title, msg, cx);
            }
            (DragKind::Resize, Origin::Event | Origin::External) if it.movable() => {
                let Some(min) = min else { return };
                let end = resize_end(it.start, day, min.max(1));
                if end == it.end || it.all_day {
                    return;
                }
                let (title, msg) = (tr!("cal-view-duration-title", title = it.title.as_str()), tr!("cal-view-ends-at", title = it.title.as_str(), time = hm(end.min)));
                let start = it.start;
                self.commit_drag(it, start, end, false, title, msg, cx);
            }
            (kind @ (DragKind::BarMove | DragKind::BarStart | DragKind::BarEnd), Origin::Event | Origin::External) if it.bar_draggable() => {
                let Some(bar) = kind.bar() else { return };
                let Some((start, end)) = m::bar_drag(&it, bar, d.grab_day, day) else { return };
                let (first, last) = m::span_days(start, end, it.all_day);
                let range = if first == last { day_short(first) } else { format!("{} – {}", day_short(first), day_short(last)) };
                let (title, msg) = match bar {
                    m::BarDrag::Move => (tr!("cal-view-move-title", title = it.title.as_str()), tr!("cal-view-moved-to", title = it.title.as_str(), when = range.as_str())),
                    _ => (tr!("cal-view-days-title", title = it.title.as_str()), tr!("cal-view-now-spans", title = it.title.as_str(), range = range.as_str())),
                };
                self.commit_drag(it, start, end, true, title, msg, cx);
            }
            (DragKind::Move, Origin::Task) => {
                let Some(t) = &it.task else { return };
                let Some(raw) = t.raw.as_deref() else { return };
                let time = if it.all_day { None } else { min.map(|v| v as u32).or(Some(it.start.min)) };
                if day == it.start.day && (it.all_day || time == Some(it.start.min)) {
                    return;
                }
                if let Some(text) = cal_data::task_with_due(raw, day, time) {
                    let when = match time {
                        Some(m) => format!("{} · {}", day_short(day), hm(m)),
                        None => day_short(day),
                    };
                    let msg = tr!("cal-view-task-moves", title = it.title.as_str(), when = when.as_str());
                    self.retime_tasks(vec![(t.page_id.clone(), t.block_id.clone(), text, raw.to_string())], msg, cx);
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------- items to show

    fn visible_items(&self) -> Vec<CalItem> {
        let Some(d) = &self.data else { return Vec::new() };
        let hidden: HashSet<&str> =
            d.calendars.iter().filter(|c| !c.visible).map(|c| c.id.as_str()).chain(d.sources.iter().filter(|s| !s.visible).map(|s| s.id.as_str())).collect();
        let items: Vec<CalItem> = d
            .items
            .iter()
            .filter(|i| if i.is_task() { self.show_tasks } else { !hidden.contains(i.group.as_str()) })
            .cloned()
            .collect();
        if self.locked { busy_view(&items) } else { items }
    }

    fn toggle_task(&mut self, it: &CalItem, cx: &mut Context<Self>) {
        if let Some(t) = &it.task {
            let before = t.clone();
            let mut t = t.clone();
            t.done = !t.done;
            let msg = if t.done { tr!("cal-view-task-done", title = it.title.as_str()) } else { tr!("cal-view-task-reopened", title = it.title.as_str()) };
            // The app writes it and reloads the calendar once it is stored.
            cx.emit(CalEvent::ToggleTask(t));
            cx.emit(CalEvent::Undoable { message: msg, undo: CalUndo::Toggle(before) });
        }
    }
}

fn day_of(w: When) -> i64 {
    match w {
        When::Date(d) => d,
        When::Floating(w) => w.day,
        When::Instant(ms) => ms.div_euclid(86_400_000),
    }
}

fn min_of(w: When) -> Option<u32> {
    match w {
        When::Floating(w) => Some(w.min),
        _ => None,
    }
}

/// Second line of a subscription: what it holds and how fresh it is, or why it failed (and what stays).
fn source_status(s: &Source, count: i64, now: i64, account: bool) -> (String, bool) {
    match (&s.last_error, s.last_ok_ms) {
        (Some(e), ok) => {
            let msg = m::unpack_error(e).1.to_string();
            match ok {
                Some(ok) => (tr!("cal-view-copy-from", msg = msg.as_str(), age = crate::cal_model::bare_age(&age_text(now - ok))), true),
                None => (msg, true),
            }
        }
        (None, Some(ok)) if account => (tr!("cal-view-synced", age = age_text(now - ok)), false),
        (None, Some(ok)) => (tr!("cal-view-items-age", count = count, age = age_text(now - ok)), false),
        (None, None) if cfg!(target_arch = "wasm32") || crate::syscal::elsewhere(&s.provider) => (tr!("cal-view-web-waits"), false),
        (None, None) => (tr!("cal-view-never-synced"), false),
    }
}

// ------------------------------------------------------------------------------------- rendering

impl CalendarScreen {
    fn item_color(&self, t: &Tokens, it: &CalItem) -> Hsla {
        if it.overdue {
            t.danger
        } else if it.is_task() {
            t.accent
        } else {
            cal_color(t, &it.color)
        }
    }

    /// A one-line chip (month cell, all-day strip).
    fn chip(&self, it: &CalItem, day: i64, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let col = self.item_color(t, it);
        let dragging = self.drag.as_ref().is_some_and(|d| d.moved && d.item.key == it.key);
        let item = it.clone();
        let time = (!it.all_day && !self.narrow).then(|| hm(it.start.min));
        let el = div()
            .id(SharedString::from(format!("cc-{}-{day}", it.key)))
            .flex()
            .items_center()
            .gap(t.space_1)
            .h(t.control_snug)
            .px(if self.narrow { px(3.) } else { t.space_1_5 })
            .rounded(t.radius_xs)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(t.text_xs)
            .text_color(if it.done { t.text_faint } else { t.text_strong })
            .bg(mix(col, t.surface, if it.is_task() { 0.08 } else { 0.18 }))
            .when(!it.is_task(), |d| d.border_l_2().border_color(col))
            .when(it.done, |d| d.line_through())
            .when(dragging, |d| d.opacity(0.4))
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .when(it.is_task(), |d| {
                d.child(if it.done {
                    Icon::new(IconName::CircleCheck).size(t.icon_xs).color(col).into_any_element()
                } else {
                    div().flex_none().size(px(11.)).rounded(t.radius_full).border_1().border_color(col).into_any_element()
                })
            })
            .when_some(time, |d, tm| d.child(div().flex_none().text_color(t.text_muted).child(tm)))
            // (a week in a phone has room for three letters: the dots would take two of them)
            .child(div().min_w_0().map(|d| if self.narrow { d.overflow_hidden() } else { d.truncate() }).child(it.title.clone()))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.press(item.clone(), DragKind::Move, ev, cx);
            }));
        self.settling(el, it, day, t)
    }

    /// An item that was just moved, resized or added rises into place once; the rest as they are.
    fn settling<E: IntoElement + Styled + 'static>(&self, el: E, it: &CalItem, day: i64, t: &Tokens) -> AnyElement {
        match &self.settled {
            Some((id, ep)) if *id == it.id => {
                folio_ui::motion::pop_in(el, replay_id(SharedString::from(format!("settle-{}-{day}", it.key)), *ep), t).into_any_element()
            }
            _ => el.into_any_element(),
        }
    }

    /// The bars of one row of `cols` days from `from` (month row or all-day strip), each placed over
    /// its columns: `top` is where lane 0 starts. Bars past `MAX_LANES` are left to the "+N más" count.
    fn bar_layer(&self, items: &[CalItem], bars: &[m::Bar], from: i64, cols: usize, top: Pixels, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        for b in bars.iter().filter(|b| b.lane < MAX_LANES) {
            let it = &items[b.idx];
            let col = self.item_color(t, it);
            let first_day = from + b.col as i64;
            let item = it.clone();
            let time = if it.all_day {
                None
            } else if !b.cut_left && b.cut_right {
                Some(hm(it.start.min))
            } else if b.cut_left && !b.cut_right {
                Some(tr!("cal-view-until-time", time = hm(it.end.min)))
            } else if !b.cut_left && !b.cut_right {
                Some(format!("{} → {}", hm(it.start.min), hm(it.end.min)))
            } else {
                None
            };
            let dragging = self.drag.as_ref().is_some_and(|d| d.moved && d.item.key == it.key);
            let can_drag = it.bar_draggable();
            let (item_l, item_r) = (it.clone(), it.clone());
            let edge = |id: &'static str, left: bool| {
                div().id(SharedString::from(format!("{id}-{}-{from}", it.key))).absolute().top_0().bottom_0().w(px(7.)).when(left, |d| d.left_0()).when(!left, |d| d.right_0()).cursor_col_resize()
            };
            let el = div()
                .id(SharedString::from(format!("cb-{}-{from}", it.key)))
                .relative()
                .flex()
                .items_center()
                .gap(t.space_1)
                .size_full()
                .px(t.space_1_5)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(t.text_xs)
                .text_color(t.text_strong)
                .bg(mix(col, t.surface, 0.3))
                .when(!b.cut_left, |d| d.rounded_l(t.radius_xs).border_l_2().border_color(col))
                .when(!b.cut_right, |d| d.rounded_r(t.radius_xs))
                .when(dragging, |d| d.opacity(0.4))
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .when(b.cut_left, |d| d.child(Icon::new(IconName::ChevronLeft).size(t.icon_xs).color(t.text_muted)))
                .child(div().flex_1().min_w_0().overflow_hidden().child(it.title.clone()))
                .when_some(time, |d, tm| d.child(div().flex_none().text_color(t.text_muted).child(tm)))
                .when(b.cut_right, |d| d.child(Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_muted)))
                // The ends of a bar that is whole stretch it; a bar cut at the row's edge only moves.
                .when(can_drag && !b.cut_left, |d| {
                    d.child(edge("cbl", true).on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.press(item_l.clone(), DragKind::BarStart, ev, cx);
                    })))
                })
                .when(can_drag && !b.cut_right, |d| {
                    d.child(edge("cbr", false).on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.press(item_r.clone(), DragKind::BarEnd, ev, cx);
                    })))
                })
                // A press must not reach the cell below (it would open the composer); a click opens the card on release.
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.press(item.clone(), DragKind::BarMove, ev, cx);
                }));
            let el = self.settling(el, it, first_day, t);
            out.push(
                div()
                    .absolute()
                    .top(top + px(LANE_PX * b.lane as f32))
                    .left(relative_pct(b.col as f32 / cols as f32))
                    .w(relative_pct(b.span as f32 / cols as f32))
                    .h(px(BAR_H))
                    .px(px(2.))
                    .child(el)
                    .into_any_element(),
            );
        }
        out
    }

    /// Where a multi-day bar being dragged would land, drawn over the row of `cols` days from `from`.
    fn bar_ghost(&self, from: i64, cols: usize, top: Pixels, t: &Tokens) -> Option<AnyElement> {
        let d = self.drag.as_ref().filter(|d| d.moved)?;
        let bar = d.kind.bar()?;
        let (day, _) = self.target(d.pos, d.grab_min)?;
        let (ns, ne) = m::bar_drag(&d.item, bar, d.grab_day, day)?;
        let (first, last) = m::span_days(ns, ne, d.item.all_day);
        let (a, b) = (first.max(from), last.min(from + cols as i64 - 1));
        if a > b {
            return None;
        }
        let col = (a - from) as f32;
        let span = (b - a + 1) as f32;
        Some(
            div()
                .absolute()
                .top(top)
                .left(relative_pct(col / cols as f32))
                .w(relative_pct(span / cols as f32))
                .h(px(BAR_H))
                .px(px(2.))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .px(t.space_1_5)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(t.text_xs)
                        .text_color(t.text_strong)
                        .bg(t.accent_soft)
                        .border_1()
                        .border_color(t.accent)
                        .when(first >= from, |d| d.rounded_l(t.radius_xs))
                        .when(last < from + cols as i64, |d| d.rounded_r(t.radius_xs))
                        .child(d.item.title.clone()),
                )
                .into_any_element(),
        )
    }

    /// "50 citas · 22 tareas pendientes" for the loaded period.
    fn counts_line(&self) -> Option<String> {
        let d = self.data.as_ref()?;
        let items = self.visible_items();
        let _ = d;
        let events = items.iter().filter(|i| !i.is_task()).count();
        let tasks = items.iter().filter(|i| i.is_task() && !i.done).count();
        Some(format!("{} · {}", tr!("cal-view-events-count", n = events), tr!("cal-view-tasks-open-count", n = tasks)))
    }

    /// «Sincronizar»: every account and subscription shown, now. Only when there is any; it turns
    /// while that sync runs.
    fn sync_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let any = self.data.as_ref().is_some_and(|d| d.sources.iter().any(|s| s.visible && !crate::syscal::elsewhere(&s.provider)));
        if !any || cfg!(target_arch = "wasm32") {
            return None;
        }
        let busy = self.sync.read(cx).busy();
        Some(
            IconButton::new("cal-sync", IconName::RefreshCw)
                .tooltip(if busy { tr!("cal-view-syncing") } else { tr!("cal-view-sync-tip") })
                .spin(busy)
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.sync.update(cx, |s, cx| s.sync_shown(cx))))
                .into_any_element(),
        )
    }

    fn render_header(&self, t: &Tokens, compact: bool, tight: bool, cx: &mut Context<Self>) -> AnyElement {
        let (main, small) = title(self.view, self.anchor, self.week_start);
        // Narrow, the agenda says what it is in one short word.
        let main = if self.narrow && self.view == View::Agenda { tr!("cal-view-agenda") } else { main };
        let phone = t.phone.is_some();
        let views = vec![(View::Month, tr!("cal-view-month")), (View::Week, tr!("cal-view-week")), (View::Day, tr!("cal-view-day")), (View::Agenda, tr!("cal-view-agenda"))];
        let shown = if phone { self.view } else { self.view };
        let sel = views.iter().position(|(v, _)| *v == shown).unwrap_or(0);
        let kinds: Vec<View> = views.iter().map(|(v, _)| *v).collect();
        let seg = Segmented::new("cal-view", views.into_iter().map(|(_, l)| (l.into(), None)).collect::<Vec<_>>(), sel)
        .on_select({
            let me = cx.entity();
            move |i, _, cx| me.update(cx, |this, cx| this.set_view(kinds[i], cx))
        });
        div()
            .flex()
            .items_center()
            .gap(if compact { t.space_1_5 } else { t.space_2 })
            .min_h(t.toolbar_height + t.space_2)
            .py(t.space_2)
            .px(if compact { t.space_3 } else { t.space_4 })
            .flex_none()
            // On a phone the views go under the title, and «+» is the one of the bar.
            .when(phone, |d| d.flex_wrap().gap_y(t.space_2))
            // A narrow window has no room for the side column: no button for it either.
            .when(!self.narrow, |d| {
                d.child(
                    IconButton::new("cal-side-toggle", IconName::PanelLeft)
                        .tooltip(tr!("cal-view-calendar-list"))
                        .selected(self.side_open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.side_open = !this.side_open;
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink(1.)
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .gap(t.space_2)
                            .child(div().font_family(t.serif.clone()).text_size(if compact { t.text_xl } else { t.text_h2 }).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(main))
                            // The year after a week's long title does not fit beside the controls in a smaller window.
                            .when(!self.narrow && !(compact && self.side_open && (tight || self.view != View::Month)), |d| {
                                d.child(div().font_family(t.serif.clone()).text_size(t.text_md).text_color(t.text_faint).child(small))
                            }),
                    )
                    .children(self.counts_line().filter(|_| !compact).map(|c| div().whitespace_nowrap().text_size(t.text_xs).text_color(t.text_faint).child(c))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_1)
                    .child(IconButton::new("cal-prev", IconName::ChevronLeft).tooltip(tr!("cal-view-prev")).on_click(cx.listener(|this, _, _, cx| this.go(-1, cx))))
                    .child(Button::new("cal-today", tr!("common-today")).outline().sm().on_click(cx.listener(|this, _, _, cx| this.today_clicked(cx))))
                    .child(IconButton::new("cal-next", IconName::ChevronRight).tooltip(tr!("cal-view-next")).on_click(cx.listener(|this, _, _, cx| this.go(1, cx)))),
            )
            .child(div().flex_1().min_w_0())
            .children(self.sync_button(cx))
            .child(seg)
            .children((!phone).then(|| if compact {
                IconButton::new("cal-new", IconName::Plus)
                    .filled()
                    .tooltip(tr!("cal-view-new-tip"))
                    .disabled(self.locked || crate::peers::reader(cx))
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        let at = ev.position() - point(px(300.), px(-30.));
                        this.open_composer(this.anchor, None, at, Mode::Event, cx)
                    }))
                    .into_any_element()
            } else {
                Button::new("cal-new", tr!("cal-view-new"))
                    .primary()
                    .icon(IconName::Plus)
                    .disabled(self.locked || crate::peers::reader(cx))
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        let at = ev.position() - point(px(300.), px(-30.));
                        this.open_composer(this.anchor, None, at, Mode::Event, cx)
                    }))
                    .into_any_element()
            }))
            .into_any_element()
    }

    // ------------------------------------------------------------ side column

    fn side_row(&self, id: impl Into<gpui::ElementId>, col: Hsla, label: String, on: bool, sub: Option<(String, bool)>, count: Option<usize>, t: &Tokens) -> folio_ui::Tap {
        let hover = t.surface_hover;
        folio_ui::tap(id)
            .flex()
            .items_center()
            .gap(t.space_2)
            .min_h(t.control_sm + t.space_1)
            .px(t.space_2)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex_none()
                    .size(t.checkbox_size - px(4.))
                    .rounded(t.radius_xs)
                    .border_1()
                    .border_color(col)
                    .bg(if on { col } else { gpui::transparent_black() }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().overflow_hidden().whitespace_nowrap().text_size(t.text_sm).text_color(if on { t.text } else { t.text_faint }).child(label))
                    .children(sub.map(|(s, bad)| {
                        div().overflow_hidden().whitespace_nowrap().text_size(t.text_2xs).text_color(if bad { t.danger_text } else { t.text_faint }).child(s)
                    })),
            )
            .children(count.map(|n| div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(n.to_string())))
    }

    /// The month of the anchor day, to jump around.
    fn mini_calendar(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (y, mo) = m::ym_of(self.anchor);
        let today = Clock::now().today();
        let (ty, tm) = m::ym_of(today);
        let (_, _, ad) = folio_core::calendar::date::civil_from_days(self.anchor);
        let first = folio_core::calendar::date::days_from_civil(y, i64::from(mo), 1);
        let dim = i64::from(folio_core::calendar::date::days_in_month(y, mo));
        let busy: Vec<u32> = self
            .visible_items()
            .iter()
            .flat_map(|i| {
                let (a, b) = i.days();
                (a..=b).collect::<Vec<_>>()
            })
            .filter(|d| *d >= first && *d < first + dim)
            .map(|d| (d - first + 1) as u32)
            .collect::<HashSet<u32>>()
            .into_iter()
            .collect();
        let me = cx.entity();
        let (m1, m2, m3) = (me.clone(), me.clone(), me);
        div()
            .px(t.space_1)
            .pt(t.space_1)
            .child(
                MiniCalendar::new("cal-mini", y as i32, mo)
                    .week_start(self.week_start)
                    .selected(Some(ad))
                    .today((ty == y && tm == mo).then(|| folio_core::calendar::date::civil_from_days(today).2))
                    .event_days(busy)
                    .on_prev(move |_, _, cx| m1.update(cx, |this, cx| this.jump_to(step_anchor(View::Month, this.anchor, -1), cx)))
                    .on_next(move |_, _, cx| m2.update(cx, |this, cx| this.jump_to(step_anchor(View::Month, this.anchor, 1), cx)))
                    .on_select(move |d, _, cx| m3.update(cx, |this, cx| this.jump_to(first + i64::from(d) - 1, cx))),
            )
            .into_any_element()
    }

    /// "Ahora": what is on at this minute and what comes next today.
    fn now_card(&self, t: &Tokens) -> Option<AnyElement> {
        let clock = Clock::now();
        let today = clock.today();
        let now = Wall::new(today, ((clock.now_ms + clock.offset_ms).rem_euclid(86_400_000) / 60_000) as u32);
        let items: Vec<CalItem> = self.visible_items().into_iter().filter(|i| !i.all_day && i.days().0 <= today && i.days().1 >= today).collect();
        let (cur, next) = now_next(&items, now);
        if cur.is_none() && next.is_none() {
            return None;
        }
        let mut c = div().flex().flex_col().gap(t.space_0_5).mx(t.space_1).my(t.space_2).p(t.space_3).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface_raised);
        if let Some(i) = cur {
            let it = &items[i];
            c = c
                .child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_2xs).font_weight(FontWeight::SEMIBOLD).text_color(t.accent_text).child(StatusDot::new(Tone::Accent)).child(tr!("cal-view-now-caps")))
                .child(div().font_family(t.serif.clone()).text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(it.title.clone()))
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(tr!("cal-view-until", time = hm(it.end.min))));
        }
        if let Some(i) = next {
            let it = &items[i];
            c = c.child(
                div().pt(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).child(if cur.is_some() { tr!("cal-view-after", title = it.title.as_str(), time = hm(it.start.min)) } else { tr!("cal-view-next-up", title = it.title.as_str(), time = hm(it.start.min)) }),
            );
        }
        Some(c.into_any_element())
    }

    fn render_side(&self, t: &Tokens, tight: bool, cx: &mut Context<Self>) -> AnyElement {
        let head = |s: String| div().px(t.space_2).pt(t.space_3).pb(t.space_1).text_size(t.text_2xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).child(s.to_uppercase());
        let subs_label = tr!("cal-view-subscribed");
        // An account keeps its own spelling (an address is not shouted).
        let head_owned = |s: String| {
            let text = if s == subs_label { s.to_uppercase() } else { s };
            div().px(t.space_2).pt(t.space_3).pb(t.space_1).text_size(t.text_2xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).child(text)
        };
        let count_of = |g: &str| self.data.as_ref().map(|d| d.items.iter().filter(|i| !i.is_task() && i.group == g).count()).unwrap_or(0);
        let mut col = div().flex().flex_col().gap(t.space_0_5);
        if self.locked {
            col = col.child(
                div().p(t.space_3).text_size(t.text_sm).text_color(t.text_muted).child(tr!("cal-view-locked-side")),
            );
        } else if let Some(d) = &self.data {
            col = col.child(self.mini_calendar(t, cx));
            col = col.children(self.now_card(t));
            col = col.child(head(tr!("cal-view-in-notebook")));
            col = col.child(
                self.side_row("sc-tasks", t.accent, tr!("cal-view-tasks"), self.show_tasks, None, Some(d.items.iter().filter(|i| i.is_task()).count()), t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.show_tasks = !this.show_tasks;
                        cx.notify();
                    }),
                ),
            );
            col = col.children(self.own_section(t, &count_of, cx));
            let in_account: HashSet<&str> = d.accounts.iter().flat_map(|(_, ids)| ids.iter().map(|s| s.as_str())).collect();
            let now = Clock::now().now_ms;
            let mut groups: Vec<(String, Vec<&Source>)> = d
                .accounts
                .iter()
                .map(|(name, ids)| (name.clone(), ids.iter().filter_map(|id| d.sources.iter().find(|s| &s.id == id)).collect()))
                .collect();
            let subs: Vec<&Source> = d.sources.iter().filter(|s| s.provider != folio_store::CAL_JOINT && !in_account.contains(s.id.as_str())).collect();
            if !subs.is_empty() {
                groups.push((subs_label.clone(), subs));
            }
            for (name, list) in groups {
                if list.is_empty() {
                    continue;
                }
                col = col.child(head_owned(name.clone()));
                let account = name != subs_label;
                for s in list {
                    let id = s.id.clone();
                    let sub = source_status(s, d.source_counts.get(&s.id).copied().unwrap_or(0), now, account);
                    let busy = self.refreshing.contains(&s.id);
                    let sub = if busy { (if account { tr!("cal-view-syncing") } else { tr!("cal-view-refreshing") }, false) } else { sub };
                    let shown = d.joint.as_ref().map(|j| j.contains(&s.id));
                    col = col.child(
                        self.side_row(SharedString::from(format!("ss-{}", s.id)), cal_color(t, &s.color), s.name.clone(), s.visible, Some(sub), Some(count_of(&s.id)), t)
                            .children(shown.map(|on| {
                                let id = s.id.clone();
                                // (the row under it hides the calendar)
                                div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                                    IconButton::new(SharedString::from(format!("sj-{id}")), IconName::Users)
                                        .sm()
                                        .selected(on)
                                        .tooltip(if on { tr!("cal-joint-shown") } else { tr!("cal-joint-show") })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.show_to_all(&id, cx)
                                        })),
                                )
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_source(&id, cx))),
                    );
                }
            }
            let others: Vec<&Source> = d.sources.iter().filter(|s| s.provider == folio_store::CAL_JOINT).collect();
            let mine = d.joint.as_ref().is_some_and(|j| !j.is_empty());
            if (d.joint.is_some() && !mine) || !others.is_empty() {
                col = col.child(head(tr!("cal-joint-title")));
                if others.is_empty() {
                    col = col.child(div().px(t.space_2).text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-joint-empty")));
                }
            }
            for s in others {
                let id = s.id.clone();
                let who = s.config["by"].as_str().and_then(|a| self.people.get(a)).cloned().unwrap_or_else(|| tr!("cloud-share-somebody"));
                let waits = s.last_ok_ms.is_none();
                let sub = if waits { format!("{who} · {}", tr!("cal-view-web-waits")) } else { who };
                col = col.child(
                    self.side_row(SharedString::from(format!("ss-{}", s.id)), cal_color(t, &s.color), s.name.clone(), s.visible, Some((sub, false)), Some(count_of(&s.id)), t)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_source(&id, cx))),
                );
            }
        }
        div()
            .id("cal-side")
            .flex_none()
            .w(t.sidebar_width + if tight { px(0.) } else { px(SIDE_MORE) })
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(t.border_subtle)
            .px(t.space_2)
            .py(t.space_2)
            .child(div().id("cal-side-scroll").track_scroll(&self.own.scroll).flex_1().min_h_0().overflow_y_scroll().child(col))
            .child(
                div().pt(t.space_2).child(
                    Button::new("cal-connect", tr!("cal-view-connect"))
                        .outline()
                        .icon(IconName::Link)
                        .disabled(self.locked)
                        .on_click(cx.listener(|this, _, window, cx| this.open_connect(window, cx))),
                ),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ month

    fn render_month(&self, items: &[CalItem], t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (from, to) = range_of(View::Month, self.anchor, self.week_start);
        let rows = ((to - from) / 7).max(1);
        let (ay, am) = m::ym_of(self.anchor);
        let today = Clock::now().today();
        let buckets = bucket_days(items, from, to);
        let grid_h = f32::from(self.grid.get().size.height);
        let cell_h = if grid_h > 10. { grid_h / rows as f32 } else { 120. };
        // number row 24, 1 chip = control_snug (about 20) + 2 gap
        let fit = (((cell_h - 30.) / 22.).floor() as i64).max(0) as usize;
        let drop_day = self.drag.as_ref().filter(|d| d.moved && d.kind.bar().is_none()).and_then(|d| self.target(d.pos, d.grab_min)).map(|(d, _)| d);

        let heads = div().flex().flex_none().h(t.control_sm + t.space_1).children((0..7).map(|i| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .px(if self.narrow { px(3.) } else { t.space_2 })
                .text_size(t.text_xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_faint)
                .child(m::weekdays_short()[m::column_weekday(i, self.week_start)].to_uppercase())
        }));
        let spans: Vec<(i64, i64)> = items.iter().map(|it| if m::is_multiday(it) { it.days() } else { (1, 0) }).collect();

        let mut body = div().relative().flex_1().min_h_0().flex().flex_col();
        for r in 0..rows {
            let mut row = div().relative().flex().flex_1().min_h_0();
            // Bars of events that span days: they cross the cells of this row, above the one-day chips.
            let bars = m::layout_bars(&spans, from + r * 7, 7);
            let lanes = m::lane_count(&bars).min(MAX_LANES);
            let hidden = m::hidden_bars(&bars, MAX_LANES, 7);
            for c in 0..7 {
                let day = from + r * 7 + c;
                let (y, mo, dd) = folio_core::calendar::date::civil_from_days(day);
                let _ = y;
                let in_month = (y, mo) == (ay, am);
                let list: Vec<usize> = buckets.get(&day).map(|v| v.iter().copied().filter(|&i| !m::is_multiday(&items[i])).collect()).unwrap_or_default();
                let hb = hidden[c as usize];
                let (shown, _) = month_overflow(list.len() + hb, fit.saturating_sub(lanes));
                let shown = shown.min(list.len());
                let more = list.len() + hb - shown;
                let is_today = day == today;
                let target = drop_day == Some(day);
                let num = div()
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .h(px(22.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_w(px(22.))
                            .h(px(22.))
                            .rounded(t.radius_full)
                            .text_size(t.text_xs)
                            .font_weight(if is_today { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if is_today { t.on_accent } else if in_month { t.text } else { t.text_faint })
                            .when(is_today, |d| d.bg(t.accent))
                            .child(if dd == 1 { tr!("cal-clock-compact", day = dd, month = m::months_short()[mo as usize - 1]) } else { dd.to_string() }),
                    );
                let mut cell = div()
                    .id(("cal-cell", day as usize))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(if self.narrow { px(1.) } else { t.space_1 })
                    .border_r_1()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .overflow_hidden()
                    .when(!in_month, |d| d.bg(mix(t.surface_sunken, t.surface, 0.5)))
                    .when(target, |d| d.bg(t.accent_faint))
                    .child(num)
                    .when(lanes > 0, |d| d.child(div().flex_none().h(px(LANE_PX * lanes as f32 - 2.))));
                for &i in list.iter().take(shown) {
                    cell = cell.child(self.chip(&items[i], day, t, cx));
                }
                if more > 0 {
                    cell = cell.child(
                        div()
                            .id(("cal-more", day as usize))
                            .px(if self.narrow { px(3.) } else { t.space_1_5 })
                            .h(t.control_snug)
                            .flex()
                            .items_center()
                            .rounded(t.radius_xs)
                            .text_size(t.text_xs)
                            .text_color(t.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(if self.narrow { format!("+{more}") } else { tr!("cal-view-more", n = more) })
                            .on_click(cx.listener(move |this, _, _, cx| this.open_day(day, cx))),
                    );
                }
                let cell = cell.on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if this.narrow {
                        this.open_day(day, cx); // a day of a phone's month has little room: it opens
                    } else if this.drag.is_none() {
                        this.open_composer(day, None, ev.position() - point(px(40.), px(0.)), Mode::Event, cx);
                    }
                }));
                row = row.child(cell);
            }
            for bar in self.bar_layer(items, &bars, from + r * 7, 7, t.space_1 + px(24.), t, cx) {
                row = row.child(bar);
            }
            row = row.children(self.bar_ghost(from + r * 7, 7, t.space_1 + px(24.), t));
            body = body.child(row);
        }
        let cellref = self.grid.clone();
        body = body.child(
            canvas(move |b, _, _| cellref.set(b), |_, _, _, _| {}).absolute().size_full(),
        );
        div().flex_1().min_h_0().flex().flex_col().px(if self.narrow { px(4.) } else { t.space_5 }).child(heads).child(div().flex_1().min_h_0().flex().flex_col().border_t_1().border_l_1().border_color(t.border_subtle).child(body)).into_any_element()
    }

    // ------------------------------------------------------------ week / day

    fn render_time_grid(&self, items: &[CalItem], from: i64, to: i64, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        self.grid_days.set((from, to));
        let n = (to - from) as usize;
        let clock = Clock::now();
        let today = clock.today();
        let now_min = ((clock.now_ms + clock.offset_ms).rem_euclid(86_400_000) / 60_000) as f32;
        let buckets = bucket_days(items, from, to);
        let gutter = px(52.);

        // day heads
        let stacked = self.narrow && n > 3;
        let mut heads = div().flex().flex_none().pl(gutter).border_b_1().border_color(t.border_subtle);
        for i in 0..n {
            let day = from + i as i64;
            let is_today = day == today;
            let (_, _, dd) = folio_core::calendar::date::civil_from_days(day);
            heads = heads.child(
                div()
                    .flex_1()
                    .flex()
                    .min_w_0()
                    // (a week in a phone: the day over its number, side by side they ran into each other)
                    .map(|d| if stacked { d.flex_col().h(px(46.)).gap(px(1.)).text_size(t.text_2xs) } else { d.gap(t.space_2).h(t.control_lg).text_size(t.text_sm) })
                    .items_center()
                    .justify_center()
                    .text_color(t.text_muted)
                    .child(m::weekdays_short()[folio_core::calendar::date::weekday(day) as usize].to_uppercase())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_w(px(26.))
                            .h(px(26.))
                            .rounded(t.radius_full)
                            .text_size(t.text_md)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_today { t.on_accent } else { t.text_strong })
                            .when(is_today, |d| d.bg(t.accent))
                            .child(dd.to_string()),
                    ),
            );
        }

        // Two strips above the hours: all-day events, then the tasks that have a day but no time.
        let strip_of = |label: &'static str, id: &'static str, tasks: bool, this: &Self, cx: &mut Context<Self>| -> Option<AnyElement> {
            let lists: Vec<Vec<usize>> = (0..n)
                .map(|i| {
                    let day = from + i as i64;
                    buckets
                        .get(&day)
                        .map(|v| v.iter().copied().filter(|&k| items[k].all_day && items[k].is_task() == tasks && !m::is_strip_bar(&items[k])).collect())
                        .unwrap_or_default()
                })
                .collect();
            // Events over several days are bars across the columns, in lanes above the one-day chips.
            let spans: Vec<(i64, i64)> = items.iter().map(|it| if !tasks && m::is_strip_bar(it) { it.days() } else { (1, 0) }).collect();
            let bars = m::layout_bars(&spans, from, n);
            let lanes = m::lane_count(&bars).min(MAX_LANES);
            let hidden = m::hidden_bars(&bars, MAX_LANES, n);
            if lists.iter().all(|l| l.is_empty()) && bars.is_empty() {
                return None;
            }
            let mut cells = div().relative().flex_1().min_w_0().flex();
            for (i, list) in lists.into_iter().enumerate() {
                let day = from + i as i64;
                let mut c = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(2.))
                    .pt(px(2. + LANE_PX * lanes as f32))
                    .min_h(px(26.))
                    .border_l_1()
                    .border_color(t.border_subtle);
                let (shown, _) = month_overflow(list.len() + hidden[i], 3usize.saturating_sub(lanes).max(1));
                let shown = shown.min(list.len());
                let more = list.len() + hidden[i] - shown;
                for &k in list.iter().take(shown) {
                    c = c.child(this.chip(&items[k], day, t, cx));
                }
                if more > 0 {
                    c = c.child(
                        div()
                            .id((id, day as usize))
                            .px(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.text))
                            .child(tr!("cal-view-more", n = more))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_day(day, cx))),
                    );
                }
                cells = cells.child(c);
            }
            for bar in this.bar_layer(items, &bars, from, n, px(2.), t, cx) {
                cells = cells.child(bar);
            }
            if !tasks {
                cells = cells.children(this.bar_ghost(from, n, px(2.), t));
            }
            let row = div()
                .flex()
                .flex_none()
                .border_b_1()
                .border_color(t.border_subtle)
                .child(div().flex_none().w(gutter).pr(t.space_2).pt(px(5.)).flex().justify_end().text_size(t.text_2xs).text_color(t.text_faint).whitespace_nowrap().child(label))
                .child(cells);
            Some(row.into_any_element())
        };
        let strip = strip_of(folio_i18n::tr_static!("cal-view-all-day"), "cal-strip-more", false, self, cx);
        let task_strip = if self.show_tasks { strip_of(folio_i18n::tr_static!("cal-view-tasks"), "cal-tstrip-more", true, self, cx) } else { None };

        // hour gutter and columns
        let mut gut = div().flex_none().w(gutter).relative().h(px(HOUR_PX * 24.));
        for h in 1..24 {
            gut = gut.child(
                div()
                    .absolute()
                    .top(px(HOUR_PX * h as f32 - 7.))
                    .right(t.space_2)
                    .text_size(t.text_2xs)
                    .text_color(t.text_faint)
                    .child(format!("{h:02}:00")),
            );
        }
        let drag = self.drag.as_ref().filter(|d| d.moved);
        let drop = drag.and_then(|d| self.target(d.pos, d.grab_min).map(|x| (d, x)));
        let mut colsrow = div().relative().flex().flex_1().h(px(HOUR_PX * 24.));
        for h in 1..24 {
            colsrow = colsrow.child(div().absolute().left_0().right_0().top(px(HOUR_PX * h as f32)).h_px().bg(t.border_subtle));
        }
        for i in 0..n {
            let day = from + i as i64;
            let list: Vec<usize> = buckets.get(&day).map(|v| v.iter().copied().filter(|&k| !items[k].all_day && !m::is_strip_bar(&items[k])).collect()).unwrap_or_default();
            let spans: Vec<(i64, i64)> = list
                .iter()
                .map(|&k| {
                    let it = &items[k];
                    let s = if it.start.day < day { 0 } else { i64::from(it.start.min) };
                    let e = if it.end.day > day { 1440 } else { i64::from(it.end.min) };
                    (s, e.max(s + MIN_EVENT_MIN).min(1440))
                })
                .collect();
            let placed = place_columns(&spans);
            let mut col = div()
                .id(("cal-col", day as usize))
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(HOUR_PX * 24.))
                .border_l_1()
                .border_color(t.border_subtle)
                .when(day == today, |d| d.bg(mix(t.accent_faint, t.surface, 0.35)))
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if this.drag.is_some() {
                        return;
                    }
                    let b = this.grid.get();
                    let y = f32::from(ev.position().y - b.origin.y);
                    let min = snap((y / HOUR_PX * 60.) as i64, 30).clamp(0, 23 * 60 + 30) as u32;
                    this.open_composer(day, Some(min), ev.position() - point(px(40.), px(0.)), Mode::Event, cx);
                }));
            for p in placed {
                let it = &items[list[p.idx]];
                let (s, e) = spans[p.idx];
                let col_w = 1. / p.cols as f32;
                let col_x = p.col as f32 * col_w;
                col = col.child(self.block(it, day, s, e, col_x, col_w, t, cx));
            }
            if let Some((d, (dd, Some(min)))) = drop
                && dd == day
            {
                let len = if d.kind == DragKind::Resize { 0 } else { d.item.grid_minutes() };
                if d.kind == DragKind::Move && !d.item.all_day {
                    col = col.child(
                        div()
                            .absolute()
                            .left(px(2.))
                            .right(px(2.))
                            .top(px(min as f32 / 60. * HOUR_PX))
                            .h(px((len as f32 / 60. * HOUR_PX).max(18.)))
                            .rounded(t.radius_sm)
                            .border_1()
                            .border_color(t.accent)
                            .bg(t.accent_soft)
                            .px(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_strong)
                            .child(format!("{} · {}", hm(min as u32), d.item.title)),
                    );
                } else if d.kind == DragKind::Move {
                    col = col.child(div().absolute().inset_0().bg(t.accent_faint));
                }
            }
            if day == today {
                col = col.child(
                    div().absolute().left_0().right_0().top(px(now_min / 60. * HOUR_PX)).h(px(2.)).bg(t.danger).child(
                        div().absolute().left(px(-4.)).top(px(-3.)).size(px(8.)).rounded(t.radius_full).bg(t.danger),
                    ),
                );
            }
            colsrow = colsrow.child(col);
        }
        let gridref = self.grid.clone();
        let colsrow = colsrow.child(canvas(move |b, _, _| gridref.set(b), |_, _, _, _| {}).absolute().size_full());
        if !self.scrolled {
            // Open on the working day (07:00 at the top), or a little before now when today is on screen.
            let top = if (from..to).contains(&today) { (now_min as i64 - 90).clamp(0, 16 * 60) } else { OPEN_MIN };
            self.scroll.set_offset(point(px(0.), px(-HOUR_PX * top as f32 / 60.)));
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(t.space_5)
            .child(heads)
            .children(strip)
            .children(task_strip)
            .child(
                div()
                    .id("cal-grid-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().flex().child(gut).child(colsrow)),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn block(&self, it: &CalItem, day: i64, s: i64, e: i64, x: f32, w: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let col = self.item_color(t, it);
        let top = s as f32 / 60. * HOUR_PX;
        let h = ((e - s) as f32 / 60. * HOUR_PX).max(18.);
        let dragging = self.drag.as_ref().is_some_and(|d| d.moved && d.item.key == it.key);
        let item = it.clone();
        let resizable = (it.origin == Origin::Event || (it.origin == Origin::External && it.movable())) && !it.all_day;
        let rid = it.clone();
        let tall = h > 34.;
        let inner = div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(t.radius_sm)
                    // A task with a time is a deadline, not a booked slot: dashed, as in the mockup.
                    .when(it.is_task(), |d| d.border_1().border_dashed())
                    .when(!it.is_task(), |d| d.border_l_2())
                    .border_color(col)
                    .bg(mix(col, t.surface, if it.is_task() { 0.10 } else { 0.20 }))
                    .px(t.space_1_5)
                    .py(px(2.))
                    .text_size(t.text_xs)
                    .text_color(if it.done { t.text_faint } else { t.text_strong })
                    .when(it.done, |d| d.line_through())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::MEDIUM)
                            .when(it.is_task(), |d| {
                                d.child(if it.done {
                                    Icon::new(IconName::CircleCheck).size(t.icon_xs).color(col).into_any_element()
                                } else {
                                    div().flex_none().size(px(10.)).rounded(t.radius_full).border_1().border_color(col).into_any_element()
                                })
                            })
                            .child(div().min_w_0().map(|d| if self.narrow { d.overflow_hidden() } else { d.truncate() }).child(it.title.clone())),
                    )
                    .when(tall && !(self.narrow && self.view == View::Week), |d| {
                        let when = if it.is_task() { tr!("cal-view-due-at", time = hm(it.start.min)) } else { format!("{} – {}", hm(it.start.min), hm(it.end.min)) };
                        d.child(div().text_color(t.text_muted).child(when))
                    });
        // The box keeps its absolute place; only what is inside it settles.
        let inner = self.settling(inner, it, day, t);
        let mut b = div()
            .id(SharedString::from(format!("cb-{}-{day}", it.key)))
            .absolute()
            .top(px(top))
            .h(px(h - 1.))
            .left(relative_pct(x))
            .w(relative_pct(w))
            .pr(px(2.))
            .child(inner)
            .when(dragging, |d| d.opacity(0.35))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.press(item.clone(), DragKind::Move, ev, cx);
            }));
        if resizable {
            b = b.child(
                div()
                    .id(SharedString::from(format!("cr-{}-{day}", it.key)))
                    .absolute()
                    .left_0()
                    .right(px(2.))
                    .bottom_0()
                    .h(px(10.))
                    .cursor_row_resize()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.press(rid.clone(), DragKind::Resize, ev, cx);
                    })),
            );
        }
        b.into_any_element()
    }

    // ------------------------------------------------------------ agenda

    fn render_agenda(&self, items: &[CalItem], split: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (from, to) = range_of(View::Agenda, self.anchor, self.week_start);
        let clock = Clock::now();
        let today = clock.today();
        let buckets = bucket_days(items, from, to);
        let rows = agenda_rows(&buckets, from, today);
        let now = Wall::new(today, ((clock.now_ms + clock.offset_ms).rem_euclid(86_400_000) / 60_000) as u32);
        let todays: Vec<CalItem> = buckets.get(&today).map(|v| v.iter().map(|&i| items[i].clone()).collect()).unwrap_or_default();
        let (cur, next) = now_next(&todays, now);
        let cur_key = cur.map(|i| todays[i].key.clone());
        let next_key = next.map(|i| todays[i].key.clone());

        let mut list = div().flex().flex_col().gap(t.space_1).w_full().max_w(px(760.)).pb(t.space_8);
        let od = m::overdue(items);
        if from <= today && today < to && !od.is_empty() {
            let n = od.len();
            let mut sec = div().flex().flex_col().gap(px(2.)).mb(t.space_3).child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_2)
                    .py(t.space_1)
                    .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger))
                    .child(
                        div()
                            .flex_1()
                            .text_size(t.text_sm)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.danger_text)
                            .child(tr!("cal-view-overdue", n = n)),
                    )
                    .when(!self.locked, |d| {
                        d.child(Button::new("cal-resched", tr!("cal-view-reschedule")).outline().sm().on_click(cx.listener(|this, _, _, cx| this.reschedule_overdue(cx))))
                    }),
            );
            const FEW: usize = 6;
            let shown = if self.overdue_all { n } else { n.min(FEW) };
            for (k, &i) in od.iter().take(shown).enumerate() {
                let row = self.agenda_row(&items[i], None, None, t, cx);
                sec = sec.child(slide_in(div().child(row), replay_id(SharedString::from(format!("od-{k}")), self.epoch), t, Edge::Bottom, px(4.), t.motion_base));
            }
            if n > FEW {
                let label = if self.overdue_all { tr!("cal-view-see-less") } else { tr!("cal-view-see-rest", n = n - FEW) };
                sec = sec.child(
                    folio_ui::tap("cal-od-more")
                        .px(t.space_2)
                        .py(t.space_1)
                        .text_size(t.text_xs)
                        .text_color(t.text_muted)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text))
                        .child(label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.overdue_all = !this.overdue_all;
                            cx.notify();
                        })),
                );
            }
            list = list.child(sec);
        }
        for r in rows {
            match r {
                AgendaRow::Gap(a, b) => {
                    let label = if a == b { day_short(a) } else { format!("{} – {}", day_short(a), day_short(b)) };
                    list = list.child(div().px(t.space_2).py(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-view-nothing-gap", label = label.as_str())));
                }
                AgendaRow::Day(d) => {
                    let ids = buckets.get(&d).cloned().unwrap_or_default();
                    let head = if d == today { tr!("cal-view-today-head", date = day_title(d)) } else if d == today + 1 { tr!("cal-view-tomorrow-head", date = day_title(d)) } else { day_title(d) };
                    let sel = split && d == self.agenda_sel;
                    let hover = t.surface_hover;
                    let mut sec = div().flex().flex_col().gap(px(2.)).mb(t.space_3).child(
                        div()
                            .id(("ag-day", d as usize))
                            .flex()
                            .items_center()
                            .px(t.space_2)
                            .py(t.space_1)
                            .rounded(t.radius_md)
                            .text_size(t.text_sm)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if d == today { t.accent_text } else { t.text_strong })
                            .when(sel, |e| e.bg(t.accent_faint))
                            .when(split && !sel, |e| e.cursor_pointer().hover(move |s| s.bg(hover)))
                            .child(head)
                            .when(split, |e| {
                                e.on_click(cx.listener(move |this, _, _, cx| {
                                    this.agenda_sel = d;
                                    this.scrolled = false;
                                    this.grid.set(Bounds::default());
                                    cx.notify();
                                }))
                            }),
                    );
                    if ids.is_empty() {
                        sec = sec.child(div().px(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(tr!("cal-view-nothing-planned")));
                    }
                    for &i in &ids {
                        let it = &items[i];
                        let tag = if d == today && Some(&it.key) == cur_key.as_ref() {
                            Some(folio_i18n::tr_static!("cal-view-tag-now"))
                        } else if d == today && Some(&it.key) == next_key.as_ref() {
                            Some(folio_i18n::tr_static!("cal-view-tag-next"))
                        } else {
                            None
                        };
                        sec = sec.child(self.agenda_row(it, tag, Some(d), t, cx));
                    }
                    list = list.child(sec);
                }
            }
        }
        div()
            .id("cal-agenda")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px(t.space_5)
            .pt(t.space_2)
            .child(list)
            .into_any_element()
    }

    /// `day`: the day of the agenda the row sits under (an event over several days has a row per day).
    fn agenda_row(&self, it: &CalItem, tag: Option<&'static str>, day: Option<i64>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let col = self.item_color(t, it);
        let item = it.clone();
        let span_day = day.and_then(|d| m::day_of_span(it, d));
        let (first_day, last_day) = it.days();
        let when = if it.all_day {
            tr!("cal-view-all-day")
        } else {
            match day {
                // A timed event over several days: starts on the first, ends on the last, whole days between.
                Some(d) if span_day.is_some() && d == first_day => tr!("cal-view-from-time", time = hm(it.start.min)),
                Some(d) if span_day.is_some() && d == last_day => tr!("cal-view-until-time", time = hm(it.end.min)),
                Some(_) if span_day.is_some() => tr!("cal-view-all-day"),
                _ => format!("{} – {}", hm(it.start.min), hm(it.end.min)),
            }
        };
        let sub = [span_day, (!it.sub.is_empty()).then(|| it.sub.clone())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let hover = t.surface_hover;
        div()
            .id(SharedString::from(format!("ar-{}", it.key)))
            .flex()
            .items_center()
            .gap(t.space_3)
            .min_h(t.control_lg)
            .px(t.space_2)
            .rounded(t.radius_md)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(div().flex_none().w(if t.phone.is_some() { px(88.) } else { px(104.) }).text_size(t.text_sm).text_color(t.text_muted).child(when))
            .child(div().flex_none().w(px(3.)).h(px(22.)).rounded(t.radius_full).bg(col))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(t.text_md).text_color(if it.done { t.text_faint } else { t.text_strong }).when(it.done, |d| d.line_through()).child(it.title.clone()))
                    .when(!sub.is_empty(), |d| d.child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(sub))),
            )
            .children(tag.map(|s| StatusChip::new(s).tone(if s == folio_i18n::tr_static!("cal-view-tag-now") { Tone::Accent } else { Tone::Neutral })))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.open_detail(item.clone(), ev.position(), cx)))
            .into_any_element()
    }

    // ------------------------------------------------------------ cards

    fn render_detail(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let it = self.detail.clone()?;
        let col = self.item_color(t, &it);
        let when = if it.all_day {
            let (a, b) = it.days();
            if a == b { day_title(a) } else { format!("{} – {}", day_short(a), day_short(b)) }
        } else {
            format!("{} · {} – {}", day_title(it.start.day), hm(it.start.min), hm(it.end.min))
        };
        let origin_label = match it.origin {
            Origin::Task => tr!("cal-view-page-task"),
            Origin::Event => self.data.as_ref().and_then(|d| d.calendars.iter().find(|c| c.id == it.group)).map(|c| c.name.clone()).unwrap_or_default(),
            Origin::External => {
                let mut name = self.data.as_ref().and_then(|d| d.sources.iter().find(|s| s.id == it.group)).map(|s| s.name.clone()).unwrap_or_default();
                if let Some((head, _)) = self.data.as_ref().and_then(|d| d.accounts.iter().find(|(_, ids)| ids.contains(&it.group))) {
                    name = format!("{name} · {head}");
                }
                match &it.sync {
                    _ if !it.editable => tr!("cal-view-read-only", name = name.as_str()),
                    folio_core::calendar::SyncStatus::Pending => tr!("cal-view-not-sent", name = name.as_str()),
                    folio_core::calendar::SyncStatus::Failed(_) => tr!("cal-view-send-failed", name = name.as_str()),
                    _ => name,
                }
            }
        };
        let mut actions = div().flex().flex_wrap().items_center().gap(t.space_2).pt(t.space_1);
        if let Some(j) = it.join.clone() {
            actions = actions.child(
                Button::new("cd-join", tr!("cal-view-join", service = j.kind.name()))
                    .sm()
                    .brand(join_color(j.kind))
                    .icon(join_icon(j.kind))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        crate::kinds::open_url(cx, &j.url);
                        this.close_detail(cx);
                    })),
            );
        }
        // Meetings from the calendar (`cal_meet.rs`): record it in one gesture, or open its notes.
        let mut notes_row = None;
        if let Some(ev) = self.event_ref(&it).filter(|e| !e.all_day && !self.locked) {
            let links = crate::cal_meet::links(cx);
            let note = links.notes.find(&ev).cloned();
            let this_one = links.recording.as_deref() == Some(ev.key().as_str());
            let open_notes = |id: &'static str, page: String, cx: &mut Context<Self>| {
                Button::new(id, tr!("cal-view-open-notes")).outline().sm().icon(IconName::FileText).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_detail(cx);
                    cx.emit(CalEvent::OpenMeetingNotes { page_id: page.clone() });
                }))
            };
            match note {
                // recorded (or recording now): its notes take the place of the button
                Some(n) if n.recorded || this_one => actions = actions.child(open_notes("cd-notes", n.page_id, cx)),
                note => {
                    let join = ev.join.is_some();
                    let label = if join { tr!("cal-view-join-record") } else { tr!("cal-view-record-meeting") };
                    let b = Button::new("cd-rec", label).sm().icon(IconName::Mic).disabled(links.busy);
                    let b = if join { b.outline() } else { b.primary() };
                    let b = if links.busy { b.tooltip(tr!("cal-view-recording-busy")) } else { b.tooltip(if join { tr!("cal-view-join-record-tip") } else { tr!("cal-view-record-tip") }) };
                    let ev2 = ev.clone();
                    actions = actions.child(b.on_click(cx.listener(move |this, _, _, cx| {
                        this.close_detail(cx);
                        cx.emit(CalEvent::RecordMeeting { event: ev2.clone(), join });
                    })));
                    if links.quill && { let c = crate::clock::Clock::now(); ev.start > Wall::from_ms(c.now_ms + c.offset_ms) } {
                        actions = actions.child(Button::new("cd-prep", tr!("cal-meet-prepare")).outline().sm().icon(IconName::Quill).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_detail(cx);
                            cx.emit(CalEvent::PrepareMeeting { event: ev.clone() });
                        })));
                    }
                    // prepared before it starts: its notes too
                    if let Some(n) = note {
                        notes_row = Some(open_notes("cd-notes", n.page_id, cx));
                    }
                }
            }
        }
        match it.origin {
            Origin::Task => {
                let (a, b) = (it.clone(), it.clone());
                actions = actions
                    .child(Button::new("cd-done", if it.done { tr!("cal-view-reopen") } else { tr!("cal-view-complete") }).primary().sm().on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_task(&a, cx);
                        this.close_detail(cx);
                    })))
                    .child(Button::new("cd-open", tr!("cal-view-open-page")).outline().sm().on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = &b.task {
                            cx.emit(CalEvent::OpenPage { page_id: t.page_id.clone(), block_id: t.block_id.clone() });
                        }
                        this.close_detail(cx);
                    })));
            }
            Origin::Event | Origin::External if !self.locked && it.editable => {
                let (a, b) = (it.clone(), it.clone());
                actions = actions
                    .child(Button::new("cd-edit", tr!("common-edit")).outline().sm().on_click(cx.listener(move |this, _, window, cx| this.open_sheet_for(&a, window, cx))))
                    .child(Button::new("cd-del", tr!("common-delete")).danger().sm().on_click(cx.listener(move |this, _, _, cx| {
                        if b.recurring {
                            this.delete_occurrence(&b, cx);
                        } else if b.origin == Origin::External {
                            this.close_detail(cx);
                            let (src, id, msg) = (b.group.clone(), b.id.clone(), tr!("cal-view-deleted-event", title = b.title.as_str()));
                            this.change_account(src.clone(), msg, move |w| {
                                crate::cal_accounts::local_change(w, &src, folio_core::calendar::WriteOp::Delete { id, etag: None, scope: folio_core::calendar::SeriesScope::All })
                            }, cx);
                        } else {
                            this.delete_event(b.id.clone(), cx);
                        }
                    })));
            }
            _ => {}
        }
        let card = div()
            .id("cal-detail")
            .occlude()
            .w(px(300.))
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2)
                    .child(div().flex_none().mt(px(5.)).size(px(10.)).rounded(t.radius_full).bg(col))
                    .child(div().flex_1().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(it.title.clone())),
            )
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(when))
            .when(!it.location.is_empty(), |d| d.child(div().text_size(t.text_sm).text_color(t.text_muted).child(it.location.clone())))
            .when(!it.sub.is_empty() && it.origin == Origin::Task, |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(it.sub.clone())))
            .when(!it.notes.is_empty(), |d| d.child(div().max_h(px(120.)).overflow_hidden().text_size(t.text_sm).text_color(t.text).child(it.notes.clone())))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(origin_label))
            .child(actions)
            .children(notes_row.map(|b| div().flex().child(b)));
        floating_presence(
            self.detail_pos,
            card,
            &self.detail_presence,
            {
                let me = cx.entity();
                move |_, cx| me.update(cx, |this, cx| this.close_detail(cx))
            },
            cx,
        )
    }

    fn render_composer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.composer.clone()?;
        let card = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(c);
        floating_presence(self.composer_pos, card, &self.composer_presence, { let me = cx.entity(); move |_, cx| me.update(cx, |this, cx| this.close_composer(cx)) }, cx)
    }

    fn render_connect(&self) -> Option<AnyElement> {
        if !self.connect_presence.mounted() {
            return None;
        }
        let d = self.connect.clone()?;
        Some(div().absolute().top_0().left_0().size_full().child(d).into_any_element())
    }

    fn render_body(&self, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.data.is_none() {
            return match &self.error {
                Some(e) => div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        EmptyState::new(IconName::CircleX, tr!("cal-view-read-failed"))
                            .description(e.clone())
                            .action(Button::new("cal-retry", tr!("common-retry")).outline().on_click(cx.listener(|this, _, _, cx| this.reload(cx)))),
                    )
                    .into_any_element(),
                None => self.render_skeleton(t),
            };
        }
        let items = self.visible_items();
        let wide = t.plain_width(window.viewport_size().width) >= SPLIT_W;
        let v = self.view;
        let body = match v {
            View::Month => self.render_month(&items, t, cx),
            View::Week | View::Day => {
                let (from, to) = range_of(v, self.anchor, self.week_start);
                self.render_time_grid(&items, from, to, t, cx)
            }
            View::Agenda if wide && !self.locked => {
                // The list, and the chosen day as a grid beside it.
                let sel = self.agenda_sel;
                let grid = self.render_time_grid(&items, sel, sel + 1, t, cx);
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().flex().flex_col().child(self.render_agenda(&items, true, t, cx)))
                    .child(
                        div()
                            .flex_none()
                            .w(relative_pct(0.42))
                            .h_full()
                            .flex()
                            .flex_col()
                            .border_l_1()
                            .border_color(t.border_subtle)
                            .child(
                                div()
                                    .px(t.space_5)
                                    .pt(t.space_2)
                                    .pb(t.space_1)
                                    .font_family(t.serif.clone())
                                    .text_size(t.text_lg)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_strong)
                                    .child(day_title(sel)),
                            )
                            .child(slide_in(div().flex_1().min_h_0().flex().flex_col().child(grid), replay_id("cal-agday", sel as usize), t, Edge::Bottom, px(6.), t.motion_base)),
                    )
                    .into_any_element()
            }
            View::Agenda => self.render_agenda(&items, false, t, cx),
        };
        // A new view fades in; a new period slides in from the side it comes from.
        let id = replay_id("cal-body", self.epoch);
        let holder = div().flex_1().min_h_0().flex().flex_col().child(body);
        let body = match self.dir {
            d if d > 0 => slide_in(holder, id, t, Edge::Right, px(24.), t.motion_slow).into_any_element(),
            d if d < 0 => slide_in(holder, id, t, Edge::Left, px(24.), t.motion_slow).into_any_element(),
            _ => fade_in(holder, id, t).into_any_element(),
        };
        let empty = items.is_empty() && !self.loading && self.data.as_ref().is_some_and(|d| d.sources.is_empty());
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
            .when(empty && !self.locked, |d| {
                d.child(
                    div().absolute().bottom(t.space_6).left_0().right_0().flex().justify_center().child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_3)
                            .px(t.space_4)
                            .py(t.space_2_5)
                            .rounded(t.radius_lg)
                            .bg(t.surface_raised)
                            .border_1()
                            .border_color(t.border)
                            .shadow_md()
                            .text_size(t.text_sm)
                            .text_color(t.text_muted)
                            .child(tr!("cal-view-empty-period"))
                            .child(Button::new("cal-empty-connect", tr!("cal-view-connect")).outline().sm().on_click(cx.listener(|this, _, window, cx| this.open_connect(window, cx)))),
                    ),
                )
            })
            .when(self.loading && self.data.is_some(), |d| {
                d.child(div().absolute().top(t.space_1).right(t.space_6).text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-view-refreshing")))
            })
            .children(self.first_sync_bar(t))
            .into_any_element()
    }

    /// A thin bar while a subscription that has never been read is downloading for the first time.
    fn first_sync_bar(&self, t: &Tokens) -> Option<AnyElement> {
        let d = self.data.as_ref()?;
        let first: Vec<&str> = d.sources.iter().filter(|s| s.last_ok_ms.is_none() && self.refreshing.contains(&s.id)).map(|s| s.name.as_str()).collect();
        let name = first.first()?;
        let label = if first.len() == 1 { tr!("cal-view-first-sync-one", name = *name) } else { tr!("cal-view-first-sync-many", n = first.len()) };
        Some(
            div()
                .absolute()
                .top_0()
                .left(t.space_5)
                .right(t.space_5)
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(folio_ui::motion::pulse(div().h(px(2.)).w_full().rounded(t.radius_full).bg(t.accent), "cal-sync-bar", t, 0.25))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(label))
                .into_any_element(),
        )
    }

    /// The month's shape, faint and breathing, while the first read is under way.
    fn render_skeleton(&self, t: &Tokens) -> AnyElement {
        let mut body = div().flex_1().min_h_0().flex().flex_col().border_t_1().border_l_1().border_color(t.border_subtle);
        for r in 0..5 {
            let mut row = div().flex().flex_1().min_h_0();
            for c in 0..7 {
                let mut cell = div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).p(t.space_1_5).border_r_1().border_b_1().border_color(t.border_subtle);
                cell = cell.child(div().w(px(16.)).h(px(10.)).rounded(t.radius_xs).bg(t.surface_hover));
                // A few bars of different widths so it reads as a month with things in it.
                if (r * 7 + c) % 3 != 1 {
                    cell = cell.child(div().w(relative_pct(0.5 + ((r * 7 + c) % 4) as f32 * 0.1)).h(px(12.)).rounded(t.radius_xs).bg(t.surface_hover));
                }
                if (r + c) % 4 == 0 {
                    cell = cell.child(div().w(relative_pct(0.6)).h(px(12.)).rounded(t.radius_xs).bg(t.surface_hover));
                }
                row = row.child(cell);
            }
            body = body.child(row);
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(t.space_5)
            .pb(t.space_3)
            .child(div().h(t.control_sm + t.space_1))
            .child(folio_ui::motion::pulse(body, "cal-skeleton", t, 0.45))
            .into_any_element()
    }
}

fn relative_pct(f: f32) -> gpui::DefiniteLength {
    gpui::relative(f)
}

impl Render for CalendarScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if matches!(self.view, View::Week | View::Day) && !self.scrolled && self.grid.get().size.height > px(1.) {
            self.scrolled = true;
        }
        let room = t.plain_width(window.viewport_size().width);
        self.narrow = room < NARROW;
        let tight = room < 1060.;
        if !self.focus.contains_focused(window, cx) && !self.composer_presence.is_open() && !self.connect_presence.is_open() && !self.edit.busy() && window.focused(cx).is_none() {
            // Nothing has the keyboard: the calendar takes it, so its shortcuts work from the first moment.
            window.focus(&self.focus, cx);
        }
        let side = (self.side_open && !self.narrow).then(|| self.render_side(&t, tight, cx));
        let compact = room < 1400.;
        let header = self.render_header(&t, compact, tight, cx);
        let body = self.render_body(&t, window, cx);
        let conflict = self.render_conflict(&t, cx);
        let detail = self.render_detail(&t, cx);
        let composer = self.render_composer(cx);
        let connect = self.render_connect();
        if let Some((data, cal)) = self.edit.queued.take() {
            // «Más opciones» from the composer (it has no window to open the sheet with).
            self.open_new_sheet(data, Some(cal), window, cx);
        }
        let sheet = self.render_sheet();
        let scope = self.render_scope(&t, cx);
        let cal_menu = self.render_cal_menu(&t, cx);
        div()
            .id("calendar-screen")
            .relative()
            .size_full()
            .flex()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.key_down(ev, window, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.drag_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, window, cx| this.drag_end(ev, window, cx)))
            .children(side)
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(header).children(conflict).child(body))
            .children(detail)
            .children(composer)
            .children(connect)
            .children(cal_menu)
            .children(sheet)
            .children(scope)
    }
}

/// The colour of the service a meeting link opens (darkened where white text would not read).
pub(crate) fn join_color(kind: fc::JoinKind) -> gpui::Hsla {
    gpui::rgb(match kind {
        fc::JoinKind::Teams => 0x5B5FC7,
        fc::JoinKind::Zoom => 0x0B5CFF,
        fc::JoinKind::Meet => 0x188038,
        fc::JoinKind::Webex => 0x0A6E8F,
        fc::JoinKind::Jitsi => 0x1D76BA,
    })
    .into()
}

pub(crate) fn join_icon(kind: fc::JoinKind) -> IconName {
    match kind {
        fc::JoinKind::Teams => IconName::BrandTeams,
        fc::JoinKind::Zoom => IconName::BrandZoom,
        fc::JoinKind::Meet => IconName::BrandMeet,
        fc::JoinKind::Webex => IconName::BrandWebex,
        fc::JoinKind::Jitsi => IconName::Video,
    }
}
