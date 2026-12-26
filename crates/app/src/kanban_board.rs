//! The Kanban board component, shared by the `kanban` block in a page, its full-screen mode and
//! the Tasks screen. It owns what is only the view's: filter pills, drag and drop, the open
//! side sheet, inline editors, menus and scroll positions. It never writes tasks itself: data
//! comes in through [`BoardView::set_data`] and every change goes out as a [`BoardEvent`] that
//! the host applies (one undo step each) before sending the new data back.
//!
//! The data model (lanes, filters, what a drop writes) is `kanban.rs`; the sheet and the menus
//! are `kanban_sheet.rs`.

use folio_i18n::tr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use web_time::Duration;

use folio_store::TaskPriority;
use folio_ui::primitives::{Avatar, Checkbox, ControlSize};
use folio_ui::{Icon, IconName, Tokens, mix, tokens};
use gpui::{
    AnimationExt, AnyElement, Bounds, Context, CursorStyle, DispatchPhase, ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render,
    ScrollHandle, SharedString, Size, Styled, Subscription, Window, anchored, canvas, deferred, div, point, prelude::*, px, size,
};

use crate::blocks::inline_text;
use crate::clock::Clock;
use crate::editor::{EditorEvent, TextEditor};
use crate::kanban::{self, Card, Config, ConfigEdit, Dir, DropPlan, Group, Lane, Preset, Sort, Tint, View, Wip};
use crate::task_block::Edit;
use crate::theme::Theme;

/// Height of the board when it is a block of a page (the lanes scroll inside it).
pub const BLOCK_H: f32 = 560.;
const LANE_MIN_W: f32 = 220.;
const COLLAPSED_W: f32 = 48.;
/// Below this width the board uses the narrow layout: one lane almost fills the width.
const NARROW_W: f32 = 640.;
/// Pixels the pointer has to move before a press on a card becomes a drag.
const DRAG_SLOP: f32 = 4.;

/// Where the board lives: the groupings offered differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Page,
    Hub,
}

/// What the host gives the board.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardData {
    pub config: Config,
    pub cards: Vec<Card>,
    pub clock: Clock,
    pub title: String,
    /// Under the title in the full-screen board (the page the board belongs to).
    pub subtitle: Option<String>,
    /// The board is one that can bring tasks from a service.
    pub link: Option<BoardLink>,
}

/// Which block it is, and what it is linked to (`links/board.rs`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoardLink {
    pub page: String,
    pub block: String,
    pub link: Option<folio_connect::linked::Link>,
    /// The other half of the cards that have one.
    pub exts: HashMap<String, folio_connect::linked::Ext>,
}

/// A change the board asks its host for.
#[derive(Clone, Debug)]
pub enum BoardEvent {
    Config(ConfigEdit),
    /// A card was dropped (or moved with the keyboard): edits and place as ONE undo step.
    Drop(DropPlan),
    /// Edits to one task as ONE undo step.
    Edit { key: String, edits: Vec<Edit> },
    /// A card typed into a lane's folio_i18n::tr_static!("views-kanban-add-card").
    AddCard { lane: String, title: String },
    /// folio_i18n::tr_static!("views-kanban-add-task"): a new empty task in the first lane; the host opens its sheet.
    AddTask,
    Delete { key: String },
    /// «Traer tareas de…».
    Link,
    /// The pill: bring and send now.
    Sync,
    /// A card both sides changed: what is here stays, or what is there.
    Settle { key: String, here: bool },
    /// To another page.
    Move { key: String },
    OpenPage { key: String },
    /// folio_i18n::tr_static!("views-canvas-fullscreen") (`true`) or folio_i18n::tr_static!("views-canvas-back-to-page") (`false`).
    Fullscreen(bool),
}

/// Bounds of what was painted last frame, in window coordinates (drag and drop reads them).
#[derive(Default)]
pub struct Geo {
    pub root: Bounds<Pixels>,
    /// Where the columns go: what the header and the filters leave, however high they are.
    area: Bounds<Pixels>,
    pub lanes: HashMap<String, Bounds<Pixels>>,
    pub bodies: HashMap<String, Bounds<Pixels>>,
    pub cards: HashMap<(String, String), Bounds<Pixels>>,
}

struct Press {
    key: String,
    lane: String,
    origin: Point<Pixels>,
    grab: Point<Pixels>,
    size: Size<Pixels>,
    on_title: bool,
}

struct Drag {
    key: String,
    from: String,
    size: Size<Pixels>,
    grab: Point<Pixels>,
    pos: Point<Pixels>,
    /// Lane and position the card would land at; `None` over a lane that refuses drops.
    target: Option<(String, usize)>,
    /// The lane under the pointer, whether it accepts drops or not.
    over: Option<String>,
    epoch: usize,
    /// The place of the gap in each lane that has had one (a lane the pointer left closes it where it was).
    gaps: HashMap<String, usize>,
    ticking: bool,
}

/// A menu of the board, open at a window position.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuState {
    Lane(String),
    Group,
    Sort,
    Options,
    Filter,
    Hidden,
    /// The status picker of the sheet.
    SheetStatus,
}

pub struct TitleEdit {
    pub key: String,
    pub editor: Entity<TextEditor>,
    pub _sub: Subscription,
}

pub struct Adding {
    pub lane: String,
    pub editor: Entity<TextEditor>,
    pub _sub: Subscription,
}

pub struct Renaming {
    pub lane: String,
    pub editor: Entity<TextEditor>,
    pub _sub: Subscription,
}

pub struct BoardView {
    pub(crate) host: Host,
    pub(crate) data: BoardData,
    pub(crate) preset: Preset,
    lanes: Vec<Lane>,
    lanes_dirty: bool,
    pub(crate) focus: FocusHandle,
    /// The card the keyboard acts on.
    pub(crate) selected: Option<String>,
    scroll: ScrollHandle,
    lane_scroll: RefCell<HashMap<String, ScrollHandle>>,
    pub(crate) geo: Rc<RefCell<Geo>>,
    press: Option<Press>,
    drag: Option<Drag>,
    drag_epoch: usize,
    settled: Option<(String, usize)>,
    settle_epoch: usize,
    pub(crate) full: bool,
    pub(crate) menu: Option<(MenuState, Point<Pixels>)>,
    pub(crate) title_edit: Option<TitleEdit>,
    pub(crate) adding: Option<Adding>,
    pub(crate) renaming: Option<Renaming>,
    pub(crate) sheet: Option<crate::kanban_sheet::Sheet>,
    pub(crate) sheet_presence: folio_ui::motion::Presence,
    pub(crate) sheet_epoch: usize,
}

impl EventEmitter<BoardEvent> for BoardView {}

impl Focusable for BoardView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

pub fn tint_color(t: &Tokens, tint: Tint) -> Hsla {
    match tint {
        Tint::Argb(c) => gpui::rgb(c & 0x00FF_FFFF).into(),
        Tint::Neutral => t.text_faint,
        Tint::Danger => t.danger,
        Tint::Warning => t.warning,
        Tint::Info => t.info,
        Tint::Success => t.success,
    }
}

/// `colorArgb` of a colour (what a picked swatch is stored as).
pub fn to_argb(c: Hsla) -> u32 {
    let r: gpui::Rgba = c.into();
    let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
    0xFF00_0000 | byte(r.r) << 16 | byte(r.g) << 8 | byte(r.b)
}

impl BoardView {
    pub fn new(host: Host, data: BoardData, cx: &mut Context<Self>) -> Self {
        if let Some(l) = crate::links::links(cx).filter(|_| host == Host::Page) {
            cx.observe(&l, |this: &mut Self, _, cx| {
                if this.data.link.as_ref().is_some_and(|l| l.link.is_some()) {
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            host,
            data,
            preset: Preset::All,
            lanes: Vec::new(),
            lanes_dirty: true,
            focus: cx.focus_handle(),
            selected: None,
            scroll: ScrollHandle::new(),
            lane_scroll: RefCell::new(HashMap::new()),
            geo: Rc::new(RefCell::new(Geo::default())),
            press: None,
            drag: None,
            drag_epoch: 0,
            settled: None,
            settle_epoch: 0,
            full: false,
            menu: None,
            title_edit: None,
            adding: None,
            renaming: None,
            sheet: None,
            sheet_presence: folio_ui::motion::Presence::new(false),
            sheet_epoch: 0,
        }
    }

    /// New data from the host. Nothing happens (no repaint) when it did not change.
    pub fn set_data(&mut self, data: BoardData, cx: &mut Context<Self>) {
        if self.data == data {
            return;
        }
        self.data = data;
        self.lanes_dirty = true;
        // A card that is gone cannot stay open, selected or being edited.
        let has = |k: &str, cards: &[Card]| cards.iter().any(|c| c.key == k);
        if self.selected.as_deref().is_some_and(|k| !has(k, &self.data.cards)) {
            self.selected = None;
        }
        if self.sheet.as_ref().is_some_and(|s| !has(&s.key, &self.data.cards)) {
            self.close_sheet(cx);
        }
        if self.title_edit.as_ref().is_some_and(|e| !has(&e.key, &self.data.cards)) {
            self.title_edit = None;
        }
        if self.drag.as_ref().is_some_and(|d| !has(&d.key, &self.data.cards)) {
            self.drag = None;
        }
        cx.notify();
    }

    pub fn data(&self) -> &BoardData {
        &self.data
    }

    /// Full-screen look (no frame, folio_i18n::tr_static!("views-canvas-back-to-page") instead of folio_i18n::tr_static!("views-canvas-fullscreen")).
    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            cx.notify();
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn view_of<'a>(&'a self, today: &'a str, week_end: &'a str, today_day: i64) -> View<'a> {
        View {
            cfg: &self.data.config,
            group: self.data.config.group,
            sort: self.data.config.sort,
            preset: self.preset,
            show_done: self.data.config.show_done,
            today,
            week_end,
            today_day,
        }
    }

    fn ensure_lanes(&mut self) {
        if !self.lanes_dirty {
            return;
        }
        let day = self.data.clock.today();
        let today = self.data.clock.today_iso();
        let week_end = folio_store::queries::iso_date(day + (6 - crate::clock::weekday(day) as i64));
        let view = self.view_of(&today, &week_end, day);
        self.lanes = kanban::build_lanes(&self.data.cards, &view);
        self.lanes_dirty = false;
    }

    pub(crate) fn lanes(&mut self) -> &[Lane] {
        self.ensure_lanes();
        &self.lanes
    }

    pub(crate) fn card(&self, key: &str) -> Option<&Card> {
        self.data.cards.iter().find(|c| c.key == key)
    }

    pub(crate) fn set_preset(&mut self, p: Preset, cx: &mut Context<Self>) {
        if self.preset != p {
            self.preset = p;
            self.lanes_dirty = true;
            cx.notify();
        }
    }

    pub(crate) fn config_edit(&mut self, e: ConfigEdit, cx: &mut Context<Self>) {
        cx.emit(BoardEvent::Config(e));
    }

    pub(crate) fn edit_card(&mut self, key: &str, edits: Vec<Edit>, cx: &mut Context<Self>) {
        if !edits.is_empty() {
            cx.emit(BoardEvent::Edit { key: key.to_string(), edits });
        }
    }

    fn lane_handle(&self, lane: &str) -> ScrollHandle {
        self.lane_scroll.borrow_mut().entry(lane.to_string()).or_default().clone()
    }

    // ------------------------------------------------------------------ pointer

    fn begin_press(&mut self, key: &str, lane: &str, ev: &MouseDownEvent, on_title: bool, window: &mut Window, cx: &mut Context<Self>) {
        let b = self.geo.borrow().cards.get(&(lane.to_string(), key.to_string())).copied();
        let b = b.unwrap_or_else(|| Bounds::new(ev.position, size(px(LANE_MIN_W - 16.), px(60.))));
        self.press = Some(Press {
            key: key.to_string(),
            lane: lane.to_string(),
            origin: ev.position,
            grab: ev.position - b.origin,
            size: b.size,
            on_title,
        });
        self.selected = Some(key.to_string());
        self.menu = None;
        // Finish an inline edit elsewhere first (its text is kept).
        if self.title_edit.as_ref().is_some_and(|e| e.key != key) {
            self.commit_title(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            if self.drag.is_some() {
                self.finish_drag(true, cx);
            }
            self.press = None;
            return;
        }
        if let Some(p) = &self.press {
            let moved = ((ev.position.x - p.origin.x).abs()).max((ev.position.y - p.origin.y).abs());
            if moved >= px(DRAG_SLOP) {
                let p = self.press.take().unwrap();
                // A blocked task stays where it is until it is unblocked (its red mark says why).
                if self.card(&p.key).is_some_and(|c| c.data.blocked) {
                    return;
                }
                self.begin_drag(p, ev.position, cx);
            }
        }
        if self.drag.is_some() {
            self.drag.as_mut().unwrap().pos = ev.position;
            self.update_target(cx);
            cx.notify();
        }
    }

    fn on_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            self.finish_drag(true, cx);
            return;
        }
        let Some(p) = self.press.take() else { return };
        // A click that did not move: the title edits in place, the rest of the card opens the sheet.
        if p.on_title && self.sheet.is_none() {
            self.start_title_edit(&p.key, window, cx);
        } else {
            self.open_sheet(&p.key, window, cx);
        }
    }

    fn begin_drag(&mut self, p: Press, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag_epoch += 1;
        self.drag = Some(Drag {
            key: p.key,
            from: p.lane,
            size: p.size,
            grab: p.grab,
            pos,
            target: None,
            over: None,
            epoch: self.drag_epoch,
            gaps: HashMap::new(),
            ticking: false,
        });
        self.menu = None;
        self.title_edit = None;
        self.update_target(cx);
        self.start_ticker(cx);
    }

    /// Where the pointer would drop the card: the lane under it and the position among its cards.
    fn update_target(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.drag.as_ref() else { return };
        let (pos, key) = (d.pos, d.key.clone());
        self.ensure_lanes();
        let geo = self.geo.borrow();
        let spans: Vec<(f32, f32)> = self
            .lanes
            .iter()
            .map(|l| geo.lanes.get(&l.key).map_or((f32::MAX, f32::MAX), |b| (f32::from(b.left()), f32::from(b.right()))))
            .collect();
        let Some(li) = kanban::lane_at(&spans, f32::from(pos.x)) else { return };
        let lane = &self.lanes[li];
        let over = lane.key.clone();
        let target = if !lane.droppable {
            None
        } else if lane.collapsed {
            Some((lane.key.clone(), lane.cards.len()))
        } else {
            let mids: Vec<f32> = lane
                .cards
                .iter()
                .map(|&i| &self.data.cards[i])
                .filter(|c| c.key != key)
                .filter_map(|c| geo.cards.get(&(lane.key.clone(), c.key.clone())))
                .map(|b| f32::from(b.top() + b.size.height / 2.))
                .collect();
            Some((lane.key.clone(), kanban::target_index(&mids, f32::from(pos.y))))
        };
        drop(geo);
        let d = self.drag.as_mut().unwrap();
        d.over = Some(over);
        if let Some((l, i)) = &target {
            d.gaps.insert(l.clone(), *i);
        }
        if d.target != target {
            d.target = target;
            cx.notify();
        }
    }

    /// Scrolls the lane and the board while the pointer is near their edges.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.drag.as_mut() else { return };
        if d.ticking {
            return;
        }
        d.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let alive = this.update(cx, |b, cx| b.tick(cx)).unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.drag.as_ref() else { return false };
        let pos = d.pos;
        let target_lane = d.target.as_ref().map(|t| t.0.clone());
        let (mut moved, geo) = (false, self.geo.borrow());
        // Vertically: the lane under the pointer.
        if let Some(lane) = target_lane
            && let Some(body) = geo.bodies.get(&lane)
        {
            let dy = kanban::edge_scroll(f32::from(pos.y), f32::from(body.top()), f32::from(body.bottom()), 44., 16.);
            if dy != 0. {
                let h = self.lane_handle(&lane);
                let (off, max) = (h.offset(), h.max_offset());
                let y = (f32::from(off.y) - dy).clamp(-f32::from(max.y), 0.);
                if y != f32::from(off.y) {
                    h.set_offset(point(off.x, px(y)));
                    moved = true;
                }
            }
        }
        // Horizontally: the board.
        let root = geo.root;
        drop(geo);
        let dx = kanban::edge_scroll(f32::from(pos.x), f32::from(root.left()), f32::from(root.right()), 56., 22.);
        if dx != 0. {
            let (off, max) = (self.scroll.offset(), self.scroll.max_offset());
            let x = (f32::from(off.x) - dx).clamp(-f32::from(max.x), 0.);
            if x != f32::from(off.x) {
                self.scroll.set_offset(point(px(x), off.y));
                moved = true;
            }
        }
        if moved {
            self.update_target(cx);
            cx.notify();
        }
        true
    }

    /// End the drag: `commit` drops the card where the gap is, otherwise it goes back.
    fn finish_drag(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(d) = self.drag.take() else { return };
        cx.notify();
        if !commit {
            return;
        }
        let Some((to, index)) = d.target.clone() else { return };
        let day = self.data.clock.today();
        let today = self.data.clock.today_iso();
        let week_end = folio_store::queries::iso_date(day + (6 - crate::clock::weekday(day) as i64));
        self.ensure_lanes();
        let view = self.view_of(&today, &week_end, day);
        let plan = kanban::plan_drop(&self.data.cards, &self.lanes, &view, &d.key, &d.from, &to, index);
        if let Some(plan) = plan {
            self.settle_epoch += 1;
            self.settled = Some((plan.key.clone(), self.settle_epoch));
            cx.emit(BoardEvent::Drop(plan));
        }
    }

    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.drag.is_some() || self.press.is_some();
        self.press = None;
        self.finish_drag(false, cx);
        was
    }

    // ------------------------------------------------------------------ keyboard

    pub(crate) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        if k.key == "escape" {
            if self.cancel_drag(cx) {
                cx.stop_propagation();
            } else if self.menu.take().is_some() {
                cx.notify();
                cx.stop_propagation();
            } else if self.sheet.is_some() {
                self.close_sheet(cx);
                cx.stop_propagation();
            } else if self.selected.take().is_some() {
                cx.notify();
                cx.stop_propagation();
            } else if self.full {
                cx.emit(BoardEvent::Fullscreen(false));
                cx.stop_propagation();
            }
            return;
        }
        if self.title_edit.is_some() || self.adding.is_some() || self.renaming.is_some() {
            return;
        }
        // The card keys (Space, Enter, arrows…) are for the board itself: never while a text is being typed in
        // the sheet, whose keys bubble up to here, nor behind an open sheet.
        let on_board = self.focus.is_focused(window);
        if !on_board || self.sheet_key().is_some() {
            if on_board && !(m.alt || m.control || m.platform) {
                cx.stop_propagation();
            }
            return;
        }
        let Some(sel) = self.selected.clone() else { return };
        if let Some(dir) = kanban::dir_for_key(&k.key, m.alt, m.control || m.platform, m.shift) {
            self.key_move(&sel, dir, cx);
            cx.stop_propagation();
            return;
        }
        if m.alt || m.control || m.platform {
            return;
        }
        match k.key.as_str() {
            "enter" => self.open_sheet(&sel, window, cx),
            "space" => {
                if let Some(c) = self.card(&sel) {
                    let edits = kanban::toggle_done_edits(&self.data.config, c);
                    self.edit_card(&sel, edits, cx);
                }
            }
            "f2" => self.start_title_edit(&sel, window, cx),
            "up" | "down" | "left" | "right" => self.step_selection(&k.key, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Alt + arrow on a card: move it to the next lane or one place up or down.
    pub fn key_move(&mut self, key: &str, dir: Dir, cx: &mut Context<Self>) -> bool {
        // A blocked card stays where it is, as with the mouse.
        if self.card(key).is_some_and(|c| c.data.blocked) {
            return false;
        }
        let day = self.data.clock.today();
        let today = self.data.clock.today_iso();
        let week_end = folio_store::queries::iso_date(day + (6 - crate::clock::weekday(day) as i64));
        self.ensure_lanes();
        let view = self.view_of(&today, &week_end, day);
        // The lane the card is shown in (the first one, when it has several tags).
        let Some(from) = self.lanes.iter().find(|l| l.cards.iter().any(|&i| self.data.cards[i].key == key)).map(|l| l.key.clone()) else {
            return false;
        };
        let Some(plan) = kanban::key_move(&self.data.cards, &self.lanes, &view, key, &from, dir) else { return false };
        self.settle_epoch += 1;
        self.settled = Some((plan.key.clone(), self.settle_epoch));
        cx.emit(BoardEvent::Drop(plan));
        true
    }

    fn step_selection(&mut self, key: &str, cx: &mut Context<Self>) {
        self.ensure_lanes();
        let Some(sel) = self.selected.clone() else { return };
        let Some(li) = self.lanes.iter().position(|l| l.cards.iter().any(|&i| self.data.cards[i].key == sel)) else { return };
        let pos = self.lanes[li].cards.iter().position(|&i| self.data.cards[i].key == sel).unwrap_or(0);
        let next = match key {
            "up" => pos.checked_sub(1).map(|p| (li, p)),
            "down" => (pos + 1 < self.lanes[li].cards.len()).then_some((li, pos + 1)),
            "left" | "right" => {
                let step: isize = if key == "left" { -1 } else { 1 };
                let mut j = li as isize + step;
                let mut found = None;
                while j >= 0 && (j as usize) < self.lanes.len() {
                    let l = &self.lanes[j as usize];
                    if !l.cards.is_empty() && !l.collapsed {
                        found = Some((j as usize, pos.min(l.cards.len() - 1)));
                        break;
                    }
                    j += step;
                }
                found
            }
            _ => None,
        };
        if let Some((l, p)) = next {
            self.selected = Some(self.data.cards[self.lanes[l].cards[p]].key.clone());
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ inline editors

    pub(crate) fn make_editor(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextEditor> {
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let end = text.len();
        editor.update(cx, |e, cx| {
            e.set_smart_paste(false);
            e.load(text.to_string(), end..end, window, cx);
            e.focus(window, cx);
        });
        editor
    }

    pub(crate) fn commit_title(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.title_edit.take() else { return };
        let text = e.editor.read(cx).text().trim().to_string();
        if self.card(&e.key).is_some_and(|c| c.data.title != text) {
            self.edit_card(&e.key, vec![Edit::Title(text)], cx);
        }
        cx.notify();
    }
}

impl BoardView {
    pub(crate) fn start_title_edit(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(key) else { return };
        let (text, key) = (card.data.title.clone(), key.to_string());
        let editor = self.make_editor(&text, window, cx);
        let sub = cx.subscribe_in(&editor, window, move |this, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter | EditorEvent::Blurred => {
                this.commit_title(cx);
                if matches!(ev, EditorEvent::Enter) {
                    window.focus(&this.focus, cx);
                }
            }
            EditorEvent::Escape => {
                this.title_edit = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            _ => {}
        });
        self.title_edit = Some(TitleEdit { key, editor, _sub: sub });
        cx.notify();
    }

    /// Open the folio_i18n::tr_static!("views-kanban-add-card") field of `lane`.
    pub(crate) fn begin_adding(&mut self, lane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.make_editor("", window, cx);
        let lane_key = lane.to_string();
        let sub = cx.subscribe_in(&editor, window, move |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter => {
                let title = ed.read(cx).text().trim().to_string();
                if !title.is_empty() {
                    cx.emit(BoardEvent::AddCard { lane: lane_key.clone(), title });
                    ed.update(cx, |e, cx| e.load(String::new(), 0..0, window, cx));
                }
            }
            EditorEvent::Escape => {
                this.adding = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            EditorEvent::Blurred => {
                let title = ed.read(cx).text().trim().to_string();
                if !title.is_empty() {
                    cx.emit(BoardEvent::AddCard { lane: lane_key.clone(), title });
                }
                this.adding = None;
                cx.notify();
            }
            _ => {}
        });
        self.adding = Some(Adding { lane: lane.to_string(), editor, _sub: sub });
        cx.notify();
    }

    pub(crate) fn begin_rename(&mut self, lane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(col) = self.data.config.columns.iter().find(|c| c.id == lane) else { return };
        let label = col.label();
        let editor = self.make_editor(&label, window, cx);
        let id = lane.to_string();
        let sub = cx.subscribe_in(&editor, window, move |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter | EditorEvent::Blurred => {
                let text = ed.read(cx).text().trim().to_string();
                this.renaming = None;
                if !text.is_empty() {
                    cx.emit(BoardEvent::Config(ConfigEdit::Rename(id.clone(), text)));
                }
                if matches!(ev, EditorEvent::Enter) {
                    window.focus(&this.focus, cx);
                }
                cx.notify();
            }
            EditorEvent::Escape => {
                this.renaming = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            _ => {}
        });
        self.renaming = Some(Renaming { lane: lane.to_string(), editor, _sub: sub });
        self.menu = None;
        cx.notify();
    }

    // ------------------------------------------------------------------ rendering

    fn pill(&self, t: &Tokens, id: impl Into<ElementId>, label: &str, on: bool) -> folio_ui::Tap {
        let (bg, bd, fg) = if on { (t.accent_soft, t.accent_border, t.text_strong) } else { (gpui::transparent_black(), t.border, t.text_secondary) };
        let (hover, strong) = (t.surface_hover, t.text_strong);
        folio_ui::tap(id)
            .h(t.control_sm)
            .px(t.space_2_5)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .rounded(t.radius_full)
            .border_1()
            .border_color(bd)
            .bg(bg)
            .text_color(fg)
            .text_size(t.text_meta)
            .whitespace_nowrap()
            .cursor_pointer()
            .when(!on, move |d| d.hover(move |s| s.bg(hover).text_color(strong)))
            .child(SharedString::from(label.to_string()))
    }

    fn render_bar(&self, t: &Tokens, narrow: bool, cx: &Context<Self>) -> AnyElement {
        let group = self.data.config.group;
        let sort = self.data.config.sort;
        let weak = cx.entity().downgrade();
        let open_at = move |state: MenuState| {
            let w = weak.clone();
            move |ev: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                w.update(cx, |this, cx| {
                    this.menu = Some((state.clone(), ev.position()));
                    cx.notify();
                })
                .ok();
            }
        };
        let mut bar = div().flex().flex_wrap().items_center().gap(t.space_1_5).pb(t.space_3);
        if narrow {
            // One dropdown for the filters instead of the pills.
            let on = self.preset != Preset::All;
            bar = bar.child(
                self.pill(t, "kb-filter", self.preset.label(), on)
                    .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
                    .on_click(open_at(MenuState::Filter)),
            );
        } else {
            for p in Preset::ALL {
                let on = self.preset == p;
                bar = bar.child(self.pill(t, ("kb-preset", p as usize), p.label(), on).on_click(cx.listener(move |this, _, _, cx| this.set_preset(p, cx))));
            }
        }
        bar = bar.child(div().flex_1().min_w(px(8.)));
        let group_label = group.label();
        bar = bar
            .child(
                self.pill(t, "kb-group", group_label, false)
                    .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
                    .on_click(open_at(MenuState::Group)),
            )
            .child(
                self.pill(t, "kb-sort", sort.label(), false)
                    .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
                    .on_click(open_at(MenuState::Sort)),
            )
            .child(
                self.pill(t, "kb-options", "", false)
                    .px(t.space_2)
                    .child(Icon::new(IconName::SlidersHorizontal).size(t.icon_sm).color(t.text_secondary))
                    .on_click(open_at(MenuState::Options)),
            )
            .when(self.host == Host::Page, |d| d.child(
                folio_ui::tap("kb-add-task")
                    .h(t.control_sm)
                    .px(t.space_3)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_1_5)
                    .rounded(t.radius_full)
                    .bg(t.accent)
                    .text_color(t.on_accent)
                    .text_size(t.text_meta)
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.on_accent))
                    // (on a phone the word would send it to a line of its own)
                    .children(t.phone.is_none().then(|| folio_i18n::tr_static!("views-kanban-add-task")))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(BoardEvent::AddTask))),
            ));
        bar.into_any_element()
    }

    fn render_header(&self, t: &Tokens, narrow: bool, cx: &Context<Self>) -> AnyElement {
        let open = self.data.cards.iter().filter(|c| !c.data.done()).count();
        let done = self.data.cards.len() - open;
        let counts = tr!("views-kanban-counts", open = open, done = done);
        let full = self.full;
        // (in a narrow one there is no room for both)
        let linked = self.data.link.as_ref().is_some_and(|l| l.link.is_some());
        let mut head = div().flex().items_center().gap(t.space_2_5).pb(t.space_3).min_h(t.control_lg);
        head = head
            .child(
                div()
                    .size(t.control_snug)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_sm)
                    .bg(t.accent_soft)
                    .child(Icon::new(IconName::LayoutGrid).size(t.icon_md).color(t.accent)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(t.serif.clone())
                            .text_size(t.text_h2 * 0.9)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .truncate()
                            .child(SharedString::from(self.data.title.clone())),
                    )
                    .when_some(self.data.subtitle.clone().filter(|_| full), |d, s| {
                        d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(format!("{s} · {counts}"))))
                    }),
            )
            .when(!full && !(narrow && linked), |d| d.child(div().text_size(t.text_meta).text_color(t.text_faint).child(SharedString::from(counts.clone()))))
            .children(self.link_pill(t, cx))
            .child(div().flex_1());
        if self.host == Host::Page {
            let (label, icon) = if full { (folio_i18n::tr_static!("views-canvas-back-to-page"), IconName::ArrowLeft) } else { (folio_i18n::tr_static!("views-canvas-fullscreen"), IconName::Maximize2) };
            head = head.child(
                folio_ui::tap("kb-full")
                    .h(t.control_sm)
                    .px(t.space_2)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_1_5)
                    .rounded(t.radius_sm)
                    .text_size(t.text_meta)
                    .text_color(t.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover).text_color(t.text_strong))
                    .child(Icon::new(icon).size(t.icon_sm).color(t.text_faint))
                    .children(t.phone.is_none().then_some(label))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(BoardEvent::Fullscreen(!full)))),
            );
        }
        head.into_any_element()
    }

    /// One card; `ghost` draws it as the floating copy under the pointer (no handlers).
    #[allow(clippy::too_many_arguments)]
    fn render_card(&self, t: &Tokens, theme: &Theme, card: &Card, lane: &str, ghost: bool, cx: &Context<Self>) -> AnyElement {
        let d = &card.data;
        let clock = self.data.clock;
        let today = clock.today();
        let today_iso = clock.today_iso();
        let key = card.key.clone();
        let done = d.done();
        let editing = self.title_edit.as_ref().filter(|e| e.key == key).map(|e| e.editor.clone());
        let selected = !ghost && self.selected.as_deref() == Some(key.as_str());
        let overdue = !done && d.due_date().is_some_and(|x| x.as_str() < today_iso.as_str());
        let due_today = !done && d.due_date().is_some_and(|x| x == today_iso);

        // Title.
        let title: AnyElement = match editing {
            Some(e) if !ghost => div().flex_1().min_w_0().child(e).into_any_element(),
            _ => {
                let (el, _) = if d.title.trim().is_empty() {
                    (div().text_color(t.text_faint).child(folio_i18n::tr_static!("views-tasks-untitled")).into_any_element(), None)
                } else {
                    inline_text(&d.title, theme)
                };
                let colored = if done {
                    div().text_color(t.text_faint).line_through().child(el)
                } else if d.blocked {
                    div().text_color(t.danger_text).line_through().child(el)
                } else {
                    div().text_color(t.text_strong).child(el)
                };
                let mut tt = div()
                    .id(SharedString::from(format!("kt-{lane}-{key}")))
                    .flex_1()
                    .min_w_0()
                    .text_size(t.text_md)
                    .line_height(t.text_md * 1.4)
                    .font_weight(FontWeight::MEDIUM)
                    .child(colored);
                if !ghost {
                    let (k, l) = (key.clone(), lane.to_string());
                    tt = tt.cursor_text().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.begin_press(&k, &l, ev, true, window, cx);
                        }),
                    );
                }
                tt.into_any_element()
            }
        };

        let check = {
            let (k, c2) = (key.clone(), cx.entity().downgrade());
            let cb = Checkbox::new(SharedString::from(format!("kck-{lane}-{key}")), done).on_change(move |_, _, cx| {
                c2.update(cx, |this, cx| {
                    if let Some(c) = this.card(&k) {
                        let edits = kanban::toggle_done_edits(&this.data.config, c);
                        this.edit_card(&k, edits, cx);
                    }
                })
                .ok();
            });
            div().flex_none().mt(px(1.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(cb)
        };

        // Meta row: priority bars, due date, subtasks, flags.
        let mut meta = div().flex().items_center().flex_wrap().gap_x(t.space_2).gap_y(t.space_1_5).pl(t.space_6 + t.space_0_5).min_h(px(20.));
        let mut has_meta = false;
        if let Some(p) = d.priority {
            let (level, color) = match p {
                TaskPriority::Highest | TaskPriority::High => (3, t.warning),
                TaskPriority::Medium => (2, t.info),
                TaskPriority::Low | TaskPriority::Lowest => (1, t.text_faint),
            };
            let mut bars = div().flex().items_end().gap(px(2.)).h(px(12.));
            for (i, h) in [5., 8., 12.].into_iter().enumerate() {
                bars = bars.child(div().w(px(3.5)).h(px(h)).rounded(px(1.)).bg(if i < level { color } else { t.chip }));
            }
            meta = meta.child(bars);
            has_meta = true;
        }
        if let Some(label) = crate::task_view::due_text(d, today) {
            let (fg, bg, bd) = if overdue {
                (t.danger_text, Some(t.danger_soft), Some(t.danger_border))
            } else if due_today {
                (t.warning, Some(t.warning_soft), None)
            } else {
                (t.text_faint, None, None)
            };
            meta = meta.child(
                div()
                    .h(px(20.))
                    .px(t.space_1_5)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(t.radius_xs + px(1.))
                    .text_size(t.text_xs)
                    .text_color(fg)
                    .when_some(bg, |d, c| d.bg(c))
                    .when_some(bd, |d, c| d.border_1().border_color(c))
                    .child(Icon::new(IconName::Calendar).size(t.icon_xs).color(fg))
                    .child(SharedString::from(label)),
            );
            has_meta = true;
        }
        if !d.subtasks.is_empty() {
            let (n, total) = (d.subtasks.iter().filter(|s| s.done).count(), d.subtasks.len());
            let full = n == total;
            let frac = n as f32 / total as f32;
            meta = meta.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(if full { t.accent_text } else { t.text_faint })
                    .child(
                        div()
                            .w(px(26.))
                            .h(px(4.))
                            .rounded_full()
                            .bg(t.chip)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(frac)).rounded_full().bg(t.accent)),
                    )
                    .child(SharedString::from(format!("{n}/{total}"))),
            );
            has_meta = true;
        }
        if d.blocked {
            meta = meta.child(
                div()
                    .h(px(20.))
                    .px(t.space_1_5)
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .rounded(t.radius_xs + px(1.))
                    .bg(t.danger_soft)
                    .text_size(t.text_xs)
                    .text_color(t.danger_text)
                    .child(Icon::new(IconName::CircleAlert).size(t.icon_xs).color(t.danger_text))
                    .child(folio_i18n::tr_static!("views-tasks-blocked")),
            );
            has_meta = true;
        }
        // A description: a small mark, the text is in the sheet.
        if d.has_description() {
            meta = meta.child(Icon::new(IconName::FileText).size(t.icon_xs).color(t.text_faint));
            has_meta = true;
        }
        if d.recurrence.is_some() {
            meta = meta.child(Icon::new(IconName::RefreshCw).size(t.icon_xs).color(t.text_faint));
            has_meta = true;
        }
        if d.reminder {
            meta = meta.child(Icon::new(IconName::Bell).size(t.icon_xs).color(t.text_faint));
            has_meta = true;
        }
        if let Some((_, page)) = &card.page {
            meta = meta.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .min_w_0()
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::FileText).size(t.icon_xs).color(t.text_faint))
                    .child(div().truncate().child(SharedString::from(if page.trim().is_empty() { folio_i18n::tr_static!("common-untitled").to_string() } else { page.clone() }))),
            );
            has_meta = true;
        }

        // Tags and assignee.
        let mut tags = div().flex().flex_wrap().items_center().gap(t.space_1_5).pl(t.space_6 + t.space_0_5);
        let has_tags = !d.tags.is_empty() || d.assignee.is_some();
        for tag in d.tags.iter().take(3) {
            tags = tags.child(
                div()
                    .px(t.space_1_5)
                    .py(px(1.))
                    .rounded(t.radius_xs + px(1.))
                    .bg(t.chip)
                    .text_size(t.text_caption)
                    .text_color(t.text_secondary)
                    .whitespace_nowrap()
                    .child(SharedString::from(format!("#{tag}"))),
            );
        }
        if let Some(a) = &d.assignee {
            tags = tags.child(div().flex_none().ml_auto().child(Avatar::new(a.clone()).size(ControlSize::Sm).diameter(px(20.)).ring(t.surface)));
        }

        let (ext_line, clash) = self.ext_els(t, card, ghost, cx);
        let settled = self.settled.as_ref().filter(|(k, _)| *k == key).map(|(_, e)| *e);
        let mut el = folio_ui::tap(SharedString::from(format!("kcard-{lane}-{key}-{}", ghost as u8)))
            .group(SharedString::from(format!("kg-{lane}-{key}")))
            .relative()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .py(t.space_2_5)
            .px(t.space_3)
            .rounded(t.radius_md + px(0.))
            .border_1()
            .border_color(if selected { t.accent } else if ghost { t.accent } else { t.border })
            .bg(if done { mix(t.surface, t.surface_sunken, 0.7) } else { t.surface })
            .child(div().flex().gap(t.space_2_5).items_start().child(check).child(title))
            .when(has_meta, |d| d.child(meta))
            .children(ext_line)
            .when(has_tags, |d| d.child(tags))
            .children(clash);
        if selected {
            el = el.shadow(vec![gpui::BoxShadow {
                color: mix(t.accent, t.bg_content, 0.18).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(3.),
                inset: false,
            }]);
        }
        if ghost {
            return el.shadow(t.shadow_raised()).opacity(0.97).into_any_element();
        }
        let (k, l) = (key.clone(), lane.to_string());
        let geo = self.geo.clone();
        let rec = (l.clone(), k.clone());
        el = el
            .cursor(CursorStyle::OpenHand)
            .hover(|s| s.border_color(t.border_strong))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.begin_press(&k, &l, ev, false, window, cx);
                }),
            )
            .child(
                canvas(
                    move |b, _, _| {
                        geo.borrow_mut().cards.insert(rec, b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        let moved_here = settled;
        let el = match moved_here {
            Some(epoch) => {
                let (accent, border) = (t.accent, t.border);
                el.with_animation(
                    folio_ui::motion::replay_id(format!("kb-settle-{lane}-{key}"), epoch),
                    folio_ui::motion::anim(t, t.motion_slower, t.ease_out),
                    move |e, v| e.border_color(folio_ui::motion::blend(accent, border, v)),
                )
                .into_any_element()
            }
            None => el.into_any_element(),
        };
        el
    }
}

// ---------------------------------------------------------------------- lanes and the board

/// Height the lane area does not get: padding, header and filter bar of a board.
const CHROME_H: f32 = 150.;

impl BoardView {
    fn wip_row(&self, t: &Tokens, lane: &Lane) -> Option<AnyElement> {
        let limit = lane.limit?;
        let (text, fg, bg, bd, tone_bars) = match lane.wip() {
            Wip::Over { by } => (tr!("views-kanban-wip-over", by = by), t.danger_text, t.danger_soft, Some(t.danger_border), t.danger),
            Wip::Reached { limit } => (tr!("views-kanban-wip-reached", limit = limit), t.warning, t.warning_soft, Some(t.warning_border), t.warning),
            Wip::Under { count, limit } => (tr!("views-kanban-wip-under", count = count, limit = limit), t.text_faint, gpui::transparent_black(), None, t.text_faint),
            Wip::None => return None,
        };
        let filled = lane.total.min(limit as usize);
        let mut bars = div().flex().items_center().gap(px(2.));
        for i in 0..(limit.min(8) as usize) {
            bars = bars.child(div().w(px(4.)).h(px(10.)).rounded(px(1.)).bg(if i < filled { tone_bars } else { t.chip }));
        }
        Some(
            div()
                .mx(t.space_3_5)
                .mb(t.space_1_5)
                .h(px(24.))
                .px(t.space_2)
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_1_5)
                .rounded(t.radius_full)
                .bg(bg)
                .when_some(bd, |d, c| d.border_1().border_color(c))
                .text_size(t.text_xs)
                .text_color(fg)
                .child(bars)
                .child(SharedString::from(text))
                .into_any_element(),
        )
    }

    /// The gap that opens where the dragged card would land, and closes again when the pointer leaves.
    fn gap_element(&self, t: &Tokens, lane: &str, d: &Drag) -> AnyElement {
        let active = d.target.as_ref().is_some_and(|(l, _)| l == lane);
        let open = d.size.height + px(8.);
        let target = if active { open } else { px(0.) };
        let mut anim = gpui::SpringAnimation::new(folio_ui::motion::spring_for(t.motion_base, 0.)).to(target).from(px(0.)).with_epsilon(0.4);
        if t.reduce_motion {
            anim = anim.playback(gpui::SpringPlayback::Completed);
        }
        let inner = div()
            .flex_none()
            .h(d.size.height)
            .mb(px(8.))
            .rounded(t.radius_md)
            .border_1()
            .border_dashed()
            .border_color(t.accent_border)
            .bg(t.accent_faint);
        div()
            .overflow_hidden()
            .flex_none()
            .child(inner)
            .with_spring(SharedString::from(format!("kb-gap-{lane}-{}", d.epoch)), anim, |e, v| e.h(v))
            .into_any_element()
    }

    fn render_lane(&self, t: &Tokens, theme: &Theme, ix: usize, lane: &Lane, narrow: bool, root_w: f32, max_h: f32, cx: &Context<Self>) -> AnyElement {
        let tint = tint_color(t, lane.tint);
        let key = lane.key.clone();
        let over = self.drag.as_ref().is_some_and(|d| d.over.as_deref() == Some(key.as_str()));
        let refused = over && !lane.droppable;
        let accepting = self.drag.as_ref().is_some_and(|d| d.target.as_ref().is_some_and(|(l, _)| *l == key));
        let base = mix(tint, t.surface_sunken, 0.08);
        let (bg, bd) = if refused {
            (t.danger_soft, t.danger_border)
        } else if accepting {
            (mix(t.accent, t.surface_sunken, 0.08), t.accent_border)
        } else {
            (base, t.border_subtle)
        };
        let geo = self.geo.clone();
        let rec = key.clone();
        let mut el = div()
            .id(SharedString::from(format!("kb-lane-{key}")))
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .max_h(px(max_h))
            .rounded(t.radius_lg)
            .border_1()
            .border_color(bd)
            .bg(bg)
            .overflow_hidden()
            .child(
                canvas(
                    move |b, _, _| {
                        geo.borrow_mut().lanes.insert(rec, b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        if lane.collapsed {
            // A strip: dot, count and the title letter by letter (GPUI cannot turn text sideways).
            let (id, w) = (key.clone(), px(COLLAPSED_W));
            let letters: String = lane.label.chars().take(14).collect();
            let mut strip = div().flex().flex_col().items_center().gap(px(1.)).pt(t.space_3);
            for ch in letters.chars() {
                strip = strip.child(div().text_size(t.text_sm).font_family(t.serif.clone()).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(ch.to_string()));
            }
            return el
                .w(w)
                .items_center()
                .gap(t.space_2)
                .py(t.space_3)
                .cursor_pointer()
                .hover(|s| s.border_color(t.border_strong))
                .child(div().size(px(9.)).rounded_full().bg(tint))
                .child(div().text_size(t.text_caption).text_color(t.text_secondary).child(SharedString::from(lane.total.to_string())))
                .child(strip)
                .on_click(cx.listener(move |this, _, _, cx| this.config_edit(ConfigEdit::Collapse(id.clone(), false), cx)))
                .into_any_element();
        }
        el = if narrow { el.w(px((root_w * 0.84).max(LANE_MIN_W))) } else { el.min_w(px(LANE_MIN_W)).flex_basis(px(LANE_MIN_W)).flex_grow(1.).flex_shrink_0() };

        // Header.
        let renaming = self.renaming.as_ref().filter(|r| r.lane == key).map(|r| r.editor.clone());
        let title: AnyElement = match renaming {
            Some(e) => div().flex_1().min_w_0().child(e).into_any_element(),
            None => {
                let mut tt = div()
                    .id(SharedString::from(format!("kb-lane-title-{key}")))
                    .min_w_0()
                    .font_family(t.serif.clone())
                    .text_size(t.text_lg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .truncate()
                    .child(SharedString::from(lane.label.clone()));
                if lane.column {
                    let id = key.clone();
                    tt = tt.on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        if ev.click_count() >= 2 {
                            this.begin_rename(&id, window, cx);
                        }
                    }));
                }
                tt.into_any_element()
            }
        };
        let menu_btn = {
            let id = key.clone();
            folio_ui::tap(SharedString::from(format!("kb-lane-menu-{key}")))
                .size(t.control_sm)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(IconName::Ellipsis).size(t.icon_md).color(t.text_secondary))
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    this.menu = Some((MenuState::Lane(id.clone()), ev.position()));
                    cx.notify();
                }))
        };
        let shown = lane.cards.len();
        let count = if shown != lane.total { format!("{shown}/{}", lane.total) } else { shown.to_string() };
        el = el
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_2)
                    .min_h(px(46.))
                    .pl(t.space_3_5)
                    .pr(t.space_2)
                    .child(div().size(px(9.)).flex_none().rounded_full().bg(tint).shadow(vec![gpui::BoxShadow {
                        color: mix(tint, base, 0.22).into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(3.),
                        inset: false,
                    }]))
                    .child(title)
                    .child(
                        div()
                            .px(t.space_1_5)
                            .py(px(1.))
                            .min_w(px(20.))
                            .flex()
                            .justify_center()
                            .rounded(t.radius_full)
                            .bg(t.chip)
                            .text_size(t.text_caption)
                            .text_color(t.text_secondary)
                            .child(SharedString::from(count)),
                    )
                    .child(div().flex_1())
                    .when(lane.column, |d| d.child(menu_btn)),
            )
            .children(self.wip_row(t, lane));

        // Cards (with the gap and the collapsing source while a card is dragged).
        let dragging = self.drag.as_ref();
        let drag_key = dragging.map(|d| d.key.as_str());
        let gap_at = dragging.and_then(|d| d.gaps.get(&key).copied());
        let mut body = div().flex().flex_col().px(t.space_2).pt(t.space_1).pb(t.space_0_5);
        let mut n = 0usize;
        let mut gap_done = false;
        for &ci in &lane.cards {
            let card = &self.data.cards[ci];
            let is_dragged = drag_key == Some(card.key.as_str());
            if !is_dragged {
                if let (Some(d), Some(g)) = (dragging, gap_at)
                    && g == n
                    && !gap_done
                {
                    body = body.child(self.gap_element(t, &key, d));
                    gap_done = true;
                }
                n += 1;
            }
            let card_el = self.render_card(t, theme, card, &key, false, cx);
            if is_dragged && let Some(d) = dragging {
                // The card leaves its place: its slot closes.
                if d.from == key {
                    let mut anim = gpui::SpringAnimation::new(folio_ui::motion::spring_for(t.motion_base, 0.)).to(px(0.)).from(d.size.height + px(8.)).with_epsilon(0.4);
                    if t.reduce_motion {
                        anim = anim.playback(gpui::SpringPlayback::Completed);
                    }
                    body = body.child(
                        div()
                            .overflow_hidden()
                            .flex_none()
                            .child(div().flex_none().invisible().pb(px(8.)).child(card_el))
                            .with_spring(SharedString::from(format!("kb-src-{}-{}", card.key, d.epoch)), anim, |e, v| e.h(v)),
                    );
                }
                continue;
            }
            body = body.child(div().flex_none().pb(px(8.)).child(card_el));
        }
        if let (Some(d), Some(g)) = (dragging, gap_at)
            && !gap_done
            && g >= n
        {
            body = body.child(self.gap_element(t, &key, d));
        }
        if lane.cards.is_empty() && gap_at.is_none() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(t.space_1_5)
                    .px(t.space_3_5)
                    .py(t.space_5 + t.space_0_5)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_dashed()
                    .border_color(t.border_strong)
                    .text_size(t.text_meta)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::Inbox).size(t.icon_lg).color(t.text_faint))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(folio_i18n::tr_static!("views-kanban-lane-empty")))
                    .child(if lane.total > 0 { folio_i18n::tr_static!("views-kanban-lane-filtered") } else { folio_i18n::tr_static!("views-kanban-lane-drop") }),
            );
        }
        let handle = self.lane_handle(&key);
        let geo = self.geo.clone();
        let rec = key.clone();
        let scroller = div()
            .id(SharedString::from(format!("kb-body-{key}")))
            // (not `size_full`: in a lane as high as it can be, the cards then went on under «Añadir tarjeta»)
            .w_full()
            .flex_initial()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&handle)
            .child(body);
        el = el.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(56.))
                .child(
                    canvas(
                        move |b, _, _| {
                            geo.borrow_mut().bodies.insert(rec, b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .child(scroller),
        );

        // Footer: add a card.
        if lane.droppable && self.host == Host::Page {
            let adding = self.adding.as_ref().filter(|a| a.lane == key).map(|a| a.editor.clone());
            let foot: AnyElement = match adding {
                Some(e) => div()
                    .mx(t.space_2)
                    .mb(t.space_2)
                    .p(t.space_2)
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .rounded(t.radius_md)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.accent_border)
                    .child(div().min_h(px(38.)).text_size(t.text_md).child(e))
                    .child(div().text_size(t.text_2xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-kanban-add-hint")))
                    .into_any_element(),
                None => {
                    let id = key.clone();
                    folio_ui::tap(SharedString::from(format!("kb-add-{key}")))
                        .mx(t.space_2)
                        .mb(t.space_2)
                        .h(px(32.))
                        .px(t.space_2_5)
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(t.space_2)
                        .rounded(t.radius_sm)
                        .text_size(t.text_sm)
                        .text_color(t.text_faint)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover).text_color(t.text_strong))
                        .child(Icon::new(IconName::Plus).size(t.icon_md).color(t.text_faint))
                        .child(folio_i18n::tr_static!("views-kanban-add-card"))
                        .on_click(cx.listener(move |this, _, window, cx| this.begin_adding(&id, window, cx)))
                        .into_any_element()
                }
            };
            el = el.child(foot);
        }
        let _ = ix;
        el.into_any_element()
    }

    /// A thin bar under the lanes while they do not fit.
    fn h_scroll_indicator(&self, t: &Tokens) -> Option<AnyElement> {
        let (off, max) = (self.scroll.offset(), self.scroll.max_offset());
        let (vp, max) = (f32::from(self.scroll.bounds().size.width), f32::from(max.x));
        if max < 1. || vp < 1. {
            return None;
        }
        let thumb = (vp * vp / (vp + max)).max(32.);
        let left = (-f32::from(off.x) / max).clamp(0., 1.) * (vp - thumb);
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(0.))
                .h(px(6.))
                .child(div().absolute().top_0().h(px(4.)).left(px(left)).w(px(thumb)).rounded_full().bg(t.border_strong))
                .into_any_element(),
        )
    }
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_sheet(window, cx);
        let started = web_time::Instant::now();
        self.ensure_lanes();
        let t = tokens(cx).clone();
        let theme = cx.global::<Theme>();
        let (root_w, root_h, area_h) = {
            let g = self.geo.borrow();
            (f32::from(g.root.size.width), f32::from(g.root.size.height), f32::from(g.area.size.height))
        };
        let narrow = root_w > 1. && root_w < NARROW_W;
        let full = self.full;
        let root_h = if root_h > 1. { root_h } else { BLOCK_H };
        // (measured: with the header in two lines, or with a bigger text, the last card was cut)
        let max_h = if area_h > 1. { (area_h - 12.).max(120.) } else { (root_h - CHROME_H).max(200.) };
        let view_cx: &Context<Self> = cx;

        let mut lanes = div()
            .id("kb-lanes")
            .w_full()
            .flex()
            .items_start()
            .gap(t.space_3)
            .h(px(max_h + 12.))
            .pb(t.space_3)
            .map(folio_ui::touch::sideways)
            .track_scroll(&self.scroll);
        for (i, l) in self.lanes.iter().enumerate() {
            lanes = lanes.child(self.render_lane(&t, theme, i, l, narrow, root_w - 40., max_h, view_cx));
        }
        // "+": a new column.
        lanes = lanes.child(
            div()
                .id("kb-new-col")
                .flex_none()
                .w(if narrow { px(70.) } else { px(44.) })
                .h(px(46.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_lg)
                .border_1()
                .border_dashed()
                .border_color(t.border_strong)
                .text_color(t.text_faint)
                .cursor_pointer()
                .hover(|s| s.border_color(t.accent_border).bg(t.accent_faint).text_color(t.text_strong))
                .child(Icon::new(IconName::Plus).size(t.icon_md).color(t.text_faint))
                .on_click(view_cx.listener(|this, _, _, cx| this.add_column(cx))),
        );

        let weak = cx.entity().downgrade();
        let geo = self.geo.clone();
        let dragging = self.drag.is_some();
        let listeners = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                geo.borrow_mut().root = bounds;
                let w = weak.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        w.update(cx, |b, cx| {
                            if b.press.is_some() || b.drag.is_some() {
                                b.on_move(ev, cx);
                            }
                        })
                        .ok();
                    }
                });
                let w = weak.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        w.update(cx, |b, cx| {
                            if b.press.is_some() || b.drag.is_some() {
                                b.on_up(window, cx);
                            }
                        })
                        .ok();
                    }
                });
                if dragging {
                    let w = weak.clone();
                    window.on_key_event(move |ev: &KeyDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && ev.keystroke.key == "escape" {
                            w.update(cx, |b, cx| {
                                b.cancel_drag(cx);
                            })
                            .ok();
                            cx.stop_propagation();
                        }
                    });
                }
            },
        )
        .absolute()
        .size_full();

        let weak = cx.entity().downgrade();
        let geo = self.geo.clone();
        let area = canvas(
            |_, _, _| (),
            move |bounds, _, _, cx| {
                let was = std::mem::replace(&mut geo.borrow_mut().area, bounds);
                if (f32::from(was.size.height) - f32::from(bounds.size.height)).abs() > 0.5 {
                    let w = weak.clone();
                    cx.defer(move |cx| {
                        w.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
        )
        .absolute()
        .size_full();

        let ghost = self.drag.as_ref().and_then(|d| {
            let card = self.card(&d.key)?;
            let el = self.render_card(&t, theme, card, &d.from, true, view_cx);
            let at = d.pos - d.grab;
            Some(deferred(anchored().position(at).anchor(gpui::Anchor::TopLeft).child(div().w(d.size.width).child(el))).with_priority(3))
        });

        let mut root = div()
            .id("kanban")
            .track_focus(&self.focus)
            .key_context("KanbanBoard")
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    // The page must not take a press on the board for a click on its background.
                    cx.stop_propagation();
                    if this.menu.take().is_some() || this.selected.take().is_some() {
                        cx.notify();
                    }
                }),
            );
        root = if full {
            if self.host == Host::Hub { root.size_full() } else { root.size_full().px(t.space_6).pt(t.space_4) }
        } else {
            root.h(px(BLOCK_H)).my(px(4.))
        };
        root = root
            .child(self.render_header(&t, narrow, view_cx))
            .child(self.render_bar(&t, narrow, view_cx))
            .child(div().relative().flex_1().min_h_0().child(area).child(lanes).children(self.h_scroll_indicator(&t)))
            .child(listeners)
            .children(self.render_sheet(&t, theme, narrow, window, view_cx))
            .children(self.render_menu(&t, view_cx))
            .children(self.render_when(view_cx))
            .children(self.render_repeat(view_cx))
            .children(ghost);
        crate::trace!("board render: {} cards, {} lanes, dragging {}: {:.2} ms", self.data.cards.len(), self.lanes.len(), self.drag.is_some(), started.elapsed().as_secs_f64() * 1000.);
        root
    }
}
