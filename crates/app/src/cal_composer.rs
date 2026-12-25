//! The "new event / new task" card of the calendar: one text line that reads dates, times,
//! priority and `#tags` as it is typed (`dateparse.rs`, the same parser as the quick-capture
//! field) and shows what it understood as chips. Enter creates; Escape closes. The same card
//! edits an own event.

use folio_i18n::tr;
use folio_core::calendar::date::iso;
use folio_core::calendar::{Calendar, Wall, When};
use folio_ui::motion::{Edge, slide_in};
use folio_ui::prelude::*;
use folio_ui::{mix, tokens};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div,
    prelude::*,
};

use crate::cal_model::{day_short, hm};
use crate::capture::NewTask;
use crate::clock::{Clock, due_label};
use crate::dateparse::{Parsed, Part, PartKind, parse};
use crate::textarea::{FieldEvent, TextArea};

/// Which thing the card is making.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Event,
    Task,
}

/// An event the card wants created or changed.
#[derive(Clone, Debug, PartialEq)]
pub struct EventDraft {
    pub title: String,
    pub start: When,
    pub end: Option<When>,
    pub calendar_id: String,
}

pub enum ComposerEvent {
    Close,
    Create(EventDraft),
    /// Edited event (its id) with the new content.
    Update(String, EventDraft),
    CreateTask(NewTask),
    /// «Más opciones»: the whole event sheet with what was typed so far.
    More(EventDraft),
}

/// The card.
pub struct Composer {
    field: Entity<TextArea>,
    pub mode: Mode,
    /// The day the card was opened on.
    day: i64,
    /// The minute of the slot clicked in a time grid (`None`: a whole day).
    slot_min: Option<u32>,
    /// Duration used when only a start time is typed, minutes.
    default_len: i64,
    calendars: Vec<Calendar>,
    calendar: usize,
    parsed: Parsed,
    skip: Vec<String>,
    clock: Clock,
    /// Editing this own event.
    editing: Option<String>,
    want_focus: bool,
    _sub: Subscription,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.field.read(cx).focus_handle(cx)
    }
}

impl Composer {
    /// A card for `day` (and the clicked time slot, if any). `calendars`: where an event may go.
    pub fn new(day: i64, slot_min: Option<u32>, calendars: Vec<Calendar>, mode: Mode, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextArea::new("cal-composer", &folio_i18n::tr!("cal-composer-placeholder"), cx).max_chars(240));
        let sub = cx.subscribe(&field, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => this.reparse(cx),
            FieldEvent::Submit => this.submit(cx),
            FieldEvent::Escape => cx.emit(ComposerEvent::Close),
        });
        Self {
            want_focus: true,
            field,
            mode,
            day,
            slot_min,
            default_len: 60,
            calendars,
            calendar: 0,
            parsed: parse("", day, &[]),
            skip: Vec::new(),
            clock: Clock::now(),
            editing: None,
            _sub: sub,
        }
    }

    /// Edit an own event: the text starts as its title and its day and time are the base.
    pub fn editing(mut self, id: &str, title: &str, calendar_id: &str, len_min: i64, cx: &mut Context<Self>) -> Self {
        self.editing = Some(id.to_string());
        self.mode = Mode::Event;
        self.default_len = len_min.max(15);
        if let Some(i) = self.calendars.iter().position(|c| c.id == calendar_id) {
            self.calendar = i;
        }
        let title = title.to_string();
        self.field.update(cx, |f, cx| f.set_value(&title, cx));
        self
    }

    /// Take the keyboard at the next frame (the floating layer that holds the card grabs it first).
    pub fn refocus(&mut self, cx: &mut Context<Self>) {
        self.want_focus = true;
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.editing.is_none() && self.mode != mode {
            self.mode = mode;
            cx.notify();
        }
    }

    fn reparse(&mut self, cx: &mut Context<Self>) {
        self.clock = Clock::now();
        let text = self.field.read(cx).value().to_string();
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

    /// What an event would be with the text typed so far.
    pub fn draft(&self, text: &str) -> Option<EventDraft> {
        let cal = self.calendars.get(self.calendar).map(|c| c.id.clone()).unwrap_or_default();
        make_draft(text, &self.parsed, self.day, self.slot_min, self.default_len, cal)
    }

    /// What a task would be: the typed line, with the card's day when no date was typed.
    pub fn task(&self, text: &str) -> Option<NewTask> {
        make_task(text, self.clock.today(), &self.skip, self.day, self.slot_min)
    }

    fn more(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).value().to_string();
        let d = self.draft(&text).unwrap_or_else(|| {
            let cal = self.calendars.get(self.calendar).map(|c| c.id.clone()).unwrap_or_default();
            match self.slot_min {
                Some(m) => EventDraft {
                    title: text.trim().to_string(),
                    start: When::Floating(Wall::new(self.day, m)),
                    end: Some(When::Floating(Wall::new(self.day, m).plus_minutes(self.default_len))),
                    calendar_id: cal,
                },
                None => EventDraft { title: text.trim().to_string(), start: When::Date(self.day), end: Some(When::Date(self.day + 1)), calendar_id: cal },
            }
        });
        cx.emit(ComposerEvent::More(d));
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).value().to_string();
        match (self.mode, &self.editing) {
            (Mode::Event, Some(id)) => {
                if let Some(d) = self.draft(&text) {
                    cx.emit(ComposerEvent::Update(id.clone(), d));
                }
            }
            (Mode::Event, None) => {
                if let Some(d) = self.draft(&text) {
                    cx.emit(ComposerEvent::Create(d));
                }
            }
            (Mode::Task, _) => {
                if let Some(t) = self.task(&text) {
                    cx.emit(ComposerEvent::CreateTask(t));
                }
            }
        }
    }

    fn chip(&self, part: &Part, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let today = self.clock.today();
        let (icon, label) = match &part.kind {
            PartKind::Date(d) => (IconName::Calendar, format!("{} · {}", due_label(&iso(*d), today), day_short(*d))),
            PartKind::Time(h, m) => {
                let start = h * 60 + m;
                let end = (start + self.default_len as u32).min(1439);
                (IconName::Clock, if self.mode == Mode::Event { format!("{} – {}", hm(start), hm(end)) } else { hm(start) })
            }
            PartKind::Priority(_) => (IconName::Zap, part.text.clone()),
            PartKind::InProgress => (IconName::Play, tr!("cal-composer-in-progress")),
            PartKind::Tag(tag) => (IconName::Hash, tag.clone()),
        };
        let key = part.key();
        let id = SharedString::from(format!("cc-chip-{key}"));
        let hover = t.surface_hover;
        let chip = folio_ui::tap(id.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2_5)
            .h(t.control_sm)
            .rounded(t.radius_full)
            .border_1()
            .border_color(t.accent_border)
            .bg(t.accent_faint)
            .text_color(t.text_strong)
            .text_size(t.text_xs)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(Tooltip::text(tr!("cal-composer-remove")))
            .child(Icon::new(icon).size(t.icon_xs).color(t.accent_text))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.dismiss(key.clone(), cx)));
        slide_in(chip, SharedString::from(format!("{id}-in")), t, Edge::Top, t.space_1, t.motion_base).into_any_element()
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.want_focus {
            self.want_focus = false;
            self.field.update(cx, |f, cx| f.focus(window, cx));
        }
        let editing = self.editing.is_some();
        let mode = self.mode;
        let text = self.field.read(cx).value().to_string();
        let ready = !text.trim().is_empty();
        let tab = |id: &'static str, label: String, icon: IconName, m: Mode, cx: &mut Context<Self>| {
            let on = mode == m;
            let hover = t.surface_hover;
            folio_ui::tap(id)
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .h(t.control_sm)
                .px(t.space_2_5)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .cursor_pointer()
                .text_color(if on { t.text_strong } else { t.text_muted })
                .when(on, |d| d.bg(t.chip))
                .when(!on, |d| d.hover(move |s| s.bg(hover)))
                .child(Icon::new(icon).size(t.icon_sm).color(if on { t.accent_text } else { t.text_faint }))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_mode(m, cx)))
        };
        let tabs = div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .child(if editing {
                div().text_size(t.text_sm).text_color(t.text_strong).child(tr!("cal-composer-edit-event")).into_any_element()
            } else {
                div()
                    .flex()
                    .gap(t.space_1)
                    .child(tab("cc-tab-event", tr!("cal-composer-tab-event"), IconName::Calendar, Mode::Event, cx))
                    .child(tab("cc-tab-task", tr!("cal-composer-tab-task"), IconName::CircleCheck, Mode::Task, cx))
                    .into_any_element()
            })
            .child(div().flex_1())
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-composer-day", day = day_short(self.day))));

        let parts: Vec<Part> = self
            .parsed
            .parts
            .iter()
            .filter(|p| mode == Mode::Task || matches!(p.kind, PartKind::Date(_) | PartKind::Time(..)))
            .cloned()
            .collect();
        let chips: Vec<AnyElement> = parts.iter().map(|p| self.chip(p, &t, cx)).collect();

        let calendars = (mode == Mode::Event && !self.calendars.is_empty()).then(|| {
            div().flex().flex_wrap().gap(t.space_1_5).children(self.calendars.iter().enumerate().map(|(i, c)| {
                let on = i == self.calendar;
                let col = crate::calendar_view::cal_color(&t, &c.color);
                let hover = t.surface_hover;
                div()
                    .id(("cc-cal", i))
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .h(t.control_sm)
                    .px(t.space_2_5)
                    .rounded(t.radius_full)
                    .text_size(t.text_xs)
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { mix(col, t.surface_raised, 0.5) } else { t.border })
                    .bg(if on { mix(col, t.surface_raised, 0.16) } else { t.surface_raised })
                    .text_color(if on { t.text_strong } else { t.text_muted })
                    .when(!on, |d| d.hover(move |s| s.bg(hover)))
                    .child(div().size(t.space_2).rounded(t.radius_full).bg(col))
                    .child(c.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.calendar = i;
                        cx.notify();
                    }))
            }))
        });

        let go_label = match (mode, editing) {
            (_, true) => tr!("cal-composer-save"),
            (Mode::Event, _) => tr!("cal-composer-create-event"),
            (Mode::Task, _) => tr!("cal-composer-create-task"),
        };
        let footer = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .when(t.phone.is_none(), |d| {
                d.child(Kbd::new(tr!("cal-composer-key-enter")))
                    .child(tr!("cal-composer-create-hint"))
                    .child(Kbd::new("Esc"))
                    .child(tr!("cal-composer-close-hint"))
            })
            .child(div().flex_1())
            .when(mode == Mode::Event && !editing, |d| {
                d.child(Button::new("cc-more", tr!("cal-composer-more")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.more(cx))))
            })
            .child(Button::new("cc-go", go_label).primary().sm().disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.submit(cx))));

        div()
            .id("cal-composer-card")
            .occlude()
            .w(t.phone.map_or(t.toast_width + t.space_8, |w| w - t.space_6))
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .text_color(t.text)
            .child(tabs)
            .child(div().text_size(t.text_lg).child(self.field.clone()))
            .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().items_center().gap(t.space_1_5).children(chips)))
            .children(calendars)
            .child(footer)
    }
}

/// The event a line of text makes on `day` (and the clicked time slot, if any).
pub fn make_draft(raw: &str, p: &Parsed, day: i64, slot_min: Option<u32>, len_min: i64, calendar_id: String) -> Option<EventDraft> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let explicit = p.parts.iter().find_map(|x| if let PartKind::Date(d) = x.kind { Some(d) } else { None });
    let day = explicit.unwrap_or(day);
    let min = p.time.map(|(h, m)| h * 60 + m).or(slot_min);
    let title = if p.title.is_empty() { raw.to_string() } else { p.title.clone() };
    let (start, end) = match min {
        Some(m) => {
            let s = Wall::new(day, m);
            (When::Floating(s), Some(When::Floating(s.plus_minutes(len_min))))
        }
        None => (When::Date(day), Some(When::Date(day + 1))),
    };
    Some(EventDraft { title, start, end, calendar_id })
}

/// The task a line of text makes: its own date, or `day` (and the slot's time) when it has none.
pub fn make_task(raw: &str, today: i64, skip: &[String], day: i64, slot_min: Option<u32>) -> Option<NewTask> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut p = parse(raw, today, skip);
    let explicit = p.parts.iter().any(|x| matches!(x.kind, PartKind::Date(_)));
    if !explicit {
        p.due_day = Some(day);
        if p.time.is_none() {
            p.time = slot_min.map(|m| (m / 60, m % 60));
        }
    }
    let title = if p.title.is_empty() { raw.to_string() } else { p.title.clone() };
    Some(NewTask { kind: "task", text: p.task_json(&title), page: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: i64 = 20_800;

    fn d(raw: &str, day: i64, slot: Option<u32>) -> Option<EventDraft> {
        make_draft(raw, &parse(raw, TODAY, &[]), day, slot, 60, "cal".into())
    }

    #[test]
    fn drafts_follow_the_typed_text() {
        assert!(d("   ", TODAY, None).is_none());
        // a slot click without time words: timed at the slot, one hour long
        let e = d("comida con Marta", TODAY + 3, Some(600)).unwrap();
        assert_eq!(e.title, "comida con Marta");
        assert_eq!(e.start, When::Floating(Wall::new(TODAY + 3, 600)));
        assert_eq!(e.end, Some(When::Floating(Wall::new(TODAY + 3, 660))));
        assert_eq!(e.calendar_id, "cal");
        // words win over the slot
        let e = d("comida con Marta mañana 14:00", TODAY + 3, Some(600)).unwrap();
        assert_eq!(e.title, "comida con Marta");
        assert_eq!(e.start, When::Floating(Wall::new(TODAY + 1, 840)));
        // only a time typed: it goes on the card's day, not on today
        let e = d("Cena 21:00", TODAY + 3, None).unwrap();
        assert_eq!(e.start, When::Floating(Wall::new(TODAY + 3, 1260)));
        // no slot and no time: an all-day event
        let e = d("Cumpleaños", TODAY + 3, None).unwrap();
        assert_eq!((e.start, e.end), (When::Date(TODAY + 3), Some(When::Date(TODAY + 4))));
    }

    #[test]
    fn tasks_take_the_cards_day_unless_a_date_is_typed() {
        let v = |raw: &str| -> serde_json::Value { serde_json::from_str(&make_task(raw, TODAY, &[], TODAY + 3, None).unwrap().text).unwrap() };
        assert_eq!(v("Llamar a la gestoría")["dueDate"], iso(TODAY + 3));
        let t = v("Pagar mañana");
        assert_eq!(t["dueDate"], iso(TODAY + 1));
        assert_eq!(t["title"], "Pagar");
        // a clicked slot gives the task a time
        let t: serde_json::Value = serde_json::from_str(&make_task("Estudiar", TODAY, &[], TODAY + 3, Some(930)).unwrap().text).unwrap();
        assert_eq!(t["dueDate"], format!("{}T15:30", iso(TODAY + 3)));
        assert!(make_task("  ", TODAY, &[], TODAY, None).is_none());
    }
}
