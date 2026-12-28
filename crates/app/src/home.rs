//! The Home screen ("Inicio"): the landscape with the greeting and the day in one sentence
//! (`home_hero.rs`), today as one thread of events and tasks by hour, the next days, the notes to go
//! back to, a month calendar and quick capture. It only shows data; the app (`screens.rs`) loads it
//! and performs what the view asks for through `HomeEvent`.

#[path = "home/more.rs"]
pub mod more;
#[path = "home/parts.rs"]
pub mod parts;
#[path = "home/weather.rs"]
pub mod weather;

use std::collections::{BTreeMap, HashMap, HashSet};

use folio_store::queries::days_from_civil;
use folio_store::{RecentPage, TaskItem, TaskPriority};
use folio_ui::hero::{Landscape, Look};
use folio_ui::motion::{Edge, blend, replay_id, slide_in, stagger, tween_bool};
use folio_ui::prelude::*;
use folio_ui::surfaces::EmptyState;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, FontWeight, Hsla, IntoElement, ParentElement, Render, ScrollHandle, SharedString, Styled,
    Subscription, Window, canvas, div, prelude::*, relative,
};

use crate::cal_home::{AGENDA_ROWS, AgendaRow};
use crate::cal_model::{hm, task_item};
use crate::calendar_view::{cal_color, join_color, join_icon};
use crate::capture::{CaptureEvent, CaptureField, NewTask};
use crate::clock::{Clock, compact_date, due_label, parse_iso, relative as relative_time, step_month};
use crate::home_header::{HeaderEvent, HomeHeader, HomeHeaderPrefs};
use crate::home_hero::{DayCounts, Target, tabbable};
use crate::overview::{HomeData, HomeRequest, TODAY_TASKS, TODAY_WINDOW_DAYS};
use crate::tasks::rich;
use parts::{HomePart, HomeParts, Shelf};

pub enum HomeEvent {
    Weather(weather::WeatherPrefs),
    /// Open a page (`new_tab`: in a tab of its own), optionally at a block.
    OpenPage { page_id: String, new_tab: bool, block: Option<String> },
    NewNote,
    /// The checkbox of a task was clicked.
    ToggleTask(TaskItem),
    /// A line typed in the quick-capture task field.
    AddTask(NewTask),
    /// The calendar month or day changed: the app reloads Home data.
    Refresh,
    ShowTasks,
    /// No control of Home asks for it since the figures went away; the app still answers it.
    #[allow(dead_code)]
    ShowMeetings,
    ShowCalendar,
    /// An event (or timed task) was clicked: open the calendar on its day with
    /// its detail card (`key` is the calendar item's key).
    OpenEvent { day: i64, key: String },
    /// A line typed in the quick-capture event field.
    AddEvent(crate::cal_composer::EventDraft),
    /// The head of Home was changed: keep it.
    Header(HomeHeaderPrefs),
    /// Its parts were chosen or moved.
    Parts(HomeParts),
    /// Something went wrong with its picture.
    HeaderFailed(&'static str),
    /// Something of the app was asked for.
    Go(more::HomeGo),
    /// Columns and clock.
    Look(more::HomeLook),
}

pub struct HomeView {
    header: Entity<HomeHeader>,
    _header_sub: Subscription,
    scroll: ScrollHandle,
    data: Option<HomeData>,
    open_tasks: i64,
    clock: Clock,
    year: i32,
    month: u32,
    selected_day: Option<i64>,
    /// Weekday the calendar week starts on (0 Monday, 5 Saturday, 6 Sunday).
    week_start: u32,
    adding: bool,
    quick: Option<Entity<CaptureField>>,
    _quick_sub: Option<Subscription>,
    adding_event: bool,
    quick_event: Option<Entity<CaptureField>>,
    _quick_event_sub: Option<Subscription>,
    /// Where the open quick line is drawn: under the button that opened it.
    slot: Slot,
    /// Tasks completed while Home is on screen: they stay, struck, though the loader drops them.
    done: Vec<TaskItem>,
    /// Order in which tasks were first listed, so completing one does not move it.
    rank: HashMap<String, usize>,
    hovered_note: Option<String>,
    /// One column: there is no room for the calendar beside the day.
    narrow: bool,
    /// «Personalizar Inicio» is open.
    arranging: bool,
    shelf: Shelf,
    /// It draws again with what sounds.
    _music: Option<Subscription>,
    weather: Option<(Entity<weather::WeatherPart>, Subscription)>,
    /// The next look of the clock.
    tick: Option<gpui::Task<()>>,
    /// Bumped whenever the screen is shown, so the entrance plays again.
    epoch: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Today,
    Capture,
}

/// A line of a day.
#[derive(Clone, Debug)]
enum Entry {
    /// An event, or a timed task the task list did not bring.
    Event(AgendaRow),
    /// A task, with its hour when it has one on that day.
    Task { item: TaskItem, min: Option<u32> },
}

/// What Home lists, in order.
#[derive(Debug, Default)]
struct Plan {
    today: Vec<Entry>,
    next: Vec<(i64, Vec<Entry>)>,
    /// Open tasks shown because none has a date in the window.
    loose: Vec<TaskItem>,
    counts: DayCounts,
}

fn due_day(t: &TaskItem) -> Option<i64> {
    t.due.as_deref().and_then(parse_iso)
}

/// Merge events and tasks by day and hour. `done` are tasks completed on this screen; `rank` keeps the
/// order of those without an hour.
fn plan(d: &HomeData, done: &[TaskItem], rank: &HashMap<String, usize>, today: i64) -> Plan {
    let mut p = Plan::default();
    let mut days: BTreeMap<i64, Vec<Entry>> = BTreeMap::new();
    let loaded: HashSet<&str> = d.today_tasks.iter().map(|t| t.block_id.as_str()).collect();
    let tasks: Vec<&TaskItem> = d.today_tasks.iter().chain(done.iter().filter(|t| !loaded.contains(t.block_id.as_str()))).collect();
    let listed: HashSet<String> = tasks.iter().map(|t| format!("task:{}", t.block_id)).collect();
    for t in tasks {
        let Some(due) = due_day(t).filter(|d| *d <= today + TODAY_WINDOW_DAYS) else {
            p.loose.push(t.clone());
            continue;
        };
        // The hour of an overdue task belongs to another day.
        let min = task_item(t, today).filter(|i| !i.all_day && due >= today).map(|i| i.start.min);
        days.entry(due.max(today)).or_default().push(Entry::Task { item: t.clone(), min });
    }
    for r in d.agenda.iter().filter(|r| !listed.contains(&r.key)) {
        days.entry(r.day).or_default().push(Entry::Event(r.clone()));
    }
    let place = |id: &str| rank.get(id).copied().unwrap_or(usize::MAX);
    for v in days.values_mut() {
        // Whole-day events, then by hour (events first), then tasks without one, the oldest first.
        v.sort_by_key(|e| match e {
            Entry::Event(r) => (u8::from(r.start_min.is_some()), i64::from(r.start_min.unwrap_or(0)), 0, 0),
            Entry::Task { min: Some(m), item } => (1, i64::from(*m), 1, place(&item.block_id)),
            Entry::Task { min: None, item } => (2, due_day(item).unwrap_or(today), 1, place(&item.block_id)),
        });
    }
    p.loose.sort_by_key(|t| place(&t.block_id));
    p.today = days.remove(&today).unwrap_or_default();
    p.next = days.into_iter().collect();

    let c = &mut p.counts;
    for e in &p.today {
        match e {
            Entry::Task { item, .. } if item.done => c.done += 1,
            Entry::Task { .. } => c.tasks += 1,
            Entry::Event(r) if r.task => c.tasks += 1,
            Entry::Event(r) if r.past => c.past += 1,
            Entry::Event(_) => c.events += 1,
        }
    }
    // The loader stops at a limit: when all it brought is for today there may be more.
    c.tasks_more = c.tasks > 1 && d.today_tasks.len() >= TODAY_TASKS && d.today_tasks.iter().all(|t| due_day(t).is_some_and(|d| d <= today));
    c.events_more = c.events > 1 && d.agenda.len() >= AGENDA_ROWS && d.agenda.iter().all(|r| r.day == today);
    p
}

/// A stable number for a page, to choose the piece of landscape of its cover.
fn seed(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

impl EventEmitter<HomeEvent> for HomeView {}

fn title_or_untitled(t: &str) -> SharedString {
    if t.trim().is_empty() { folio_i18n::tr!("common-untitled").into() } else { t.to_string().into() }
}

impl HomeView {
    /// Nothing is scrolled.
    pub(crate) fn at_top(&self) -> bool {
        self.scroll.offset().y > gpui::px(-1.)
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        let clock = Clock::now();
        let (y, m, _) = folio_store::queries::civil_from_days(clock.today());
        let header = cx.new(HomeHeader::new);
        let sub = cx.subscribe(&header, |this: &mut Self, _, ev: &HeaderEvent, cx| {
            cx.emit(match ev {
                HeaderEvent::Link(Target::Tasks) => HomeEvent::ShowTasks,
                HeaderEvent::Link(Target::Events) => HomeEvent::ShowCalendar,
                HeaderEvent::Arrange => return this.arrange(true, cx),
                HeaderEvent::Save(h) => HomeEvent::Header(h.clone()),
                HeaderEvent::Failed(m) => HomeEvent::HeaderFailed(m),
            });
            // (the covers of the notes follow it)
            cx.notify();
        });
        Self {
            header,
            _header_sub: sub,
            scroll: ScrollHandle::new(),
            data: None,
            open_tasks: 0,
            clock,
            year: y as i32,
            month: m,
            selected_day: None,
            week_start: 0,
            adding: false,
            quick: None,
            _quick_sub: None,
            adding_event: false,
            quick_event: None,
            _quick_event_sub: None,
            slot: Slot::Capture,
            done: Vec::new(),
            rank: HashMap::new(),
            hovered_note: None,
            narrow: false,
            arranging: false,
            shelf: Shelf::default(),
            _music: None,
            weather: None,
            tick: None,
            epoch: 0,
        }
    }

    /// What the calendar currently shows (the app passes it to the loader).
    pub fn request(&self, cx: &gpui::App) -> HomeRequest {
        let parts = parts::current(cx).0;
        let on = |p| parts.contains(&p);
        let lists = more::Wanted { repeats: on(HomePart::Repeats), bookmarks: on(HomePart::Bookmarks), databases: on(HomePart::Databases) };
        HomeRequest { year: self.year, month: self.month, selected_day: self.selected_day, lists }
    }

    /// The week start before the first draw (no notification needed).
    pub fn start_week_on(&mut self, first: u32) {
        self.week_start = first;
    }

    /// The «La semana empieza en» setting.
    pub fn set_week_start(&mut self, first: u32, cx: &mut Context<Self>) {
        if self.week_start != first {
            self.week_start = first;
            cx.notify();
        }
    }

    /// Show the head with «Personalizar» open.
    pub fn customise(&mut self, cx: &mut Context<Self>) {
        self.scroll.set_offset(Default::default());
        self.header.update(cx, |h, cx| h.customise(cx));
        cx.notify();
    }

    pub fn show_again(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.arranging = false;
        self.forget_done();
        let clock = Clock::now();
        // Midnight passed while the app was open: follow the new today.
        if clock.today() != self.clock.today() {
            let (y, m, _) = folio_store::queries::civil_from_days(clock.today());
            self.year = y as i32;
            self.month = m;
        }
        self.clock = clock;
        cx.notify();
    }

    /// What was completed on a previous visit is not shown again.
    fn forget_done(&mut self) {
        if let Some(d) = &mut self.data {
            d.today_tasks.retain(|t| !t.done);
        }
        self.done.clear();
        self.rank.clear();
        self.hovered_note = None;
        self.rank_tasks();
    }

    fn rank_tasks(&mut self) {
        for t in self.data.iter().flat_map(|d| &d.today_tasks) {
            let next = self.rank.len();
            self.rank.entry(t.block_id.clone()).or_insert(next);
        }
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.data = None;
        self.forget_done();
        self.selected_day = None;
        self.adding = false;
        self.adding_event = false;
        cx.notify();
    }

    pub fn set_data(&mut self, data: HomeData, open_tasks: i64, clock: Clock, cx: &mut Context<Self>) {
        // Open again (from its page, say): the loaded one counts.
        self.done.retain(|t| !data.today_tasks.iter().any(|o| o.block_id == t.block_id));
        self.data = Some(data);
        self.rank_tasks();
        self.open_tasks = open_tasks;
        self.clock = clock;
        cx.notify();
    }

    fn open(&mut self, page_id: &str, ev: &ClickEvent, cx: &mut Context<Self>) {
        let new_tab = ev.modifiers().control || ev.modifiers().platform || ev.is_middle_click();
        cx.emit(HomeEvent::OpenPage { page_id: page_id.to_string(), new_tab, block: None });
    }

    /// Open the quick event line where `slot` says (the task line closes).
    fn begin_add_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_event = true;
        self.adding = false;
        if self.quick_event.is_none() {
            let field = cx.new(|cx| CaptureField::for_events("home-quick-event", folio_i18n::tr!("shell-home-new-event-placeholder"), window, cx));
            let sub = cx.subscribe_in(&field, window, |this, _, ev: &CaptureEvent, _, cx| match ev {
                CaptureEvent::Event(draft) => {
                    this.adding_event = false;
                    cx.emit(HomeEvent::AddEvent(draft.clone()));
                    cx.notify();
                }
                CaptureEvent::Escape => {
                    this.adding_event = false;
                    cx.notify();
                }
                CaptureEvent::Submit(_) => {}
            });
            self.quick_event = Some(field);
            self._quick_event_sub = Some(sub);
        }
        if let Some(f) = &self.quick_event {
            f.update(cx, |f, cx| {
                f.clear(window, cx);
                f.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn begin_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = true;
        self.adding_event = false;
        if self.quick.is_none() {
            let field = cx.new(|cx| CaptureField::new("home-quick-task", folio_i18n::tr!("shell-home-new-task-placeholder"), window, cx));
            let sub = cx.subscribe_in(&field, window, |this, _, ev: &CaptureEvent, _, cx| match ev {
                CaptureEvent::Submit(task) => cx.emit(HomeEvent::AddTask(task.clone())),
                CaptureEvent::Escape => {
                    this.adding = false;
                    cx.notify();
                }
                CaptureEvent::Event(_) => {}
            });
            self.quick = Some(field);
            self._quick_sub = Some(sub);
        }
        if let Some(f) = &self.quick {
            f.update(cx, |f, cx| {
                f.clear(window, cx);
                f.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn set_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        (self.year, self.month) = step_month(self.year, self.month, delta);
        cx.emit(HomeEvent::Refresh);
        cx.notify();
    }

    fn pick_day(&mut self, dom: u32, cx: &mut Context<Self>) {
        let day = days_from_civil(self.year as i64, self.month as i64, dom as i64);
        self.selected_day = if self.selected_day == Some(day) { None } else { Some(day) };
        cx.emit(HomeEvent::Refresh);
        cx.notify();
    }

    // -- pieces ----------------------------------------------------------------------------

    fn toggle_task(&mut self, mut item: TaskItem, cx: &mut Context<Self>) {
        item.done = !item.done;
        // The row flips at once; the write and the reload follow through the app. A completed task is
        // no longer in what the loader returns: it stays here, struck, until Home is shown again.
        self.done.retain(|t| t.block_id != item.block_id);
        if item.done {
            self.done.push(item.clone());
        }
        if let Some(d) = &mut self.data {
            match d.today_tasks.iter_mut().find(|t| t.block_id == item.block_id) {
                Some(t) => t.done = item.done,
                None if !item.done => d.today_tasks.push(item.clone()),
                None => {}
            }
        }
        self.open_tasks += if item.done { -1 } else { 1 };
        cx.emit(HomeEvent::ToggleTask(item));
        cx.notify();
    }

    fn heading(&self, text: impl Into<SharedString>, t: &Tokens) -> gpui::Div {
        div()
            .h(t.control_md)
            .flex()
            .items_center()
            .gap(t.space_1)
            .font_family(t.title_family())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(t.text_brand)
            .text_color(t.text_strong)
            .child(text.into())
    }

    /// Heading of a day of «Próximos días»: Mañana or «Lun 14 dic».
    fn day_heading(&self, day: i64) -> String {
        let today = self.clock.today();
        if day - today == 1 {
             return folio_i18n::tr!("common-tomorrow");
        }
        let wd = {
            let short = folio_i18n::tr_in(folio_i18n::lang(), &format!("common-weekday-short-{}", crate::clock::weekday(day) + 1), None);
            let mut c = short.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        };
        format!("{wd} {}", compact_date(day, folio_store::queries::civil_from_days(today).0))
    }

    /// The frame every line of the day shares: its hour, the dot on the thread, and what it is.
    /// `i` of `n`: the thread starts at the first dot and ends at the last.
    fn line(&self, at: Option<u32>, color: Hsla, (i, n): (usize, usize), body: AnyElement, t: &Tokens) -> AnyElement {
        div()
            .flex()
            .min_h(t.control_lg + t.space_2)
            .child(
                div()
                    .flex_none()
                    .w(t.space_10 + t.space_2)
                    .pt(t.space_2_5)
                    .text_size(t.text_meta)
                    .text_color(t.text_faint)
                    .children(at.map(hm)),
            )
            .child(
                div()
                    .flex_none()
                    .relative()
                    .w(t.space_5)
                    .when(n > 1, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(t.space_1)
                                .w_px()
                                .bg(t.border)
                                .map(|l| if i == 0 { l.top(t.space_5) } else { l.top_0() })
                                .map(|l| if i + 1 == n { l.h(t.space_5) } else { l.bottom_0() }),
                        )
                    })
                    .child(div().absolute().left_0().top(t.space_3_5).size(t.space_2_5).rounded(t.radius_full).bg(t.bg_content).border_2().border_color(color)),
            )
            .child(div().flex_1().min_w_0().child(body))
            .into_any_element()
    }

    /// The hovering box of a line.
    fn line_box(&self, id: String, t: &Tokens) -> gpui::Stateful<gpui::Div> {
        let el = div()
            .id(SharedString::from(id))
            .min_h(t.control_lg + t.space_1)
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .px(t.space_2_5)
            .py(t.space_1_5)
            .rounded(t.radius_md)
            .text_size(t.text_body)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .active(|s| s.bg(t.chip));
        tabbable(el, t)
    }

    fn event_line(&self, r: &AgendaRow, pos: (usize, usize), t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (day, key) = (r.day, r.key.clone());
        let mut notes: Vec<String> = Vec::new();
        if r.task {
            notes.push(folio_i18n::tr!("shell-home-task-note"));
        } else if r.start_min.is_none() {
            notes.push(folio_i18n::tr!("shell-home-all-day"));
        } else if let Some(e) = r.end_min {
            notes.push(folio_i18n::tr!("shell-home-until", time = hm(e)));
        }
        if !r.place.is_empty() {
            notes.push(r.place.clone());
        }
        let mut body = self
            .line_box(format!("home-event-{}", r.key), t)
            .when(r.past, |d| d.opacity(0.6))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::OpenEvent { day, key: key.clone() })))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_color(t.text_strong).child(title_or_untitled(&r.title)))
                    .when(!notes.is_empty(), |d| d.child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(notes.join(" · ")))),
            );
        if let Some(j) = r.join.clone().filter(|_| !r.past) {
            body = body.child(
                Button::new(SharedString::from(format!("home-join-{}", r.key)), folio_i18n::tr!("shell-home-join"))
                    .sm()
                    .brand(join_color(j.kind))
                    .icon(join_icon(j.kind))
                    .tooltip(folio_i18n::tr!("shell-home-join-to", name = j.kind.name()))
                    .on_click(move |_, _, cx| {
                        // Only the link opens: the click must not also open the event.
                        cx.stop_propagation();
                        crate::kinds::open_url(cx, &j.url);
                    }),
            );
        }
        self.line(r.start_min, cal_color(t, &r.color), pos, body.into_any_element(), t)
    }

    /// A task: its checkbox, its text (struck with a line that draws itself when it is completed), when
    /// it was due if that is not the day it is listed under, and its priority.
    fn task_body(&self, item: &TaskItem, show_due: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let id = item.block_id.clone();
        let check = Checkbox::new(SharedString::from(format!("home-check-{id}")), item.done).on_change({
            let item = item.clone();
            move |_, _, cx| {
                // Only the box: the click must not also open the note.
                cx.stop_propagation();
                view.update(cx, |v, cx| v.toggle_task(item.clone(), cx));
            }
        });
        let phone = t.phone.is_some();
        let (source, plain, faint) = (item.text.clone(), t.text, t.text_faint);
        let text = tween_bool(
            div().relative().min_w_0().max_w_full().overflow_hidden(),
            SharedString::from(format!("home-strike-{id}")),
            t,
            item.done,
            t.motion_slow,
            0.,
            move |d, v| {
                let v = v.clamp(0., 1.);
                // (a phone gives it a second line; one line again for the stroke of a finished task)
                let one = !phone || v > 0.01;
                d.child(rich(&source).color(blend(plain, faint, v)).map(|r| if one { r.truncate() } else { r }))
                    .when(v > 0.01, |d| d.child(div().absolute().left_0().top(relative(0.54)).h_px().w(relative(v)).bg(faint)))
            },
        );
        let today = self.clock.today();
        let overdue = !item.done && due_day(item).is_some_and(|d| d < today);
        let (page, block) = (item.page_id.clone(), item.block_id.clone());
        self.line_box(format!("home-task-{id}"), t)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(HomeEvent::OpenPage { page_id: page.clone(), new_tab: false, block: Some(block.clone()) })
            }))
            .child(check)
            .child(div().flex_1().min_w_0().flex().child(text))
            .children(item.due.as_deref().filter(|_| show_due || overdue).map(|d| {
                div()
                    .flex_none()
                    .text_size(t.text_xs)
                    .text_color(if overdue { t.danger_text } else { t.text_faint })
                    .child(due_label(d, today))
            }))
            .children(item.priority.map(|p| {
                let (c, name) = match p {
                    TaskPriority::Highest => (t.warning, folio_i18n::tr!("shell-home-prio-highest")),
                    TaskPriority::High => (t.warning, folio_i18n::tr!("shell-home-prio-high")),
                    TaskPriority::Medium => (t.info, folio_i18n::tr!("shell-home-prio-medium")),
                    TaskPriority::Low => (t.text_faint, folio_i18n::tr!("shell-home-prio-low")),
                    TaskPriority::Lowest => (t.text_faint, folio_i18n::tr!("shell-home-prio-lowest")),
                };
                div()
                    .id(SharedString::from(format!("home-prio-{id}")))
                    .flex_none()
                    .py(t.space_1_5)
                    .tooltip(Tooltip::text(name))
                    .child(div().w(t.space_4).h(t.space_1).rounded(t.radius_full).bg(c))
            }))
            .into_any_element()
    }

    fn lines(&self, entries: &[Entry], t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let n = entries.len();
        let mut col = div().flex().flex_col();
        for (i, e) in entries.iter().enumerate() {
            col = col.child(match e {
                Entry::Event(r) => self.event_line(r, (i, n), t, cx),
                Entry::Task { item, min } => {
                    let body = self.task_body(item, false, t, cx);
                    self.line(*min, if item.done { t.accent } else { t.text_faint }, (i, n), body, t)
                }
            });
        }
        col
    }

    /// The field of a quick task or event, under whatever opened it.
    fn quick_line(&self, slot: Slot, t: &Tokens, cx: &gpui::App) -> Option<AnyElement> {
        if self.slot != slot {
            return None;
        }
        let (field, name, hint) = if self.adding {
            let hint = folio_i18n::tr!("shell-home-task-hint", inbox = crate::capture_into::name(cx), shortcut = crate::keymap::text("task"));
            (self.quick.clone()?, "home-line-task", hint)
        } else if self.adding_event {
            (self.quick_event.clone()?, "home-line-event", folio_i18n::tr!("shell-home-event-hint"))
        } else {
            return None;
        };
        let el = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .py(t.space_1_5)
            .child(field)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(hint));
        Some(slide_in(el, name, t, Edge::Top, t.space_1_5, t.motion_slow).into_any_element())
    }

    fn today_block(&self, plan: Option<&Plan>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().child(
            self.heading(folio_i18n::tr!("common-today"), t)
                .child(div().flex_1())
                .children((!crate::peers::reader(cx)).then(|| IconButton::new("home-add-task", IconName::Plus).tooltip(folio_i18n::tr!("shell-home-add-task")).on_click(cx.listener(|this, _, window, cx| {
                    this.slot = Slot::Today;
                    this.begin_add(window, cx)
                }))))
                .child(
                    IconButton::new("home-open-calendar", IconName::ArrowRight)
                        .tooltip(folio_i18n::tr!("shell-home-open-calendar"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::ShowCalendar))),
                ),
        );
        col = col.children(self.quick_line(Slot::Today, t, cx));
        let Some(plan) = plan else {
            // Reading takes a few milliseconds: this only shows up when it does not.
            let wait = div().py(t.space_3).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr!("shell-home-loading"));
            return col.child(stagger(wait, "home-loading", t, 8, t.motion_fast, t.motion_slow)).into_any_element();
        };
        if plan.today.is_empty() {
            let add_task = Button::new("home-empty-task", folio_i18n::tr!("shell-home-add-task")).outline().sm().icon(IconName::Plus).on_click(cx.listener(
                |this, _, window, cx| {
                    this.slot = Slot::Today;
                    this.begin_add(window, cx)
                },
            ));
            let add_event = Button::new("home-empty-event", folio_i18n::tr!("shell-home-create-event")).outline().sm().icon(IconName::Calendar).on_click(cx.listener(
                |this, _, window, cx| {
                    this.slot = Slot::Today;
                    this.begin_add_event(window, cx)
                },
            ));
            col = col.child(
                div()
                    .py(t.space_3)
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .child(div().text_color(t.text_muted).child(folio_i18n::tr!("shell-home-nothing-today-block")))
                    .children((!crate::peers::reader(cx)).then(|| div().flex().flex_wrap().gap(t.space_2).child(add_task).child(add_event))),
            );
        } else {
            col = col.child(self.lines(&plan.today, t, cx));
        }
        if !plan.loose.is_empty() {
            let mut list = div().flex().flex_col().mx(-t.space_2_5);
            for it in &plan.loose {
                list = list.child(self.task_body(it, true, t, cx));
            }
            col = col.child(self.heading(folio_i18n::tr!("shell-home-open-tasks"), t).mt(t.space_5)).child(list);
        }
        if self.open_tasks > 0 {
            let label = folio_i18n::tr!("shell-home-view-open-tasks", count = self.open_tasks);
            col = col.child(
                div().flex().pt(t.space_2).child(
                    Button::new("home-all-tasks", label)
                        .ghost()
                        .sm()
                        .trailing_icon(IconName::ArrowRight)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::ShowTasks))),
                ),
            );
        }
        col.into_any_element()
    }

    fn next_block(&self, plan: &Plan, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if plan.next.is_empty() {
            return None;
        }
        let mut col = div().flex().flex_col().child(self.heading(folio_i18n::tr!("shell-home-next-days"), t));
        for (day, entries) in &plan.next {
            col = col
                .child(div().pt(t.space_2).pb(t.space_0_5).text_size(t.text_meta).text_color(t.text_muted).child(self.day_heading(*day)))
                .child(self.lines(entries, t, cx));
        }
        Some(col.into_any_element())
    }

    fn note_card(&self, p: &RecentPage, i: usize, look: Look, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (a, b, hover_id) = (p.page_id.clone(), p.page_id.clone(), p.page_id.clone());
        let hovered = self.hovered_note.as_ref() == Some(&p.page_id);
        let lift = t.space_1;
        let cover = tween_bool(
            div().relative().h(t.cover_height * 0.65).w_full().child(Landscape::cover(("home-cover", i), look, seed(&p.page_id))),
            SharedString::from(format!("home-lift-{}", p.page_id)),
            t,
            hovered,
            t.motion_slow,
            0.,
            move |d, v| d.top(-lift * v),
        );
        let card = div()
            .id(SharedString::from(format!("home-note-{}", p.page_id)))
            .min_w_0()
            .rounded(t.radius_lg)
            .cursor_pointer()
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                // Leaving one card after entering the next must not clear the new one.
                if *on || this.hovered_note.as_ref() == Some(&hover_id) {
                    this.hovered_note = on.then(|| hover_id.clone());
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.open(&a, ev, cx)))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.open(&b, ev, cx);
                }
            }))
            .child(cover)
            .child(div().pt(t.space_2).truncate().text_size(t.text_body).text_color(t.text_strong).child(title_or_untitled(&p.title)))
            .child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(relative_time(&self.clock, p.last_edit_ms)));
        tabbable(card, t).into_any_element()
    }

    fn notes_block(&self, tight: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let year = folio_store::queries::civil_from_days(self.clock.today()).0;
        let (title, filtered) = match self.selected_day {
            Some(day) => (folio_i18n::tr!("shell-home-notes-of", date = compact_date(day, year)), true),
            None => (folio_i18n::tr!("shell-home-keep-writing"), false),
        };
        let mut head = self.heading(title, t);
        if filtered {
            head = head.child(div().flex_1()).child(Button::new("home-clear-day", folio_i18n::tr!("shell-home-view-recent")).ghost().sm().on_click(cx.listener(
                |this, _, _, cx| {
                    this.selected_day = None;
                    cx.emit(HomeEvent::Refresh);
                    cx.notify();
                },
            )));
        }
        let mut col = div().flex().flex_col().gap(t.space_2_5).child(head);
        if let Some(d) = &self.data {
            let pages = if filtered { &d.day_pages } else { &d.recent };
            if pages.is_empty() {
                let msg = if filtered { folio_i18n::tr!("shell-home-no-notes-that-day") } else { folio_i18n::tr!("shell-home-no-notes-yet") };
                col = col.child(div().text_color(t.text_muted).child(msg));
            } else {
                let look = HomeHeaderPrefs::current(cx).cover_look(&self.clock);
                let mut grid = div().grid().grid_cols(if tight { 2 } else { 3 }).gap_x(t.space_3_5).gap_y(t.space_5);
                for (i, p) in pages.iter().enumerate() {
                    grid = grid.child(self.note_card(p, i, look, t, cx));
                }
                let key = SharedString::from(format!("home-notes-{}", self.selected_day.unwrap_or(-1)));
                col = col.child(slide_in(grid, key, t, Edge::Bottom, t.space_1_5, t.motion_slow));
            }
        }
        col.into_any_element()
    }

    fn calendar_block(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let today = self.clock.today();
        let (ty, tm, td) = folio_store::queries::civil_from_days(today);
        let in_month = ty as i32 == self.year && tm == self.month;
        let selected = self.selected_day.and_then(|d| {
            let (y, m, dd) = folio_store::queries::civil_from_days(d);
            (y as i32 == self.year && m == self.month).then_some(dd)
        });
        let calendar = MiniCalendar::new("home-calendar", self.year, self.month)
            .bare(true)
            .week_start(self.week_start)
            .today(in_month.then_some(td))
            .selected(selected)
            .event_days(self.data.as_ref().map(|d| d.event_days.clone()).unwrap_or_default())
            .note_days(self.data.as_ref().map(|d| d.edit_days.clone()).unwrap_or_default())
            .on_prev(cx.listener(|this, _, _, cx| this.set_month(-1, cx)))
            .on_next(cx.listener(|this, _, _, cx| this.set_month(1, cx)))
            .on_select(move |dom, _, cx| view.update(cx, |v, cx| v.pick_day(dom, cx)));
        let mark = |color: Hsla, label: &'static str| {
            div().flex().items_center().gap(t.space_1_5).child(div().size(t.space_1).rounded(t.radius_full).bg(color)).child(label)
        };
        let legend = div()
            .flex()
            .gap(t.space_4)
            .px(t.space_2)
            .pt(t.space_1_5)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .child(mark(t.accent, folio_i18n::tr_static!("shell-home-legend-events")))
            .child(mark(t.text_faint, folio_i18n::tr_static!("shell-home-legend-notes")));
        div().w_full().child(calendar).child(legend).into_any_element()
    }

    fn capture_block(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if crate::peers::reader(cx) {
            return None;
        }
        let note = Button::new("home-capture-note", folio_i18n::tr!("shell-home-capture-note"))
            .outline()
            .icon(IconName::FileText)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::NewNote)));
        let task = Button::new("home-capture-task", folio_i18n::tr!("shell-home-task-note")).outline().icon(IconName::CircleCheck).on_click(cx.listener(|this, _, window, cx| {
            this.slot = Slot::Capture;
            this.begin_add(window, cx)
        }));
        let event = Button::new("home-capture-event", folio_i18n::tr!("shell-home-capture-event")).outline().icon(IconName::Calendar).on_click(cx.listener(|this, _, window, cx| {
            this.slot = Slot::Capture;
            this.begin_add_event(window, cx)
        }));
        let capture = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(self.heading(folio_i18n::tr!("shell-home-quick-capture"), t))
            .child(div().flex().flex_wrap().gap(t.space_1_5).child(note).child(task).child(event))
            .children(self.quick_line(Slot::Capture, t, cx));
        Some(capture.into_any_element())
    }

    /// `side`: in the narrow column.
    fn part(&mut self, p: HomePart, side: bool, plan: Option<&Plan>, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        match p {
            HomePart::Today => Some(self.today_block(plan, t, cx)),
            HomePart::Next => self.next_block(plan?, t, cx),
            HomePart::Writing => Some(self.notes_block(side && !self.narrow, t, cx)),
            HomePart::Calendar => Some(self.calendar_block(t, cx)),
            HomePart::Capture => self.capture_block(t, cx),
            other => self.part_extra(other, t, window, cx),
        }
    }

    /// The parts of the narrow column: beside the day, or under it when there is no room.
    fn side(&mut self, list: Vec<HomePart>, plan: Option<&Plan>, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let width = t.sidebar_width + t.space_5;
        let under = self.narrow && t.phone.is_none();
        let mut cal = None;
        let mut rest = div().min_w_0().flex().flex_col().gap(if t.phone.is_some() { t.space_6 } else { t.space_5 });
        for p in list {
            let Some(el) = self.part(p, true, plan, t, window, cx) else { continue };
            // Under the day, the calendar and what goes with it share the line.
            if under && p == HomePart::Calendar {
                cal = Some(div().w(width).flex_none().child(el));
            } else {
                rest = rest.child(el);
            }
        }
        if under {
            div().flex().items_start().gap(t.space_8).children(cal).child(rest.flex_1())
        } else if self.narrow {
            rest.w_full()
        } else {
            rest.w(width)
        }
    }
}

impl Render for HomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let epoch = self.epoch;
        let today = self.clock.today();
        let plan = self.data.as_ref().map(|d| plan(d, &self.done, &self.rank, today));
        // One block a little after the previous one, each time the screen is shown.
        let enter = |el: gpui::Div, name: &'static str, i: usize| {
            stagger(el, replay_id(format!("home-{name}"), epoch), &t, i, t.motion_fast / 2, t.motion_slower)
        };
        let empty_notebook = self.data.as_ref().is_some_and(|d| d.pages == 0);
        let (clock, counts) = (self.clock, plan.as_ref().map(|p| p.counts));
        self.header.update(cx, |h, _| h.set(clock, counts, epoch));

        let (main, mut side, mut under) = parts::current(cx).columns();
        // A day picked in the calendar shows its notes, wherever they are.
        if self.selected_day.is_some() && ![&main, &side].iter().any(|c| c.contains(&HomePart::Writing)) && !under.contains(&HomePart::Writing) {
            under.insert(0, HomePart::Writing);
        }
        if t.phone.is_some() {
            // (what is asked for the most, nearer the top)
            side.sort_by_key(|p| *p != HomePart::Capture);
        }
        let day = if empty_notebook {
            EmptyState::new(IconName::FileText, folio_i18n::tr!("shell-home-empty-title"))
                .description(folio_i18n::tr!("shell-home-empty-detail"))
                .action(
                    Button::new("home-first-note", folio_i18n::tr!("shell-home-create-note"))
                        .primary()
                        .icon(IconName::Plus)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::NewNote))),
                )
                .into_any_element()
        } else {
            div().flex().flex_col().gap(t.space_5).children(main.into_iter().filter_map(|p| self.part(p, false, plan.as_ref(), &t, window, cx)).collect::<Vec<_>>()).into_any_element()
        };
        let day = enter(div().min_w_0().when(!self.narrow, |d| d.flex_1()).child(day), "day", 1);
        let side = (!side.is_empty()).then(|| enter(div().flex_none().child(self.side(side, plan.as_ref(), &t, window, cx)), "side", 2));
        let body = if self.narrow {
            div().flex().flex_col().gap(t.space_8).child(day).children(side)
        } else {
            div().flex().items_start().gap(t.space_10).child(day).children(side)
        };
        let notes: Vec<AnyElement> = if empty_notebook { Vec::new() } else { under.into_iter().filter_map(|p| self.part(p, false, plan.as_ref(), &t, window, cx)).map(|el| enter(div().child(el), "notes", 3).into_any_element()).collect() };

        // Always in sight at the end, as on the phone.
        let arrange = Button::new("home-arrange-end", folio_i18n::tr!("shell-home-arrange"))
            .ghost()
            .icon(IconName::LayoutGrid)
            .on_click(cx.listener(|this, _, _, cx| this.arrange(true, cx)));
        let arranger = self.arranging.then(|| self.arranger(&t, cx));
        // The columns follow the room there is (sidebar, panels and window all change it).
        let (columns, phone) = (more::look(cx).columns, t.phone.is_some());
        let (narrow, limit, view) = (self.narrow, t.content_max_width - t.space_6, cx.entity());
        let measure = canvas(
            move |b, _, cx| {
                let now = match columns {
                    more::Columns::Auto => b.size.width < limit,
                    more::Columns::One => true,
                    more::Columns::Two => phone,
                };
                if now != narrow {
                    cx.defer(move |cx| {
                        view.update(cx, |v, cx| {
                            v.narrow = now;
                            cx.notify();
                        })
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        div().id("home-scroll").size_full().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col().items_center().child(
            div()
                .flex_none()
                .w_full()
                .max_w(t.content_max_width * 1.42)
                .px(if t.phone.is_some() { t.space_4 } else { t.space_8 })
                .pt(if t.phone.is_some() { t.space_4 } else { t.space_6 })
                // Room for the round button of Quill in the corner.
                .pb(t.space_10 * 2. + t.space_2_5)
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .gap(t.space_6)
                        .child(measure)
                        .map(|d| match arranger {
                            Some(a) => d.child(enter(div().child(a), "arrange", 0)),
                            None => d.child(enter(div().child(self.header.clone()), "hero", 0)).child(body).children(notes).child(enter(div().flex().justify_center().child(arrange), "arrange-button", 4)),
                        }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: i64 = 20_800;

    fn task(id: &str, due: Option<&str>) -> TaskItem {
        TaskItem {
            block_id: id.into(),
            page_id: "p".into(),
            page_title: "P".into(),
            kind: folio_store::TaskKind::Task,
            text: id.into(),
            done: false,
            due: due.map(|d| d[..10].to_string()),
            priority: None,
            raw: due.map(|d| format!(r#"{{"dueDate":"{d}"}}"#)),
            tags: vec![],
            assignee: None,
        }
    }

    fn row(key: &str, day: i64, start: Option<u32>) -> AgendaRow {
        AgendaRow {
            key: key.into(),
            day,
            start_min: start,
            end_min: start.map(|s| s + 60),
            title: key.into(),
            place: String::new(),
            color: "info".into(),
            join: None,
            task: key.starts_with("task:"),
            past: false,
        }
    }

    fn day(n: i64) -> String {
        folio_store::queries::iso_date(TODAY + n)
    }

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter()
            .map(|e| match e {
                Entry::Event(r) => r.title.as_str(),
                Entry::Task { item, .. } => item.block_id.as_str(),
            })
            .collect()
    }

    fn plan_of(d: &HomeData) -> Plan {
        plan(d, &[], &HashMap::new(), TODAY)
    }

    #[test]
    fn the_day_mixes_events_and_tasks_by_hour() {
        let at = |h: &str| format!("{}T{h}", day(0));
        let d = HomeData {
            agenda: vec![row("fiesta", TODAY, None), row("diez", TODAY, Some(600)), row("task:t9", TODAY, Some(540)), row("tarde", TODAY, Some(1000))],
            today_tasks: vec![task("vieja", Some(&day(-3))), task("suelta", Some(&day(0))), task("t9", Some(&at("09:00"))), task("t10", Some(&at("10:00")))],
            today_is_dated: true,
            ..Default::default()
        };
        let p = plan_of(&d);
        // Whole-day first, then the hours (an event before a task at the same one), then what has no
        // hour with the overdue one ahead; a timed task is listed once.
        assert_eq!(names(&p.today), ["fiesta", "t9", "diez", "t10", "tarde", "vieja", "suelta"]);
        assert!(p.next.is_empty() && p.loose.is_empty());
        assert_eq!((p.counts.tasks, p.counts.events, p.counts.tasks_more), (4, 3, false));
    }

    #[test]
    fn other_days_go_under_their_own_heading() {
        let d = HomeData {
            agenda: vec![row("cena", TODAY + 1, Some(1260))],
            today_tasks: vec![task("pasado", Some(&day(2))), task("mañana", Some(&day(1)))],
            today_is_dated: true,
            ..Default::default()
        };
        let p = plan_of(&d);
        assert!(p.today.is_empty());
        let days: Vec<(i64, Vec<&str>)> = p.next.iter().map(|(d, v)| (*d, names(v))).collect();
        assert_eq!(days, [(TODAY + 1, vec!["cena", "mañana"]), (TODAY + 2, vec!["pasado"])]);
        assert_eq!(p.counts, DayCounts::default());
    }

    #[test]
    fn tasks_without_a_date_are_listed_apart_and_not_counted() {
        let d = HomeData { today_tasks: vec![task("a", None), task("b", Some(&day(90)))], today_is_dated: false, ..Default::default() };
        let p = plan_of(&d);
        assert_eq!(p.loose.iter().map(|t| t.block_id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(p.counts.tasks, 0);
    }

    #[test]
    fn a_completed_task_keeps_its_place_and_counts_as_done() {
        let mut done = task("b", Some(&day(0)));
        done.done = true;
        let d = HomeData { today_tasks: vec![task("a", Some(&day(0))), task("c", Some(&day(0)))], today_is_dated: true, ..Default::default() };
        let rank: HashMap<String, usize> = [("a".to_string(), 0), ("b".to_string(), 1), ("c".to_string(), 2)].into();
        let p = plan(&d, std::slice::from_ref(&done), &rank, TODAY);
        assert_eq!(names(&p.today), ["a", "b", "c"]);
        assert_eq!((p.counts.tasks, p.counts.done), (2, 1));
        // Before the reload it is still in the loaded list, already flipped: listed once.
        let d = HomeData { today_tasks: vec![task("a", Some(&day(0))), done.clone()], today_is_dated: true, ..Default::default() };
        assert_eq!(names(&plan(&d, &[done], &rank, TODAY).today), ["a", "b"]);
    }

    #[test]
    fn past_events_and_a_full_list() {
        let mut gone = row("gone", TODAY, Some(60));
        gone.past = true;
        let d = HomeData {
            agenda: vec![gone, row("later", TODAY, Some(1200))],
            today_tasks: (0..TODAY_TASKS).map(|i| task(&format!("t{i}"), Some(&day(0)))).collect(),
            today_is_dated: true,
            ..Default::default()
        };
        let c = plan_of(&d).counts;
        assert_eq!((c.events, c.past, c.tasks, c.tasks_more, c.events_more), (1, 1, TODAY_TASKS, true, false));
    }
}
