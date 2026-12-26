//! Drawing and editing the rich `task` block in the page (data and edits: `task_block.rs`).
//!
//! The block is a to-do line plus a compact meta row (due date, priority, status, tags,
//! assignee, recurrence, reminder) and the subtasks. The checkbox toggles done, a click on the
//! title edits it in place (the editor sits where the text is, like table cells), and any chip of
//! the meta row opens a small popover to change the date, priority and status.

use folio_i18n::tr;
use folio_store::TaskPriority;
use folio_ui::overlays::{Popover, floating_presence};
use folio_ui::primitives::{Checkbox, SectionLabel};
use folio_ui::{Icon, IconName, tokens};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, MouseButton, ParentElement, SharedString, Styled, Subscription, Window, div,
    prelude::*, px,
};

use crate::blocks::{RowCtx, hit_display_index, inline_text};
use crate::clock::{Clock, due_label};
use crate::editor::{EditorEvent, Nav};
use crate::field::{FieldEvent, TextField};
use crate::model::{DocBlock, Kind};
use crate::page::{PageEvent, PageView, RowTarget};
use crate::page_ext::MenuKind;
use crate::task_block::{self, Edit, Status, TaskData};
use crate::theme::Theme;
use crate::task_when::{self, WhenAct};
use crate::{markup, text};

/// Height of the meta row (chips) and the gap above it, in px.
const META_H: f32 = 22.;
const META_GAP: f32 = 2.;

/// Is this the rich task block?
pub fn is_task(kind: &Kind) -> bool {
    matches!(kind, Kind::Other(n) if &**n == "task")
}

/// Height model shape: title line, meta row and one line per subtask.
pub fn shape(b: &DocBlock, m: &crate::heights::Metrics, gap2: f32) -> crate::heights::Shape {
    let subs = task_block::parse(&b.source).map_or(0, |t| t.subtasks.len());
    let lh = m.body_line_height;
    crate::heights::Shape::Fixed(gap2 + lh + META_GAP + META_H + subs as f32 * (lh + 4.))
}

fn chip(id: (&'static str, usize), theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(META_H))
        .px(px(6.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .rounded(theme.radius_small)
        .cursor_pointer()
        .text_size(theme.small_size)
        .text_color(theme.text_muted)
        .whitespace_nowrap()
        .hover(|s| s.bg(theme.divider).text_color(theme.text))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn priority_color(p: TaskPriority, theme: &Theme) -> gpui::Hsla {
    match p {
        TaskPriority::Highest | TaskPriority::High => theme.warning,
        TaskPriority::Medium => theme.info,
        TaskPriority::Low | TaskPriority::Lowest => theme.text_faint,
    }
}

/// "Hoy" / "Hace 3 d" / "12 mar", with the time when one is stored.
pub fn due_text(t: &TaskData, today: i64) -> Option<String> {
    let date = t.due_date()?;
    let mut s = due_label(&date, today);
    if let Some(time) = t.due.as_deref().and_then(|d| d.get(10..)).and_then(|r| r.strip_prefix('T')).and_then(|r| r.get(..5)) {
        s.push(' ');
        s.push_str(time);
    }
    Some(s)
}

/// The block as a row of the page.
pub fn render(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, editor: Option<AnyElement>) -> AnyElement {
    let (uid, ix) = (block.uid, rc.block_ix);
    let line_h = theme.body_line_height();
    let Some(t) = task_block::parse(&block.source) else {
        return div()
            .my(px(4.))
            .px(px(12.))
            .py(px(8.))
            .rounded(theme.radius)
            .border_1()
            .border_dashed()
            .border_color(theme.border)
            .text_size(theme.small_size)
            .text_color(theme.text_faint)
            .child(folio_i18n::tr_static!("views-tasks-unreadable"))
            .into_any_element();
    };
    let clock = Clock::now();
    let today = clock.today();
    let overdue = !t.done() && t.due_date().is_some_and(|d| d.as_str() < clock.today_iso().as_str());

    let page = rc.page.clone();
    let check = Checkbox::new(("task-check", uid as usize), t.done()).on_change(move |_, _, cx| {
        page.update(cx, |p, cx| p.toggle_task(uid, cx)).ok();
    });

    // Title: the editor while editing, else the inline Markdown, clickable.
    let title: AnyElement = match editor {
        Some(e) => div().flex_1().min_w_0().child(e).into_any_element(),
        None if t.title.trim().is_empty() => {
            let page = rc.page.clone();
            div()
                .id(("task-title", ix))
                .flex_1()
                .min_w_0()
                .cursor_text()
                .text_color(theme.text_faint)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    page.update(cx, |p, cx| p.start_task_editing(uid, None, window, cx)).ok();
                })
                .child(folio_i18n::tr_static!("views-tasks-untitled"))
                .into_any_element()
        }
        None => {
            let (el, layout) = inline_text(&t.title, theme);
            let page = rc.page.clone();
            let title_src = t.title.clone();
            let styled = if t.done() {
                div().text_color(theme.text_faint).line_through().child(el)
            } else if t.blocked {
                div().text_color(theme.danger_text).line_through().child(el)
            } else {
                div().child(el)
            };
            div()
                .id(("task-title", ix))
                .flex_1()
                .min_w_0()
                .cursor_text()
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    let hit = hit_display_index(&layout, ev.position)
                        .map(|d| text::snap_nearest(&title_src, markup::display_to_source(&markup::parse(&title_src), &title_src, d)));
                    page.update(cx, |p, cx| p.start_task_editing(uid, hit, window, cx)).ok();
                })
                .child(styled)
                .into_any_element()
        }
    };

    // Meta row.
    let open = |rc: &RowCtx<'_>| {
        let page = rc.page.clone();
        move |ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            let at = ev.position();
            page.update(cx, |p, cx| p.open_task_popover(uid, at, window, cx)).ok();
        }
    };
    let group = SharedString::from(format!("task{uid}"));
    let mut meta = div().h(px(META_H)).mt(px(META_GAP)).flex().items_center().gap(px(2.)).min_w_0().overflow_hidden();
    // Date: always there (a faint folio_i18n::tr_static!("views-kanban-group-due") until hovered when none is set).
    let due = due_text(&t, today);
    let dated = due.is_some();
    let due_color = if overdue {
        theme.danger_text
    } else if t.due_date().is_some_and(|d| d == clock.today_iso()) && !t.done() {
        theme.link
    } else {
        theme.text_muted
    };
    let mut due_chip = chip(("task-due", ix), theme)
        .on_click(open(rc))
        .child(Icon::new(IconName::Calendar).size(theme.icon_size * 0.8).color(if due.is_some() { due_color } else { theme.text_faint }));
    due_chip = match due {
        Some(d) => due_chip.text_color(due_color).child(SharedString::from(d)),
        None => due_chip.map(folio_ui::touch::hidden).group_hover(group.clone(), |s| s.visible()).child(folio_i18n::tr_static!("views-kanban-group-due")),
    };
    // Those that only show under the pointer go last: before the others they would leave a hole.
    let mut unset = Vec::new();
    if dated { meta = meta.child(due_chip) } else { unset.push(due_chip) }
    match t.priority {
        Some(p) => {
            meta = meta.child(
                chip(("task-prio", ix), theme)
                    .on_click(open(rc))
                    .child(div().size(px(7.)).rounded_full().bg(priority_color(p, theme)))
                    .child(task_block::priority_label(p)),
            )
        }
        None => {
            unset.push(
                chip(("task-prio", ix), theme)
                    .on_click(open(rc))
                    .map(folio_ui::touch::hidden)
                    .group_hover(group.clone(), |s| s.visible())
                    .child(div().size(px(7.)).rounded_full().bg(theme.text_faint))
                    .child(folio_i18n::tr_static!("views-kanban-group-priority")),
            )
        }
    }
    if t.status != Status::Todo || t.done() {
        let c = if t.done() { theme.success } else { theme.info };
        meta = meta.child(
            chip(("task-status", ix), theme)
                .on_click(open(rc))
                .text_color(c)
                .child(Icon::new(if t.done() { IconName::CircleCheck } else { IconName::Clock }).size(theme.icon_size * 0.8).color(c))
                .child(t.status.label()),
        );
    }
    if t.blocked {
        meta = meta.child(
            chip(("task-blocked", ix), theme)
                .text_color(theme.danger_text)
                .child(Icon::new(IconName::CircleAlert).size(theme.icon_size * 0.8).color(theme.danger_text))
                .child(folio_i18n::tr_static!("views-tasks-blocked")),
        );
    }
    for (n, tag) in t.tags.iter().enumerate().take(4) {
        meta = meta.child(
            div()
                .id(("task-tag", ix * 8 + n))
                .h(px(META_H - 4.))
                .px(px(6.))
                .flex()
                .items_center()
                .flex_none()
                .rounded(theme.radius_small)
                .bg(theme.chip)
                .text_size(theme.small_size)
                .text_color(theme.text_muted)
                .child(SharedString::from(format!("#{tag}"))),
        );
    }
    if let Some(a) = &t.assignee {
        meta = meta.child(
            div()
                .h(px(META_H))
                .px(px(6.))
                .flex()
                .items_center()
                .flex_none()
                .gap(px(4.))
                .text_size(theme.small_size)
                .text_color(theme.text_muted)
                .child(Icon::new(IconName::User).size(theme.icon_size * 0.8).color(theme.text_faint))
                .child(SharedString::from(a.clone())),
        );
    }
    if let Some(r) = &t.recurrence {
        meta = meta.child(
            div()
                .h(px(META_H))
                .px(px(4.))
                .flex()
                .items_center()
                .flex_none()
                .gap(px(3.))
                .text_size(theme.small_size)
                .text_color(theme.text_muted)
                .child(Icon::new(IconName::RefreshCw).size(theme.icon_size * 0.8).color(theme.text_faint))
                .child(recurrence_label(r)),
        );
    }
    if t.reminder {
        meta = meta.child(
            div()
                .h(px(META_H))
                .px(px(4.))
                .flex()
                .items_center()
                .flex_none()
                .child(Icon::new(IconName::Bell).size(theme.icon_size * 0.8).color(theme.link)),
        );
    }
    meta = meta.children(unset);
    if !t.subtasks.is_empty() {
        let done = t.subtasks.iter().filter(|s| s.done).count();
        meta = meta.child(div().flex_1()).child(
            div()
                .flex_none()
                .px(px(6.))
                .text_size(theme.small_size)
                .text_color(theme.text_faint)
                .child(SharedString::from(format!("{done}/{}", t.subtasks.len()))),
        );
    }

    let mut col = div().flex_1().min_w_0().flex().flex_col().child(div().flex().child(title)).child(meta);
    for (n, s) in t.subtasks.iter().enumerate() {
        let page = rc.page.clone();
        let cb = Checkbox::new(("task-sub", ix * 256 + n), s.done).on_change(move |_, _, cx| {
            page.update(cx, |p, cx| p.toggle_subtask(uid, n, cx)).ok();
        });
        let (el, _) = inline_text(&s.title, theme);
        let label = if s.done {
            div().min_w_0().text_color(theme.text_faint).line_through().child(el)
        } else {
            div().min_w_0().text_color(theme.text).child(el)
        };
        col = col.child(
            div()
                .h(line_h + px(4.))
                .pl(px(4.))
                .flex()
                .items_center()
                .gap(theme.todo_gap)
                .text_size(theme.small_size * 1.1)
                .child(div().flex_shrink_0().child(cb))
                .child(label),
        );
    }
    div()
        .id(("task", ix))
        .group(group)
        .flex()
        .gap(theme.todo_gap)
        .child(div().mt((line_h - theme.checkbox_size) / 2.).flex_shrink_0().child(check))
        .child(col)
        .into_any_element()
}

pub(crate) fn recurrence_label(r: &str) -> &'static str {
    match r {
        "daily" => folio_i18n::tr_static!("views-tasks-rec-daily"),
        "weekly" => folio_i18n::tr_static!("views-tasks-rec-weekly"),
        "monthly" => folio_i18n::tr_static!("views-tasks-rec-monthly"),
        "yearly" => folio_i18n::tr_static!("views-tasks-rec-yearly"),
        _ => folio_i18n::tr_static!("views-tasks-rec-repeats"),
    }
}

// ------------------------------------------------------------------ the page side

/// What the task popover keeps between frames.
pub struct TaskPopover {
    pub field: Entity<TextField>,
    /// Month shown by the date picker, and its time list.
    pub month: (i64, u32),
    pub scroll: gpui::ScrollHandle,
    pub _sub: Subscription,
}

impl PageView {
    /// Write `edit` into task block `uid` as one undo step.
    pub(crate) fn edit_task(&mut self, uid: u64, edit: Edit, cx: &mut Context<Self>) -> bool {
        if self.hdr.locked {
            self.locked_notice(cx);
            return false;
        }
        let Some(ix) = self.doc.index_of(uid) else { return false };
        let Some(new) = task_block::apply(&self.doc.blocks[ix].source, &edit) else { return false };
        let new = self.next_date_of(ix, new, cx);
        let now = self.now_ms();
        self.doc.history.seal();
        if !self.doc.edit_text(ix, &new, 0..0, 0..0, false, now) {
            return false;
        }
        self.doc.history.seal();
        self.doc.blocks[ix].refresh();
        self.rows_dirty = true;
        self.remeasure_block(ix);
        self.content_changed(cx);
        true
    }

    /// `new`, the text about to be written to task `ix`; when it completes a repeating task, the task on its next
    /// date (and the window says which).
    pub(crate) fn next_date_of(&self, ix: usize, new: String, cx: &mut Context<Self>) -> String {
        let Some(next) = task_block::rolled(&self.doc.blocks[ix].source, &new, crate::clock::Clock::now().today()) else { return new };
        cx.emit(PageEvent::Notice { message: crate::clock::next_date_text(next.day), error: false, open: None });
        next.text
    }

    /// The checkbox of a task block.
    pub fn toggle_task(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let Some(done) = task_block::parse(&self.doc.blocks[ix].source).map(|t| t.done()) else { return };
        self.edit_task(uid, Edit::Status(if done { Status::Todo } else { Status::Done }), cx);
    }

    /// A subtask's checkbox.
    pub fn toggle_subtask(&mut self, uid: u64, n: usize, cx: &mut Context<Self>) {
        self.edit_task(uid, Edit::Subtask(n), cx);
    }

    /// Edit the title of task block `uid` in place; `at`: byte offset in the title.
    pub(crate) fn start_task_editing(&mut self, uid: u64, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut ix) = self.doc.index_of(uid) else { return };
        let Some(t) = task_block::parse(&self.doc.blocks[ix].source) else { return };
        self.close_block_menu(cx);
        self.editing_title = false;
        self.close_slash(cx);
        self.expand_to(ix);
        if self.editing != Some(uid) {
            if let Some(prev) = self.editing {
                self.finish_block(prev);
            }
            ix = self.doc.index_of(uid).unwrap_or(ix);
        }
        self.doc.history.seal();
        let title = t.title;
        let off = text::clamp_char(&title, at.unwrap_or(title.len()).min(title.len()));
        let editor = self.ensure_editor(window, cx);
        editor.update(cx, |e, cx| {
            e.set_code(None);
            e.set_smart_paste(false);
            e.load(title, off..off, window, cx);
            e.focus(window, cx);
            e.request_reveal();
        });
        self.editing = Some(uid);
        // Shares the table cell's routing of editor events and its cleanup (see `on_cell_event`).
        self.ext.editing_cell = Some((0, 0));
        let handle = gpui::Focusable::focus_handle(editor.read(cx), cx);
        self.mark_focus_row(RowTarget::Block(uid), handle);
        self.remeasure_block(ix);
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    /// Events of the editor while it holds a task's title.
    pub(crate) fn on_task_event(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.editing else { return };
        match ev {
            EditorEvent::Edited { before, command, .. } => {
                let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else { return };
                let Some(new) = task_block::apply(&self.doc.blocks[ix].source, &Edit::Title(text)) else { return };
                let now = self.now_ms();
                if self.doc.edit_text(ix, &new, before.clone(), sel, !*command, now) {
                    self.remeasure_block(ix);
                    self.sb.cause.set(self.sb.cause.get() | crate::page::CAUSE_REVEAL);
                    self.content_changed(cx);
                }
            }
            EditorEvent::Enter | EditorEvent::Escape => self.end_editing(Some(window), cx),
            // Tab opens the details popover (date, priority, status) of the task being edited.
            EditorEvent::Indent { outdent: false } => {
                let at = self
                    .editor
                    .as_ref()
                    .and_then(|(e, _)| e.read(cx).caret_bounds())
                    .map(|b| gpui::point(b.left(), b.bottom() + px(6.)))
                    .unwrap_or(self.ext.slash_anchor);
                self.open_task_popover(uid, at, window, cx);
            }
            EditorEvent::Nav(nav @ (Nav::Up(_) | Nav::Down(_))) => self.navigate(*nav, window, cx),
            EditorEvent::Moved => self.doc.history.seal(),
            EditorEvent::Blurred => {
                if self.editing.is_some() && !self.ext.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Task) {
                    self.end_editing(None, cx);
                }
            }
            EditorEvent::DuplicateBlock => self.duplicate_current_block(window, cx),
            _ => {}
        }
    }

    /// Open the details popover of task `uid` at `at` (window coordinates).
    pub(crate) fn open_task_popover(&mut self, uid: u64, at: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let Some(t) = task_block::parse(&self.doc.blocks[ix].source) else { return };
        // The popover takes the keyboard: the title editor lets go without ending the edit.
        let field = cx.new(|cx| TextField::plain("task-date", &folio_i18n::tr!("views-tasks-date-type"), cx));
        let sub = cx.subscribe(&field, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let today = Clock::now().today();
                let typed = f.read(cx).value().to_string();
                if typed.trim().is_empty() {
                    this.edit_task(uid, Edit::Due(None), cx);
                    this.close_block_menu(cx);
                } else if let Some((day, time)) = task_block::parse_when_input(&typed, today) {
                    let (d0, t0) = task_block::split_stamp(this.task_due(uid).as_deref());
                    let day = day.or(d0).unwrap_or_else(|| task_block::iso_in(today, 0));
                    this.set_task_due(uid, Some(task_block::join_stamp(&day, time.or(t0).as_deref())), cx);
                    this.close_block_menu(cx);
                } else {
                    f.update(cx, |f, cx| f.fail(cx));
                }
            }
            FieldEvent::Escape => this.close_block_menu(cx),
            FieldEvent::Changed => {}
        });
        self.ext.k.task_pop = Some(TaskPopover {
            field: field.clone(),
            month: task_when::first_month(t.due_date().as_deref(), Clock::now().today()),
            scroll: gpui::ScrollHandle::new(),
            _sub: sub,
        });
        if let Some(p) = &self.ext.k.task_pop {
            task_when::reveal_time(&p.scroll, t.due_time());
        }
        self.open_block_menu(uid, MenuKind::Task, at, cx);
        // The popover layer takes the focus when it first renders; the field takes it after that.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(web_time::Duration::from_millis(60)).await;
            this.update_in(cx, |_, window, cx| {
                let handle = gpui::Focusable::focus_handle(field.read(cx), cx);
                window.focus(&handle, cx);
            })
            .ok();
        })
        .detach();
    }

    fn task_due(&self, uid: u64) -> Option<String> {
        task_block::parse(&self.doc.blocks[self.doc.index_of(uid)?].source)?.due
    }

    /// Store the due date of task `uid` (day and time in one undo step).
    fn set_task_due(&mut self, uid: u64, stamp: Option<String>, cx: &mut Context<Self>) {
        if self.task_due(uid) == stamp {
            return;
        }
        let Some(id) = self.doc.index_of(uid).map(|ix| self.doc.blocks[ix].id.clone()) else { return };
        self.board_edit(&id, &task_block::due_edits(stamp.as_deref()), cx);
    }

    fn on_task_when(&mut self, uid: u64, act: WhenAct, cx: &mut Context<Self>) {
        if let Some(stamp) = task_when::after(self.task_due(uid).as_deref(), &act, Clock::now().today()) {
            self.set_task_due(uid, stamp, cx);
        }
        if let Some(p) = self.ext.k.task_pop.as_mut() {
            match &act {
                WhenAct::Month(by) => p.month = task_when::shift_month(p.month, *by),
                WhenAct::Day(d) => p.month = task_when::first_month(Some(d), 0),
                _ => {}
            }
        }
        cx.notify();
    }

    /// The popover element (called by the block menu renderer).
    pub(crate) fn render_task_popover(&self, uid: u64, pos: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ix = self.doc.index_of(uid)?;
        let t = task_block::parse(&self.doc.blocks[ix].source)?;
        let state = self.ext.k.task_pop.as_ref()?;
        let field = state.field.clone();
        let tk = tokens(cx).clone();
        let clock = Clock::now();
        let today = clock.today();
        let option = |id: (&'static str, usize), label: SharedString, selected: bool, edit: Edit, cx: &mut Context<Self>| {
            div()
                .id(id)
                .h(tk.control_sm)
                .px(tk.space_2)
                .flex()
                .items_center()
                .rounded(tk.radius_sm)
                .cursor_pointer()
                .text_size(tk.text_sm)
                .when(selected, |d| d.bg(tk.accent_soft).text_color(tk.text_strong))
                .when(!selected, |d| d.bg(tk.chip).text_color(tk.text_secondary).hover(|s| s.bg(tk.surface_raised_hover)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_task(uid, edit.clone(), cx);
                    this.close_block_menu(cx);
                }))
        };
        let me = cx.entity().downgrade();
        let on = std::rc::Rc::new(move |a: WhenAct, _: &mut Window, cx: &mut App| {
            me.update(cx, |p, cx| p.on_task_when(uid, a, cx)).ok();
        });
        let dates = task_when::panel("task-when", t.due.as_deref(), state.month, today, &state.scroll, field.into_any_element(), on, cx);
        let mut prios = div().flex().flex_wrap().gap(tk.space_1);
        prios = prios.child(option(("task-p", 9), folio_i18n::tr_static!("common-none").into(), t.priority.is_none(), Edit::Priority(None), cx));
        for (n, (stored, label)) in task_block::PRIORITY_CHOICES.into_iter().map(|(k, id)| (k, folio_i18n::tr_static(id))).enumerate() {
            let selected = t.priority == TaskPriority::parse(stored);
            prios = prios.child(option(("task-p", n), label.into(), selected, Edit::Priority(Some(stored)), cx));
        }
        let mut states = div().flex().flex_wrap().gap(tk.space_1);
        // On a page with a board, its columns; anywhere else, the three states.
        let board = self.doc.blocks.iter().find(|b| crate::kanban_view::is_board(b)).map(|b| crate::kanban::parse_config(&b.source));
        match board {
            Some(cfg) => {
                let cur = crate::kanban::column_index(t.column.as_deref(), t.status, &cfg.columns);
                for (n, c) in cfg.columns.iter().enumerate() {
                    let edit = Edit::Column { id: c.id.clone(), status: task_block::column_status(&c.id) };
                    states = states.child(option(("task-s", n), c.label().into(), n == cur, edit, cx));
                }
            }
            None => {
                for (n, s) in [Status::Todo, Status::InProgress, Status::Done].into_iter().enumerate() {
                    states = states.child(option(("task-s", n), s.label().into(), t.status == s, Edit::Status(s), cx));
                }
            }
        }
        let pop = Popover::new()
            .child(SectionLabel::new(folio_i18n::tr_static!("views-kanban-group-due")))
            .child(dates)
            .child(SectionLabel::new(folio_i18n::tr_static!("views-kanban-group-priority")))
            .child(prios)
            .child(SectionLabel::new(folio_i18n::tr_static!("views-kanban-group-status")))
            .child(states);
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
        };
        floating_presence(pos, pop, &self.ext.menu_presence, dismiss, cx)
    }
}
