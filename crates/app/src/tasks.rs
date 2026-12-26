//! The Tasks screen: every task of the notebook (plain checklist items are not tasks), grouped by
//! date or by page, filtered with the old hub's presets, searchable, in a
//! virtualised list. It only shows data; the app (`screens.rs`) loads it and
//! performs the writes the view asks for through `TasksEvent`.

use folio_i18n::tr;
use std::collections::HashSet;
use web_time::{Duration, Instant};

use folio_store::{TaskFilter, TaskItem, TaskPriority};
use folio_ui::motion::{Edge, leave};
use folio_ui::prelude::*;
use folio_ui::surfaces::EmptyState;
use folio_ui::tokens;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, KeyBinding, ParentElement,
    Render, ScrollStrategy, SharedString, Styled, Subscription, UniformListScrollHandle, Window, actions, div, prelude::*, px,
    uniform_list,
};

use crate::capture::{CaptureEvent, CaptureField, NewTask};
use crate::clock::{Clock, due_label};
use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::kanban_board::{BoardData, BoardEvent, BoardView, Host};

actions!(folio_tasks, [TasksUp, TasksDown, TasksToggle, TasksOpen]);

pub const TASKS_CONTEXT: &str = "FolioTasks";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", TasksUp, Some(TASKS_CONTEXT)),
        KeyBinding::new("down", TasksDown, Some(TASKS_CONTEXT)),
        KeyBinding::new("space", TasksToggle, Some(TASKS_CONTEXT)),
        KeyBinding::new("enter", TasksOpen, Some(TASKS_CONTEXT)),
    ]);
}

// ------------------------------------------------------------------ pure logic

/// How the list is grouped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    Date,
    Page,
}

/// The filters of the screen (the old hub's presets and search).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filters {
    pub preset: TaskFilter,
    pub query: String,
}

impl Default for Filters {
    fn default() -> Self {
        Self { preset: TaskFilter::Open, query: String::new() }
    }
}

/// Date group of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DateGroup {
    Overdue,
    Today,
    Upcoming,
    NoDate,
    Done,
}

impl DateGroup {
    pub fn label(self) -> &'static str {
        match self {
            DateGroup::Overdue => folio_i18n::tr_static!("views-tasks-group-overdue"),
            DateGroup::Today => folio_i18n::tr_static!("common-today"),
            DateGroup::Upcoming => folio_i18n::tr_static!("views-tasks-group-upcoming"),
            DateGroup::NoDate => folio_i18n::tr_static!("views-kanban-lane-no-date"),
            DateGroup::Done => folio_i18n::tr_static!("views-kanban-preset-done"),
        }
    }
}

pub fn date_group(t: &TaskItem, today: &str) -> DateGroup {
    match (t.done, t.due.as_deref()) {
        (true, _) => DateGroup::Done,
        (false, None) => DateGroup::NoDate,
        (false, Some(d)) if d < today => DateGroup::Overdue,
        (false, Some(d)) if d == today => DateGroup::Today,
        _ => DateGroup::Upcoming,
    }
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Header { label: String, count: usize },
    /// Index into the items.
    Task(usize),
}

/// Search as the old hub: text, page title, tags and assignee, case-insensitive.
pub fn matches_query(t: &TaskItem, q_lower: &str) -> bool {
    q_lower.is_empty()
        || t.text.to_lowercase().contains(q_lower)
        || t.page_title.to_lowercase().contains(q_lower)
        || t.tags.iter().any(|g| g.to_lowercase().contains(q_lower))
        || t.assignee.as_deref().is_some_and(|a| a.to_lowercase().contains(q_lower))
}

/// Indices of the items to show: those passing the filters, plus `keep` (tasks
/// that just left the filter and are playing their leave animation), sorted by
/// due date (undated last) then title as the old hub does.
pub fn select(items: &[TaskItem], f: &Filters, today: &str, keep: &HashSet<&str>) -> Vec<usize> {
    let q = f.query.trim().to_lowercase();
    let mut out: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            matches_query(t, &q)
                && (f.preset.matches(t, today) || keep.contains(t.block_id.as_str()))
        })
        .map(|(i, _)| i)
        .collect();
    out.sort_by(|&a, &b| {
        let (x, y) = (&items[a], &items[b]);
        match (&x.due, &y.due) {
            (Some(p), Some(q)) if p != q => p.cmp(q),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => x.text.to_lowercase().cmp(&y.text.to_lowercase()),
        }
    });
    out
}

/// Turn the selected items into headers and task rows.
/// `leaving` holds tasks that just changed state and are fading out: they stay in the group they were
/// in (as if not yet flipped) so the fade plays where the row was, not in the group they jump to.
pub fn build_rows(items: &[TaskItem], idx: &[usize], group: GroupBy, today: &str, leaving: &HashSet<&str>) -> Vec<Row> {
    let mut rows = Vec::with_capacity(idx.len() + 8);
    match group {
        GroupBy::Date => {
            let mut buckets: [Vec<usize>; 5] = Default::default();
            for &i in idx {
                let mut shown = items[i].clone();
                if leaving.contains(shown.block_id.as_str()) {
                    shown.done = !shown.done;
                }
                buckets[date_group(&shown, today) as usize].push(i);
            }
            for (g, b) in [DateGroup::Overdue, DateGroup::Today, DateGroup::Upcoming, DateGroup::NoDate, DateGroup::Done]
                .into_iter()
                .zip(buckets)
            {
                if !b.is_empty() {
                    rows.push(Row::Header { label: g.label().into(), count: b.len() });
                    rows.extend(b.into_iter().map(Row::Task));
                }
            }
        }
        GroupBy::Page => {
            // Pages in order of first appearance of one of their tasks, tasks in sort order.
            let mut order: Vec<&str> = Vec::new();
            for &i in idx {
                if !order.contains(&items[i].page_id.as_str()) {
                    order.push(&items[i].page_id);
                }
            }
            for p in order {
                let members: Vec<usize> = idx.iter().copied().filter(|&i| items[i].page_id == p).collect();
                let title = &items[members[0]].page_title;
                let label = if title.trim().is_empty() { folio_i18n::tr_static!("common-untitled").to_string() } else { title.clone() };
                rows.push(Row::Header { label, count: members.len() });
                rows.extend(members.into_iter().map(Row::Task));
            }
        }
    }
    rows
}

/// Plain text of inline Markdown (markers removed), for struck-through done tasks.
pub fn plain_text(text: &str) -> String {
    folio_core::parse_inline(text).into_iter().map(|s| s.text).collect()
}

/// Inline Markdown as a `RichText` (bold, code; other marks show as plain text).
pub fn rich(text: &str) -> RichText {
    let mut r = RichText::new();
    for s in folio_core::parse_inline(text) {
        r = if s.marks.code {
            r.code(s.text)
        } else if s.marks.bold {
            r.strong(s.text)
        } else {
            r.text(s.text)
        };
    }
    r
}

/// The next/previous task row from `from` (row index), skipping headers.
pub fn step_row(rows: &[Row], from: Option<usize>, delta: isize) -> Option<usize> {
    let mut i = match from {
        Some(f) => f as isize + delta,
        None if delta > 0 => 0,
        None => rows.len() as isize - 1,
    };
    while i >= 0 && (i as usize) < rows.len() {
        if matches!(rows[i as usize], Row::Task(_)) {
            return Some(i as usize);
        }
        i += delta.signum();
    }
    None
}

// ------------------------------------------------------------------ the view

pub enum TasksEvent {
    /// The checkbox of this task was clicked.
    Toggle(TaskItem),
    /// Open the page (and scroll to the block).
    Open { page_id: String, block_id: String },
    /// A line typed in the quick-capture field: add it to the Inbox.
    AddTask(NewTask),
    /// The board changed a task block (`item` as it was; the app writes the edits).
    Edit { item: TaskItem, edits: Vec<crate::task_block::Edit> },
    /// «Mover a otra página».
    Move(TaskItem),
    /// New settings of the board (its config JSON), to be remembered per notebook.
    BoardConfig(String),
}

/// List or board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    List,
    Board,
}

pub struct TasksView {
    items: Vec<TaskItem>,
    loaded: bool,
    clock: Clock,
    filters: Filters,
    group: GroupBy,
    rows: Vec<Row>,
    selected: Option<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    search: Option<Entity<TextEditor>>,
    _search_sub: Option<Subscription>,
    /// The quick-capture field (created on first render).
    capture: Option<Entity<CaptureField>>,
    _capture_sub: Option<Subscription>,
    /// Tasks that just stopped passing the filter and are fading out.
    leaving: Vec<(String, Instant)>,
    mode: Mode,
    /// Bumped by every switch of mode (restarts the fade).
    mode_epoch: usize,
    /// The board's settings (`kanban` config JSON; also holds `view`).
    board_cfg: String,
    board: Option<Entity<BoardView>>,
    _board_sub: Option<Subscription>,
}

impl EventEmitter<TasksEvent> for TasksView {}

const ROW_PREFIX: &str = "task-row";

/// Hint of the filter field (drawn by its editor while empty).
fn search_placeholder() -> &'static str {
    folio_i18n::tr_static!("views-tasks-search-ph")
}

impl TasksView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            items: Vec::new(),
            loaded: false,
            clock: Clock::now(),
            filters: Filters::default(),
            group: GroupBy::Date,
            rows: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            search: None,
            _search_sub: None,
            capture: None,
            _capture_sub: None,
            leaving: Vec::new(),
            mode: Mode::List,
            mode_epoch: 0,
            board_cfg: String::new(),
            board: None,
            _board_sub: None,
        }
    }

    /// Forget everything (another notebook is opening).
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.items.clear();
        self.loaded = false;
        self.rows.clear();
        self.selected = None;
        self.leaving.clear();
        cx.notify();
    }

    pub fn set_items(&mut self, items: Vec<TaskItem>, clock: Clock, cx: &mut Context<Self>) {
        self.items = items;
        self.loaded = true;
        self.clock = clock;
        self.rebuild();
        self.sync_board(cx);
        cx.notify();
    }

    pub fn open_count(&self) -> usize {
        self.items.iter().filter(|t| !t.done).count()
    }

    fn rebuild(&mut self) {
        let now = Instant::now();
        self.leaving.retain(|(_, until)| *until > now);
        let keep: HashSet<&str> = self.leaving.iter().map(|(id, _)| id.as_str()).collect();
        let today = self.clock.today_iso();
        let idx = select(&self.items, &self.filters, &today, &keep);
        self.rows = build_rows(&self.items, &idx, self.group, &today, &keep);
        if let Some(sel) = &self.selected
            && !self.rows.iter().any(|r| matches!(r, Row::Task(i) if &self.items[*i].block_id == sel))
        {
            self.selected = None;
        }
    }

    fn selected_row(&self) -> Option<usize> {
        let sel = self.selected.as_ref()?;
        self.rows.iter().position(|r| matches!(r, Row::Task(i) if &self.items[*i].block_id == sel))
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(r) = step_row(&self.rows, self.selected_row(), delta)
            && let Row::Task(i) = self.rows[r]
        {
            self.selected = Some(self.items[i].block_id.clone());
            self.scroll.scroll_to_item(r, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn selected_item(&self) -> Option<&TaskItem> {
        let sel = self.selected.as_ref()?;
        self.items.iter().find(|t| &t.block_id == sel)
    }

    /// Flip a task right away (the write goes through the app); under a filter it no longer
    /// passes it fades out first.
    fn toggle(&mut self, block_id: &str, cx: &mut Context<Self>) {
        let Some(item) = self.items.iter_mut().find(|t| t.block_id == block_id) else { return };
        item.done = !item.done;
        let snapshot = item.clone();
        let today = self.clock.today_iso();
        let t = tokens(cx);
        let hold = t.motion_base + Duration::from_millis(120);
        if !self.filters.preset.matches(&snapshot, &today) {
            self.leaving.push((block_id.to_string(), Instant::now() + hold));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(hold + Duration::from_millis(30)).await;
                this.update(cx, |this, cx| {
                    this.rebuild();
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        self.rebuild();
        cx.emit(TasksEvent::Toggle(snapshot));
        cx.notify();
    }

    fn open(&mut self, block_id: &str, cx: &mut Context<Self>) {
        if let Some(t) = self.items.iter().find(|t| t.block_id == block_id) {
            cx.emit(TasksEvent::Open { page_id: t.page_id.clone(), block_id: t.block_id.clone() });
        }
    }

    fn set_preset(&mut self, p: TaskFilter, cx: &mut Context<Self>) {
        self.filters.preset = p;
        self.leaving.clear();
        self.rebuild();
        cx.notify();
    }

    fn ensure_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            return;
        }
        let editor = cx.new(|cx| {
            let mut e = TextEditor::new(window, cx);
            e.set_placeholder(search_placeholder());
            e
        });
        editor.update(cx, |e, cx| e.load(String::new(), 0..0, window, cx));
        let sub = cx.subscribe_in(&editor, window, |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Edited { .. } => {
                this.filters.query = ed.read(cx).text().to_string();
                this.rebuild();
                cx.notify();
            }
            EditorEvent::Nav(Nav::Down(_)) | EditorEvent::Enter => {
                // Hand the keyboard to the list.
                window.focus(&this.focus, cx);
                if this.selected.is_none() {
                    this.step(1, cx);
                }
            }
            EditorEvent::Escape => window.focus(&this.focus, cx),
            _ => {}
        });
        self.search = Some(editor);
        self._search_sub = Some(sub);
    }

    fn ensure_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture.is_some() {
            return;
        }
        let field = cx.new(|cx| CaptureField::new("tasks-capture", folio_i18n::tr!("views-tasks-capture-ph"), window, cx));
        let sub = cx.subscribe_in(&field, window, |this, _, ev: &CaptureEvent, window, cx| match ev {
            CaptureEvent::Submit(task) => cx.emit(TasksEvent::AddTask(task.clone())),
            CaptureEvent::Escape => window.focus(&this.focus, cx),
            CaptureEvent::Event(_) => {}
        });
        self.capture = Some(field);
        self._capture_sub = Some(sub);
    }

    /// Put the cursor in the quick-capture field (Ctrl+Shift+T).
    pub fn focus_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_capture(window, cx);
        if let Some(f) = &self.capture {
            f.update(cx, |f, cx| f.focus(window, cx));
        }
    }

    // -- rendering -------------------------------------------------------------------------

    fn pill(&self, id: &'static str, label: &'static str, on: bool, cx: &mut Context<Self>, f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
        let t = tokens(cx);
        let (bg, fg) = if on { (t.accent_soft, t.text_strong) } else { (t.chip, t.text_secondary) };
        let hover = t.surface_hover;
        folio_ui::tap(id)
            .flex_none()
            .px(t.space_2_5)
            .py(t.space_1)
            .rounded(t.radius_full)
            .bg(bg)
            .text_color(fg)
            .text_size(t.text_sm)
            .cursor_pointer()
            .when(!on, move |d| d.hover(move |s| s.bg(hover)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| f(this, cx)))
            .into_any_element()
    }

    fn render_row(&self, row_ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let phone = t.phone.is_some();
        // (one height for every row of the list: a phone has two lines in each)
        let height = if phone { px(54.) } else { t.control_lg };
        match &self.rows[row_ix] {
            Row::Header { label, count } => div()
                .h(height)
                .flex()
                .items_end()
                .gap(t.space_2)
                .pb(t.space_1_5)
                .px(t.space_2)
                .child(div().text_size(t.text_caption).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_muted).child(label.to_uppercase()))
                .child(div().text_size(t.text_caption).text_color(t.text_faint).child(count.to_string()))
                .into_any_element(),
            Row::Task(i) => {
                let item = &self.items[*i];
                let id = item.block_id.clone();
                let leaving = self.leaving.iter().any(|(l, _)| *l == id);
                let selected = self.selected.as_deref() == Some(id.as_str());
                let this = cx.entity();
                let toggle_id = id.clone();
                let check = Checkbox::new(SharedString::from(format!("{ROW_PREFIX}-check-{id}")), item.done).on_change({
                    let this = this.clone();
                    move |_, _, cx| {
                        let id = toggle_id.clone();
                        this.update(cx, |v, cx| v.toggle(&id, cx));
                    }
                });
                let text: AnyElement = if item.done {
                    div().truncate().line_through().text_color(t.text_faint).child(plain_text(&item.text)).into_any_element()
                } else {
                    div().w_full().min_w_0().overflow_hidden().child(rich(&item.text).color(t.text).truncate()).into_any_element()
                };
                let page_title: SharedString =
                    if item.page_title.trim().is_empty() { folio_i18n::tr_static!("common-untitled").into() } else { item.page_title.clone().into() };
                let (page_id, block_id) = (item.page_id.clone(), id.clone());
                let page_link = div()
                    .id(SharedString::from(format!("{ROW_PREFIX}-page-{id}")))
                    .map(|d| if phone { d.flex_initial().min_w_0() } else { d.flex_none().max_w(t.sidebar_width) })
                    .truncate()
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child(page_title)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        cx.emit(TasksEvent::Open { page_id: page_id.clone(), block_id: block_id.clone() });
                        this.selected = Some(block_id.clone());
                    }));
                let overdue = !item.done && item.due.as_deref().is_some_and(|d| d < self.clock.today_iso().as_str());
                let due = item.due.as_deref().map(|d| {
                    div()
                        .flex_none()
                        .text_size(t.text_xs)
                        .text_color(if overdue { t.danger_text } else { t.text_faint })
                        .child(due_label(d, self.clock.today()))
                });
                let marker = item.priority.map(|p| {
                    let c = match p {
                        TaskPriority::Highest | TaskPriority::High => t.warning,
                        TaskPriority::Medium => t.info,
                        TaskPriority::Low | TaskPriority::Lowest => t.text_faint,
                    };
                    div().w(t.space_4).h(t.space_1).flex_none().rounded(t.radius_full).bg(c)
                });
                let select_id = id.clone();
                let (text, page_link, due, marker) = if phone {
                    // The task over its page and its day: side by side the title kept no room.
                    let under = div().flex().items_center().gap(t.space_2).min_w_0().children(marker).children(due).child(page_link);
                    (div().flex().flex_col().gap(px(1.)).child(text).child(under).into_any_element(), None, None, None)
                } else {
                    (text, Some(page_link), due, marker)
                };
                let el = div()
                    .id(SharedString::from(format!("{ROW_PREFIX}-{}{id}", if leaving { "out-" } else { "" })))
                    .h(height)
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .px(t.space_2)
                    .rounded(t.radius_sm)
                    .text_size(t.text_body)
                    .text_color(t.text)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.accent_soft))
                    .when(!selected, |d| d.hover(|s| s.bg(t.surface_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = Some(select_id.clone());
                        if phone {
                            // A finger has no Enter: the tap opens it.
                            this.open(&select_id, cx);
                        } else {
                            window.focus(&this.focus, cx);
                        }
                        cx.notify();
                    }))
                    .child(check)
                    .child(div().flex_1().min_w_0().overflow_hidden().child(text))
                    .children(page_link)
                    .children(due)
                    .children(marker);
                if leaving {
                    leave(el, SharedString::from(format!("{ROW_PREFIX}-leave-{id}")), &t, Edge::Right, t.space_6).into_any_element()
                } else {
                    el.into_any_element()
                }
            }
        }
    }
}

impl Focusable for TasksView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TasksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_search(window, cx);
        let first_capture = self.capture.is_none();
        self.ensure_capture(window, cx);
        // Test hook: FOLIO_TEST_FOCUS_CAPTURE=1 focuses the field when the screen first shows (what Ctrl+Shift+T does).
        if first_capture && std::env::var_os("FOLIO_TEST_FOCUS_CAPTURE").is_some() {
            self.focus_capture(window, cx);
        }
        // Rebuild lazily once the leaving tasks are gone (the timer also notifies).
        if !self.leaving.is_empty() && self.leaving.iter().all(|(_, u)| *u <= Instant::now()) {
            self.rebuild();
        }
        let t = tokens(cx).clone();
        let open = self.open_count();
        let done = self.items.len() - open;
        let subtitle = if !self.loaded {
            folio_i18n::tr!("views-tasks-searching").to_string()
        } else if self.items.is_empty() {
            folio_i18n::tr!("views-tasks-none-yet").to_string()
        } else {
            tr!("views-tasks-subtitle", open = open, done = done)
        };
        let p = self.filters.preset;
        let phone = t.phone.is_some();
        let chips = div()
            .id("tasks-filters")
            .flex()
            // (a phone keeps them in one line that slides under the finger)
            .map(|d| if phone { folio_ui::touch::sideways(d) } else { d.flex_wrap() })
            .items_center()
            .gap(t.space_1_5)
            .child(self.pill("f-all", folio_i18n::tr_static!("views-kanban-preset-all"), p == TaskFilter::All, cx, |v, cx| v.set_preset(TaskFilter::All, cx)))
            .child(self.pill("f-open", folio_i18n::tr_static!("views-tasks-filter-active"), p == TaskFilter::Open, cx, |v, cx| v.set_preset(TaskFilter::Open, cx)))
            .child(self.pill("f-done", folio_i18n::tr_static!("views-kanban-preset-done"), p == TaskFilter::Done, cx, |v, cx| v.set_preset(TaskFilter::Done, cx)))
            .child(self.pill("f-today", folio_i18n::tr_static!("common-today"), p == TaskFilter::DueToday, cx, |v, cx| v.set_preset(TaskFilter::DueToday, cx)))
            .child(self.pill("f-7", folio_i18n::tr_static!("views-tasks-filter-next7"), p == TaskFilter::Next7Days, cx, |v, cx| v.set_preset(TaskFilter::Next7Days, cx)))
            .child(self.pill("f-over", folio_i18n::tr_static!("views-tasks-group-overdue"), p == TaskFilter::Overdue, cx, |v, cx| v.set_preset(TaskFilter::Overdue, cx)))
            .child(self.pill("f-none", folio_i18n::tr_static!("views-kanban-lane-no-date"), p == TaskFilter::NoDate, cx, |v, cx| v.set_preset(TaskFilter::NoDate, cx)));
        let group = self.group;
        let options = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_1_5)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-tasks-group-by")))
            .child(self.pill("g-date", folio_i18n::tr_static!("views-tasks-by-date"), group == GroupBy::Date, cx, |v, cx| {
                v.group = GroupBy::Date;
                v.rebuild();
                cx.notify();
            }))
            .child(self.pill("g-page", folio_i18n::tr_static!("views-tasks-by-page"), group == GroupBy::Page, cx, |v, cx| {
                v.group = GroupBy::Page;
                v.rebuild();
                cx.notify();
            }));
        let search = InputShell::new("tasks-search")
            .icon(IconName::Search)
            .placeholder(search_placeholder())
            .content(self.search.clone().expect("created above"));

        let body: AnyElement = if !self.loaded {
            div().into_any_element()
        } else if self.items.is_empty() {
            EmptyState::new(IconName::CircleCheck, folio_i18n::tr_static!("views-tasks-empty-title"))
                .description(folio_i18n::tr_static!("views-tasks-empty-desc"))
                .into_any_element()
        } else if self.rows.is_empty() {
            EmptyState::new(IconName::Search, folio_i18n::tr_static!("views-tasks-nothing"))
                .description(folio_i18n::tr_static!("views-tasks-no-match"))
                .into_any_element()
        } else {
            uniform_list(
                "tasks-list",
                self.rows.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _w: &mut Window, cx| {
                    range.map(|i| this.render_row(i, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        let board_mode = self.mode == Mode::Board;
        if board_mode {
            self.ensure_board(window, cx);
        }
        // On a phone how it is grouped goes at the end of the same line, and there is no line for it alone.
        let group_pill = (phone && !board_mode).then(|| {
            let page = self.group == GroupBy::Page;
            self.pill("g-flip", if page { folio_i18n::tr_static!("views-tasks-by-page") } else { folio_i18n::tr_static!("views-tasks-by-date") }, false, cx, move |v, cx| {
                v.group = if page { GroupBy::Date } else { GroupBy::Page };
                v.rebuild();
                cx.notify();
            })
        });
        let modes = div()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .child(self.pill("m-list", folio_i18n::tr_static!("views-tasks-mode-list"), !board_mode, cx, |v, cx| v.set_mode(Mode::List, cx)))
            .child(self.pill("m-board", folio_i18n::tr_static!("views-kanban-board"), board_mode, cx, |v, cx| v.set_mode(Mode::Board, cx)))
            .children(group_pill.map(|p| div().flex_1().flex().justify_end().child(p)));
        let list = div()
            .id("tasks-list-wrap")
            .key_context(TASKS_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &TasksUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &TasksDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &TasksToggle, _, cx| {
                if let Some(id) = this.selected_item().map(|t| t.block_id.clone()) {
                    this.toggle(&id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TasksOpen, _, cx| {
                if let Some(id) = this.selected_item().map(|t| t.block_id.clone()) {
                    this.open(&id, cx);
                }
            }))
            .flex_1()
            .min_h_0()
            .w_full()
            .child(body);
        let main: AnyElement = match (&self.board, board_mode) {
            (Some(b), true) if self.loaded => div().flex_1().min_h_0().w_full().child(b.clone()).into_any_element(),
            _ => div().flex().flex_col().gap(t.space_3).flex_1().min_h_0().w_full().child(search).child(chips).children((!phone).then_some(options)).child(list).into_any_element(),
        };
        let main = folio_ui::motion::fade_in(div().flex().flex_col().flex_1().min_h_0().w_full().child(main), folio_ui::motion::replay_id("tasks-mode", self.mode_epoch), &t);

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .max_w(if board_mode { px(1500.) } else { t.content_max_width + t.space_10 * 2. })
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .px(if phone { t.space_4 } else { t.space_6 })
                    .pt(if phone { t.space_4 } else { t.space_8 })
                    .pb(t.space_4)
                    .child(PageHeader::new(folio_i18n::tr_static!("views-tasks-title")).subtitle(subtitle))
                    .children(self.capture.clone().filter(|_| !crate::peers::reader(cx)))
                    .child(modes)
                    .child(main),
            )
    }
}

// ------------------------------------------------------------------ the board

impl TasksView {
    /// The board's settings as saved in the notebook (also says whether it was left open).
    pub fn set_board_config(&mut self, raw: Option<String>, cx: &mut Context<Self>) {
        let raw = raw.unwrap_or_default();
        if raw == self.board_cfg {
            return;
        }
        let was = self.mode;
        self.board_cfg = raw;
        // The saved choice only counts before the user has switched in this session.
        if self.mode_epoch == 0 {
            let board = serde_json::from_str::<serde_json::Value>(&self.board_cfg).ok().and_then(|v| v.get("view").and_then(|s| s.as_str().map(str::to_owned)));
            self.mode = if board.as_deref() == Some("board") { Mode::Board } else { Mode::List };
        }
        if was != self.mode {
            cx.notify();
        }
        self.sync_board(cx);
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.mode_epoch += 1;
        let mut v = serde_json::from_str::<serde_json::Value>(&self.board_cfg).ok().filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
        let obj = v.as_object_mut().expect("object");
        if mode == Mode::Board {
            obj.insert("view".into(), "board".into());
        } else {
            obj.shift_remove("view");
        }
        self.board_cfg = serde_json::to_string(&v).unwrap_or_default();
        cx.emit(TasksEvent::BoardConfig(self.board_cfg.clone()));
        cx.notify();
    }

    /// Only `task` blocks are cards (a to-do has no status, date or priority to move).
    fn board_data(&self) -> BoardData {
        let cards = self
            .items
            .iter()
            .filter(|t| t.kind == folio_store::TaskKind::Task)
            .filter_map(|t| {
                let data = crate::task_block::parse(t.raw.as_deref()?)?;
                Some(crate::kanban::Card { key: t.block_id.clone(), data, page: Some((t.page_id.clone(), t.page_title.clone())) })
            })
            .collect();
        BoardData { config: crate::kanban::parse_config(&self.board_cfg), cards, clock: self.clock, title: folio_i18n::tr_static!("views-kanban-board").into(), subtitle: None, link: None }
    }

    fn sync_board(&mut self, cx: &mut Context<Self>) {
        if self.board.is_some() {
            let data = self.board_data();
            if let Some(b) = &self.board {
                b.update(cx, |b, cx| b.set_data(data, cx));
            }
        }
    }

    fn ensure_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.board.is_some() {
            return;
        }
        let data = self.board_data();
        let board = cx.new(|cx| {
            let mut b = BoardView::new(Host::Hub, data, cx);
            b.set_full(true, cx);
            b
        });
        self._board_sub = Some(cx.subscribe_in(&board, window, |this, _, ev: &BoardEvent, _, cx| this.on_board_event(ev, cx)));
        self.board = Some(board);
    }

    fn on_board_event(&mut self, ev: &BoardEvent, cx: &mut Context<Self>) {
        match ev {
            BoardEvent::Config(e) => {
                if let Some(new) = crate::kanban::edit_config(&self.board_cfg, e) {
                    self.board_cfg = new.clone();
                    cx.emit(TasksEvent::BoardConfig(new));
                    self.sync_board(cx);
                }
            }
            BoardEvent::Edit { key, edits } => self.edit_item(key, edits, cx),
            // Order inside a lane is the order of the notebook: only what the drop writes counts.
            BoardEvent::Drop(plan) => self.edit_item(&plan.key, &plan.edits, cx),
            BoardEvent::OpenPage { key } => self.open(key, cx),
            BoardEvent::Move { key } => {
                if let Some(item) = self.items.iter().find(|t| t.block_id == *key).cloned() {
                    cx.emit(TasksEvent::Move(item));
                }
            }
            _ => {}
        }
    }

    /// Change a task right away (so the board answers at once) and ask the app to write it.
    fn edit_item(&mut self, key: &str, edits: &[crate::task_block::Edit], cx: &mut Context<Self>) {
        let Some(item) = self.items.iter_mut().find(|t| t.block_id == key) else { return };
        let Some(raw) = item.raw.as_deref() else { return };
        let Some(new) = crate::kanban_view::apply_edits(raw, edits) else { return };
        let Some(data) = crate::task_block::parse(&new) else { return };
        let before = item.clone();
        item.done = data.done();
        item.due = data.due_date();
        item.priority = data.priority;
        item.tags = data.tags.clone();
        item.assignee = data.assignee.clone();
        item.text = data.title.clone();
        item.raw = Some(new);
        self.rebuild();
        self.sync_board(cx);
        cx.emit(TasksEvent::Edit { item: before, edits: edits.to_vec() });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::TaskKind;

    fn item(id: &str, page: &str, text: &str, done: bool, due: Option<&str>, kind: TaskKind) -> TaskItem {
        TaskItem {
            block_id: id.into(),
            page_id: page.into(),
            page_title: format!("Página {page}"),
            kind,
            text: text.into(),
            done,
            due: due.map(Into::into),
            priority: None,
            raw: None,
            tags: Vec::new(),
            assignee: None,
        }
    }

    fn sample() -> Vec<TaskItem> {
        vec![
            item("1", "p1", "zeta sin fecha", false, None, TaskKind::Todo),
            item("2", "p1", "Pagar luz", false, Some("2026-12-01"), TaskKind::Task),
            item("3", "p2", "Reunión hoy", false, Some("2026-12-10"), TaskKind::Task),
            item("4", "p2", "Viaje", false, Some("2026-12-30"), TaskKind::Task),
            item("5", "p2", "ya hecha", true, Some("2026-12-02"), TaskKind::Todo),
            item("6", "p1", "alfa sin fecha", false, None, TaskKind::Todo),
        ]
    }

    const TODAY: &str = "2026-12-10";

    #[test]
    fn groups_by_date_in_order() {
        let items = sample();
        let f = Filters { preset: TaskFilter::All, ..Default::default() };
        let idx = select(&items, &f, TODAY, &HashSet::new());
        let rows = build_rows(&items, &idx, GroupBy::Date, TODAY, &HashSet::new());
        let heads: Vec<String> = rows.iter().filter_map(|r| if let Row::Header { label, count } = r { Some(format!("{label}:{count}")) } else { None }).collect();
        assert_eq!(heads, ["Atrasadas:1", "Hoy:1", "Próximas:1", "Sin fecha:2", "Hechas:1"]);
        // within folio_i18n::tr_static!("views-kanban-lane-no-date"): by title, case-insensitive
        let nodate: Vec<&str> = rows.iter().filter_map(|r| if let Row::Task(i) = r { Some(items[*i].text.as_str()) } else { None }).collect();
        assert_eq!(nodate, ["Pagar luz", "Reunión hoy", "Viaje", "alfa sin fecha", "zeta sin fecha", "ya hecha"]);
    }

    #[test]
    fn groups_by_page() {
        let items = sample();
        let f = Filters { preset: TaskFilter::Open, ..Default::default() };
        let idx = select(&items, &f, TODAY, &HashSet::new());
        let rows = build_rows(&items, &idx, GroupBy::Page, TODAY, &HashSet::new());
        let heads: Vec<(&str, usize)> = rows.iter().filter_map(|r| if let Row::Header { label, count } = r { Some((label.as_str(), *count)) } else { None }).collect();
        assert_eq!(heads, [("Página p1", 3), ("Página p2", 2)]);
    }

    #[test]
    fn presets_and_search() {
        let items = sample();
        let sel = |f: Filters| select(&items, &f, TODAY, &HashSet::new()).len();
        assert_eq!(sel(Filters::default()), 5);
        assert_eq!(sel(Filters { preset: TaskFilter::Done, ..Default::default() }), 1);
        assert_eq!(sel(Filters { preset: TaskFilter::DueToday, ..Default::default() }), 1);
        assert_eq!(sel(Filters { preset: TaskFilter::Overdue, ..Default::default() }), 1);
        assert_eq!(sel(Filters { preset: TaskFilter::NoDate, ..Default::default() }), 2);
        assert_eq!(sel(Filters { preset: TaskFilter::Next7Days, ..Default::default() }), 1);
        assert_eq!(sel(Filters { query: "  LUZ ".into(), ..Default::default() }), 1);
        assert_eq!(sel(Filters { query: "página p2".into(), ..Default::default() }), 2);
        assert_eq!(sel(Filters { query: "nada".into(), ..Default::default() }), 0);
    }

    #[test]
    fn search_reaches_tags_and_assignee() {
        let mut t = item("1", "p", "x", false, None, TaskKind::Task);
        t.tags = vec!["Urgente".into()];
        t.assignee = Some("Marta".into());
        assert!(matches_query(&t, "urg"));
        assert!(matches_query(&t, "mart"));
        assert!(!matches_query(&t, "juan"));
    }

    #[test]
    fn leaving_tasks_stay_until_released() {
        let items = sample();
        let f = Filters::default();
        let mut done = items.clone();
        done[0].done = true; // just completed under the "open" filter
        let keep: HashSet<&str> = ["1"].into_iter().collect();
        assert_eq!(select(&done, &f, TODAY, &keep).len(), 5);
        assert_eq!(select(&done, &f, TODAY, &HashSet::new()).len(), 4);
    }

    #[test]
    fn a_leaving_task_fades_in_its_old_group() {
        let mut items = sample();
        items[0].done = true; // just completed: its date group would be Hechas
        let idx: Vec<usize> = (0..items.len()).collect();
        let heads = |keep: &HashSet<&str>| -> Vec<String> {
            build_rows(&items, &idx, GroupBy::Date, TODAY, keep)
                .iter()
                .filter_map(|r| if let Row::Header { label, count } = r { Some(format!("{label}:{count}")) } else { None })
                .collect()
        };
        assert_eq!(heads(&HashSet::new()), ["Atrasadas:1", "Hoy:1", "Próximas:1", "Sin fecha:1", "Hechas:2"]);
        let keep: HashSet<&str> = ["1"].into_iter().collect();
        assert_eq!(heads(&keep), ["Atrasadas:1", "Hoy:1", "Próximas:1", "Sin fecha:2", "Hechas:1"]);
    }

    #[test]
    fn keyboard_steps_skip_headers() {
        let rows = vec![Row::Header { label: "a".into(), count: 1 }, Row::Task(0), Row::Header { label: "b".into(), count: 1 }, Row::Task(1)];
        assert_eq!(step_row(&rows, None, 1), Some(1));
        assert_eq!(step_row(&rows, Some(1), 1), Some(3));
        assert_eq!(step_row(&rows, Some(3), 1), None);
        assert_eq!(step_row(&rows, Some(3), -1), Some(1));
        assert_eq!(step_row(&rows, Some(1), -1), None);
        assert_eq!(step_row(&rows, None, -1), Some(3));
    }

    #[test]
    fn markdown_is_inline_only() {
        assert_eq!(plain_text("Llamar a **Ana** `ya`"), "Llamar a Ana ya");
    }
}
