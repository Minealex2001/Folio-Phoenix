//! The page tree's own interactions, besides opening pages: drag and drop (with the maths in
//! `tree_dnd.rs`), inline rename (double click), «Mover a…» (`move_dialog.rs`), folders (create, convert,
//! delete keeping their contents) and the brief highlight of a row that just landed somewhere.
//! The rows themselves are drawn in `chrome.rs`.
//!
//! A drag starts after the pointer moves a few pixels with the button held on a row (so a click is still a
//! click). While it lasts, the sidebar listens to the whole window's pointer (the list's canvas registers
//! the handlers), a line or a highlighted row shows where the page would go, a ghost of the row follows
//! the pointer, a collapsed row opens after hovering it a moment, and the list scrolls near its edges.
//! Escape cancels. Every change goes through the writer and ends in a tree reload.

use folio_i18n::tr;
use std::cell::Cell;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_ui::overlays::ToastTone;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Bounds, Context, Entity, Focusable, Pixels, Point, SharedString, Subscription, Task, Window};

use crate::app::FolioApp;
use crate::emoji_pop::{EmojiPop, EmojiPopEvent};
use folio_ui::motion::Presence;
use crate::field::{FieldEvent, TextField};
use crate::move_dialog::{Candidate, MoveDialog, MoveEvent};
use crate::tree_dnd::{self, DropTarget, Indicator};

/// Hovering a collapsed row this long while dragging opens it.
const HOVER_EXPAND: Duration = Duration::from_millis(600);
/// How long a row that just landed stays highlighted.
const LANDED_FOR: Duration = Duration::from_millis(900);

pub(crate) struct TreeUi {
    /// The button went down on this row (id, where): a drag once it moves far enough.
    press: Option<(String, Point<Pixels>)>,
    pub(crate) drag: Option<Drag>,
    /// The list's viewport in window coordinates, measured while painting.
    pub(crate) list: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// A drag just ended on a row: the click GPUI reports for that release is not a click.
    swallow_click: bool,
    /// Auto-scroll and hover-to-open while dragging.
    tick: Option<Task<()>>,
    pub(crate) drag_epoch: usize,
    pub(crate) rename: Option<Rename>,
    /// A rename to start on the next frame (a new folder: the window is needed to focus the field).
    pending_rename: Option<String>,
    pub(crate) move_dlg: Option<(Entity<MoveDialog>, Subscription)>,
    /// The row that just moved (or was revealed), highlighted for a moment.
    pub(crate) landed: Option<String>,
    landed_task: Option<Task<()>>,
    op: Option<Task<()>>,
    /// The emoji picker of a row (a folder's icon: folders have no page header).
    pub(crate) icon_pop: Option<IconPop>,
    pub(crate) icon_presence: Presence,
    /// Rows just opened or folded away under a row, while they move.
    pub(crate) fold: Option<Fold>,
    /// The deletion dialog of a section is open: where its pages go (the option chosen).
    pub(crate) section_fate: Option<SectionFate>,
}

/// A row opening or closing: its children come out one by one while the rows below make room (or the rows
/// below close the gap). The list is virtual, so this only moves what it draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fold {
    /// Visible position of the row that was toggled, and how many rows it showed or hid.
    pub(crate) at: usize,
    pub(crate) count: usize,
    pub(crate) opening: bool,
    pub(crate) since: Instant,
}

impl Fold {
    /// 0..1 of the way after `elapsed`, or `None` once it is over.
    pub(crate) fn progress(&self, t: &folio_ui::Tokens) -> Option<f32> {
        let p = self.since.elapsed().as_secs_f32() / t.motion_slow.as_secs_f32().max(0.001);
        (p < 1. && !t.reduce_motion).then(|| t.ease_out.func()(p))
    }

    /// How far (in rows) the visible row `v` is from its place, and its opacity, at progress `p`.
    pub(crate) fn offset(&self, v: usize, p: f32) -> (f32, f32) {
        let n = self.count as f32;
        if v <= self.at {
            (0., 1.)
        } else if self.opening && v <= self.at + self.count {
            (0., (p * n - (v - self.at - 1) as f32).clamp(0., 1.))
        } else if self.opening {
            (-n * (1. - p), 1.)
        } else {
            (n * (1. - p), 1.)
        }
    }
}

impl Default for TreeUi {
    fn default() -> Self {
        Self {
            press: None,
            drag: None,
            list: Default::default(),
            swallow_click: false,
            tick: None,
            drag_epoch: 0,
            rename: None,
            pending_rename: None,
            move_dlg: None,
            landed: None,
            landed_task: None,
            op: None,
            icon_pop: None,
            icon_presence: Presence::new(false),
            fold: None,
            section_fate: None,
        }
    }
}

/// What happens to the pages of a section being deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SectionFate {
    /// To the end of this other section.
    To(String),
    Trash,
    /// The last section: its pages stay at the top level and the notebook has no sections any more.
    Loose,
}

pub(crate) struct IconPop {
    pub(crate) id: String,
    pub(crate) view: Entity<EmojiPop>,
    /// Window position of the popover's top-left corner (under the row's icon).
    pub(crate) at: Point<Pixels>,
    _sub: Subscription,
}

pub(crate) struct Drag {
    pub(crate) id: String,
    pub(crate) at: Point<Pixels>,
    pub(crate) target: Option<DropTarget>,
    /// The visible row the pointer rests inside of, and since when.
    hover: Option<(usize, Instant)>,
    /// The canvas under the pointer, outside the list: dropping there adds a page card of the page.
    pub(crate) canvas: Option<Entity<crate::canvas_view::CanvasView>>,
    /// The open page under the pointer, outside the list (and not on a canvas): dropping there links the page.
    pub(crate) page: Option<Entity<crate::page::PageView>>,
    last_tick: Instant,
}

pub(crate) struct Rename {
    pub(crate) id: String,
    pub(crate) field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

impl TreeUi {
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The pointer is being watched (a press that may become a drag, or a drag).
    pub(crate) fn tracking(&self) -> bool {
        self.press.is_some() || self.drag.is_some()
    }
}

impl FolioApp {
    // -- clicks ------------------------------------------------------------------------------------

    /// The button went down on a row.
    pub(crate) fn tree_press(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.tree_ui.rename.as_ref().is_some_and(|r| r.id == id) {
            return; // pressing inside the rename field places the caret
        }
        self.tree_ui.swallow_click = false;
        self.tree_ui.press = Some((id.to_string(), at));
        cx.notify(); // the next frame listens to the window's pointer
    }

    /// A click on a row: a folder opens or closes, a page opens; the second click of a double click
    /// renames inline.
    pub(crate) fn tree_click(&mut self, id: &str, count: usize, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tree_ui.swallow_click) {
            return;
        }
        if self.tree_ui.rename.as_ref().is_some_and(|r| r.id == id) {
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else { return };
        window.focus(&self.sidebar_focus, cx);
        if count >= 2 {
            if self.rows[ix].folder {
                self.toggle_row(ix, cx); // the first click opened or closed it: put it back
            }
            self.start_rename(id, window, cx);
            return;
        }
        if self.rows[ix].folder {
            self.selected = Some(ix);
            self.toggle_row(ix, cx);
            return;
        }
        let dest = if new_tab { crate::app::Dest::NewTab } else { crate::app::Dest::Current };
        self.go_to(id, dest, None, false, cx);
    }

    /// Show a folder in the tree: its ancestors and itself open, the row selected and scrolled to.
    pub(crate) fn show_folder(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else { return };
        let id = row.id.clone();
        self.expand_id(&id);
        self.reveal_row(ix);
        self.selected = Some(ix);
        self.scroll_to_row(ix);
        self.flash_row(&id, cx);
        cx.notify();
    }

    /// Highlight a row for a moment (where a page landed, a folder opened from elsewhere).
    pub(crate) fn flash_row(&mut self, id: &str, cx: &mut Context<Self>) {
        self.tree_ui.landed = Some(id.to_string());
        let id = id.to_string();
        self.tree_ui.landed_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LANDED_FOR).await;
            this.update(cx, |this, cx| {
                if this.tree_ui.landed.as_deref() == Some(id.as_str()) {
                    this.tree_ui.landed = None;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    // -- drag and drop -----------------------------------------------------------------------------

    /// The pointer moved anywhere in the window while a press or a drag is tracked.
    pub(crate) fn tree_pointer_move(&mut self, at: Point<Pixels>, held: bool, cx: &mut Context<Self>) {
        if !held {
            // The button was released where we could not see it (outside the window).
            self.tree_drag_end(false, cx);
            return;
        }
        if let Some((id, start)) = self.tree_ui.press.clone() {
            let d = at - start;
            if !tree_dnd::past_threshold(f32::from(d.x), f32::from(d.y)) {
                return;
            }
            self.tree_ui.press = None;
            if !self.rows.iter().any(|r| r.id == id) || self.writer.is_none() {
                return;
            }
            self.close_menu(cx);
            self.commit_rename(cx);
            self.tree_ui.drag_epoch += 1;
            self.tree_ui.drag = Some(Drag { id, at, target: None, hover: None, canvas: None, page: None, last_tick: Instant::now() });
            self.start_drag_tick(cx);
        }
        if let Some(drag) = self.tree_ui.drag.as_mut() {
            drag.at = at;
            self.update_drop_target(cx);
            self.update_canvas_hover(cx);
        }
    }

    /// Off the list, a page (not a section) over an editable canvas: that canvas lights up.
    fn update_canvas_hover(&mut self, cx: &mut Context<Self>) {
        let section = self.tree_ui.drag.as_ref().is_some_and(|d| self.rows.iter().any(|r| r.id == d.id && r.section));
        let Some(drag) = self.tree_ui.drag.as_mut() else { return };
        let free = drag.target.is_none() && !section;
        let now = if free { crate::canvas_cards::drop_zone_at(drag.at) } else { None };
        // Not on a canvas: the open page under the pointer shows where a link would go.
        let page = if free && now.is_none() { crate::page_ext::page_zone_at(drag.at, cx) } else { None };
        let (at, id) = (drag.at, drag.id.clone());
        if page.as_ref().map(|e| e.entity_id()) != drag.page.as_ref().map(|e| e.entity_id())
            && let Some(old) = drag.page.take()
        {
            old.update(cx, |v, cx| v.set_tree_drop(None, &id, cx));
        }
        if let Some(p) = &page {
            p.update(cx, |v, cx| v.set_tree_drop(Some(at), &id, cx));
        }
        drag.page = page;
        if now.as_ref().map(|e| e.entity_id()) == drag.canvas.as_ref().map(|e| e.entity_id()) {
            return;
        }
        if let Some(old) = drag.canvas.take() {
            old.update(cx, |v, cx| v.set_drop_hover(false, cx));
        }
        if let Some(new) = &now {
            new.update(cx, |v, cx| v.set_drop_hover(true, cx));
        }
        drag.canvas = now;
        cx.notify();
    }

    /// The button came up. After a drag the keyboard goes to the tree (not to the row the press focused,
    /// which would then show its focus ring).
    /// Over an open page, the page is linked (with Alt, embedded) where its line shows.
    pub(crate) fn tree_pointer_up(&mut self, alt: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tree_ui.dragging() {
            window.focus(&self.sidebar_focus, cx);
        }
        if let Some(drag) = self.tree_ui.drag.as_mut().filter(|d| d.target.is_none())
            && let Some(page) = drag.page.take()
        {
            let id = drag.id.clone();
            let title = self.rows.iter().find(|r| r.id == id).map(|r| r.title.to_string()).unwrap_or_default();
            crate::diag::info("tree: page dropped on a page", &[("embed", alt.into())]);
            page.update(cx, |p, cx| p.drop_tree_page(&id, &title, alt, window, cx));
        }
        self.tree_drag_end(true, cx);
    }

    /// End a press or a drag; `drop`: move the page where the indicator says.
    pub(crate) fn tree_drag_end(&mut self, drop: bool, cx: &mut Context<Self>) {
        self.tree_ui.press = None;
        self.tree_ui.tick = None;
        let Some(drag) = self.tree_ui.drag.take() else { return };
        self.tree_ui.swallow_click = true;
        cx.notify();
        if let Some(page) = drag.page.clone() {
            page.update(cx, |v, cx| v.set_tree_drop(None, &drag.id, cx));
        }
        if let Some(canvas) = drag.canvas.clone() {
            if drop && drag.target.is_none() {
                crate::diag::info("tree: page dropped on a canvas", &[]);
                canvas.update(cx, |v, cx| v.drop_page(&drag.id, drag.at, cx));
                return;
            }
            canvas.update(cx, |v, cx| v.set_drop_hover(false, cx));
        }
        let Some(target) = drag.target.filter(|_| drop) else { return };
        let id_of = |r: usize| self.rows.get(r).map(|row| row.id.clone());
        let parent = target.place.parent.and_then(id_of);
        let after = target.place.after.and_then(id_of);
        self.move_page_to(drag.id, parent, after, cx);
    }

    /// Recompute where a drop would land, and open a collapsed row the pointer rests on.
    fn update_drop_target(&mut self, cx: &mut Context<Self>) {
        let target = self.compute_drop_target(cx);
        let now = Instant::now();
        let mut expand: Option<usize> = None;
        if let Some(drag) = self.tree_ui.drag.as_mut() {
            let inside = match target.map(|t| t.indicator) {
                Some(Indicator::Inside { v }) => self.visible.get(v).copied(),
                _ => None,
            };
            match (inside, drag.hover) {
                (Some(r), Some((h, since))) if r == h => {
                    if now - since >= HOVER_EXPAND {
                        expand = Some(r);
                        drag.hover = None;
                    }
                }
                (Some(r), _) => drag.hover = Some((r, now)),
                (None, _) => drag.hover = None,
            }
            if drag.target != target {
                drag.target = target;
            }
        }
        if let Some(r) = expand {
            let can_open = self.rows.get(r).is_some_and(|row| row.folder) || self.has_children(r);
            if can_open && !self.row_expanded(r) {
                let id = self.rows[r].id.clone();
                self.expand_id(&id);
                self.recompute_visible();
                let again = self.compute_drop_target(cx);
                if let Some(d) = self.tree_ui.drag.as_mut() {
                    d.target = again;
                }
            }
        }
        cx.notify();
    }

    fn compute_drop_target(&self, cx: &Context<Self>) -> Option<DropTarget> {
        let drag = self.tree_ui.drag.as_ref()?;
        let b = self.tree_ui.list.get()?;
        let t = tokens(cx);
        let at = drag.at;
        // Off the list sideways, or above it: no drop (releasing there cancels).
        if at.x < b.left() || at.x > b.right() || at.y < b.top() || at.y > b.bottom() {
            return None;
        }
        let dragged = self.rows.iter().position(|r| r.id == drag.id)?;
        let oy = self.sidebar_scroll.0.borrow().base_handle.offset().y;
        let y_items = (f32::from(at.y - b.top() - oy) / f32::from(t.tree_row)).max(0.);
        let sections = self.has_sections();
        // Pages under a section are drawn one level to the left of their depth.
        let level = f32::from(at.x - b.left() - t.space_2) / f32::from(t.tree_indent) - 0.5 + if sections { 1. } else { 0. };
        let kind = |r: usize| match &self.rows[r] {
            row if row.section => tree_dnd::Kind::Section,
            row if row.folder => tree_dnd::Kind::Folder,
            _ => tree_dnd::Kind::Page,
        };
        // The list's lines to the rows' maths: the hint of an empty section means «inside it».
        let y_rows = match self.items.get(y_items as usize) {
            Some(crate::tree::Item::Row(v)) => *v as f32 + y_items.fract(),
            Some(crate::tree::Item::Empty(sec)) => {
                let v = self.visible.iter().position(|r| r == sec)?;
                if !self.rows[dragged].section {
                    return tree_dnd::inside_section(&self.depths, dragged, v, *sec);
                }
                v as f32 + 0.99 // a section: as over the lower half of that header
            }
            _ => self.visible.len() as f32 + 0.5,
        };
        tree_dnd::hit(&self.depths, &self.visible, dragged, y_rows, level, sections, kind)
    }

    /// While dragging: scroll near the list's edges, and keep the hover timer running without moves.
    fn start_drag_tick(&mut self, cx: &mut Context<Self>) {
        self.tree_ui.tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let go_on = this
                    .update(cx, |this, cx| {
                        if this.tree_ui.drag.is_none() {
                            return false;
                        }
                        this.drag_tick(cx);
                        true
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        }));
    }

    fn drag_tick(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.tree_ui.list.get() else { return };
        let row = f32::from(tokens(cx).tree_row);
        let Some(drag) = self.tree_ui.drag.as_mut() else { return };
        let now = Instant::now();
        let dt = (now - drag.last_tick).as_secs_f32().min(0.1);
        drag.last_tick = now;
        let inside_x = drag.at.x >= b.left() && drag.at.x <= b.right();
        let speed = if inside_x { tree_dnd::edge_scroll(f32::from(drag.at.y - b.top()), f32::from(b.size.height), row * 1.2) } else { 0. };
        let handle = self.sidebar_scroll.0.borrow().base_handle.clone();
        if speed != 0. {
            let off = handle.offset();
            let max = f32::from(handle.max_offset().y).max(0.);
            let y = (f32::from(off.y) - speed * row * dt).clamp(-max, 0.);
            if (y - f32::from(off.y)).abs() > 0.01 {
                handle.set_offset(gpui::point(off.x, gpui::px(y)));
            }
        }
        // Moves, scrolling and the hover timer all change the answer.
        self.update_drop_target(cx);
    }

    // -- moving ------------------------------------------------------------------------------------

    /// Move `id` under `parent` (None: the root) after the sibling `after` (None: first), then reload
    /// the tree and highlight where it landed.
    pub(crate) fn move_page_to(&mut self, id: String, parent: Option<String>, after: Option<String>, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let (pid, par, aft) = (id.clone(), parent.clone(), after);
        let rx = w.run_job("move page", move |s| s.move_page(&pid, par.as_deref(), aft.as_deref()));
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(())) => {
                    if let Some(p) = parent {
                        this.expand_id(&p);
                    }
                    let moved = id.clone();
                    this.after_tree.push(Box::new(move |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| r.id == moved) {
                            this.reveal_row(ix);
                            this.scroll_to_row(ix);
                            this.flash_row(&moved, cx);
                        }
                    }));
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-move", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-move-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    /// «Mover a…»: the destinations are every page and folder but the page itself and its subpages.
    pub(crate) fn open_move_dialog(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else { return };
        if self.writer.is_none() {
            return;
        }
        self.commit_rename(cx);
        if self.rows[ix].section {
            return; // a section moves among the sections only (drag it, or «Subir»/«Bajar»)
        }
        let end = tree_dnd::subtree_end(&self.depths, ix);
        let current = tree_dnd::parent_of(&self.depths, ix);
        // With sections, a page goes inside one: the root is not a destination.
        let mut all = Vec::new();
        if !self.has_sections() {
            all.push(Candidate {
                id: None,
                title: SharedString::default(),
                emoji: None,
                folder: false,
                section: false,
                depth: 0,
                path: SharedString::default(),
                current: current.is_none(),
            });
        }
        for (r, row) in self.rows.iter().enumerate() {
            if (ix..end).contains(&r) {
                continue;
            }
            let path = crate::tree::ancestors(&self.depths, r)
                .into_iter()
                .map(|a| match (&self.rows[a].emoji, self.rows[a].section) {
                    (Some(e), true) => folio_core::icon::named(Some(e), &self.rows[a].display_title()),
                    _ => self.rows[a].display_title().to_string(),
                })
                .collect::<Vec<_>>()
                .join(" › ");
            all.push(Candidate {
                id: Some(row.id.clone()),
                title: row.title.clone(),
                emoji: row.emoji.clone(),
                folder: row.folder,
                section: row.section,
                depth: row.depth,
                path: path.into(),
                current: current == Some(r),
            });
        }
        let title = self.rows[ix].display_title();
        let view = cx.new(|cx| MoveDialog::new(title, all, cx));
        let moving = id.to_string();
        let sub = cx.subscribe(&view, move |this, _, ev: &MoveEvent, cx| match ev {
            MoveEvent::Pick(parent) => {
                // At the end of the chosen parent.
                let after = match parent {
                    Some(p) => this.rows.iter().position(|r| &r.id == p).and_then(|pix| tree_dnd::last_child(&this.depths, pix)),
                    None => tree_dnd::last_root(&this.depths),
                }
                .map(|r| this.rows[r].id.clone())
                .filter(|a| *a != moving);
                let after = match after {
                    Some(a) => Some(a),
                    // The page is the last one there already: after the one before it, i.e. where it is.
                    None => {
                        let parent_ix = parent.as_ref().and_then(|p| this.rows.iter().position(|r| &r.id == p));
                        let kids: Vec<usize> = match parent_ix {
                            Some(pix) => (pix + 1..tree_dnd::subtree_end(&this.depths, pix))
                                .filter(|&r| this.depths[r] == this.depths[pix] + 1)
                                .collect(),
                            None => (0..this.rows.len()).filter(|&r| this.depths[r] == 0).collect(),
                        };
                        kids.into_iter().map(|r| this.rows[r].id.clone()).filter(|k| *k != moving).last()
                    }
                };
                this.move_page_to(moving.clone(), parent.clone(), after, cx);
            }
            MoveEvent::Closed => {
                this.tree_ui.move_dlg = None;
                cx.notify();
            }
        });
        self.tree_ui.move_dlg = Some((view, sub));
        cx.notify();
    }

    // -- rename ------------------------------------------------------------------------------------

    /// Rename a row in place: the label becomes a field with the title selected. Enter or leaving the
    /// field keeps the new name, Escape puts the old one back.
    pub(crate) fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        self.commit_rename(cx);
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else { return };
        if self.writer.is_none() {
            return;
        }
        self.reveal_row(ix);
        self.scroll_to_row(ix);
        let title = self.rows[ix].title.to_string();
        let field = cx.new(|cx| {
            let mut f = TextField::plain("tree-rename", folio_i18n::tr_static!("common-untitled"), cx).compact().max_chars(200);
            f.set_value(&title, cx);
            f.select_all(cx);
            f
        });
        let rid = id.to_string();
        let on_event = cx.subscribe_in(&field, window, move |this, _, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit => {
                this.commit_rename(cx);
                window.focus(&this.sidebar_focus, cx);
            }
            FieldEvent::Escape => {
                this.cancel_rename(cx);
                window.focus(&this.sidebar_focus, cx);
            }
            FieldEvent::Changed => {}
        });
        let focus = field.focus_handle(cx);
        let on_blur = cx.on_blur(&focus, window, move |this, _, cx| {
            if this.tree_ui.rename.as_ref().is_some_and(|r| r.id == rid) {
                this.commit_rename(cx);
            }
        });
        window.focus(&focus, cx);
        self.tree_ui.rename = Some(Rename { id: id.to_string(), field, _subs: vec![on_event, on_blur] });
        cx.notify();
    }

    pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.tree_ui.rename.take().is_some() {
            cx.notify();
        }
    }

    /// Keep what is typed in the inline rename field (sidebar, tabs, the open page, the writer).
    pub(crate) fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.tree_ui.rename.take() else { return };
        cx.notify();
        let title = r.field.read(cx).value().trim().to_string();
        let Some(row) = self.rows.iter_mut().find(|row| row.id == r.id) else { return };
        if row.title.as_ref() == title {
            return;
        }
        let old = row.title.to_string();
        row.title = title.clone().into();
        let Some(w) = self.writer.clone() else { return };
        w.rename(&r.id, &title);
        self.push_directory(cx);
        let shown = if title.is_empty() { folio_i18n::tr_static!("common-untitled") } else { title.as_str() };
        self.tabs.rename(&r.id, shown);
        self.page.update(cx, |p, cx| p.retitle(&r.id, &title, cx));
        self.meet_page_retitled(&r.id, &old, &title, cx);
        // Breadcrumbs of the open page may show this title.
        if let Some(ix) = self.selected {
            let crumbs = self.crumbs_for(ix);
            let open = self.rows[ix].id.clone();
            self.page.update(cx, |p, cx| {
                if p.page_id() == Some(open.as_str()) {
                    p.set_crumbs(crumbs, cx);
                }
            });
        }
        self.screens_dirty(cx);
    }

    /// Start what needs the window (called from `render`): the rename of a folder just created.
    pub(crate) fn tree_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.tree_ui.pending_rename.take() {
            if self.rows.iter().any(|r| r.id == id) {
                self.start_rename(&id, window, cx);
            }
        }
    }

    // -- folders -----------------------------------------------------------------------------------

    /// Create a folder (at the root or inside `parent`) and rename it in place.
    pub(crate) fn new_folder(&mut self, parent: Option<String>, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let par = parent.clone();
        let rx = w.run_job("new folder", move |s| s.create_folder(par.as_deref(), &folio_i18n::tr!("views-drive-new-folder")));
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(meta)) => {
                    if let Some(p) = &parent {
                        this.expand_id(p);
                    }
                    let id = meta.id.clone();
                    this.after_tree.push(Box::new(move |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| r.id == id) {
                            this.reveal_row(ix);
                            this.tree_ui.pending_rename = Some(id.clone());
                            cx.notify();
                        }
                    }));
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-folder-create", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-folder-create-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    /// «Duplicar»: a copy after it, with the pages under it.
    pub(crate) fn duplicate_page(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let (Some(w), Some(row)) = (self.writer.clone(), self.rows.iter().find(|r| r.id == id)) else { return };
        let title = tr!("common-copy-of", name = row.title.as_ref());
        let (id, folder) = (id.to_string(), row.folder);
        let rx = w.run_job("duplicate page", move |s| s.duplicate_page(&id, true, &title));
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(60)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(new)) => {
                    this.after_tree.push(Box::new(move |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| r.id == new) {
                            this.reveal_row(ix);
                        }
                        if !folder {
                            this.go_to(&new, crate::app::Dest::Current, None, false, cx);
                        }
                    }));
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-duplicate", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-change-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    /// «Convertir en carpeta» / «Convertir en página». A page that becomes a folder keeps its blocks
    /// (they come back if it becomes a page again); its tabs close, a folder has no editor.
    pub(crate) fn set_folder(&mut self, id: &str, folder: bool, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let pid = id.to_string();
        let rx = w.run_job("folder flag", move |s| s.set_page_field(&pid, "isFolder", Some(serde_json::Value::Bool(folder))));
        let id = id.to_string();
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(_)) => {
                    if folder {
                        if let Some(w) = &this.writer {
                            w.page_closed(&id);
                        }
                        match this.tabs.remove_pages(std::slice::from_ref(&id)) {
                            crate::tabs::Closed::Same => {}
                            crate::tabs::Closed::Switch(_) => this.show_active_tab(cx),
                            crate::tabs::Closed::Empty => this.show_no_page(cx),
                        }
                        this.expand_id(&id);
                    }
                    let shown = id.clone();
                    this.after_tree.push(Box::new(move |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| r.id == shown) {
                            this.reveal_row(ix);
                            this.flash_row(&shown, cx);
                        }
                    }));
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-change", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-change-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    /// Whether the page waiting for the trash confirmation is a folder that holds pages.
    pub(crate) fn trash_target_is_full_folder(&self) -> bool {
        let Some((id, _)) = &self.trash_target else { return false };
        self.rows.iter().position(|r| &r.id == id).is_some_and(|ix| self.rows[ix].folder && self.has_children(ix))
    }

    /// «Eliminar solo la carpeta»: its pages move up to its place, the empty folder goes to the trash.
    /// «Deshacer» brings the folder back with its pages inside, in their order.
    pub(crate) fn dissolve_target_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        if !self.trash_dialog.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.trash_dialog.set(false, hold, cx);
        window.focus(&self.sidebar_focus, cx);
        let (Some(w), Some((id, title))) = (self.writer.clone(), self.trash_target.clone()) else { return };
        let fid = id.clone();
        let rx = w.run_job("dissolve folder", move |s| s.dissolve_folder(&fid));
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(kids)) => {
                    this.refresh_trash_count(cx);
                    this.screens_dirty(cx);
                    let folder = id.clone();
                    let undo: crate::toasts::ToastFn = Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| {
                        this.undo_dissolve(folder.clone(), kids.clone(), cx)
                    });
                    this.toast(
                        tr!("views-tree-folder-trashed", title = title.as_str()),
                        ToastTone::Neutral,
                        Some((folio_i18n::tr_static!("common-undo"), undo)),
                        cx,
                    );
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-folder-delete", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-folder-delete-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
        cx.notify();
    }

    fn undo_dissolve(&mut self, folder: String, kids: Vec<String>, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let fid = folder.clone();
        let rx = w.run_job("undo folder", move |s| {
            s.restore_trashed_page(&fid)?;
            let mut after: Option<String> = None;
            for k in &kids {
                // A page trashed or moved inside the folder in the meantime is left where it is.
                if s.page_meta(k)?.is_some_and(|m| m.trashed_at.is_none()) {
                    s.move_page(k, Some(&fid), after.as_deref())?;
                    after = Some(k.clone());
                }
            }
            Ok(())
        });
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(())) => {
                    this.refresh_trash_count(cx);
                    this.expand_id(&folder);
                    let f = folder.clone();
                    this.after_tree.push(Box::new(move |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| r.id == f) {
                            this.show_folder(ix, cx);
                        }
                    }));
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-undo", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-undo-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    // -- sections ----------------------------------------------------------------------------------

    /// «Nueva sección»: made last (the first one gathers the pages at the top into «Páginas»), then renamed
    /// in place.
    pub(crate) fn new_section(&mut self, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let first = !self.has_sections() && !self.rows.is_empty();
        let rx = w.create_section(&folio_i18n::tr!("views-tree-new-section"));
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(meta)) => {
                    let id = meta.id.clone();
                    this.after_tree.push(Box::new(move |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| r.id == id) {
                            this.scroll_to_row(ix);
                            this.flash_row(&id, cx);
                            this.tree_ui.pending_rename = Some(id.clone());
                            cx.notify();
                        }
                    }));
                    if first {
                        this.toast(tr!("views-tree-moved-to-section", name = folio_store::first_section_name()), ToastTone::Neutral, None, cx);
                    }
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-section-create", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-section-create-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    /// The sections' row indices, in order.
    pub(crate) fn section_rows(&self) -> Vec<usize> {
        (0..self.rows.len()).filter(|&r| self.rows[r].section).collect()
    }

    /// «Subir» (`-1`) / «Bajar» (`1`) a section among the sections.
    pub(crate) fn step_section(&mut self, id: &str, delta: isize, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let secs = self.section_rows();
        let Some(i) = secs.iter().position(|&r| self.rows[r].id == id) else { return };
        let to = i as isize + delta;
        if to < 0 || to >= secs.len() as isize {
            return;
        }
        // Up: after the one two above (or first); down: after the next one.
        let after = if delta < 0 { i.checked_sub(2).map(|j| secs[j]) } else { Some(secs[i + 1]) };
        let after = after.map(|r| self.rows[r].id.clone());
        self.move_page_to(id.to_string(), None, after, cx);
    }

    /// «Plegar las demás»: every other section folds, this one opens.
    pub(crate) fn fold_other_sections(&mut self, id: &str, cx: &mut Context<Self>) {
        for r in self.section_rows() {
            let rid = self.rows[r].id.clone();
            if rid == id {
                self.expanded.remove(&rid);
            } else {
                self.expanded.insert(rid);
            }
        }
        // ponytail: no fold animation when several sections fold at once (`Fold` moves one block of rows).
        self.recompute_visible();
        cx.notify();
    }

    /// The other sections a deleted section's pages can go to (row indices).
    pub(crate) fn other_sections(&self, id: &str) -> Vec<usize> {
        self.section_rows().into_iter().filter(|&r| self.rows[r].id != id).collect()
    }

    /// The top-level pages of section row `ix`.
    pub(crate) fn section_pages(&self, ix: usize) -> Vec<String> {
        let d = self.depths[ix];
        (ix + 1..tree_dnd::subtree_end(&self.depths, ix)).filter(|&r| self.depths[r] == d + 1).map(|r| self.rows[r].id.clone()).collect()
    }

    /// «Borrar sección…» confirmed: its pages go to section `to`, to the trash (`SectionFate::Trash`), or, for the
    /// last section, stay at the top level without sections (`Loose`).
    pub(crate) fn delete_section(&mut self, id: &str, fate: SectionFate, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else { return };
        let title = self.rows[ix].display_title();
        let subtree: Vec<String> = (ix..tree_dnd::subtree_end(&self.depths, ix)).map(|r| self.rows[r].id.clone()).collect();
        let kids = self.section_pages(ix);
        let sid = id.to_string();
        let rx = match &fate {
            SectionFate::To(to) => w.delete_section(id, Some(to)),
            SectionFate::Trash => w.delete_section(id, None),
            SectionFate::Loose => w.run_job("remove section", move |s| {
                s.set_page_field(&sid, "isSection", None)?;
                let mut after: Option<String> = None;
                for k in &kids {
                    s.move_page(k, None, after.as_deref())?;
                    after = Some(k.clone());
                }
                s.trash_page(&sid)?;
                Ok(())
            }),
        };
        let to_name = match &fate {
            SectionFate::To(to) => self.rows.iter().find(|r| &r.id == to).map(|r| r.display_title()),
            _ => None,
        };
        if let SectionFate::To(to) = &fate {
            self.expand_id(to);
        }
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(())) => {
                    match (&fate, to_name) {
                        (SectionFate::Trash, _) => {
                            this.after_trash(subtree.clone(), title.clone(), cx);
                            match this.tabs.remove_pages(&subtree) {
                                crate::tabs::Closed::Same => {}
                                crate::tabs::Closed::Switch(_) => this.show_active_tab(cx),
                                crate::tabs::Closed::Empty => this.show_no_page(cx),
                            }
                        }
                        (_, Some(to)) => {
                            this.refresh_trash_count(cx);
                            this.toast(tr!("views-tree-section-deleted", title = title.as_str(), to = to.as_str()), ToastTone::Neutral, None, cx);
                        }
                        _ => {
                            this.refresh_trash_count(cx);
                            this.toast(tr!("views-tree-section-deleted-none", title = title.as_str()), ToastTone::Neutral, None, cx);
                        }
                    }
                    this.screens_dirty(cx);
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-section-delete", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-section-delete-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
    }

    // -- icon --------------------------------------------------------------------------------------

    /// «Cambiar icono…»: a folder gets the emoji picker under its row; a page opens and its header's
    /// picker opens (the page header owns the picker of pages).
    pub(crate) fn tree_change_icon(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else { return };
        if self.rows[ix].folder {
            self.open_row_icon_pop(id, window, cx);
            return;
        }
        self.go_to(id, crate::app::Dest::Current, None, false, cx);
        // The picker waits until the page is on screen (it may still be loading).
        self.page.update(cx, |p, cx| p.open_icon_picker(window, cx));
    }

    /// The emoji picker anchored under the icon of row `id` (scrolled into view first).
    pub(crate) fn open_row_icon_pop(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else { return };
        if self.writer.is_none() {
            return;
        }
        self.commit_rename(cx);
        self.reveal_row(ix);
        let Some(v) = self.item_of_row(ix) else { return };
        self.sidebar_scroll.scroll_to_item(v, gpui::ScrollStrategy::Nearest);
        let t = tokens(cx).clone();
        let at = match self.tree_ui.list.get() {
            Some(b) => {
                let oy = self.sidebar_scroll.0.borrow().base_handle.offset().y;
                let (x, y) = row_icon_anchor(
                    f32::from(b.left()),
                    f32::from(b.top()),
                    f32::from(oy),
                    f32::from(b.size.height),
                    v,
                    self.shown_depth(ix),
                    (f32::from(t.tree_row), f32::from(t.tree_indent), f32::from(t.space_2), f32::from(t.icon_xs) + f32::from(t.space_1_5)),
                );
                // Not enough room under the row: above it, so the row stays in sight.
                let room = f32::from(window.viewport_size().height) - f32::from(t.space_2);
                let y = place_above_if_needed(y, f32::from(t.tree_row), ICON_POP_HEIGHT, room);
                gpui::point(gpui::px(x), gpui::px(y))
            }
            None => self.menu_at,
        };
        let has_icon = self.rows[ix].emoji.is_some();
        let view = cx.new(|cx| EmojiPop::new("tree-emoji", has_icon, window, cx));
        let pid = id.to_string();
        let sub = cx.subscribe_in(&view, window, move |this, _, ev: &EmojiPopEvent, window, cx| match ev {
            EmojiPopEvent::Pick(g) => {
                this.set_row_icon(&pid, Some(g.clone()), cx);
                this.close_row_icon_pop(window, cx);
            }
            EmojiPopEvent::Remove => {
                this.set_row_icon(&pid, None, cx);
                this.close_row_icon_pop(window, cx);
            }
            EmojiPopEvent::Close => this.close_row_icon_pop(window, cx),
        });
        if self.tree_ui.icon_presence.is_open() {
            self.tree_ui.icon_presence.set(false, Duration::ZERO, cx);
        }
        self.tree_ui.icon_pop = Some(IconPop { id: id.to_string(), view, at, _sub: sub });
        self.tree_ui.icon_presence.set(true, t.motion_base, cx);
        self.selected = Some(ix);
        cx.notify();
    }

    pub(crate) fn close_row_icon_pop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tree_ui.icon_presence.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.tree_ui.icon_presence.set(false, hold, cx);
        window.focus(&self.sidebar_focus, cx);
        cx.notify();
    }

    /// Set or remove the icon of a row's page: shown at once, then stored and the tree re-read.
    pub(crate) fn set_row_icon(&mut self, id: &str, emoji: Option<String>, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let emoji = emoji.map(|e| e.trim().to_string()).filter(|e| !e.is_empty());
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            row.emoji = emoji.clone().map(SharedString::from);
        }
        self.push_directory(cx);
        let pid = id.to_string();
        let rx = w.run_job("page icon", move |s| s.set_page_icon(&pid, emoji.as_deref()).map(|_| ()));
        let id = id.to_string();
        self.tree_ui.op = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(())) => {
                    let shown = id.clone();
                    this.after_tree.push(Box::new(move |this, cx| this.flash_row(&shown, cx)));
                    this.reload_tree(None, cx);
                    this.screens_dirty(cx);
                }
                Ok(Err(e)) => this.toast(tr!("views-tree-err-icon", error = e.to_string()), ToastTone::Danger, None, cx),
                Err(_) => this.toast(tr!("views-tree-err-icon-timeout"), ToastTone::Danger, None, cx),
            })
            .ok();
        }));
        cx.notify();
    }

    /// The row's emoji picker, floating under the row (with its pop-in and leave animations).
    pub(crate) fn render_row_icon_pop(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.tree_ui.icon_presence.mounted() {
            return None;
        }
        let pop = self.tree_ui.icon_pop.as_ref()?;
        // Its row went away (trashed, the notebook closed): nothing to anchor to.
        if !self.rows.iter().any(|r| r.id == pop.id) {
            return None;
        }
        let body = gpui::div()
            .id("tree-icon-pop")
            // Presses inside must not reach the tree (focus theft, see CLAUDE.md).
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(pop.view.clone());
        let weak = cx.entity().downgrade();
        let dismiss = move |window: &mut Window, cx: &mut gpui::App| {
            weak.update(cx, |this, cx| this.close_row_icon_pop(window, cx)).ok();
        };
        folio_ui::overlays::floating_presence(pop.at, body, &self.tree_ui.icon_presence, dismiss, cx)
    }
}

/// Height of the emoji picker popover (search, tabs, grid, footer), as drawn with the default tokens.
const ICON_POP_HEIGHT: f32 = 400.;

/// The top of a popover `h` tall that would open at `below` (just under a row `row` tall): there if it
/// fits above `bottom`, otherwise ending just above the row.
pub(crate) fn place_above_if_needed(below: f32, row: f32, h: f32, bottom: f32) -> f32 {
    if below + h <= bottom { below } else { (below - row - 4. - h).max(0.) }
}

/// Where a row's popover opens (window coordinates): just under the row `v` of the visible list, at
/// its icon. `geom` = (row height, indent per level, row's left padding, width of the chevron slot and
/// gap before the icon). Rows scrolled off the list are clamped to its edges.
pub(crate) fn row_icon_anchor(
    list_left: f32,
    list_top: f32,
    scroll_y: f32,
    list_h: f32,
    v: usize,
    depth: u32,
    geom: (f32, f32, f32, f32),
) -> (f32, f32) {
    let (row, indent, pad, lead) = geom;
    let x = list_left + pad + indent * depth as f32 + lead - 4.;
    let bottom = list_top + scroll_y + (v as f32 + 1.) * row;
    (x, bottom.clamp(list_top + row, list_top + list_h.max(row)) + 2.)
}

#[cfg(test)]
mod tests {
    use folio_store::Store;

    #[test]
    fn row_popover_opens_under_the_rows_icon() {
        let geom = (28., 14., 8., 18.);
        // third visible row, depth 1, list not scrolled
        let (x, y) = super::row_icon_anchor(0., 100., 0., 500., 2, 1, geom);
        assert_eq!(x, 8. + 14. + 18. - 4.);
        assert_eq!(y, 100. + 3. * 28. + 2.);
        // scrolled by two rows: it moves up with the row
        let (_, y2) = super::row_icon_anchor(0., 100., -56., 500., 2, 1, geom);
        assert_eq!(y2, 100. + 28. + 2.);
        // a row below the list's end: clamped to the list
        let (_, y3) = super::row_icon_anchor(0., 100., 0., 200., 40, 0, geom);
        assert_eq!(y3, 300. + 2.);
        // room below: under the row; none: above it (row 28 tall, 4 px gap)
        assert_eq!(super::place_above_if_needed(200., 28., 400., 900.), 200.);
        assert_eq!(super::place_above_if_needed(600., 28., 400., 900.), 600. - 28. - 4. - 400.);
        assert_eq!(super::place_above_if_needed(300., 28., 400., 500.), 0.);
    }

    /// Test hook (does nothing unless `FOLIO_SEED_DIR` and `FOLIO_SEED_TREE=1` are set): a notebook «Árbol»
    /// with nested pages, a folder holding two pages, an empty folder and a page with an emoji, to drive the
    /// page tree by hand under Xvfb (`folio --data-dir <dir>`).
    #[test]
    fn seed_tree_data_dir() {
        let (Ok(dir), Ok(_)) = (std::env::var("FOLIO_SEED_DIR"), std::env::var("FOLIO_SEED_TREE")) else { return };
        let info = crate::opener::create_notebook(std::path::Path::new(&dir), "Árbol", "leaf", None, false).unwrap().info;
        let mut st = Store::open(&info.db, crate::keys::opts()).unwrap();
        let first = st.page_tree().unwrap()[0].meta.id.clone();
        st.rename_page(&first, "Inicio").unwrap();
        // Long paragraphs, to see «Ancho completo» take the whole editor area.
        for (i, n) in [3usize, 5, 2].into_iter().enumerate() {
            let text = "El ancho completo deja que el texto ocupe toda la zona del editor en lugar de la columna de lectura. ".repeat(n);
            let b = folio_core::Block { id: format!("p{i}"), kind: "paragraph".into(), text, depth: 0, checked: None, extra: Default::default() };
            st.insert_block_between(&first, None, None, &b).unwrap();
        }
        let a = st.create_page(None, "Proyecto A").unwrap().id;
        let a1 = st.create_page(Some(&a), "Tareas de A").unwrap().id;
        st.create_page(Some(&a1), "Detalle").unwrap();
        st.create_page(Some(&a), "Notas de A").unwrap();
        let f = st.create_folder(None, "Recetas").unwrap().id;
        st.create_page(Some(&f), "Tortilla").unwrap();
        let p = st.create_page(Some(&f), "Paella").unwrap().id;
        st.set_page_icon(&p, Some("🥘")).unwrap();
        st.create_folder(None, "Vacía").unwrap();
        let b = st.create_page(None, "Diario").unwrap().id;
        st.set_page_icon(&b, Some("📓")).unwrap();
        for i in 1..=30 {
            st.create_page(None, &format!("Página {i:02}")).unwrap();
        }
        st.checkpoint().unwrap();
    }
}
