//! The database component: one per `database` block, in the page and full screen. It holds
//! the parsed data and what is only the view's (open menus, the cell being edited, drags,
//! scroll positions). Every change goes through [`DatabaseView::change`]: applied here at once,
//! encoded, and sent to the page as [`DbEvent::Write`], which writes the block (one undo step).
//! The page sends the block's text back with [`DatabaseView::set_source`] (after an undo too).

use folio_i18n::tr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use folio_core::database::{Around, Ctx, Database, PropType, Property, View, ViewType};
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{
    AnimationExt, AnyElement, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, ParentElement, Pixels,
    Point, Render, ScrollHandle, SharedString, Styled, Subscription, Window, canvas, div, prelude::*, px,
};
use serde_json::Value;

use crate::editor::{EditorEvent, TextEditor};
use crate::field::{FieldEvent, TextField};
use crate::textarea::TextArea;

use super::ui;

/// What the database asks the page for.
#[derive(Clone, Debug)]
pub enum DbEvent {
    /// The new text of the block (one undo step).
    Write(String),
    /// &tr!("editor-db-ui-full-screen") (`true`) or &tr!("editor-db-ui-back-to-the-page") (`false`).
    Fullscreen(bool),
    /// The column with the options of the chart opens or closes.
    Options(bool),
    /// A row was opened in one of the views of a panel: the panel shows it.
    Row(String),
    /// Its new name in the page (one undo step).
    Title(String),
    /// A link to a page in a cell (`folio://open/<id>`) was opened.
    OpenPage { page_id: String, block: Option<String>, new_tab: bool },
    /// What the others call it from now on.
    Name(String),
}

/// An open popover.
#[derive(Clone, Debug, PartialEq)]
pub enum Pop {
    AddView,
    /// A new view in the panel shown.
    AddTile,
    ViewMenu,
    /// Its name in the page.
    Title,
    /// What its rows are put together by, and what is worked out under a column.
    Group,
    Total(String),
    Property(String),
    AddProperty,
    /// What a form does not ask yet.
    FormAdd,
    PropConfig(String),
    Filter,
    Sort,
    Visible,
    Row(String),
    Select { row: String, prop: String },
    Date { row: String, prop: String },
    Relation { row: String, prop: String },
    Person { row: String, prop: String },
    Place { row: String, prop: String },
    Files { row: String, prop: String },
    /// An option of the chart, and the rows behind one of its slices.
    Chart(folio_core::database::chart::What),
    ChartRows(String, Vec<String>),
}

/// A chooser opened from inside a popover (a property, an operator, a type…).
#[derive(Clone, Debug, PartialEq)]
pub enum Sub {
    FilterProp(Vec<usize>, usize),
    FilterOp(Vec<usize>, usize),
    FilterValue(Vec<usize>, usize),
    SortProp(usize),
    PropType(String),
    /// Which database a relation points at.
    Target(String),
    /// What a rollup looks at there, and what it works out.
    RollupTarget(String),
    RollupOp(String),
}

pub struct CellEdit {
    pub row: String,
    pub prop: String,
    pub editor: Entity<TextEditor>,
    _sub: Subscription,
}

pub struct Resize {
    pub prop: String,
    pub start_x: f32,
    pub start_w: f32,
    pub width: f32,
}

/// Bounds painted last frame (window coordinates), for drag and drop and the full screen.
#[derive(Default)]
pub struct Geo {
    pub root: Bounds<Pixels>,
    /// Board columns by key, and cards by (column key, row id).
    pub cols: Vec<(String, Bounds<Pixels>)>,
    pub cards: Vec<(String, String, Bounds<Pixels>)>,
    /// Calendar days by day number.
    pub days: Vec<(i64, Bounds<Pixels>)>,
    /// The selected table cell (choosers opened from the keyboard appear under it).
    pub sel: Option<Bounds<Pixels>>,
}

pub struct Press {
    pub row: String,
    pub from: String,
    pub origin: Point<Pixels>,
    pub grab: Point<Pixels>,
    pub size: gpui::Size<Pixels>,
}

/// A card (board) or event (calendar) being dragged.
pub struct Drag {
    pub row: String,
    pub from: String,
    pub pos: Point<Pixels>,
    pub grab: Point<Pixels>,
    pub size: gpui::Size<Pixels>,
    /// Board: (column key, index among its cards); calendar: (day as text, 0).
    pub target: Option<(String, usize)>,
    pub epoch: usize,
}

pub const DRAG_SLOP: f32 = 4.;

pub struct DatabaseView {
    pub(super) db: Option<Database>,
    /// Its name in the page (`folio_core::database::TITLE` in what the block says of itself).
    pub(super) title: String,
    /// The pointer is over it, or something of it is open: its tools are seen.
    near: bool,
    /// The search has its field out.
    searching: bool,
    /// Rows asked for in each group, when they are more than fit at first.
    pub(super) more: HashMap<String, usize>,
    /// The picture of each row, in a gallery or a board.
    pub(super) covers: HashMap<usize, (String, crate::page_ext::ImgState)>,
    /// How wide what the view shows is (the cards of a gallery).
    pub(super) wide: Rc<std::cell::Cell<Pixels>>,
    /// The place it is shown in, if the same database is in others (`folio_core::database::PLACE`).
    place: Option<String>,
    source: String,
    pub(super) ctx: Ctx,
    pub(super) full: bool,
    pub(super) focus: FocusHandle,
    pub(super) geo: Rc<RefCell<Geo>>,
    /// Replays the entrance of the view's content when the view changes.
    pub(super) view_epoch: usize,
    pub(super) search: Entity<TextField>,
    pub(super) search_text: String,
    _search_sub: Subscription,
    pub(super) pop: Option<(Pop, Point<Pixels>)>,
    pub(super) pop_epoch: usize,
    pub(super) sub: Option<(Sub, Point<Pixels>)>,
    /// Text fields of the open popover, by role.
    pub(super) fields: HashMap<String, (Entity<TextArea>, Subscription)>,
    pub(super) edit: Option<CellEdit>,
    /// The cell the keyboard acts on (row id, property id).
    pub(super) selected: Option<(String, String)>,
    pub(super) resize: Option<Resize>,
    pub(super) press: Option<Press>,
    pub(super) drag: Option<Drag>,
    pub(super) drag_epoch: usize,
    /// The row open in the side sheet.
    pub(super) sheet: Option<String>,
    pub(super) sheet_presence: folio_ui::motion::Presence,
    /// Rows just added (entrance animation), with their epoch.
    pub(super) fresh: HashMap<String, usize>,
    pub(super) fresh_epoch: usize,
    /// The month the calendar shows (year, month); `None`: this month.
    pub(super) month: Option<(i64, u32)>,
    pub(super) scroll_x: ScrollHandle,
    pub(super) scroll_y: ScrollHandle,
    pub(super) last_click: Point<Pixels>,
    /// A change shown but not written yet (a filter value being typed).
    pub(super) pending: bool,
    /// The month the date chooser shows.
    pub(super) pick_month: (i64, u32),
    seq: usize,
    /// What the page lends (the notebook's writer, the remote pictures setting…).
    pub(super) host: super::media::DbHost,
    pub(super) media: super::media::Media,
    /// A timeline bar being dragged.
    pub(super) bar: Option<super::timeline::BarPress>,
    /// The tab strip; it brings the shown view's tab into sight when the view changes.
    tabs_scroll: ScrollHandle,
    tab_to_show: std::cell::Cell<bool>,
    pub(super) chart: super::chart::ChartUi,
    /// The databases its relations reach, and the names of the reader.
    pub(super) around: Around,
    pub(super) around_task: Option<gpui::Task<()>>,
    pub(super) saved_sub: Option<Subscription>,
    /// The databases of the notebook, for a relation to choose one.
    pub(super) others: Vec<folio_store::related::DatabaseRef>,
    /// The last thing the store could not do, said in the open popover.
    pub(super) failed: Option<String>,
    /// It shows this row only (the header of its page).
    pub(super) only: Option<String>,
    /// The date chooser: the next day pressed is the end.
    pub(super) pick_end: bool,
    pub(super) form: super::form::FormUi,
    pub(super) map: super::map::MapUi,
    /// It is one of the views of a panel, and shows that one only.
    pub(super) within: Option<super::panel::Within>,
    /// The views of the panel shown.
    pub(super) tiles: super::panel::Tiles,
    /// Where the chart starts, in the window.
    pub(super) chart_top: Rc<std::cell::Cell<Pixels>>,
}

impl EventEmitter<DbEvent> for DatabaseView {}

impl Focusable for DatabaseView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

fn now_ctx() -> Ctx {
    let c = crate::clock::Clock::now();
    Ctx { now_ms: c.now_ms, offset_ms: c.offset_ms }
}

impl DatabaseView {
    pub fn new(text: &str, place: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _ = window;
        let search = cx.new(|cx| TextField::plain("db-search", &tr!("editor-db-ui-search-in-view"), cx).icon(IconName::Search).max_chars(200));
        let sub = cx.subscribe(&search, |this: &mut Self, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => {
                this.search_text = f.read(cx).value().to_string();
                cx.notify();
            }
            FieldEvent::Escape => {
                f.update(cx, |f, cx| f.clear(cx));
                this.searching = false;
                cx.notify();
            }
            FieldEvent::Submit => {}
        });
        let mut me = Self {
            db: None,
            title: String::new(),
            near: false,
            searching: false,
            more: HashMap::new(),
            covers: HashMap::new(),
            wide: Default::default(),
            place,
            source: String::new(),
            ctx: now_ctx(),
            full: false,
            focus: cx.focus_handle(),
            geo: Rc::new(RefCell::new(Geo::default())),
            view_epoch: 0,
            search,
            search_text: String::new(),
            _search_sub: sub,
            pop: None,
            pop_epoch: 0,
            sub: None,
            fields: HashMap::new(),
            edit: None,
            selected: None,
            resize: None,
            press: None,
            drag: None,
            drag_epoch: 0,
            sheet: None,
            sheet_presence: folio_ui::motion::Presence::new(false),
            fresh: HashMap::new(),
            fresh_epoch: 0,
            month: None,
            scroll_x: ScrollHandle::new(),
            scroll_y: ScrollHandle::new(),
            last_click: Point::default(),
            pending: false,
            pick_month: (2026, 1),
            seq: 0,
            host: Default::default(),
            media: Default::default(),
            bar: None,
            tabs_scroll: ScrollHandle::new(),
            tab_to_show: std::cell::Cell::new(true),
            chart: Default::default(),
            around: Around::default(),
            around_task: None,
            saved_sub: None,
            others: Vec::new(),
            failed: None,
            only: None,
            pick_end: false,
            form: Default::default(),
            map: Default::default(),
            within: None,
            tiles: Default::default(),
            chart_top: Default::default(),
        };
        me.load(text);
        me
    }

    /// A view of a panel.
    pub(super) fn within(text: &str, place: Option<String>, within: super::panel::Within, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut me = Self::new(text, place, window, cx);
        me.set_within(within);
        me
    }

    pub(super) fn set_within(&mut self, within: super::panel::Within) {
        if let Some(db) = self.db.as_mut() {
            db.active_view_id = Some(within.view.clone());
        }
        self.within = Some(within);
    }

    pub(super) fn source(&self) -> &str {
        &self.source
    }

    pub(super) fn place(&self) -> Option<&str> {
        self.place.as_deref()
    }

    /// What a view of the panel changed: it is of the whole database, and the page writes it.
    pub(super) fn adopt(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.source == text {
            return;
        }
        self.load(text);
        self.ctx = now_ctx();
        cx.emit(DbEvent::Write(text.to_string()));
        cx.notify();
    }

    fn load(&mut self, text: &str) {
        self.source = text.to_string();
        self.db = if text.trim().is_empty() { Some(Database::empty()) } else { Database::parse_in(text, self.place.as_deref()) };
        if let (Some(db), Some(w)) = (self.db.as_mut(), &self.within) {
            db.active_view_id = Some(w.view.clone());
        }
        if let Some(db) = self.db.as_mut() {
            db.around = self.around.clone();
        }
    }

    /// It is the header of the page of this row.
    pub(super) fn show_only(&mut self, row: &str) {
        self.only = Some(row.to_string());
    }

    pub(super) fn only(&self) -> Option<&str> {
        self.only.as_deref()
    }

    /// Back to what is stored.
    pub(super) fn restore(&mut self, text: &str, cx: &mut Context<Self>) {
        self.load(text);
        cx.notify();
    }

    pub fn set_title(&mut self, title: &str, cx: &mut Context<Self>) {
        if self.title != title {
            self.title = title.to_string();
            cx.notify();
        }
    }

    /// The block's text, from the page. Nothing happens when it is what we already have.
    pub fn set_source(&mut self, text: &str, place: Option<String>, cx: &mut Context<Self>) {
        if self.source == text && self.place == place {
            return;
        }
        self.place = place;
        let before = self.db.as_ref().map(|d| d.active_view().id.clone());
        self.load(text);
        self.ctx = now_ctx();
        let Some(db) = &self.db else {
            self.edit = None;
            self.pop = None;
            cx.notify();
            return;
        };
        if before.as_deref() != Some(db.active_view().id.as_str()) {
            self.view_epoch += 1;
        }
        // What refers to rows or properties that are gone closes.
        let has_row = |id: &str| db.row(id).is_some();
        let has_prop = |id: &str| db.property(id).is_some();
        let drop_edit = self.edit.as_ref().is_some_and(|e| !has_row(&e.row) || !has_prop(&e.prop));
        let drop_sheet = self.sheet.as_deref().is_some_and(|r| !has_row(r));
        let drop_sel = self.selected.as_ref().is_some_and(|(r, p)| !has_row(r) || !has_prop(p));
        let stale = match self.pop.as_ref().map(|p| &p.0) {
            Some(Pop::Property(p) | Pop::PropConfig(p)) => !has_prop(p),
            Some(Pop::Row(r)) => !has_row(r),
            Some(Pop::Select { row, prop } | Pop::Date { row, prop } | Pop::Relation { row, prop } | Pop::Person { row, prop } | Pop::Place { row, prop } | Pop::Files { row, prop }) => !has_row(row) || !has_prop(prop),
            _ => false,
        };
        if drop_edit {
            self.edit = None;
        }
        if drop_sel {
            self.selected = None;
        }
        if drop_sheet {
            self.close_sheet(cx);
        }
        if stale {
            self.close_pop(cx);
        }
        cx.notify();
    }

    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn root_bounds(&self) -> Bounds<Pixels> {
        self.geo.borrow().root
    }

    pub(super) fn db(&self) -> &Database {
        self.db.as_ref().expect("database")
    }

    pub(super) fn active(&self) -> &View {
        self.db().active_view()
    }

    pub(super) fn locked(&self) -> bool {
        self.within.as_ref().is_some_and(|w| w.held) || self.db.as_ref().is_some_and(|d| d.active_view().locked)
    }

    pub(super) fn next_id(&mut self) -> usize {
        self.seq += 1;
        self.seq
    }

    /// Apply `f` to the data; when it changed something, the page writes it (one undo step).
    pub(super) fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Database) -> bool) -> bool {
        let who = self.who(cx);
        let Some(db) = self.db.as_mut() else { return false };
        let before = db.active_view().id.clone();
        let was = db.clone();
        if !f(db) {
            return false;
        }
        db.stamp(&was, now_ctx().now_ms, who.as_deref());
        let left = self.chart.open && (db.active_view().id != before || db.active_view().ty != ViewType::Chart);
        if left {
            self.chart.open = false;
            cx.emit(DbEvent::Options(false));
        }
        if (db.active_view().id != before || db.active_view().ty != ViewType::Panel)
            && let Some(e) = self.tiles.take_options()
        {
            e.update(cx, |v, cx| v.toggle_chart_panel(false, cx));
            cx.emit(DbEvent::Options(false));
        }
        if db.active_view().id != before {
            self.view_epoch += 1;
            self.tab_to_show.set(true);
        }
        // (a view of a panel is shown here only: the block goes on showing the panel)
        let mine = self.within.as_ref().map(|w| std::mem::replace(&mut db.active_view_id, w.outer.clone()));
        let text = db.encode();
        if let Some(mine) = mine {
            db.active_view_id = mine;
        }
        if text == self.source {
            return false;
        }
        self.source = text.clone();
        self.ctx = now_ctx();
        cx.emit(DbEvent::Write(text));
        cx.notify();
        true
    }

    /// Set one cell.
    pub(super) fn set_cell(&mut self, row: &str, prop: &str, v: Value, cx: &mut Context<Self>) {
        let (row, prop) = (row.to_string(), prop.to_string());
        self.change(cx, |db| db.set_value(&row, &prop, v));
    }

    /// A new row (after `after`, or at the end) with some values; it slides in.
    pub(super) fn add_row(&mut self, after: Option<String>, values: Vec<(String, Value)>, cx: &mut Context<Self>) -> Option<String> {
        if self.locked() {
            return None;
        }
        let mut new = None;
        self.change(cx, |db| {
            let id = db.add_row(after.as_deref());
            for (p, v) in &values {
                db.set_value(&id, p, v.clone());
            }
            new = Some(id);
            true
        });
        if let Some(id) = &new {
            self.fresh_epoch += 1;
            self.fresh.insert(id.clone(), self.fresh_epoch);
        }
        new
    }

    pub(super) fn set_active(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.close_pop(cx);
        self.edit = None;
        self.selected = None;
        self.change(cx, |db| {
            if db.active_view_id.as_deref() == Some(id.as_str()) || db.view(&id).is_none() {
                return false;
            }
            db.active_view_id = Some(id);
            true
        });
    }

    // ------------------------------------------------------------------------ popovers

    pub(super) fn open_pop(&mut self, pop: Pop, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.fields.clear();
        self.sub = None;
        self.pop_epoch += 1;
        self.pop = Some((pop.clone(), at));
        // Escape and the arrows reach the database unless a field of the popover takes the focus.
        window.focus(&self.focus, cx);
        self.prepare_fields(&pop, window, cx);
        cx.notify();
    }

    pub(super) fn close_pop(&mut self, cx: &mut Context<Self>) {
        if self.pop.is_some() || self.sub.is_some() {
            // The fields are read before the popover goes.
            self.commit_fields(cx);
            self.pop = None;
            self.sub = None;
            self.fields.clear();
            cx.notify();
        }
    }

    /// A text field of the open popover (created once per popover).
    pub(super) fn field(&mut self, key: &str, initial: &str, placeholder: &str, focus: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextArea> {
        if let Some((f, _)) = self.fields.get(key) {
            return f.clone();
        }
        let n = self.next_id();
        let id = format!("db-field-{n}");
        let f = cx.new(|cx| {
            let mut f = TextArea::new(&id, placeholder, cx).max_chars(2000).max_lines(10);
            f.set_value(initial, cx);
            f
        });
        let k = key.to_string();
        let sub = cx.subscribe_in(&f, window, move |this: &mut Self, f, ev: &FieldEvent, window, cx| {
            let text = f.read(cx).value().to_string();
            this.on_field(&k, ev, &text, window, cx);
        });
        if focus {
            f.update(cx, |f, cx| {
                f.select_all(cx);
                f.focus(window, cx);
            });
        }
        self.fields.insert(key.to_string(), (f.clone(), sub));
        f
    }

    pub(super) fn field_text(&self, key: &str, cx: &gpui::App) -> Option<String> {
        self.fields.get(key).map(|(f, _)| f.read(cx).value().to_string())
    }

    // ---------------------------------------------------------------------- cell editing

    /// Begin editing a cell: text in place, a chooser for the rest, a toggle for a checkbox.
    pub(super) fn start_edit(&mut self, row: &str, prop: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        let Some(p) = self.db.as_ref().and_then(|d| d.property(prop)).cloned() else { return };
        self.selected = Some((row.to_string(), prop.to_string()));
        let (row, prop) = (row.to_string(), prop.to_string());
        match p.ty {
            ty if ty.is_fixed() => {}
            PropType::Checkbox => {
                let on = self.db().row(&row).map(|r| folio_core::database::value::sanitize(&p, r.values.get(&prop)) == Value::Bool(true)).unwrap_or(false);
                self.set_cell(&row, &prop, Value::Bool(!on), cx);
            }
            PropType::Select | PropType::MultiSelect => self.open_pop(Pop::Select { row, prop }, at, window, cx),
            PropType::Date => self.open_pop(Pop::Date { row, prop }, at, window, cx),
            PropType::Relation => self.open_pop(Pop::Relation { row, prop }, at, window, cx),
            PropType::Files => self.open_pop(Pop::Files { row, prop }, at, window, cx),
            PropType::Person => self.open_pop(Pop::Person { row, prop }, at, window, cx),
            PropType::Place => self.open_pop(Pop::Place { row, prop }, at, window, cx),
            _ => self.start_text_edit(&row, &prop, window, cx),
        }
        cx.notify();
    }

    fn start_text_edit(&mut self, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_pop(cx);
        self.commit_edit(cx);
        let Some(db) = &self.db else { return };
        let (Some(r), Some(p)) = (db.row(row), db.property(prop)) else { return };
        let text = folio_core::database::value::display(&folio_core::database::value::sanitize(p, r.values.get(prop)));
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let end = text.len();
        editor.update(cx, |e, cx| {
            e.set_smart_paste(false);
            e.load(text, end..end, window, cx);
            e.focus(window, cx);
        });
        let sub = cx.subscribe_in(&editor, window, move |this: &mut Self, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter => {
                this.commit_edit(cx);
                this.move_selection(0, 1, cx);
                window.focus(&this.focus, cx);
            }
            EditorEvent::Indent { outdent } => {
                this.commit_edit(cx);
                this.move_selection(if *outdent { -1 } else { 1 }, 0, cx);
                window.focus(&this.focus, cx);
            }
            EditorEvent::Blurred => this.commit_edit(cx),
            EditorEvent::Escape => {
                this.edit = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            _ => {}
        });
        self.edit = Some(CellEdit { row: row.to_string(), prop: prop.to_string(), editor, _sub: sub });
        cx.notify();
    }

    /// Save the cell being edited (its text is kept).
    pub(super) fn commit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edit.take() else { return };
        let text = e.editor.read(cx).text().trim_end_matches('\n').to_string();
        self.set_cell(&e.row, &e.prop, Value::String(text), cx);
        cx.notify();
    }

    /// Move the selected cell by columns / rows in the shown table.
    pub(super) fn move_selection(&mut self, dx: i32, dy: i32, cx: &mut Context<Self>) {
        let Some((row, prop)) = self.selected.clone() else { return };
        let Some(db) = &self.db else { return };
        let view = db.active_view();
        let rows: Vec<usize> = self.laid().into_iter().filter(|(s, _)| s.as_ref().is_none_or(|s| !s.folded)).flat_map(|x| x.1).collect();
        let props: Vec<String> = db.visible_properties(view).iter().map(|p| p.id.clone()).collect();
        let (Some(ri), Some(pi)) = (rows.iter().position(|&i| db.rows[i].id == row), props.iter().position(|p| *p == prop)) else { return };
        let ni = (ri as i32 + dy).clamp(0, rows.len() as i32 - 1) as usize;
        let np = (pi as i32 + dx).clamp(0, props.len() as i32 - 1) as usize;
        self.selected = Some((db.rows[rows[ni]].id.clone(), props[np].clone()));
        cx.notify();
    }

    // -------------------------------------------------------------------------- the sheet

    pub(super) fn open_sheet(&mut self, row: &str, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.close_pop(cx);
        if self.within.is_some() {
            // It has the room of the whole panel.
            cx.emit(DbEvent::Row(row.to_string()));
            return;
        }
        let hold = tokens(cx).motion_base;
        self.sheet = Some(row.to_string());
        self.sheet_presence.set(true, hold, cx);
        cx.notify();
    }

    pub(super) fn close_sheet(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.sheet_presence.set(false, hold, cx);
        cx.notify();
    }

    // ------------------------------------------------------------------------- keyboard

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if k.key == "escape" {
            if self.sub.take().is_some() {
                cx.notify();
            } else if self.pop.is_some() {
                self.close_pop(cx);
                window.focus(&self.focus, cx);
            } else if self.drag.take().is_some() || self.bar.take().is_some() {
                cx.notify();
            } else if self.chart.open {
                self.toggle_chart_panel(false, cx);
            } else if self.sheet.is_some() && self.sheet_presence.is_open() {
                self.close_sheet(cx);
            } else if self.selected.take().is_some() {
                cx.notify();
            } else if self.full {
                cx.emit(DbEvent::Fullscreen(false));
            } else {
                return;
            }
            cx.stop_propagation();
            return;
        }
        if self.edit.is_some() || self.pop.is_some() || !self.focus.is_focused(window) {
            return;
        }
        let m = &k.modifiers;
        if m.control || m.platform || m.alt {
            return;
        }
        let Some((row, prop)) = self.selected.clone() else { return };
        match k.key.as_str() {
            "up" => self.move_selection(0, -1, cx),
            "down" => self.move_selection(0, 1, cx),
            "left" => self.move_selection(-1, 0, cx),
            "right" | "tab" => self.move_selection(if m.shift { -1 } else { 1 }, 0, cx),
            "enter" | "f2" => {
                let at = self.geo.borrow().sel.map(|b| b.bottom_left() + gpui::point(px(0.), px(4.))).unwrap_or(self.last_click);
                self.start_edit(&row, &prop, at, window, cx);
            }
            _ if !self.locked() && k.key_char.as_deref().is_some_and(|c| !c.is_empty() && !c.chars().any(char::is_control)) => {
                // Typing on a selected text cell starts editing it with what was typed.
                let ty = self.db.as_ref().and_then(|d| d.property(&prop)).map(|p| p.ty);
                if !ty.is_some_and(|t| matches!(t, PropType::Text | PropType::Number | PropType::Url | PropType::Email | PropType::Phone | PropType::AiGenerated)) {
                    return;
                }
                let typed = k.key_char.clone().unwrap_or_default();
                self.start_text_edit(&row, &prop, window, cx);
                if let Some(e) = &self.edit {
                    let len = typed.len();
                    e.editor.update(cx, |ed, cx| ed.load(typed, len..len, window, cx));
                }
            }
            "backspace" | "delete" if !self.locked() => {
                let ty = self.db.as_ref().and_then(|d| d.property(&prop)).map(|p| p.ty);
                if let Some(ty) = ty.filter(|t| !t.is_fixed()) {
                    let v = if ty.is_list() { Value::Array(Vec::new()) } else if ty == PropType::Checkbox { Value::Bool(false) } else { Value::String(String::new()) };
                    self.set_cell(&row, &prop, v, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---------------------------------------------------------------------------- render

    /// One of the buttons at the right: an icon with its name over it, and what it has on (`2`).
    fn header_tool(&self, t: &Tokens, id: &'static str, icon: IconName, name: String, on: Option<String>) -> folio_ui::Tap {
        ui::tool(t, id, icon, on.clone(), on.is_some()).when(on.is_none(), |d| d.px(px(0.)).w(t.control_sm).justify_center()).tooltip(folio_ui::prelude::Tooltip::text(name))
    }

    /// Its name, its views and, when the pointer is near, what is done with it.
    fn render_header(&self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let phone = t.phone.is_some();
        let always = self.full || phone || folio_ui::touch::active();
        let near = always || self.near || self.pop.is_some() || self.searching;
        let seen = folio_ui::motion::glided_bool(SharedString::from(format!("db-near-{}", cx.entity_id())), t, near, t.motion_base, 0., window, cx).clamp(0., 1.);
        let out = folio_ui::motion::glided_bool(SharedString::from(format!("db-search-{}", cx.entity_id())), t, self.searching, t.motion_base, 0., window, cx).clamp(0., 1.);
        let db = self.db();
        let view = db.active_view();
        let active = view.id.clone();
        let locked = self.locked();
        let views = db.tabs();
        let alone = views.len() == 1 && !self.title.is_empty();
        let mut tabs = div().id("db-tabs").flex().items_center().gap(t.space_0_5).min_w_0().map(folio_ui::touch::sideways).track_scroll(&self.tabs_scroll);
        if self.tab_to_show.replace(false)
            && let Some(ix) = views.iter().position(|v| v.id == active)
        {
            self.tabs_scroll.scroll_to_item(ix);
        }
        for v in &views {
            let on = v.id == active;
            let id = v.id.clone();
            let tab = folio_ui::tap(SharedString::from(format!("db-tab-{}", v.id)))
                .flex_none()
                .h(t.control_sm)
                .px(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .rounded(t.radius_sm)
                .text_size(t.text_meta)
                .cursor_pointer()
                .text_color(if on { t.text_strong } else { t.text_secondary })
                .when(on && !alone, |d| d.bg(t.surface_hover))
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(ui::view_icon(v.ty)).size(t.icon_sm).color(if on { t.accent } else { t.text_faint }))
                .child(SharedString::from(v.name.clone()))
                .when(v.locked, |d| d.child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if this.db().active_view().id == id {
                        // A second click on the shown view opens its options.
                        this.open_pop(Pop::ViewMenu, ev.position + gpui::point(px(0.), px(16.)), window, cx);
                    } else {
                        this.set_active(&id, cx);
                    }
                }));
            tabs = tabs.child(tab);
        }
        // "+" stays in sight however many views there are (the tabs scroll, it does not).
        let add = (!locked).then(|| {
            div().flex_none().opacity(seen).child(ui::tool(t, "db-add-view", IconName::Plus, None, false).on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.open_pop(Pop::AddView, ev.position + gpui::point(px(0.), px(14.)), window, cx);
            })))
        });
        let title = (!self.title.is_empty()).then(|| {
            div()
                .id("db-title")
                .flex_none()
                .max_w(gpui::relative(if phone || views.len() > 3 { 1. } else { 0.6 }))
                .truncate()
                .mr(t.space_2)
                .font_family(t.title_family())
                .text_size(t.text_h2 * 0.82)
                .text_color(t.text_strong)
                .when(!locked, |d| d.cursor_text())
                .child(SharedString::from(folio_core::parse_inline(&self.title).into_iter().map(|s| s.text).collect::<String>()))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if !this.locked() {
                        this.open_pop(Pop::Title, gpui::point(ev.position.x, ev.position.y + px(16.)), window, cx);
                    }
                }))
        });

        // What is on is always in sight; the rest, when it is near.
        let pop = |d: folio_ui::Tap, pop: Pop, cx: &mut Context<Self>| {
            d.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.open_pop(pop.clone(), ev.position + gpui::point(px(-8.), px(16.)), window, cx);
            }))
        };
        let dim = |on: bool, d: folio_ui::Tap| div().flex_none().opacity(if on { 1. } else { seen }).child(d);
        let n_filter = view.filter.as_ref().map(|f| f.count()).unwrap_or(0);
        let n_sort = view.sorts.len();
        let count = |n: usize| (n > 0).then(|| n.to_string());
        let mut tools = div().flex_none().flex().items_center().gap(px(2.));
        if self.full {
            let rows = folio_core::database::view_rows(db, view, self.ctx, &self.search_text).len();
            let says = if rows == db.rows.len() { tr!("editor-db-ui-rows-count", count = rows as i64) } else { tr!("editor-db-ui-rows-of", shown = rows as i64, total = db.rows.len() as i64) };
            tools = tools.child(div().text_size(t.text_xs).text_color(t.text_faint).pr(t.space_1).child(SharedString::from(says)));
        }
        let field = || div().text_size(t.text_sm).overflow_hidden().child(self.search.clone());
        if out > 0.01 && !phone {
            tools = tools.child(field().w(px(180. * out)).opacity(out));
        }
        tools = tools.child(dim(
            self.searching,
            self.header_tool(t, "db-search-tool", if self.searching { IconName::X } else { IconName::Search }, tr!("editor-db-ui-search-in-view"), None).on_click(cx.listener(|this, _, window, cx| {
                this.searching = !this.searching;
                if this.searching {
                    let focus = this.search.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                } else {
                    this.search.update(cx, |f, cx| f.clear(cx));
                    window.focus(&this.focus, cx);
                }
                cx.notify();
            })),
        ));
        // (each view of a panel has its own)
        if !locked && view.ty != ViewType::Panel {
            let f = self.header_tool(t, "db-filter", IconName::Filter, tr!("editor-db-ui-filter"), count(n_filter));
            tools = tools.child(dim(n_filter > 0, pop(f, Pop::Filter, cx)));
            let f = self.header_tool(t, "db-sort", IconName::ArrowDown, tr!("editor-db-ui-sort"), count(n_sort));
            tools = tools.child(dim(n_sort > 0, pop(f, Pop::Sort, cx)));
        }
        let f = self.header_tool(t, "db-view-opts", IconName::SlidersHorizontal, tr!("editor-db-ui-view"), None);
        tools = tools.child(dim(false, pop(f, Pop::ViewMenu, cx)));
        let full = self.full;
        let (label, icon) = if full { (tr!("editor-db-ui-back-to-the-page"), IconName::ArrowLeft) } else { (tr!("editor-db-ui-full-screen"), IconName::Maximize2) };
        tools = tools.child(dim(false, self.header_tool(t, "db-full", icon, label, None).on_click(cx.listener(move |_, _, _, cx| cx.emit(DbEvent::Fullscreen(!full))))));
        if !locked && !matches!(view.ty, ViewType::Chart | ViewType::Form) {
            tools = tools.child(dim(
                full,
                self.header_tool(t, "db-new-row", IconName::Plus, tr!("editor-db-ui-new-row"), None).when(full, |d| d.bg(t.accent_faint)).on_click(cx.listener(|this, _, window, cx| {
                    if let Some(id) = this.add_row(None, this.defaults_for_view(), cx) {
                        this.after_add(&id, window, cx);
                    }
                })),
            ));
        }
        let strip = div().flex_1().min_w_0().flex().items_center().gap(t.space_0_5).when(alone, |d| d.opacity(seen)).child(tabs.flex_initial()).children(add);
        let row = div().flex().items_center().min_h(t.control_snug);
        // On a phone, or over many views, the name has a line of its own; on a phone the search too.
        let apart = phone || views.len() > 3;
        div()
            .flex()
            .flex_col()
            .pb(t.space_1)
            .map(|d| if apart { d.children(title.map(|x| row.pb(t.space_1).child(x))).child(div().flex().items_center().child(strip).child(tools)) } else { d.child(row.children(title).child(strip).child(tools)) })
            .when(phone && out > 0.01, |d| d.child(field().w_full().pt(t.space_1).opacity(out)))
            .into_any_element()
    }

    /// Values a new row gets in the shown view (what its filter asks for, when simple).
    pub(super) fn defaults_for_view(&self) -> Vec<(String, Value)> {
        self.db.as_ref().map(|d| d.defaults(d.active_view())).unwrap_or_default()
    }

    /// After &tr!("editor-db-ui-new"): the table edits the title; other views open the row.
    pub(super) fn after_add(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ty = self.active().ty;
        if ty == ViewType::Table {
            let title = self.db().title_property().id.clone();
            self.selected = Some((id.to_string(), title.clone()));
            if self.full {
                self.scroll_y.scroll_to_bottom();
            }
            self.start_text_edit(id, &title, window, cx);
        } else {
            self.open_sheet(id, cx);
        }
    }

    fn render_unreadable(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        // What the block holds, as it is (cut when very long): the user sees what is kept.
        const MAX: usize = 4000;
        let mut shown: String = self.source.chars().take(MAX).collect();
        if self.source.chars().count() > MAX {
            shown.push_str("\n…");
        }
        let source = div()
            .id("db-unreadable-source")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(t.space_2_5)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.surface_sunken)
            .font_family(t.mono.clone())
            .text_size(t.text_xs)
            .text_color(t.text_secondary)
            .child(div().flex_none().child(SharedString::from(if shown.trim().is_empty() { tr!("editor-db-ui-empty-value") } else { shown })));
        div()
            .id("db-unreadable")
            .w_full()
            .h_full()
            .p(t.space_4)
            .flex()
            .flex_col()
            .gap(t.space_2)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.warning_border)
            .bg(t.warning_soft)
            .text_size(t.text_sm)
            .child(div().flex().items_center().gap(t.space_2).text_color(t.text_strong).child(Icon::new(IconName::TriangleAlert).size(t.icon_md).color(t.warning)).child(tr!("editor-db-ui-couldnt-read-this-database")))
            .child(div().text_color(t.text_secondary).child(tr!("editor-db-ui-unreadable-detail", shortcut = crate::wording::shortcut("Mod+Z"))))
            .child(source)
            .child(div().flex().child(ui::tool(t, "db-reset", IconName::RefreshCw, Some(tr!("editor-db-ui-start-over").into()), true).on_click(cx.listener(|this, _, _, cx| {
                let text = Database::empty().encode();
                this.source = text.clone();
                this.db = Some(Database::empty());
                cx.emit(DbEvent::Write(text));
                cx.notify();
            }))))
            .into_any_element()
    }

    fn render_content(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ty = self.active().ty;
        self.covers = if matches!(ty, ViewType::Gallery | ViewType::Board) { self.pictures(cx) } else { HashMap::new() };
        let body = match ty {
            ViewType::Table => self.render_table(t, window, cx),
            ViewType::List => self.render_list(t, window, cx),
            ViewType::Board => self.render_board(t, cx),
            ViewType::Calendar => self.render_calendar(t, cx),
            ViewType::Gallery => self.render_gallery(t, window, cx),
            ViewType::Timeline => self.render_timeline(t, cx),
            ViewType::Chart => self.render_chart(t, window, cx),
            ViewType::Panel => self.render_panel(t, window, cx),
            ViewType::Form => self.render_form(t, window, cx),
            ViewType::Map => self.render_map(t, window, cx),
        };
        // Changing the view: the new one fades and slides in.
        let id = folio_ui::motion::replay_id("db-view-in", self.view_epoch);
        let still = t.reduce_motion;
        let el = div().relative().map(|d| if self.flows() { d.w_full() } else { d.size_full() }).child(body);
        if self.view_epoch == 0 {
            return el.into_any_element();
        }
        el.with_animation(id, folio_ui::motion::anim(t, t.motion_base, t.ease_out), move |e, v| e.opacity(v).top(if still { px(0.) } else { px(6. * (1. - v)) })).into_any_element()
    }

    /// In the page, as tall as what it shows.
    pub(super) fn flows(&self) -> bool {
        !self.full && !matches!(self.active().ty, ViewType::Calendar | ViewType::Timeline | ViewType::Map)
    }

    /// A property by id (cloned, for closures).
    pub(super) fn prop(&self, id: &str) -> Option<Property> {
        self.db.as_ref().and_then(|d| d.property(id)).cloned()
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.sheet_presence.mounted() && self.sheet.is_some() {
            self.sheet = None;
        }
        let geo = self.geo.clone();
        let probe = canvas(move |b, _, _| geo.borrow_mut().root = b, |_, _, _, _| {}).absolute().top_0().left_0().size_full();
        let mut root = div()
            .id("database")
            .track_focus(&self.focus)
            .key_context("Database")
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                this.near = *on;
                cx.notify();
            }))
            .relative()
            .flex()
            .flex_col()
            .w_full()
            // A quick click can end before the window listeners of `render_drag_layer` exist.
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.on_up(cx)))
            // Any press inside gives the database the focus first (cards and bars stop the press
            // from bubbling), so Ctrl+Z right after a drag reaches the page through it.
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                if this.edit.is_none() && this.pop.is_none() && !this.focus.contains_focused(window, cx) {
                    window.focus(&this.focus, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                // The page must not take a press inside the database for one on its background.
                cx.stop_propagation();
                this.last_click = ev.position;
                if this.edit.is_none() && this.pop.is_none() && !this.focus.contains_focused(window, cx) {
                    window.focus(&this.focus, cx);
                }
            }))
            .child(probe);
        if self.db.is_none() {
            return root.h(px(super::BLOCK_H)).my(px(4.)).child(self.render_unreadable(&t, cx));
        }
        if let Some(row) = self.only.clone() {
            if self.db().row(&row).is_none() {
                return root;
            }
            let cells = self.render_row(&t, &row, window, cx);
            return root.child(cells).children(self.render_pop(&t, window, cx));
        }
        root = if self.full { root.size_full().px(t.space_6).pt(t.space_4).pb(t.space_3) } else if self.flows() { root.when(self.within.is_none(), |d| d.my(px(4.))) } else { root.h(px(super::BLOCK_H)).my(px(4.)) };
        // The sheet of a row needs its room, however few rows there are.
        let sheet = self.sheet.is_some() && self.sheet_presence.is_open();
        let room = folio_ui::motion::glided_bool(SharedString::from(format!("db-room-{}", cx.entity_id())), &t, sheet, t.motion_base, 0., window, cx);
        if self.flows() {
            root = root.min_h(px(super::BLOCK_H * room));
        }
        let content = self.render_content(&t, window, cx);
        root = root
            .children(self.within.is_none().then(|| self.render_header(&t, window, cx)))
            .child({
                let (wide, weak) = (self.wide.clone(), cx.entity().downgrade());
                let boxed = matches!(self.active().ty, ViewType::Calendar | ViewType::Timeline | ViewType::Map);
                div()
                    .relative()
                    .when(!self.flows(), |d| d.flex_1().min_h_0())
                    .when(boxed, |d| d.rounded(t.radius_md).border_1().border_color(t.border_subtle).overflow_hidden())
                    .child(
                        canvas(
                            move |b, window, _| {
                                if wide.replace(b.size.width) != b.size.width {
                                    let weak = weak.clone();
                                    window.on_next_frame(move |_, cx| drop(weak.update(cx, |_, cx| cx.notify())));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(content)
            })
            .children(self.render_drag_layer(&t, cx))
            .children(self.render_sheet(&t, window, cx))
            .children(self.render_pop(&t, window, cx));
        root
    }
}
