//! Quick task capture: one text field (used by the Tasks screen and by Home) that reads
//! dates, times, priority, status and `#tags` out of what is typed (`dateparse.rs`) and shows
//! them as removable chips under the field. Enter makes the task; nothing is parsed on the
//! typing path except a pass over a few words after each edit.
//!
//! Plain lines become a to-do block as before; a line with something recognised becomes a
//! `task` block holding the JSON the old app stores (`Parsed::task_json`).

use folio_i18n::tr;
use folio_ui::motion::{Edge, slide_in};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, IntoElement, KeyBinding, ParentElement, Render, SharedString, Styled, Subscription,
    Window, actions, div, prelude::*, Focusable,
};
use folio_store::TaskPriority;

use crate::app::{FolioApp, ROOT_CONTEXT};
use crate::clock::{Clock, due_label};
use crate::dateparse::{Parsed, Part, PartKind, parse};
use crate::editor::{EditorEvent, TextEditor};
use crate::screens::MainView;

actions!(folio_capture, [QuickTask]);

/// Ctrl+Shift+T, as in the old app: focus the quick-capture field of the Tasks screen.
pub fn quick_task_key() -> &'static str {
    crate::keys::cmd!("shift-t")
}

pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([KeyBinding::new(quick_task_key(), QuickTask, Some(ROOT_CONTEXT))]);
}

/// A block to append to the Inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTask {
    /// Block kind: always `task` (a plain checklist item is not a task and would not show in Tasks).
    pub kind: &'static str,
    /// Block text: the title, or the task JSON.
    pub text: String,
    /// The page it goes to. `None`: the inbox.
    pub page: Option<String>,
}

impl NewTask {
    /// The block for a typed line (`skip`: keys of the chips the user removed). `None` for a blank line.
    pub fn from_line(line: &str, today: i64, skip: &[String]) -> Option<NewTask> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let parsed = parse(line, today, skip);
        // Only a date, a time, or the like and no words: keep the line as the title.
        if parsed.is_plain() || parsed.title.is_empty() {
            return Some(NewTask { kind: "task", text: parse("", today, &[]).task_json(line), page: None });
        }
        Some(NewTask { kind: "task", text: parsed.task_json(&parsed.title), page: None })
    }
}

pub enum CaptureEvent {
    Submit(NewTask),
    /// A line typed in a field made for events (`CaptureField::for_events`): the event it makes (the
    /// app puts it on a calendar, the draft's `calendar_id` is empty).
    Event(crate::cal_composer::EventDraft),
    Escape,
}

/// The event a quick line makes: its date and time from the words typed, today when it has none;
/// an all-day event when there is no time. `None` for a blank line.
pub fn event_from_line(line: &str, today: i64, skip: &[String]) -> Option<crate::cal_composer::EventDraft> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    crate::cal_composer::make_draft(line, &parse(line, today, skip), today, None, 60, String::new())
}

/// The field with its chips.
pub struct CaptureField {
    pub(crate) id: SharedString,
    editor: Entity<TextEditor>,
    /// What was parsed from the current text.
    parsed: Parsed,
    /// Chips the user removed (their words stay in the title).
    skip: Vec<String>,
    clock: Clock,
    placeholder: SharedString,
    /// The line makes a calendar event, not a task.
    events: bool,
    /// The page of its tasks is being chosen (`capture_into.rs`).
    pub(crate) choosing: Option<crate::capture_into::Choosing>,
    pub(crate) into_was_open: bool,
    _sub: Subscription,
}

impl EventEmitter<CaptureEvent> for CaptureField {}

impl CaptureField {
    pub fn new(id: impl Into<SharedString>, placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder: SharedString = placeholder.into();
        let editor = cx.new(|cx| {
            let mut e = TextEditor::new(window, cx);
            // The shell does not draw a placeholder over custom content: the editor does.
            e.set_placeholder(placeholder.clone());
            e
        });
        editor.update(cx, |e, cx| e.load(String::new(), 0..0, window, cx));
        let sub = cx.subscribe_in(&editor, window, |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Edited { .. } => {
                this.reparse(cx);
            }
            EditorEvent::Enter => {
                let text = ed.read(cx).text().to_string();
                if this.events {
                    if let Some(draft) = event_from_line(&text, this.clock.today(), &this.skip) {
                        cx.emit(CaptureEvent::Event(draft));
                        this.clear(window, cx);
                    }
                } else if let Some(task) = NewTask::from_line(&text, this.clock.today(), &this.skip) {
                    let page = crate::capture_into::chosen(cx).map(|(id, _)| id);
                    cx.emit(CaptureEvent::Submit(NewTask { page, ..task }));
                    this.clear(window, cx);
                }
            }
            EditorEvent::Escape => cx.emit(CaptureEvent::Escape),
            _ => {}
        });
        Self {
            id: id.into(),
            editor,
            parsed: parse("", 0, &[]),
            skip: Vec::new(),
            clock: Clock::now(),
            placeholder,
            events: false,
            choosing: None,
            into_was_open: false,
            _sub: sub,
        }
    }

    /// A field whose lines make calendar events (Enter emits `CaptureEvent::Event`).
    pub fn for_events(id: impl Into<SharedString>, placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut f = Self::new(id, placeholder, window, cx);
        f.events = true;
        f
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.focus(window, cx));
    }

    /// Empty the field and forget the removed chips.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skip.clear();
        self.editor.update(cx, |e, cx| e.load(String::new(), 0..0, window, cx));
        self.reparse(cx);
    }

    fn reparse(&mut self, cx: &mut Context<Self>) {
        // Today may change while the app stays open.
        self.clock = Clock::now();
        let text = self.editor.read(cx).text().to_string();
        if text.trim().is_empty() {
            self.skip.clear();
        }
        self.parsed = parse(&text, self.clock.today(), &self.skip);
        cx.notify();
    }

    fn dismiss(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.skip.contains(&key) {
            self.skip.push(key);
        }
        self.reparse(cx);
    }

    /// Chip text and icon of a part.
    fn describe(&self, part: &Part) -> (IconName, String) {
        let today = self.clock.today();
        match &part.kind {
            PartKind::Date(d) => (IconName::Calendar, due_label(&folio_store::queries::iso_date(*d), today)),
            PartKind::Time(h, m) => {
                let hm = format!("{h:02}:{m:02}");
                // A time with no date means today: say so.
                let dated = self.parsed.parts.iter().any(|p| matches!(p.kind, PartKind::Date(_)));
                (IconName::Clock, if dated { hm } else { tr!("cal-capture-today-at", time = hm.as_str()) })
            }
            PartKind::Priority(p) => (
                IconName::Zap,
                match p {
                    TaskPriority::Highest => tr!("cal-capture-prio-highest"),
                    TaskPriority::High => tr!("cal-capture-prio-high"),
                    TaskPriority::Medium => tr!("cal-capture-prio-medium"),
                    TaskPriority::Low | TaskPriority::Lowest => tr!("cal-capture-prio-low"),
                },
            ),
            PartKind::InProgress => (IconName::Play, tr!("cal-capture-in-progress")),
            PartKind::Tag(t) => (IconName::Hash, t.clone()),
        }
    }

    fn chip(&self, part: &Part, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let (icon, label) = self.describe(part);
        let key = part.key();
        let dom_id = SharedString::from(format!("{}-chip-{key}", self.id));
        let remove_key = key.clone();
        let hover = t.surface_hover;
        let chip = folio_ui::tap(dom_id.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .pl(t.space_2)
            .pr(t.space_1)
            .py(t.space_0_5)
            .rounded(t.radius_sm)
            .bg(t.accent_soft)
            .text_color(t.text_strong)
            .text_size(t.text_xs)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(Tooltip::text(tr!("cal-capture-remove")))
            .child(Icon::new(icon).size(t.icon_xs).color(t.text_secondary))
            .child(label)
            .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_faint))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.dismiss(remove_key.clone(), cx)));
        // Plays once when the chip first appears (the key is stable while the user keeps typing).
        slide_in(chip, SharedString::from(format!("{dom_id}-in")), &t, Edge::Top, t.space_1, t.motion_base).into_any_element()
    }
}

impl Render for CaptureField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let focused = self.editor.read(cx).focus_handle(cx).is_focused(window);
        let events = self.events;
        let chips: Vec<AnyElement> = self
            .parsed
            .parts
            .clone()
            .iter()
            .filter(|p| !events || matches!(p.kind, PartKind::Date(_) | PartKind::Time(..)))
            .map(|p| self.chip(p, cx))
            .collect();
        let mut shell = InputShell::new(SharedString::from(format!("{}-input", self.id)))
            .icon(IconName::Plus)
            .placeholder(self.placeholder.clone())
            .content(self.editor.clone())
            .focused(focused);
        if !events {
            shell = shell.trailing(self.into_chip(cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(div().relative().child(shell).children(self.into_list(cx)))
            .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().items_center().gap(t.space_1_5).px(t.space_1).children(chips)))
    }
}

// ------------------------------------------------------------------ the shortcut

impl FolioApp {
    /// Ctrl+Shift+T: go to the Tasks screen and put the cursor in its quick-capture field
    /// (the old app opened its task panel from here; the rewrite has the field instead).
    pub(crate) fn quick_task_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        self.show_main(MainView::Tasks, cx);
        self.screens.tasks.update(cx, |t, cx| t.focus_capture(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::queries::days_from_civil;
    use gpui::Keystroke;

    fn today() -> i64 {
        days_from_civil(2026, 12, 10)
    }

    #[test]
    fn a_plain_line_is_a_task_with_only_a_title() {
        let t = NewTask::from_line("  Comprar pan  ", today(), &[]).unwrap();
        assert_eq!(t, NewTask { kind: "task", text: r#"{"v":4,"title":"Comprar pan","status":"todo"}"#.into(), page: None });
        assert_eq!(NewTask::from_line("   ", today(), &[]), None);
    }

    #[test]
    fn recognised_parts_make_a_task_block_with_the_old_json() {
        let t = NewTask::from_line("Llamar a Ana mañana 9:00 p1 #familia", today(), &[]).unwrap();
        assert_eq!(t.kind, "task");
        let v: serde_json::Value = serde_json::from_str(&t.text).unwrap();
        assert_eq!(v["v"], 4);
        assert_eq!(v["title"], "Llamar a Ana");
        assert_eq!(v["status"], "todo");
        assert_eq!(v["priority"], "high");
        assert_eq!(v["dueDate"], "2026-12-11T09:00");
        assert_eq!(v["tags"], serde_json::json!(["familia"]));
    }

    #[test]
    fn removing_every_chip_gives_back_a_plain_task_with_all_the_words() {
        let line = "Llamar mañana p1";
        let keys: Vec<String> = parse(line, today(), &[]).parts.iter().map(Part::key).collect();
        assert_eq!(keys.len(), 2);
        let t = NewTask::from_line(line, today(), &keys).unwrap();
        assert_eq!(t, NewTask { kind: "task", text: r#"{"v":4,"title":"Llamar mañana p1","status":"todo"}"#.into(), page: None });
        // removing only the date keeps the rest and the date words in the title
        let t = NewTask::from_line(line, today(), &keys[..1]).unwrap();
        let v: serde_json::Value = serde_json::from_str(&t.text).unwrap();
        assert_eq!(v["title"], "Llamar mañana");
        assert_eq!(v["priority"], "high");
        assert!(v.get("dueDate").is_none());
    }

    #[test]
    fn a_line_with_only_a_date_keeps_it_as_the_title() {
        let t = NewTask::from_line("mañana", today(), &[]).unwrap();
        assert_eq!(t, NewTask { kind: "task", text: r#"{"v":4,"title":"mañana","status":"todo"}"#.into(), page: None });
    }

    #[test]
    fn a_quick_event_line_takes_its_day_and_time_from_the_words() {
        use folio_core::calendar::{Wall, When};
        let d = event_from_line("Cena con Ana mañana 21:00", today(), &[]).unwrap();
        assert_eq!(d.title, "Cena con Ana");
        assert_eq!(d.start, When::Floating(Wall::new(today() + 1, 21 * 60)));
        assert_eq!(d.end, Some(When::Floating(Wall::new(today() + 1, 22 * 60))));
        assert!(d.calendar_id.is_empty());
        // no words: an all-day event today
        let d = event_from_line("  Cumpleaños de Eva ", today(), &[]).unwrap();
        assert_eq!((d.start, d.end), (When::Date(today()), Some(When::Date(today() + 1))));
        assert_eq!(d.title, "Cumpleaños de Eva");
        assert!(event_from_line("   ", today(), &[]).is_none());
    }

    #[test]
    fn ctrl_shift_t_is_bound_to_the_quick_task_action() {
        let ks = Keystroke::parse(quick_task_key()).unwrap();
        assert!((ks.modifiers.control || ks.modifiers.platform) && ks.modifiers.shift && !ks.modifiers.alt);
        assert_eq!(ks.key, "t");
        let b = KeyBinding::new(quick_task_key(), QuickTask, Some(ROOT_CONTEXT));
        assert!(b.match_keystrokes(&[Keystroke::parse(crate::keys::cmd!("shift-t")).unwrap()]).is_some());
        assert!(b.match_keystrokes(&[Keystroke::parse(crate::keys::cmd!("t")).unwrap()]).is_none());
        assert_eq!(b.action().name(), "folio_capture::QuickTask");
    }
}
