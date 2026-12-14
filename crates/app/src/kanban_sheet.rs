//! The side sheet with every field of a task, and the menus of the board (column, grouping,
//! sorting, options). Both are part of `BoardView`; see `kanban_board.rs`.
//!
//! Everything a sheet changes goes out as `BoardEvent::Edit`, the host writes it (one undo step)
//! and the new data comes back, so the sheet is always live. Text fields commit on Enter, and also
//! when the next press lands anywhere in the sheet or the sheet closes (a field has no blur event).

use std::collections::HashSet;

use folio_store::TaskPriority;
use folio_ui::motion::{Edge, anim, present, replay_id, slide_in};
use folio_ui::overlays::floating;
use folio_ui::primitives::{Avatar, Checkbox, ControlSize, Switch};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{
    AnimationExt, AnyElement, Context, Entity, Focusable, FontWeight, MouseButton, ParentElement, Pixels, Point, ScrollHandle, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};

use crate::clock::{long_date, short_date};
use crate::editor::{EditorEvent, TextEditor};
use crate::field::{FieldEvent, TextField};
use crate::kanban::{self, Card, ConfigEdit, Group, Sort, Preset};
use crate::kanban_board::{BoardEvent, BoardView, Host, MenuState, to_argb, tint_color};
use crate::task_block::{self, Edit, Status, Subtask, TaskData};
use crate::theme::Theme;

/// The single-line text fields of the sheet (task ones, and those of the open subtask).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Start,
    DueTime,
    Reason,
    Spent,
    Estimate,
    Points,
    Rule,
    SubStart,
    SubDue,
    SubTime,
}

/// What a field shows for the stored data.
fn field_text(kind: FieldKind, d: &TaskData, sub: Option<&Subtask>) -> String {
    let pts = |p: f64| if p.fract() == 0. { format!("{}", p as i64) } else { format!("{p}") };
    match kind {
        FieldKind::Start => d.start.clone().unwrap_or_default(),
        FieldKind::DueTime => d.due_time().unwrap_or("").to_string(),
        FieldKind::Reason => d.blocked_reason.clone(),
        FieldKind::Spent => d.time_spent.map(task_block::fmt_minutes).unwrap_or_default(),
        FieldKind::Estimate => d.estimate.map(task_block::fmt_minutes).unwrap_or_default(),
        FieldKind::Points => d.story_points.map(pts).unwrap_or_default(),
        FieldKind::Rule => d.recurring_rule.clone().unwrap_or_default(),
        FieldKind::SubStart => sub.and_then(|s| s.start.clone()).unwrap_or_default(),
        FieldKind::SubDue => sub.and_then(|s| s.due.clone()).unwrap_or_default(),
        FieldKind::SubTime => sub.and_then(|s| s.time_spent).map(task_block::fmt_minutes).unwrap_or_default(),
    }
}

/// The edit a typed value stands for (`sub` is the subtask the `Sub*` kinds act on); `Err` when
/// the text is not valid for that field.
fn field_edit(kind: FieldKind, text: &str, today: i64, sub: usize) -> Result<Edit, ()> {
    let t = text.trim();
    let date = || if t.is_empty() { Ok(None) } else { task_block::parse_date_input(t, today).map(Some).ok_or(()) };
    let mins = || if t.is_empty() { Ok(None) } else { task_block::parse_minutes(t).map(Some).ok_or(()) };
    Ok(match kind {
        FieldKind::Start => Edit::Start(date()?),
        FieldKind::DueTime => Edit::DueTime(if t.is_empty() { None } else { Some(task_block::parse_time_input(t).ok_or(())?) }),
        FieldKind::Reason => Edit::BlockedReason(t.to_string()),
        FieldKind::Spent => Edit::TimeSpent(mins()?),
        FieldKind::Estimate => Edit::Estimate(mins()?),
        FieldKind::Points => Edit::StoryPoints(if t.is_empty() {
            None
        } else {
            Some(t.replace(',', ".").parse::<f64>().ok().filter(|p| p.is_finite() && *p >= 0.).ok_or(())?)
        }),
        FieldKind::Rule => Edit::RecurringRule(Some(t.to_string()).filter(|r| !r.is_empty())),
        FieldKind::SubStart => Edit::SubStart(sub, date()?),
        FieldKind::SubDue => Edit::SubDue(sub, date()?),
        FieldKind::SubTime => Edit::SubTime(sub, mins()?),
    })
}

/// Stable key of each subtask row: its `id`, or its place when it has none (or a repeated one).
fn row_keys(subs: &[Subtask]) -> Vec<String> {
    let mut seen = HashSet::new();
    subs.iter()
        .enumerate()
        .map(|(i, s)| {
            let base = if s.id.is_empty() { format!("#{i}") } else { s.id.clone() };
            if seen.insert(base.clone()) { base } else { format!("{base}~{i}") }
        })
        .collect()
}

/// A text field of the sheet and the stored text it last showed.
pub struct FieldSlot {
    pub kind: FieldKind,
    pub entity: Entity<TextField>,
    pub shown: String,
}

/// One subtask row: its title editor.
pub struct SubRow {
    pub key: String,
    pub editor: Entity<TextEditor>,
    pub shown: String,
    pub _sub: Subscription,
}

/// The expanded subtask: priority, dates, time and description.
pub struct SubDetail {
    pub key: String,
    pub fields: Vec<FieldSlot>,
    pub desc: Entity<TextEditor>,
    pub shown_desc: String,
    pub _subs: Vec<Subscription>,
}

/// What an open sheet keeps: the card and its inputs.
pub struct Sheet {
    pub key: String,
    pub title: Entity<TextEditor>,
    pub date: Entity<TextField>,
    pub assignee: Entity<TextField>,
    pub tag: Entity<TextField>,
    pub fields: Vec<FieldSlot>,
    pub description: Entity<TextEditor>,
    pub shown_desc: String,
    pub sub_new: Entity<TextField>,
    pub rows: Vec<SubRow>,
    pub detail: Option<SubDetail>,
    /// Row keys seen so far, and those that appeared after the sheet opened (they animate in).
    pub seen: HashSet<String>,
    pub fresh: HashSet<String>,
    pub synced: bool,
    /// The row that is animating out before its delete is written.
    pub leaving: Option<String>,
    pub maximized: bool,
    pub scroll: ScrollHandle,
    pub _subs: Vec<Subscription>,
}

const SHEET_W: f32 = 420.;
const SHEET_MAX_W: f32 = 720.;
const LABEL_W: f32 = 104.;
const ROW_H: f32 = 34.;

fn chip(t: &Tokens, id: SharedString, text: &str, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(26.))
        .px(t.space_2_5)
        .flex()
        .items_center()
        .rounded(t.radius_full)
        .border_1()
        .border_color(if on { t.accent_border } else { t.border })
        .bg(if on { t.accent_soft } else { gpui::transparent_black() })
        .text_size(t.text_meta)
        .text_color(if on { t.text_strong } else { t.text_secondary })
        .cursor_pointer()
        .when(!on, |d| d.hover(|s| s.bg(t.surface_raised_hover)))
        .child(SharedString::from(text.to_string()))
}

/// A press anywhere in a box puts the keyboard in its editor (the editor itself only covers its text).
fn focus_on_press(ed: Entity<TextEditor>, cx: &Context<BoardView>) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    let _ = cx;
    move |_, window, cx| {
        let h = Focusable::focus_handle(&ed, cx);
        window.focus(&h, cx);
    }
}

fn label(t: &Tokens, icon: IconName, text: &'static str) -> AnyElement {
    div()
        .w(px(LABEL_W))
        .flex_none()
        .flex()
        .items_center()
        .gap(t.space_1_5 + px(1.))
        .text_size(t.text_meta)
        .text_color(t.text_faint)
        .child(Icon::new(icon).size(t.icon_sm).color(t.text_faint))
        .child(text)
        .into_any_element()
}

fn row(t: &Tokens, l: AnyElement, c: AnyElement) -> AnyElement {
    div().flex().items_center().gap(t.space_2_5).min_h(px(32.)).text_size(t.text_sm).child(l).child(div().flex_1().min_w_0().child(c)).into_any_element()
}

impl BoardView {
    /// Open the sheet of card `key` (or switch it to that card).
    pub fn open_sheet(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(key) else { return };
        let data = card.data.clone();
        let (title, assignee) = (data.title.clone(), data.assignee.clone().unwrap_or_default());
        if self.sheet.as_ref().is_some_and(|s| s.key == key) && self.sheet_presence.is_open() {
            return;
        }
        // Another card's sheet: keep what was typed in it.
        self.flush_fields(cx);
        self.commit_sheet_title(cx);
        self.commit_description(cx);
        self.title_edit = None;
        self.menu = None;
        let key = key.to_string();
        let editor = self.make_editor(&title, window, cx);
        // Do not steal the keyboard when the card already has a title: only a new task starts typing.
        if !title.trim().is_empty() {
            window.focus(&self.focus, cx);
        }
        let mut subs = Vec::new();
        let k = key.clone();
        subs.push(cx.subscribe_in(&editor, window, move |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter | EditorEvent::Blurred => {
                this.commit_sheet_title(cx);
                if matches!(ev, EditorEvent::Enter) {
                    window.focus(&this.focus, cx);
                }
            }
            EditorEvent::Escape => this.close_sheet(cx),
            // A press places the caret; the editor does not take the keyboard by itself.
            EditorEvent::Moved => this.take_focus(ed, window, cx),
            _ => {
                let _ = &k;
            }
        }));
        let date = cx.new(|cx| TextField::plain("kb-sheet-date", "24/12, mañana, +3", cx));
        let k = key.clone();
        subs.push(cx.subscribe(&date, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let today = this.data.clock.today();
                let typed = f.read(cx).value().to_string();
                if typed.trim().is_empty() {
                    this.edit_card(&k, vec![Edit::Due(None)], cx);
                } else if let Some(d) = task_block::parse_date_input(&typed, today) {
                    this.edit_card(&k, vec![Edit::Due(Some(d))], cx);
                    f.update(cx, |f, cx| f.clear(cx));
                } else {
                    f.update(cx, |f, cx| f.fail(cx));
                }
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        let assignee_field = cx.new(|cx| TextField::plain("kb-sheet-assignee", "Sin asignar", cx).max_chars(40));
        assignee_field.update(cx, |f, cx| f.set_value(&assignee, cx));
        let k = key.clone();
        subs.push(cx.subscribe(&assignee_field, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().to_string();
                this.edit_card(&k, vec![Edit::Assignee(Some(v).filter(|v| !v.is_empty()))], cx);
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        let tag = cx.new(|cx| TextField::plain("kb-sheet-tag", "Añadir…", cx).max_chars(24));
        let k = key.clone();
        subs.push(cx.subscribe(&tag, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().trim_start_matches('#').trim().to_string();
                if !v.is_empty() {
                    this.edit_card(&k, vec![Edit::TagAdd(v)], cx);
                    f.update(cx, |f, cx| f.clear(cx));
                }
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        // The fields that show a stored value.
        let mut fields = Vec::new();
        for (kind, id, hint, max) in [
            (FieldKind::Start, "kb-sheet-start", "Sin fecha de inicio", 24),
            (FieldKind::DueTime, "kb-sheet-dtime", "Sin hora, ej. 09:30", 8),
            (FieldKind::Reason, "kb-sheet-reason", "¿Qué la bloquea?", 200),
            (FieldKind::Spent, "kb-sheet-spent", "Ej. 1h 30m", 12),
            (FieldKind::Estimate, "kb-sheet-est", "Ej. 2h", 12),
            (FieldKind::Points, "kb-sheet-pts", "Ej. 3", 6),
            (FieldKind::Rule, "kb-sheet-rule", "Ej. FREQ=WEEKLY;BYDAY=MO", 120),
        ] {
            let shown = field_text(kind, &data, None);
            let entity = self.make_field(id, hint, max, &shown, kind, &mut subs, cx);
            fields.push(FieldSlot { kind, entity, shown });
        }
        let description = self.quiet_editor(&data.description, window, cx);
        subs.push(cx.subscribe_in(&description, window, |this, ed, ev: &EditorEvent, window, cx| match ev {
            // Enter is a new line here; the text is kept when the focus leaves.
            EditorEvent::Enter => ed.update(cx, |e, cx| e.insert_text("\n", window, cx)),
            EditorEvent::Blurred => this.commit_description(cx),
            EditorEvent::Moved => this.take_focus(ed, window, cx),
            EditorEvent::Escape => {
                this.commit_description(cx);
                window.focus(&this.focus, cx);
            }
            _ => {}
        }));
        let sub_new = cx.new(|cx| TextField::plain("kb-sheet-subnew", "Añadir subtarea…", cx).max_chars(200).wrap());
        subs.push(cx.subscribe(&sub_new, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().to_string();
                if !v.is_empty() {
                    this.add_subtask(v, cx);
                    f.update(cx, |f, cx| f.clear(cx));
                }
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        self.sheet = Some(Sheet {
            key,
            title: editor,
            date,
            assignee: assignee_field,
            tag,
            fields,
            description,
            shown_desc: data.description.clone(),
            sub_new,
            rows: Vec::new(),
            detail: None,
            seen: HashSet::new(),
            fresh: HashSet::new(),
            synced: false,
            leaving: None,
            maximized: false,
            scroll: ScrollHandle::new(),
            _subs: subs,
        });
        self.sheet_epoch += 1;
        let hold = folio_ui::tokens(cx).motion_base;
        self.sheet_presence.set(true, hold, cx);
        cx.notify();
    }

    /// A single-line field showing `shown`; Enter commits it (see `commit_field`).
    #[allow(clippy::too_many_arguments)]
    fn make_field(&self, id: &str, hint: &str, max: usize, shown: &str, kind: FieldKind, subs: &mut Vec<Subscription>, cx: &mut Context<Self>) -> Entity<TextField> {
        let entity = cx.new(|cx| {
            let f = TextField::plain(id, hint, cx).max_chars(max);
            // sentences wrap; short values (dates, times, numbers) stay on one line
            if max >= 100 { f.wrap() } else { f }
        });
        entity.update(cx, |f, cx| f.set_value(shown, cx));
        subs.push(cx.subscribe(&entity, move |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => this.commit_field(kind, cx),
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        entity
    }

    fn take_focus(&self, ed: &Entity<TextEditor>, window: &mut Window, cx: &mut Context<Self>) {
        let h = Focusable::focus_handle(ed, cx);
        if !h.is_focused(window) {
            window.focus(&h, cx);
        }
    }

    /// An editor that does not take the keyboard when it is made (the rows of the sheet).
    fn quiet_editor(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextEditor> {
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let end = text.len();
        editor.update(cx, |e, cx| {
            e.set_smart_paste(false);
            e.load(text.to_string(), end..end, window, cx);
        });
        editor
    }

    fn commit_sheet_title(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.sheet else { return };
        let (key, text) = (s.key.clone(), s.title.read(cx).text().trim().to_string());
        if self.card(&key).is_some_and(|c| c.data.title != text) {
            self.edit_card(&key, vec![Edit::Title(text)], cx);
        }
    }

    fn commit_description(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.sheet else { return };
        let (key, text) = (s.key.clone(), s.description.read(cx).text().trim_end().to_string());
        if self.card(&key).is_some_and(|c| c.data.description.trim_end() != text) {
            self.edit_card(&key, vec![Edit::Description(text)], cx);
        }
    }

    fn sub_index(&self, key: &str) -> Option<usize> {
        let card = self.card(&self.sheet.as_ref()?.key)?;
        row_keys(&card.data.subtasks).iter().position(|k| k == key)
    }

    fn commit_sub_title(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.sub_index(key) else { return };
        let Some(row) = self.sheet.as_ref().and_then(|s| s.rows.iter().find(|r| r.key == key)) else { return };
        let text = row.editor.read(cx).text().trim().to_string();
        let sheet_key = self.sheet.as_ref().map(|s| s.key.clone()).unwrap_or_default();
        let stored = self.card(&sheet_key).map(|c| c.data.subtasks[ix].title.clone()).unwrap_or_default();
        // An empty title is not a rename: the old one comes back on the next sync.
        if !text.is_empty() && text != stored {
            self.edit_card(&sheet_key, vec![Edit::SubTitle(ix, text)], cx);
        }
    }

    fn commit_sub_desc(&mut self, cx: &mut Context<Self>) {
        let Some(det) = self.sheet.as_ref().and_then(|s| s.detail.as_ref()) else { return };
        let (key, text) = (det.key.clone(), det.desc.read(cx).text().trim_end().to_string());
        let Some(ix) = self.sub_index(&key) else { return };
        let sheet_key = self.sheet.as_ref().map(|s| s.key.clone()).unwrap_or_default();
        if self.card(&sheet_key).is_some_and(|c| c.data.subtasks[ix].description.trim_end() != text) {
            self.edit_card(&sheet_key, vec![Edit::SubDescription(ix, text)], cx);
        }
    }

    /// The entity of field `kind` and the subtask index it acts on (0 for the task's own fields).
    fn field_of(&self, kind: FieldKind) -> Option<(Entity<TextField>, usize)> {
        let s = self.sheet.as_ref()?;
        match kind {
            FieldKind::SubStart | FieldKind::SubDue | FieldKind::SubTime => {
                let det = s.detail.as_ref()?;
                let slot = det.fields.iter().find(|f| f.kind == kind)?;
                Some((slot.entity.clone(), self.sub_index(&det.key)?))
            }
            _ => Some((s.fields.iter().find(|f| f.kind == kind)?.entity.clone(), 0)),
        }
    }

    /// Enter in a field: write its value (or mark it wrong).
    fn commit_field(&mut self, kind: FieldKind, cx: &mut Context<Self>) {
        let Some((f, ix)) = self.field_of(kind) else { return };
        let Some(key) = self.sheet.as_ref().map(|s| s.key.clone()) else { return };
        let today = self.data.clock.today();
        match field_edit(kind, f.read(cx).value(), today, ix) {
            Ok(edit) => {
                let stored = self.card(&key).map(|c| field_text(kind, &c.data, c.data.subtasks.get(ix))).unwrap_or_default();
                if field_edit(kind, &stored, today, ix).as_ref() != Ok(&edit) {
                    self.edit_card(&key, vec![edit], cx);
                }
            }
            Err(()) => f.update(cx, |f, cx| f.fail(cx)),
        }
    }

    /// Write whatever was typed in the fields and not committed yet, as ONE undo step.
    pub(crate) fn flush_fields(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.sheet else { return };
        let Some(card) = self.card(&s.key) else { return };
        let (key, d, today) = (s.key.clone(), card.data.clone(), self.data.clock.today());
        let mut edits = Vec::new();
        let mut pending = |kind: FieldKind, f: &Entity<TextField>, ix: usize, sub: Option<&Subtask>| {
            let typed = f.read(cx).value().to_string();
            let stored = field_text(kind, &d, sub);
            if let Ok(e) = field_edit(kind, &typed, today, ix)
                && field_edit(kind, &stored, today, ix).as_ref() != Ok(&e)
            {
                edits.push(e);
            }
        };
        for slot in &s.fields {
            pending(slot.kind, &slot.entity, 0, None);
        }
        if let Some(det) = &s.detail
            && let Some(ix) = row_keys(&d.subtasks).iter().position(|k| *k == det.key)
        {
            for slot in &det.fields {
                pending(slot.kind, &slot.entity, ix, d.subtasks.get(ix));
            }
        }
        self.edit_card(&key, edits, cx);
    }

    pub fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.flush_fields(cx);
        self.commit_sheet_title(cx);
        self.commit_description(cx);
        self.commit_sub_desc(cx);
        let hold = folio_ui::tokens(cx).motion_base;
        self.sheet_presence.set(false, hold, cx);
        cx.notify();
    }

    pub fn sheet_key(&self) -> Option<&str> {
        self.sheet.as_ref().filter(|_| self.sheet_presence.is_open()).map(|s| s.key.as_str())
    }

    fn add_subtask(&mut self, title: String, cx: &mut Context<Self>) {
        let Some(key) = self.sheet.as_ref().map(|s| s.key.clone()) else { return };
        let micros = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
        self.edit_card(&key, vec![Edit::SubAdd { id: format!("st_{micros:x}"), title }], cx);
    }

    /// Delete a subtask: its row folds away first, then the delete is written.
    fn delete_subtask(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sheet.as_mut() else { return };
        if s.leaving.is_some() {
            return;
        }
        s.leaving = Some(key.to_string());
        let hold = folio_ui::tokens(cx).motion_base;
        let key = key.to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + std::time::Duration::from_millis(20)).await;
            this.update(cx, |b, cx| {
                let ix = b.sub_index(&key);
                let sheet_key = b.sheet.as_mut().map(|s| {
                    s.leaving = None;
                    if s.detail.as_ref().is_some_and(|d| d.key == key) {
                        s.detail = None;
                    }
                    s.key.clone()
                });
                if let (Some(ix), Some(k)) = (ix, sheet_key) {
                    b.edit_card(&k, vec![Edit::SubDelete(ix)], cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Open or close the details (priority, dates, time, description) of one subtask.
    fn toggle_detail(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.as_ref().is_some_and(|s| s.detail.as_ref().is_some_and(|d| d.key == key)) {
            self.flush_fields(cx);
            self.commit_sub_desc(cx);
            if let Some(s) = self.sheet.as_mut() {
                s.detail = None;
            }
            cx.notify();
            return;
        }
        self.flush_fields(cx);
        self.commit_sub_desc(cx);
        let Some(ix) = self.sub_index(key) else { return };
        let Some(d) = self.sheet.as_ref().and_then(|s| self.card(&s.key)).map(|c| c.data.clone()) else { return };
        let Some(sub) = d.subtasks.get(ix).cloned() else { return };
        let mut subs = Vec::new();
        let mut fields = Vec::new();
        for (kind, id, hint, max) in [
            (FieldKind::SubStart, "kb-sub-start", "Sin inicio", 24),
            (FieldKind::SubDue, "kb-sub-due", "Sin fecha, ej. mañana", 24),
            (FieldKind::SubTime, "kb-sub-time", "Ej. 30m", 12),
        ] {
            let shown = field_text(kind, &d, Some(&sub));
            let entity = self.make_field(id, hint, max, &shown, kind, &mut subs, cx);
            fields.push(FieldSlot { kind, entity, shown });
        }
        let desc = self.quiet_editor(&sub.description, window, cx);
        subs.push(cx.subscribe_in(&desc, window, |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter => ed.update(cx, |e, cx| e.insert_text("\n", window, cx)),
            EditorEvent::Blurred => this.commit_sub_desc(cx),
            EditorEvent::Moved => this.take_focus(ed, window, cx),
            EditorEvent::Escape => {
                this.commit_sub_desc(cx);
                window.focus(&this.focus, cx);
            }
            _ => {}
        }));
        if let Some(s) = self.sheet.as_mut() {
            s.detail = Some(SubDetail { key: key.to_string(), fields, desc, shown_desc: sub.description.clone(), _subs: subs });
        }
        cx.notify();
    }

    /// Bring the inputs of the sheet in step with the stored task: new subtask rows get their
    /// editor, a value changed from outside (undo, another window) reaches its field.
    pub(crate) fn sync_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet_key) = self.sheet.as_ref().map(|s| s.key.clone()) else { return };
        let Some(card) = self.card(&sheet_key) else { return };
        let d = card.data.clone();
        let Some(mut s) = self.sheet.take() else { return };
        for slot in &mut s.fields {
            let stored = field_text(slot.kind, &d, None);
            if slot.shown != stored {
                slot.shown = stored.clone();
                slot.entity.update(cx, |f, cx| f.set_value(&stored, cx));
            }
        }
        // An editor takes the stored text only when the stored text changed (undo, a commit): what
        // is typed and not committed yet must survive a repaint.
        let reload = |ed: &Entity<TextEditor>, shown: &mut String, text: &str, window: &mut Window, cx: &mut Context<Self>| {
            if shown != text {
                *shown = text.to_string();
                if ed.read(cx).text().trim_end() != text.trim_end() {
                    let end = text.len();
                    ed.update(cx, |e, cx| e.load(text.to_string(), end..end, window, cx));
                }
            }
        };
        reload(&s.description, &mut s.shown_desc, &d.description, window, cx);
        let keys = row_keys(&d.subtasks);
        let mut old = std::mem::take(&mut s.rows);
        let mut rows = Vec::new();
        for (k, sub) in keys.iter().zip(&d.subtasks) {
            let row = match old.iter().position(|r| r.key == *k) {
                Some(p) => old.swap_remove(p),
                None => {
                    let editor = self.quiet_editor(&sub.title, window, cx);
                    let key = k.clone();
                    let _sub = cx.subscribe_in(&editor, window, move |this, ed, ev: &EditorEvent, window, cx| match ev {
                        EditorEvent::Enter => {
                            this.commit_sub_title(&key, cx);
                            window.focus(&this.focus, cx);
                        }
                        EditorEvent::Blurred => this.commit_sub_title(&key, cx),
                        EditorEvent::Moved => this.take_focus(ed, window, cx),
                        EditorEvent::Escape => {
                            // Back to the stored title.
                            let stored = this.sub_index(&key).and_then(|ix| this.sheet.as_ref().and_then(|s| this.card(&s.key)).map(|c| c.data.subtasks[ix].title.clone()));
                            if let Some(text) = stored {
                                let end = text.len();
                                ed.update(cx, |e, cx| e.load(text, end..end, window, cx));
                            }
                            window.focus(&this.focus, cx);
                        }
                        _ => {}
                    });
                    SubRow { key: k.clone(), editor, shown: sub.title.clone(), _sub }
                }
            };
            let mut row = row;
            reload(&row.editor, &mut row.shown, &sub.title, window, cx);
            if s.synced && !s.seen.contains(k) {
                s.fresh.insert(k.clone());
            }
            s.seen.insert(k.clone());
            rows.push(row);
        }
        s.synced = true;
        s.rows = rows;
        match s.detail.as_ref().map(|det| keys.iter().position(|k| *k == det.key)) {
            Some(None) => s.detail = None,
            Some(Some(ix)) => {
                let (sub, det) = (&d.subtasks[ix], s.detail.as_mut().expect("checked"));
                for slot in &mut det.fields {
                    let stored = field_text(slot.kind, &d, Some(sub));
                    if slot.shown != stored {
                        slot.shown = stored.clone();
                        slot.entity.update(cx, |f, cx| f.set_value(&stored, cx));
                    }
                }
                reload(&det.desc, &mut det.shown_desc, &sub.description, window, cx);
            }
            None => {}
        }
        self.sheet = Some(s);
    }

    /// "+": a new column at the end (the old app's ids and its colour palette).
    pub(crate) fn add_column(&mut self, cx: &mut Context<Self>) {
        let n = self.data.config.columns.len();
        let t = folio_ui::tokens(cx);
        let palette = [t.info, t.success, t.warning, t.violet, t.danger, t.text_faint];
        let color = to_argb(palette[n % palette.len()]);
        let micros = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
        self.config_edit(ConfigEdit::AddColumn { id: kanban::new_column_id(micros), title: "Nueva columna".into(), color }, cx);
    }

    // ------------------------------------------------------------------ the sheet

    pub(crate) fn render_sheet(&self, t: &Tokens, theme: &Theme, narrow: bool, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref()?;
        let card = self.card(&sheet.key)?;
        let _ = theme;
        let d = &card.data;
        let clock = self.data.clock;
        let today = clock.today();
        let today_iso = clock.today_iso();
        let key = card.key.clone();
        let weak = cx.entity().downgrade();

        let close = {
            let w = weak.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                w.update(cx, |b, cx| b.close_sheet(cx)).ok();
            }
        };
        let icon_btn = |id: &'static str, icon: IconName| {
            div()
                .id(id)
                .size(t.control_md)
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_raised_hover))
                .child(Icon::new(icon).size(t.icon_md).color(t.text_secondary))
        };
        let maximized = sheet.maximized;
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .h(px(48.))
            .pl(t.space_4 + t.space_0_5)
            .pr(t.space_2_5)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().flex_1().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child("Detalle de la tarea"))
            .when(!narrow, |d| {
                d.child(icon_btn("kb-sheet-max", IconName::Maximize2).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = this.sheet.as_mut() {
                        s.maximized = !maximized;
                        cx.notify();
                    }
                })))
            })
            .child(icon_btn("kb-sheet-close", IconName::X).on_click(close));

        // The small builders of this sheet.
        let qd = |id: SharedString, text: &str, on: bool| chip(t, id, text, on);
        let edit = |key: &str, edits: Vec<Edit>| {
            let k = key.to_string();
            cx.listener(move |this, _: &gpui::ClickEvent, _, cx| this.edit_card(&k, edits.clone(), cx))
        };
        let field = |kind: FieldKind| -> AnyElement {
            let e = sheet.fields.iter().find(|f| f.kind == kind).map(|f| f.entity.clone());
            div().w_full().children(e).into_any_element()
        };
        let caption = |text: &'static str| div().text_size(t.text_xs).text_color(t.text_faint).child(text);

        // Estado: the column.
        let col_ix = kanban::column_of(card, &self.data.config.columns);
        let col = self.data.config.columns.get(col_ix);
        let status_ctl = {
            let tint = col.map_or(t.text_faint, |c| c.color.map_or(t.text_faint, |a| tint_color(t, kanban::Tint::Argb(a))));
            div()
                .id("kb-sheet-status")
                .h(px(30.))
                .px(t.space_2_5)
                .flex()
                .items_center()
                .gap(t.space_2)
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_raised_hover))
                .child(div().size(px(8.)).rounded_full().bg(tint))
                .child(SharedString::from(col.map_or("—".to_string(), |c| c.label())))
                .child(Icon::new(IconName::ChevronDown).size(t.icon_sm).color(t.text_faint))
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    this.menu = Some((MenuState::SheetStatus, ev.position()));
                    cx.notify();
                }))
        };
        // Prioridad.
        let mut prio = div().flex().flex_wrap().gap(t.space_1);
        let cur = d.priority.map(kanban::priority_key);
        let level = |p: Option<TaskPriority>| p.map(|p| match p {
            TaskPriority::Highest | TaskPriority::High => "high",
            TaskPriority::Medium => "medium",
            TaskPriority::Low | TaskPriority::Lowest => "low",
        });
        for (i, (stored, text)) in [("", "Ninguna"), ("low", "Baja"), ("medium", "Media"), ("high", "Alta")].into_iter().enumerate() {
            let on = if stored.is_empty() { cur.is_none() } else { level(d.priority) == Some(stored) };
            let p = if stored.is_empty() { None } else { Some(stored) };
            prio = prio.child(qd(format!("kb-sp-{i}").into(), text, on).on_click(edit(&key, vec![Edit::Priority(p)])));
        }
        // Fecha límite (and its time).
        let due = d.due_date();
        let mut dates = div().flex().flex_wrap().gap(t.space_1);
        let quick: [(&str, Option<String>); 4] = [
            ("Hoy", Some(task_block::iso_in(today, 0))),
            ("Mañana", Some(task_block::iso_in(today, 1))),
            ("Lunes", Some(task_block::next_week(today))),
            ("Sin fecha", None),
        ];
        for (i, (text, date)) in quick.into_iter().enumerate() {
            let on = if date.is_none() { due.is_none() } else { date == due };
            dates = dates.child(qd(format!("kb-sd-{i}").into(), text, on).on_click(edit(&key, vec![Edit::Due(date)])));
        }
        let overdue = !d.done() && due.as_deref().is_some_and(|x| x < today_iso.as_str());
        let due_line = due.as_deref().and_then(crate::clock::parse_iso).map(|day| {
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .text_color(t.text)
                .flex_wrap()
                .child(SharedString::from(short_date(day, 0)))
                .children(d.due_time().map(|tm| SharedString::from(format!("a las {tm}"))))
                .when(overdue, |d| {
                    d.child(
                        div()
                            .px(t.space_1_5)
                            .py(px(1.))
                            .rounded(t.radius_xs)
                            .border_1()
                            .border_color(t.danger_border)
                            .bg(t.danger_soft)
                            .text_size(t.text_xs)
                            .text_color(t.danger_text)
                            .child("Vencida"),
                    )
                })
                .into_any_element()
        });
        let _ = long_date;
        let date_block = div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(dates)
            .children(due_line)
            .child(div().w_full().child(sheet.date.clone()))
            .when(due.is_some(), |c| c.child(field(FieldKind::DueTime)));
        // Asignado.
        let assignee = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .children(d.assignee.clone().map(|a| Avatar::new(a).size(ControlSize::Sm).diameter(px(22.))))
            .child(div().flex_1().child(sheet.assignee.clone()));
        // Etiquetas.
        let mut tags = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        for (i, tag) in d.tags.iter().enumerate() {
            let k = key.clone();
            let tg = tag.clone();
            tags = tags.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(24.))
                    .pl(t.space_2)
                    .pr(px(4.))
                    .rounded(t.radius_xs + px(1.))
                    .bg(t.chip)
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .child(SharedString::from(format!("#{tag}")))
                    .child(
                        div()
                            .id(("kb-tag-x", i))
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_raised_hover))
                            .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_faint))
                            .on_click(cx.listener(move |this, _, _, cx| this.edit_card(&k, vec![Edit::TagRemove(tg.clone())], cx))),
                    ),
            );
        }
        tags = tags.child(div().w(px(110.)).child(sheet.tag.clone()));
        // Repetición: the four presets and the custom rule.
        let mut rep = div().flex().flex_wrap().gap(t.space_1);
        let cur_rep = d.recurrence.as_deref();
        for (i, (stored, text)) in [("", "Sin repetición"), ("daily", "Diaria"), ("weekly", "Semanal"), ("monthly", "Mensual"), ("yearly", "Anual")].into_iter().enumerate() {
            let on = if stored.is_empty() { cur_rep.is_none() } else { cur_rep == Some(stored) };
            let v: Option<&'static str> = match stored {
                "daily" => Some("daily"),
                "weekly" => Some("weekly"),
                "monthly" => Some("monthly"),
                "yearly" => Some("yearly"),
                _ => None,
            };
            rep = rep.child(qd(format!("kb-sr-{i}").into(), text, on).on_click(edit(&key, vec![Edit::Recurrence(v)])));
        }
        let rep = div().flex().flex_col().gap(t.space_1_5).child(rep).child(caption("Regla personalizada (RRULE)")).child(field(FieldKind::Rule));
        let toggle = |id: &'static str, on: bool, text: &'static str, mk: fn(bool) -> Edit| {
            let (w, k) = (weak.clone(), key.clone());
            Switch::new(id, on).label(text).on_change(move |v, _, cx| {
                w.update(cx, |b, cx| b.edit_card(&k, vec![mk(v)], cx)).ok();
            })
        };
        // Bloqueada: the switch, and the reason when it is on.
        let blocked = div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(toggle("kb-sheet-blk", d.blocked, "No se puede avanzar", Edit::Blocked))
            .when(d.blocked, |c| {
                c.child(slide_in(div().w_full().child(field(FieldKind::Reason)), "kb-sheet-reason-in", t, Edge::Top, px(6.), t.motion_base))
            });
        // Descripción.
        let desc_empty = sheet.description.read(cx).text().is_empty();
        let desc = div()
            .relative()
            .w_full()
            .min_h(px(76.))
            .px(t.space_2_5)
            .py(t.space_2)
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .text_size(t.text_md)
            .on_mouse_down(MouseButton::Left, focus_on_press(sheet.description.clone(), cx))
            .child(sheet.description.clone())
            .when(desc_empty, |c| c.child(div().absolute().top(t.space_2).left(t.space_2_5).text_color(t.text_faint).child("Añade una descripción…")));
        let crumb = card.page.as_ref().map(|p| p.1.clone()).or_else(|| self.data.subtitle.clone());
        let body = div()
            .id("kb-sheet-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&sheet.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_3_5)
                    .px(t.space_4 + t.space_0_5)
                    .pt(t.space_4)
                    .pb(t.space_4 + t.space_0_5)
                    .children(crumb.map(|c| {
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_meta)
                            .text_color(t.text_faint)
                            .child(Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint))
                            .child(SharedString::from(c))
                            .child("/")
                            .child("Tarea")
                    }))
                    .child(div().min_h(px(34.)).font_family(t.serif.clone()).text_size(t.text_h2).child(sheet.title.clone()))
                    .child(desc)
                    .child(row(t, label(t, IconName::CircleCheck, "Estado"), status_ctl.into_any_element()))
                    .child(row(t, label(t, IconName::Target, "Prioridad"), prio.into_any_element()))
                    .child(row(t, label(t, IconName::Calendar, "Fecha límite"), date_block.into_any_element()))
                    .child(row(t, label(t, IconName::Calendar, "Inicio"), field(FieldKind::Start)))
                    .child(row(t, label(t, IconName::User, "Asignado"), assignee.into_any_element()))
                    .child(row(t, label(t, IconName::Tag, "Etiquetas"), tags.into_any_element()))
                    .child(row(t, label(t, IconName::RefreshCw, "Repetición"), rep.into_any_element()))
                    .child(row(t, label(t, IconName::Bell, "Recordatorio"), toggle("kb-sheet-rem", d.reminder, "Recordarme en la fecha límite", Edit::Reminder).into_any_element()))
                    .child(row(t, label(t, IconName::Lock, "Bloqueada"), blocked.into_any_element()))
                    .child(row(t, label(t, IconName::Clock, "Estimación"), field(FieldKind::Estimate)))
                    .child(row(t, label(t, IconName::Clock, "Dedicado"), field(FieldKind::Spent)))
                    .child(row(t, label(t, IconName::Layers, "Puntos"), field(FieldKind::Points)))
                    .child(self.render_subtasks(t, sheet, d, &key, cx)),
            );
        let foot = {
            let (w1, w2, k1, k2) = (weak.clone(), weak.clone(), key.clone(), key.clone());
            let btn = |id: &'static str, icon: IconName, text: &'static str, danger: bool| {
                let (fg, bd) = if danger { (t.danger_text, t.danger_border) } else { (t.text, t.border) };
                div()
                    .id(id)
                    .h(px(30.))
                    .px(t.space_3)
                    .flex()
                    .items_center()
                    .gap(t.space_1_5 + px(1.))
                    .rounded(t.radius_sm)
                    .border_1()
                    .border_color(bd)
                    .text_size(t.text_sm)
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(|s| s.bg(if danger { t.danger_soft } else { t.surface_raised_hover }))
                    .child(Icon::new(icon).size(t.icon_sm).color(if danger { t.danger } else { t.text_secondary }))
                    .child(text)
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .px(t.space_3_5)
                .py(t.space_2_5)
                .border_t_1()
                .border_color(t.border_subtle)
                // On a page with a board its tasks are hidden from the page: there is nothing to open.
                .when(self.host != Host::Page, |d| {
                    d.child(btn("kb-sheet-open", IconName::ArrowUpRight, "Abrir en la página", false).on_click(move |_, _, cx| {
                        w1.update(cx, |_, cx| cx.emit(BoardEvent::OpenPage { key: k1.clone() })).ok();
                    }))
                })
                .child(div().flex_1())
                .when(self.host == Host::Page, |d| {
                    d.child(btn("kb-sheet-del", IconName::Trash2, "Borrar tarea", true).on_click(move |_, _, cx| {
                        w2.update(cx, |_, cx| cx.emit(BoardEvent::Delete { key: k2.clone() })).ok();
                    }))
                })
        };
        let vp = window.viewport_size();
        let width = if maximized { px(SHEET_MAX_W) } else { px(SHEET_W) }.min(vp.width);
        let panel = div()
            .id("kb-sheet")
            .size_full()
            .bg(t.surface_raised)
            .border_color(t.border_strong)
            .shadow(t.shadow_raised())
            .flex()
            .flex_col()
            .overflow_hidden()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            // The wheel scrolls the sheet, not the page or the lanes behind it.
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            // A press inside the sheet takes what was typed in a field (they have no blur).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.flush_fields(cx);
                }),
            )
            .when(!narrow, |d| d.border_l_1())
            .when(narrow, |d| d.border_t_1().rounded_t(t.radius_lg))
            .child(head)
            .child(body)
            .child(foot);
        let (edge, dist) = if narrow { (Edge::Bottom, px(28.)) } else { (Edge::Right, px(24.)) };
        let panel = present(&self.sheet_presence, panel, "kb-sheet-pres", t, edge, dist, cx)?;
        // Over the whole window, at its right edge (a bottom sheet when narrow).
        let (at, anchor, w, h) = if narrow {
            (gpui::point(px(0.), vp.height), gpui::Anchor::BottomLeft, vp.width, vp.height * 0.84)
        } else {
            (gpui::point(vp.width, px(0.)), gpui::Anchor::TopRight, width, vp.height)
        };
        Some(
            gpui::deferred(gpui::anchored().position(at).anchor(anchor).child(div().w(w).h(h).child(panel)))
                .with_priority(4)
                .into_any_element(),
        )
    }

    /// The subtasks: progress, one row each (check, title in place, move, details, delete) and
    /// the field that adds the next one.
    fn render_subtasks(&self, t: &Tokens, sheet: &Sheet, d: &TaskData, key: &str, cx: &Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let still = t.reduce_motion;
        let total = d.subtasks.len();
        let n = d.subtasks.iter().filter(|s| s.done).count();
        let mut col = div().flex().flex_col().gap(px(2.)).child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .pb(t.space_1)
                .text_size(t.text_meta)
                .text_color(t.text_faint)
                .child(Icon::new(IconName::ListChecks).size(t.icon_sm).color(t.text_faint))
                .child(SharedString::from(if total == 0 { "Subtareas".to_string() } else { format!("Subtareas {n}/{total}") }))
                .when(total > 0, |c| {
                    c.child(
                        div()
                            .w(px(120.))
                            .h(px(4.))
                            .rounded_full()
                            .bg(t.chip)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(n as f32 / total.max(1) as f32)).bg(t.accent)),
                    )
                }),
        );
        let mini = |id: SharedString, icon: IconName, enabled: bool| {
            div()
                .id(id)
                .size(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_raised_hover)))
                .child(Icon::new(icon).size(t.icon_sm).color(if enabled { t.text_secondary } else { t.border_strong }))
        };
        for (i, (r, s)) in sheet.rows.iter().zip(&d.subtasks).enumerate() {
            let k = r.key.clone();
            let leaving = sheet.leaving.as_deref() == Some(k.as_str());
            let open = sheet.detail.as_ref().is_some_and(|x| x.key == k);
            let (w, kk) = (weak.clone(), key.to_string());
            let cb = Checkbox::new(("kb-sub", i), s.done).on_change(move |_, _, cx| {
                w.update(cx, |b, cx| b.edit_card(&kk, vec![Edit::Subtask(i)], cx)).ok();
            });
            let (up_ok, down_ok) = (i > 0, i + 1 < total);
            let kk = key.to_string();
            let up = mini(format!("kb-sub-up-{k}").into(), IconName::ArrowUp, up_ok)
                .when(up_ok, |c| c.on_click(cx.listener(move |this, _, _, cx| this.edit_card(&kk, vec![Edit::SubMove { from: i, to: i.saturating_sub(1) }], cx))));
            let kk = key.to_string();
            let down = mini(format!("kb-sub-down-{k}").into(), IconName::ArrowDown, down_ok)
                .when(down_ok, |c| c.on_click(cx.listener(move |this, _, _, cx| this.edit_card(&kk, vec![Edit::SubMove { from: i, to: i + 1 }], cx))));
            let kd = k.clone();
            let more = mini(format!("kb-sub-more-{k}").into(), if open { IconName::ChevronUp } else { IconName::ChevronDown }, true)
                .on_click(cx.listener(move |this, _, window, cx| this.toggle_detail(&kd, window, cx)));
            let kx = k.clone();
            let del = mini(format!("kb-sub-del-{k}").into(), IconName::Trash2, true).on_click(cx.listener(move |this, _, _, cx| this.delete_subtask(&kx, cx)));
            let line = div()
                .h(px(ROW_H))
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_1)
                .rounded(t.radius_sm)
                .text_size(t.text_md)
                .when(s.done, |d| d.opacity(0.6))
                .child(cb)
                .child(div().flex_1().min_w_0().on_mouse_down(MouseButton::Left, focus_on_press(r.editor.clone(), cx)).child(r.editor.clone()))
                .child(up)
                .child(down)
                .child(more)
                .child(del);
            let wrap = div().overflow_hidden().child(line);
            let wrap = if leaving {
                wrap.with_animation(replay_id(format!("kb-sub-out-{k}"), 0), anim(t, t.motion_base, t.ease_in), move |e, v| {
                    if still { e.opacity(1. - v) } else { e.h(px(ROW_H * (1. - v))).opacity(1. - v) }
                })
                .into_any_element()
            } else if sheet.fresh.contains(&k) {
                wrap.with_animation(replay_id(format!("kb-sub-in-{k}"), 0), anim(t, t.motion_base, t.ease_out), move |e, v| {
                    if still { e.opacity(v) } else { e.h(px(ROW_H * v)).opacity(v) }
                })
                .into_any_element()
            } else {
                wrap.into_any_element()
            };
            let mut item = div().flex().flex_col().child(wrap);
            if let Some(det) = sheet.detail.as_ref().filter(|x| x.key == k && !leaving) {
                item = item.child(self.render_sub_detail(t, det, s, i, cx));
            }
            col = col.child(item);
        }
        let add = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_1)
            .min_h(px(ROW_H))
            .child(div().size(px(20.)).flex().items_center().justify_center().child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.text_faint)))
            .child(div().flex_1().child(sheet.sub_new.clone()));
        col.child(add).into_any_element()
    }

    /// The details of one subtask: priority, dates, time spent and description.
    fn render_sub_detail(&self, t: &Tokens, det: &SubDetail, s: &Subtask, i: usize, cx: &Context<Self>) -> AnyElement {
        let kv = |text: &'static str, c: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .min_h(px(30.))
                .child(div().w(px(76.)).flex_none().text_size(t.text_meta).text_color(t.text_faint).child(text))
                .child(div().flex_1().min_w_0().child(c))
                .into_any_element()
        };
        let field = |kind: FieldKind| -> AnyElement {
            let e = det.fields.iter().find(|f| f.kind == kind).map(|f| f.entity.clone());
            div().w_full().children(e).into_any_element()
        };
        let key = self.sheet.as_ref().map(|x| x.key.clone()).unwrap_or_default();
        let level = s.priority.map(|p| match p {
            TaskPriority::Highest | TaskPriority::High => "high",
            TaskPriority::Medium => "medium",
            TaskPriority::Low | TaskPriority::Lowest => "low",
        });
        let mut prio = div().flex().flex_wrap().gap(t.space_1);
        for (j, (stored, text)) in [("", "Ninguna"), ("low", "Baja"), ("medium", "Media"), ("high", "Alta")].into_iter().enumerate() {
            let on = if stored.is_empty() { s.priority.is_none() } else { level == Some(stored) };
            let p = if stored.is_empty() { None } else { Some(stored) };
            let k = key.clone();
            prio = prio.child(chip(t, format!("kb-ssp-{j}").into(), text, on).on_click(cx.listener(move |this, _, _, cx| this.edit_card(&k, vec![Edit::SubPriority(i, p)], cx))));
        }
        let empty = det.desc.read(cx).text().is_empty();
        let desc = div()
            .relative()
            .w_full()
            .min_h(px(56.))
            .px(t.space_2_5)
            .py(t.space_1_5)
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .text_size(t.text_sm)
            .on_mouse_down(MouseButton::Left, focus_on_press(det.desc.clone(), cx))
            .child(det.desc.clone())
            .when(empty, |c| c.child(div().absolute().top(t.space_1_5).left(t.space_2_5).text_color(t.text_faint).child("Descripción de la subtarea…")));
        let panel = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .ml(t.space_6)
            .my(t.space_1)
            .pl(t.space_3)
            .border_l_2()
            .border_color(t.border_subtle)
            .child(kv("Prioridad", prio.into_any_element()))
            .child(kv("Inicio", field(FieldKind::SubStart)))
            .child(kv("Vence", field(FieldKind::SubDue)))
            .child(kv("Dedicado", field(FieldKind::SubTime)))
            .child(desc);
        slide_in(panel, replay_id(format!("kb-sub-det-{}", det.key), 0), t, Edge::Top, px(6.), t.motion_base).into_any_element()
    }

    // ------------------------------------------------------------------ menus

    pub(crate) fn render_menu(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let (state, at) = self.menu.clone()?;
        let weak = cx.entity().downgrade();
        let close = {
            let w = weak.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                w.update(cx, |b, cx| {
                    if b.menu.take().is_some() {
                        cx.notify();
                    }
                })
                .ok();
            }
        };
        let item = |id: SharedString, icon: Option<IconName>, text: String, checked: bool, danger: bool, act: Box<dyn Fn(&mut BoardView, &mut Window, &mut Context<BoardView>)>| {
            let w = weak.clone();
            let (fg, ic) = if danger { (t.danger_text, t.danger) } else { (t.text, t.text_secondary) };
            let hover = if danger { t.danger_soft } else { t.surface_raised_hover };
            div()
                .id(id)
                .h(t.tree_row)
                .px(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .children(icon.map(|i| Icon::new(i).size(t.icon_md).color(ic)))
                .child(div().flex_1().truncate().child(SharedString::from(text)))
                .children(checked.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                .on_click(move |_, window, cx| {
                    w.update(cx, |b, cx| {
                        b.menu = None;
                        act(b, window, cx);
                        cx.notify();
                    })
                    .ok();
                })
                .into_any_element()
        };
        let label = |text: &str| {
            div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).text_size(t.text_xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).child(SharedString::from(text.to_string())).into_any_element()
        };
        let sep = || div().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle).into_any_element();
        let mut rows: Vec<AnyElement> = Vec::new();
        let cfg = &self.data.config;
        match state {
            MenuState::Group => {
                let choices: &[Group] = if self.host == Host::Hub { &Group::HUB } else { &Group::BLOCK };
                rows.push(label("Agrupar por"));
                for g in choices {
                    let g = *g;
                    rows.push(item(format!("kb-mg-{}", g.stored()).into(), None, g.label().into(), cfg.group == g, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Group(g), cx))));
                }
            }
            MenuState::Sort => {
                rows.push(label("Ordenar por"));
                for s in Sort::ALL {
                    rows.push(item(format!("kb-ms-{}", s.stored()).into(), None, s.label().into(), cfg.sort == s, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Sort(s), cx))));
                }
            }
            MenuState::Filter => {
                rows.push(label("Mostrar"));
                for p in Preset::ALL {
                    rows.push(item(format!("kb-mf-{}", p as usize).into(), None, p.label().into(), self.preset == p, false, Box::new(move |b, _, cx| b.set_preset(p, cx))));
                }
            }
            MenuState::Options | MenuState::Hidden => {
                let on = cfg.show_done;
                rows.push(item("kb-mo-done".into(), Some(IconName::Eye), "Mostrar tareas hechas".into(), on, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::ShowDone(!on), cx))));
                rows.push(item("kb-mo-col".into(), Some(IconName::Plus), "Añadir columna".into(), false, false, Box::new(|b, _, cx| b.add_column(cx))));
                let hidden: Vec<_> = cfg.columns.iter().filter(|c| c.hidden).collect();
                if !hidden.is_empty() {
                    rows.push(sep());
                    rows.push(label("Columnas ocultas"));
                    for c in hidden {
                        let id = c.id.clone();
                        rows.push(item(format!("kb-mh-{id}").into(), Some(IconName::Eye), format!("Mostrar «{}»", c.label()), false, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Hide(id.clone(), false), cx))));
                    }
                }
            }
            MenuState::SheetStatus => {
                let key = self.sheet.as_ref().map(|s| s.key.clone()).unwrap_or_default();
                let cur = self.card(&key).map(|c| kanban::column_of(c, &cfg.columns));
                rows.push(label("Estado"));
                for (i, c) in cfg.columns.iter().enumerate() {
                    let (id, k) = (c.id.clone(), key.clone());
                    rows.push(item(format!("kb-mst-{i}").into(), None, c.label(), cur == Some(i), false, Box::new(move |b, _, cx| {
                        b.edit_card(&k, vec![Edit::Column { id: id.clone(), status: task_block::column_status(&id) }], cx)
                    })));
                }
            }
            MenuState::Lane(lane) => {
                let Some((i, col)) = cfg.columns.iter().enumerate().find(|(_, c)| c.id == lane) else { return None };
                let n = cfg.columns.len();
                let id = lane.clone();
                rows.push(item("kb-ml-rename".into(), Some(IconName::Pencil), "Renombrar".into(), false, false, {
                    let id = id.clone();
                    Box::new(move |b, window, cx| b.begin_rename(&id, window, cx))
                }));
                // Colour swatches.
                let palette = [t.text_faint, t.info, t.success, t.warning, t.danger, t.violet, t.accent];
                let mut sw = div().flex().gap(t.space_1_5 + px(1.)).px(t.space_2).py(t.space_1_5);
                for (j, c) in palette.into_iter().enumerate() {
                    let on = col.color == Some(to_argb(c));
                    let (w, id) = (weak.clone(), id.clone());
                    sw = sw.child(
                        div()
                            .id(("kb-sw", j))
                            .size(px(20.))
                            .rounded_full()
                            .bg(c)
                            .cursor_pointer()
                            .when(on, |d| {
                                d.shadow(vec![
                                    gpui::BoxShadow { color: t.surface_raised.into(), offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false },
                                    gpui::BoxShadow { color: c.into(), offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.5), inset: false },
                                ])
                            })
                            .on_click(move |_, _, cx| {
                                w.update(cx, |b, cx| {
                                    b.menu = None;
                                    b.config_edit(ConfigEdit::Recolor(id.clone(), to_argb(c)), cx);
                                    cx.notify();
                                })
                                .ok();
                            }),
                    );
                }
                rows.push(label("Color"));
                rows.push(sw.into_any_element());
                // Work-in-progress limit stepper.
                let limit = col.limit;
                let step = |id: &'static str, icon: IconName, to: Option<u32>, col: String| {
                    let w = weak.clone();
                    div()
                        .id(id)
                        .size(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_raised_hover))
                        .child(Icon::new(icon).size(t.icon_sm).color(t.text_secondary))
                        .on_click(move |_, _, cx| {
                            w.update(cx, |b, cx| b.config_edit(ConfigEdit::Limit(col.clone(), to), cx)).ok();
                        })
                };
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_2)
                        .h(t.tree_row)
                        .text_size(t.text_sm)
                        .child(Icon::new(IconName::Layers).size(t.icon_md).color(t.text_secondary))
                        .child(div().flex_1().child("Límite de tareas"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .rounded(t.radius_sm)
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface_sunken)
                                .child(step("kb-lim-dec", IconName::Minus, limit.and_then(|n| n.checked_sub(1)).filter(|n| *n > 0), id.clone()))
                                .child(div().min_w(px(26.)).text_center().text_color(t.text_strong).child(SharedString::from(limit.map_or("—".to_string(), |n| n.to_string()))))
                                .child(step("kb-lim-inc", IconName::Plus, Some(limit.map_or(1, |n| n + 1)), id.clone())),
                        )
                        .into_any_element(),
                );
                rows.push(sep());
                let collapsed = col.collapsed;
                rows.push(item("kb-ml-collapse".into(), Some(IconName::PanelLeftClose), if collapsed { "Expandir".into() } else { "Contraer".into() }, false, false, {
                    let id = id.clone();
                    Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Collapse(id.clone(), !collapsed), cx))
                }));
                rows.push(item("kb-ml-hide".into(), Some(IconName::Eye), "Ocultar".into(), false, false, {
                    let id = id.clone();
                    Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Hide(id.clone(), true), cx))
                }));
                if i > 0 {
                    let id = id.clone();
                    rows.push(item("kb-ml-left".into(), Some(IconName::ArrowLeft), "Mover a la izquierda".into(), false, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Shift(id.clone(), -1), cx))));
                }
                if i + 1 < n {
                    let id = id.clone();
                    rows.push(item("kb-ml-right".into(), Some(IconName::ArrowRight), "Mover a la derecha".into(), false, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Shift(id.clone(), 1), cx))));
                }
                if n > 1 {
                    rows.push(sep());
                    let id = id.clone();
                    rows.push(item("kb-ml-del".into(), Some(IconName::Trash2), "Eliminar columna".into(), false, true, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::RemoveColumn(id.clone()), cx))));
                }
            }
        }
        let menu = div()
            .w(t.menu_width)
            .p(t.space_1)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .flex()
            .flex_col()
            .children(rows);
        // Without this a real mouse press moves the focus away from the page and closes the menu
        // before the button is released.
        let menu = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(menu);
        let _ = (mix, Status::Todo);
        Some(floating(at, menu, close, cx))
    }
}

#[allow(dead_code)]
fn unused(_: Pixels, _: Point<Pixels>, _: &Card) {}
