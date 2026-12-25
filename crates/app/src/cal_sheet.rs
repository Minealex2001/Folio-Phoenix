//! The event sheet of the calendar: create or edit an own event in full (title, all day, start and
//! end with date and time, repetition with friendly choices and a custom editor, reminders, location,
//! notes, calendar and «Crear reunión desde este evento»). Mockup: section 7 of
//! `crates/ui/mockup/calendario/index.html` (`F.openFicha`).
//!
//! The sheet is an entity of its own and stores nothing: it receives the event as [`SheetInput`] and
//! answers with a [`SheetEvent`]; the calendar screen saves, asks «Solo este / …» for an occurrence of
//! a series, and closes it.
//!
//! What the sheet edits lives in [`Span`] (the times, as shown) and [`Rep`] (the repetition); both are
//! plain data tested without a window. Rules are never shown raw: a stored rule the editor cannot
//! represent reads «Repetición avanzada» and is kept as it is until the user picks another one.
//!
//! Popovers (date, time list, menus) are drawn in a deferred layer above the dialog (which is itself
//! a deferred layer), so they are not `folio_ui::overlays::floating`, whose layer sits below dialogs.

// Opened by `calendar_view.rs`, which is being wired up separately; until then nothing calls it.
#![allow(dead_code)]

use std::cell::Cell;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_core::calendar::date::{civil_from_days, days_from_civil, days_in_month, weekday};
use folio_core::calendar::recur::Freq;
use folio_core::calendar::repeat::{Ends, MonthDay, Preset, Repeat};
use folio_core::calendar::{Calendar, ItemData, Wall, When};
use folio_ui::forms::Segmented;
use folio_ui::motion::{Edge, Presence, fade_in, leave, pop_in, replay_id, slide_in};
use folio_ui::overlays::{MenuLabel, MenuSeparator};
use folio_ui::prelude::*;
use folio_ui::{Tokens, mix, tokens};
use gpui::{
    Anchor, AnyElement, Bounds, ClickEvent, Context, Edges, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Render, ScrollHandle, SharedString, Styled, Subscription, Window, anchored, canvas, deferred,
    div, point, prelude::*, px, relative,
};

use crate::cal_model::{day_short, day_title, hm, months_short, weekdays, weekdays_short};
use folio_i18n::tr;
use crate::calendar_view::cal_color;
use crate::field::{FieldEvent, TextField};
use crate::textarea::{Mode, TextArea, clean_for};

// ------------------------------------------------------------------------------ interface

/// What the sheet opens with.
pub struct SheetInput {
    /// The event being edited; None: a new one.
    pub id: Option<String>,
    pub calendar_id: String,
    /// What the sheet starts with (for an occurrence of a series: that occurrence's start and end, and the series' rule).
    pub data: ItemData,
    /// Editing one occurrence of a series: its original start (the view will ask «Solo este / …» on save).
    pub occurrence: Option<Wall>,
    pub calendars: Vec<Calendar>,
    /// The event already has meeting notes (the action reads «Abrir notas de la reunión»).
    pub has_meeting: bool,
    /// The action is shown (every own or account event; `cal_meet.rs` makes the note).
    pub offer_meeting: bool,
    /// First day of the week (0 Monday, 5 Saturday, 6 Sunday), for the month and the weekday chips.
    pub week_start: u32,
    /// When the repetition cannot be changed here (an event of Outlook: each occurrence is its own
    /// event), this text replaces the selector.
    pub repeat_note: Option<&'static str>,
    /// Calendars that keep a single reminder per event (Outlook): one chip, no «Añadir otro aviso».
    pub one_alarm: Vec<String>,
    /// The account calendars (id) and the service each is on («Outlook», «iCloud»…), for the subtitle.
    pub services: Vec<(String, String)>,
}

/// What the sheet asks of the calendar screen.
pub enum SheetEvent {
    Close,
    Save { id: Option<String>, calendar_id: String, data: ItemData, occurrence: Option<Wall>, rule_changed: bool },
    Delete { id: String, occurrence: Option<Wall> },
    /// «Crear reunión desde este evento» (or open its notes when it has them).
    Meeting { id: String },
}

// ------------------------------------------------------------------------------ pure logic

/// Times a timed event gets when it has none to go back to (switching off «Todo el día»).
pub const DEFAULT_START_MIN: u32 = 9 * 60;
pub const DEFAULT_END_MIN: u32 = 10 * 60;
/// Reminder choices, minutes before the start.
pub const TIMED_ALARMS: [u32; 7] = [0, 5, 10, 15, 30, 60, 1440];
pub const ALL_DAY_ALARMS: [u32; 2] = [0, 1440];
/// The reminder a new timed event starts with.
pub const NEW_EVENT_ALARM: u32 = 10;
/// Step of the time list, minutes.
const TIME_STEP: u32 = 15;
const TIME_ROW: f32 = 30.;
const TIME_LIST_H: f32 = 232.;
/// How long «¿Eliminar este evento?» stays armed.
const ARM_DELETE: Duration = Duration::from_millis(3200);
/// A click that lands within this time after a popover closed by that same press does not reopen it.
const REOPEN_GUARD: Duration = Duration::from_millis(250);

/// The start and end as the sheet edits them. Timed: `end_day`/`end_min` is the end. All day:
/// `end_day` is the last day, inclusive («10 → 10» is one day), and the minutes are only kept to
/// return to when «Todo el día» is switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub all_day: bool,
    pub start_day: i64,
    pub end_day: i64,
    pub start_min: u32,
    pub end_min: u32,
}

impl Span {
    /// Read an item. A timed item with no end lasts an hour; a date end is exclusive in the data.
    pub fn from_data(data: &ItemData, offset_at: &dyn Fn(i64) -> i64) -> Span {
        let s = data.start.to_wall(offset_at);
        if data.start.is_date() {
            let last = match data.end {
                Some(e) => (e.to_wall(offset_at).day - 1).max(s.day),
                None => s.day,
            };
            Span { all_day: true, start_day: s.day, end_day: last, start_min: DEFAULT_START_MIN, end_min: DEFAULT_END_MIN }
        } else {
            let e = data.end.map(|e| e.to_wall(offset_at)).unwrap_or(s.plus_minutes(60));
            Span { all_day: false, start_day: s.day, end_day: e.day, start_min: s.min, end_min: e.min }
        }
    }

    pub fn start(&self) -> Wall {
        Wall::new(self.start_day, self.start_min)
    }

    pub fn end(&self) -> Wall {
        Wall::new(self.end_day, self.end_min)
    }

    /// The end comes before the start (all day: the last day before the first).
    pub fn invalid(&self) -> bool {
        if self.all_day { self.end_day < self.start_day } else { self.end() < self.start() }
    }

    /// Move the start; the end moves with it, keeping the duration.
    pub fn set_start(&mut self, day: i64, min: u32) {
        if self.all_day {
            self.end_day += day - self.start_day;
            self.start_day = day;
        } else {
            let delta = Wall::new(day, min).minutes_since(self.start());
            let end = self.end().plus_minutes(delta);
            self.start_day = day;
            self.start_min = min.min(1439);
            self.end_day = end.day;
            self.end_min = end.min;
        }
    }

    /// Change the end alone (all day: the last day; the minutes are ignored).
    pub fn set_end(&mut self, day: i64, min: u32) {
        self.end_day = day;
        if !self.all_day {
            self.end_min = min.min(1439);
        }
    }

    /// Switch «Todo el día», keeping the days, and the times to go back to.
    pub fn set_all_day(&mut self, on: bool) {
        if on == self.all_day {
            return;
        }
        if on {
            // An end at midnight closes the day before.
            if self.end_min == 0 && self.end_day > self.start_day {
                self.end_day -= 1;
            }
            self.end_day = self.end_day.max(self.start_day);
            self.all_day = true;
        } else {
            self.all_day = false;
            let end = if self.end_min == 0 { Wall::new(self.end_day + 1, 0) } else { Wall::new(self.end_day, self.end_min) };
            let end = if end <= self.start() { self.start().plus_minutes(60) } else { end };
            self.end_day = end.day;
            self.end_min = end.min;
        }
    }

    /// The span with a backwards end corrected: all day, the same day; timed, an hour after the start.
    pub fn fixed(&self) -> Span {
        let mut s = *self;
        if s.invalid() {
            if s.all_day {
                s.end_day = s.start_day;
            } else {
                let e = s.start().plus_minutes(60);
                s.end_day = e.day;
                s.end_min = e.min;
            }
        }
        s
    }

    /// The start and end to store (corrected first): dates with an exclusive end, or floating times.
    pub fn to_when(&self) -> (When, Option<When>) {
        let s = self.fixed();
        if s.all_day {
            (When::Date(s.start_day), Some(When::Date(s.end_day + 1)))
        } else {
            (When::Floating(s.start()), Some(When::Floating(s.end())))
        }
    }

    /// The small text next to the end: «1 h», «45 min», «2 días»; empty when backwards or a single day.
    pub fn duration_label(&self) -> String {
        if self.invalid() {
            return String::new();
        }
        if self.all_day {
            let n = self.end_day - self.start_day + 1;
            if n > 1 { tr!("common-duration-days", n = n) } else { String::new() }
        } else {
            duration_text(self.end().minutes_since(self.start()))
        }
    }
}

/// «1 h», «45 min», «1 h 30 min», «1 día 2 h», «0 min».
pub fn duration_text(min: i64) -> String {
    let min = min.max(0);
    let (d, h, m) = (min / 1440, min % 1440 / 60, min % 60);
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(tr!("common-duration-days", n = d));
    }
    if h > 0 {
        parts.push(tr!("common-duration-hours", n = h));
    }
    if m > 0 {
        parts.push(tr!("common-duration-minutes", n = m));
    }
    if parts.is_empty() { tr!("common-duration-minutes", n = 0) } else { parts.join(" ") }
}

/// A typed time: «14:20», «14.20», «14h20», «14h», «1420», «920», «9», «9pm». Minutes of the day.
pub fn parse_time(s: &str) -> Option<u32> {
    let s = s.trim().to_lowercase();
    let (body, pm) = if let Some(b) = s.strip_suffix("pm") {
        (b.trim_end(), Some(true))
    } else if let Some(b) = s.strip_suffix("am") {
        (b.trim_end(), Some(false))
    } else {
        (s.as_str(), None)
    };
    let body = body.strip_suffix('h').map(str::trim_end).unwrap_or(body);
    let (h, m) = if let Some(i) = body.find([':', '.', 'h']) {
        (&body[..i], &body[i + 1..])
    } else if body.len() > 2 {
        body.split_at(body.len() - 2)
    } else {
        (body, "")
    };
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    if !digits(h) || h.len() > 2 || !(m.is_empty() || (digits(m) && m.len() == 2)) {
        return None;
    }
    let mut hh: u32 = h.parse().ok()?;
    let mm: u32 = if m.is_empty() { 0 } else { m.parse().ok()? };
    match pm {
        Some(_) if hh == 0 || hh > 12 => return None,
        Some(true) if hh < 12 => hh += 12,
        Some(false) if hh == 12 => hh = 0,
        _ => {}
    }
    (hh <= 23 && mm <= 59).then_some(hh * 60 + mm)
}

/// Reminders sorted and without repeats.
pub fn normalize_alarms(mut v: Vec<u32>) -> Vec<u32> {
    v.sort_unstable();
    v.dedup();
    v
}

/// Reminders of an event that becomes all day: a day or more before → the day before, else the same day.
pub fn alarms_for_all_day(v: &[u32]) -> Vec<u32> {
    normalize_alarms(v.iter().map(|&x| if x >= 1440 { 1440 } else { 0 }).collect())
}

/// The reminders that can still be added.
pub fn alarm_choices(all_day: bool, current: &[u32]) -> Vec<u32> {
    let all: &[u32] = if all_day { &ALL_DAY_ALARMS } else { &TIMED_ALARMS };
    all.iter().copied().filter(|v| !current.contains(v)).collect()
}

/// «A la hora», «10 min antes», «1 h antes», «1 día antes»; all day: «El mismo día», «1 día antes».
pub fn alarm_label(v: u32, all_day: bool) -> String {
    let days = |n: u32| tr!("cal-sheet-alarm-days-before", n = n);
    let mins = |n: u32| tr!("cal-sheet-alarm-min-before", n = n);
    if all_day {
        return if v == 0 {
            tr!("cal-sheet-alarm-same-day")
        } else if v % 1440 == 0 {
            days(v / 1440)
        } else {
            mins(v)
        };
    }
    match v {
        0 => tr!("cal-sheet-alarm-at-time"),
        v if v < 60 => mins(v),
        v if v % 1440 == 0 => days(v / 1440),
        v if v % 60 == 0 => tr!("cal-sheet-alarm-hours-before", n = v / 60),
        v => mins(v),
    }
}

/// Which week of its month a day falls in (1..=4); the fifth counts as the last one (-1).
pub fn nth_of(day: i64) -> i32 {
    let (_, _, d) = civil_from_days(day);
    let k = (d as i32 + 6) / 7;
    if k >= 5 { -1 } else { k }
}

/// «primer», «segundo», «tercer», «cuarto», «último».
pub fn ordinal_word(n: i32) -> &'static str {
    use folio_i18n::tr_static;
    match n {
        1 => tr_static!("cal-sheet-ord-1"),
        2 => tr_static!("cal-sheet-ord-2"),
        3 => tr_static!("cal-sheet-ord-3"),
        4 => tr_static!("cal-sheet-ord-4"),
        5 => tr_static!("cal-sheet-ord-5"),
        _ => tr_static!("cal-sheet-ord-last"),
    }
}

/// The two monthly choices for a series starting on `day`: «el día 10» and «el segundo jueves».
pub fn month_mode_labels(day: i64) -> (String, String) {
    let (_, _, d) = civil_from_days(day);
    (tr!("cal-sheet-month-day", day = d), tr!("cal-sheet-month-nth", ordinal = ordinal_word(nth_of(day)), weekday = weekdays()[weekday(day) as usize]))
}

/// The custom rule a series starts with when none fits: every week on the start's weekday, for ever.
pub fn default_custom(start_day: i64) -> Repeat {
    Repeat { freq: Freq::Weekly, interval: 1, weekdays: vec![weekday(start_day)], month_day: MonthDay::SameDay, ends: Ends::Never }
}

/// Change the unit of a custom rule, keeping it valid (weekly needs at least one weekday).
pub fn set_freq(r: &mut Repeat, freq: Freq, start_day: i64) {
    r.freq = freq;
    if freq == Freq::Weekly && r.weekdays.is_empty() {
        r.weekdays = vec![weekday(start_day)];
    }
}

/// Toggle a weekday (Monday = 0) of a weekly rule; the last one left cannot be removed.
pub fn toggle_weekday(r: &mut Repeat, wd: u32) {
    if let Some(i) = r.weekdays.iter().position(|&d| d == wd) {
        if r.weekdays.len() > 1 {
            r.weekdays.remove(i);
        }
    } else {
        r.weekdays.push(wd);
        r.weekdays.sort_unstable();
    }
}

/// «La primera vez será el vie 11 dic.» when a weekly rule does not include the start's weekday.
pub fn first_time_hint(r: &Repeat, start_day: i64) -> Option<String> {
    if r.freq != Freq::Weekly || r.weekdays.is_empty() || r.weekdays.contains(&weekday(start_day)) {
        return None;
    }
    let first = (start_day..start_day + 7).find(|d| r.weekdays.contains(&weekday(*d)))?;
    Some(tr!("cal-sheet-first-time", day = day_short(first)))
}

/// «día»/«días», «semana»/«semanas», …
pub fn unit_label(freq: Freq, n: u32) -> &'static str {
    // The plural is chosen by the message itself; the two forms are cached per language.
    use folio_i18n::tr_static;
    let one = n == 1;
    match freq {
        Freq::Daily => if one { tr_static!("cal-sheet-unit-day-one") } else { tr_static!("cal-sheet-unit-day-other") },
        Freq::Weekly => if one { tr_static!("cal-sheet-unit-week-one") } else { tr_static!("cal-sheet-unit-week-other") },
        Freq::Monthly => if one { tr_static!("cal-sheet-unit-month-one") } else { tr_static!("cal-sheet-unit-month-other") },
        Freq::Yearly => if one { tr_static!("cal-sheet-unit-year-one") } else { tr_static!("cal-sheet-unit-year-other") },
    }
}

/// «jue 10 dic 2026».
pub fn date_label(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    tr!("cal-sheet-date-label", weekday = weekdays_short()[weekday(day) as usize], day = d, month = months_short()[m as usize - 1], year = y)
}

/// The repetition being edited.
#[derive(Clone, Debug, PartialEq)]
pub enum Rep {
    Preset(Preset),
    Custom(Repeat),
    /// A stored rule the editor cannot show; kept untouched until replaced.
    Advanced(String),
}

impl Rep {
    /// What a stored rule is, for a series starting on `start_day`.
    pub fn of(rule: Option<&str>, start_day: i64) -> Rep {
        match Preset::of(rule, start_day) {
            Some(Preset::Custom(r)) => Rep::Custom(r),
            Some(p) => Rep::Preset(p),
            None => Rep::Advanced(rule.unwrap_or_default().to_string()),
        }
    }

    /// The rule to store.
    pub fn rule(&self, start_day: i64) -> Option<String> {
        match self {
            Rep::Preset(p) => p.rrule(start_day),
            Rep::Custom(r) => Some(r.to_rrule()),
            Rep::Advanced(s) => Some(s.clone()),
        }
    }

    /// The text of the repetition button.
    pub fn label(&self, start_day: i64) -> String {
        match self {
            Rep::Preset(p) => Preset::menu(start_day)
                .into_iter()
                .find(|(q, _)| q == p)
                .map(|(_, l)| l)
                .unwrap_or_else(|| if *p == Preset::None { tr!("cal-sheet-rep-none") } else { tr!("cal-sheet-rep-yes") }),
            Rep::Custom(r) => r.summary(start_day),
            Rep::Advanced(_) => tr!("cal-sheet-rep-advanced"),
        }
    }
}

/// The rule to save and whether it differs from the one the sheet opened with. An untouched
/// repetition keeps the stored rule exactly as it was.
pub fn rule_to_save(input: Option<&str>, touched: Option<Option<String>>) -> (Option<String>, bool) {
    match touched {
        None => (input.map(str::to_string), false),
        Some(rule) => {
            let changed = rule.as_deref() != input;
            (rule, changed)
        }
    }
}

// ------------------------------------------------------------------------------ the entity

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopKind {
    StartDate,
    EndDate,
    UntilDate,
    StartTime,
    EndTime,
    Repeat,
    Alarm,
}

impl PopKind {
    fn is_time(self) -> bool {
        matches!(self, PopKind::StartTime | PopKind::EndTime)
    }
}

/// An open popover; `view` is the month a date picker shows.
#[derive(Clone, Copy)]
struct Pop {
    kind: PopKind,
    view: (i64, u32),
}

/// Where each popover anchors (filled while painting).
#[derive(Default)]
struct Anchors {
    start_date: Rc<Cell<Bounds<Pixels>>>,
    end_date: Rc<Cell<Bounds<Pixels>>>,
    until_date: Rc<Cell<Bounds<Pixels>>>,
    start_time: Rc<Cell<Bounds<Pixels>>>,
    end_time: Rc<Cell<Bounds<Pixels>>>,
    repeat: Rc<Cell<Bounds<Pixels>>>,
    alarm: Rc<Cell<Bounds<Pixels>>>,
}

impl Anchors {
    fn of(&self, k: PopKind) -> &Rc<Cell<Bounds<Pixels>>> {
        match k {
            PopKind::StartDate => &self.start_date,
            PopKind::EndDate => &self.end_date,
            PopKind::UntilDate => &self.until_date,
            PopKind::StartTime => &self.start_time,
            PopKind::EndTime => &self.end_time,
            PopKind::Repeat => &self.repeat,
            PopKind::Alarm => &self.alarm,
        }
    }
}

/// Everything that counts as a change (to ask before discarding).
#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    title: String,
    location: String,
    notes: String,
    span: Span,
    rep: Rep,
    alarms: Vec<u32>,
    calendar_id: String,
}

pub struct EventSheet {
    input: SheetInput,
    focus: FocusHandle,
    leaving: bool,
    epoch: usize,
    title: Entity<TextArea>,
    location: Entity<TextArea>,
    notes: Entity<TextArea>,
    start_time: Entity<TextField>,
    end_time: Entity<TextField>,
    span: Span,
    /// The input's start and end as walls, to keep an absolute time untouched when not moved.
    initial_span: Span,
    rep: Rep,
    rep_touched: bool,
    custom_epoch: usize,
    alarms: Vec<u32>,
    fresh_alarm: Option<u32>,
    removing_alarm: Option<u32>,
    calendar_id: String,
    initial: Snapshot,
    title_error: bool,
    error_epoch: usize,
    confirm_discard: bool,
    discard_epoch: usize,
    arm_delete: bool,
    arm_token: usize,
    allday_epoch: usize,
    pop: Option<Pop>,
    pop_presence: Presence,
    pop_closed: Option<(PopKind, Instant)>,
    anchors: Anchors,
    time_scroll: ScrollHandle,
    body_scroll: ScrollHandle,
    want_focus: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SheetEvent> for EventSheet {}

impl Focusable for EventSheet {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventSheet {
    pub fn new(input: SheetInput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offset = crate::cal_data::offset_at;
        let span = Span::from_data(&input.data, &offset);
        let rep = Rep::of(input.data.rrule.as_deref(), span.start_day);
        let alarms = if input.id.is_none() && input.data.alarms.is_empty() && !span.all_day {
            vec![NEW_EVENT_ALARM]
        } else {
            normalize_alarms(input.data.alarms.clone())
        };
        let title = cx.new(|cx| TextArea::new("fs-title", folio_i18n::tr_static!("cal-sheet-title-placeholder"), cx).max_chars(120));
        let location = cx.new(|cx| TextArea::new("fs-loc", folio_i18n::tr_static!("cal-sheet-location-placeholder"), cx).icon(IconName::Pin).max_chars(200));
        let notes = cx.new(|cx| TextArea::new("fs-notes", folio_i18n::tr_static!("cal-sheet-notes-placeholder"), cx).icon(IconName::FileText).max_chars(4000).max_lines(12).multiline());
        let start_time = cx.new(|cx| TextField::plain("fs-stime", "", cx).max_chars(8));
        let end_time = cx.new(|cx| TextField::plain("fs-etime", "", cx).max_chars(8));
        title.update(cx, |f, cx| f.set_value(&input.data.title, cx));
        location.update(cx, |f, cx| f.set_value(&input.data.location, cx));
        // Notes keep their paragraphs (Enter is a new line there; Ctrl+Enter saves).
        notes.update(cx, |f, cx| f.set_value(&input.data.notes, cx));
        start_time.update(cx, |f, cx| f.set_value(&hm(span.start_min), cx));
        end_time.update(cx, |f, cx| f.set_value(&hm(span.end_min), cx));

        let mut subs = vec![
            cx.subscribe(&title, |this, _, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Changed) && this.title_error {
                    this.title_error = false;
                    cx.notify();
                }
            }),
            cx.subscribe(&start_time, |this, _, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Submit) {
                    this.commit_time(PopKind::StartTime, cx);
                    this.close_pop(cx);
                }
            }),
            cx.subscribe(&end_time, |this, _, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Submit) {
                    this.commit_time(PopKind::EndTime, cx);
                    this.close_pop(cx);
                }
            }),
        ];
        for kind in [PopKind::StartTime, PopKind::EndTime] {
            let handle = if kind == PopKind::StartTime { start_time.focus_handle(cx) } else { end_time.focus_handle(cx) };
            subs.push(cx.on_focus(&handle, window, move |this, _, cx| this.open_pop(kind, cx)));
            subs.push(cx.on_blur(&handle, window, move |this, _, cx| {
                this.commit_time(kind, cx);
                if this.pop.is_some_and(|p| p.kind == kind) && this.pop_presence.is_open() {
                    this.close_pop(cx);
                }
            }));
        }

        let calendar_id = input.calendar_id.clone();
        let mut sheet = Self {
            focus: cx.focus_handle(),
            leaving: false,
            epoch: 0,
            title,
            location,
            notes,
            start_time,
            end_time,
            span,
            initial_span: span,
            rep: rep.clone(),
            rep_touched: false,
            custom_epoch: 0,
            alarms,
            fresh_alarm: None,
            removing_alarm: None,
            calendar_id,
            initial: Snapshot {
                title: String::new(),
                location: String::new(),
                notes: String::new(),
                span,
                rep,
                alarms: Vec::new(),
                calendar_id: String::new(),
            },
            title_error: false,
            error_epoch: 0,
            confirm_discard: false,
            discard_epoch: 0,
            arm_delete: false,
            arm_token: 0,
            allday_epoch: 0,
            pop: None,
            pop_presence: Presence::new(false),
            pop_closed: None,
            anchors: Anchors::default(),
            time_scroll: ScrollHandle::new(),
            body_scroll: ScrollHandle::new(),
            want_focus: true,
            input,
            _subs: subs,
        };
        sheet.initial = sheet.snapshot(cx);
        sheet
    }

    /// Entrance / exit animation driven by the view's `Presence`.
    pub fn set_presence(&mut self, leaving: bool, epoch: usize, cx: &mut Context<Self>) {
        self.leaving = leaving;
        self.epoch = epoch;
        if leaving {
            self.pop = None;
        }
        cx.notify();
    }

    fn snapshot(&self, cx: &gpui::App) -> Snapshot {
        Snapshot {
            title: self.title.read(cx).value().to_string(),
            location: self.location.read(cx).value().to_string(),
            notes: self.notes.read(cx).value().to_string(),
            span: self.span,
            rep: self.rep.clone(),
            alarms: self.alarms.clone(),
            calendar_id: self.calendar_id.clone(),
        }
    }

    pub(super) fn has_keyboard(&self, window: &Window, cx: &gpui::App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub(super) fn dirty(&self, cx: &gpui::App) -> bool {
        self.snapshot(cx) != self.initial
    }

    fn is_new(&self) -> bool {
        self.input.id.is_none()
    }

    /// The day the repetition is read against: the (possibly moved) start.
    fn rep_day(&self) -> i64 {
        self.span.start_day
    }

    // ------------------------------------------------------------ times

    /// The time fields show the current times (unless the user is typing in one).
    fn sync_times(&mut self, cx: &mut Context<Self>) {
        for (field, min) in [(self.start_time.clone(), self.span.start_min), (self.end_time.clone(), self.span.end_min)] {
            let text = hm(min);
            if field.read(cx).value() != text {
                field.update(cx, |f, cx| f.set_value(&text, cx));
            }
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.sync_times(cx);
        cx.notify();
    }

    /// Read what was typed in a time field: a valid time is applied, anything else shakes and reverts.
    fn commit_time(&mut self, kind: PopKind, cx: &mut Context<Self>) {
        let (field, cur) = match kind {
            PopKind::StartTime => (self.start_time.clone(), self.span.start_min),
            PopKind::EndTime => (self.end_time.clone(), self.span.end_min),
            _ => return,
        };
        let text = field.read(cx).value().to_string();
        if text == hm(cur) {
            return;
        }
        match parse_time(&text) {
            Some(m) => self.set_time(kind, m, cx),
            None => {
                field.update(cx, |f, cx| {
                    f.set_value(&hm(cur), cx);
                    f.fail(cx);
                });
            }
        }
    }

    fn set_time(&mut self, kind: PopKind, min: u32, cx: &mut Context<Self>) {
        match kind {
            PopKind::StartTime => self.span.set_start(self.span.start_day, min),
            PopKind::EndTime => {
                let day = self.span.end_day;
                self.span.set_end(day, min);
            }
            _ => {}
        }
        self.changed(cx);
    }

    fn pick_date(&mut self, kind: PopKind, day: i64, cx: &mut Context<Self>) {
        match kind {
            PopKind::StartDate => self.span.set_start(day, self.span.start_min),
            PopKind::EndDate => {
                let min = self.span.end_min;
                self.span.set_end(day, min);
            }
            PopKind::UntilDate => {
                let first = self.span.start_day;
                self.edit_custom(cx, |r, _| r.ends = Ends::Until(day.max(first)));
            }
            _ => {}
        }
        self.close_pop(cx);
        self.changed(cx);
    }

    fn toggle_all_day(&mut self, on: bool, cx: &mut Context<Self>) {
        self.span.set_all_day(on);
        if on {
            self.alarms = alarms_for_all_day(&self.alarms);
        }
        self.allday_epoch += 1;
        if self.pop.is_some_and(|p| p.kind.is_time()) {
            self.close_pop(cx);
        }
        self.changed(cx);
    }

    fn fix_end(&mut self, cx: &mut Context<Self>) {
        self.span = self.span.fixed();
        self.changed(cx);
    }

    // ------------------------------------------------------------ popovers

    fn open_pop(&mut self, kind: PopKind, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        let day = match kind {
            PopKind::StartDate => self.span.start_day,
            PopKind::EndDate => self.span.end_day,
            PopKind::UntilDate => match &self.rep {
                Rep::Custom(Repeat { ends: Ends::Until(d), .. }) => *d,
                _ => self.span.start_day,
            },
            _ => self.span.start_day,
        };
        let (y, m, _) = civil_from_days(day);
        if kind.is_time() {
            let cur = if kind == PopKind::StartTime { self.span.start_min } else { self.span.end_min };
            let idx = (cur + TIME_STEP / 2) / TIME_STEP;
            let y = (idx as f32 * TIME_ROW - TIME_LIST_H / 2. + TIME_ROW / 2.).max(0.);
            self.time_scroll.set_offset(point(px(0.), px(-y)));
        }
        self.pop = Some(Pop { kind, view: (y, m) });
        let t = tokens(cx).clone();
        if self.pop_presence.is_open() {
            // Another popover replaces the open one: replay the entrance.
            self.pop_presence.set(false, Duration::ZERO, cx);
        }
        self.pop_presence.set(true, t.motion_base, cx);
        cx.notify();
    }

    /// Toggle a popover from its button. A press that just closed it (outside-click) does not reopen it.
    fn toggle_pop(&mut self, kind: PopKind, cx: &mut Context<Self>) {
        if self.pop.is_some_and(|p| p.kind == kind) && self.pop_presence.is_open() {
            self.close_pop(cx);
            return;
        }
        if self.pop_closed.is_some_and(|(k, at)| k == kind && at.elapsed() < REOPEN_GUARD) {
            return;
        }
        self.open_pop(kind, cx);
    }

    fn close_pop(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.pop
            && self.pop_presence.is_open()
        {
            self.pop_closed = Some((p.kind, Instant::now()));
            let t = tokens(cx).clone();
            self.pop_presence.set(false, t.motion_base, cx);
        }
        cx.notify();
    }

    fn pop_open(&self) -> bool {
        self.pop.is_some() && self.pop_presence.is_open()
    }

    fn shift_view(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(p) = self.pop.as_mut() {
            let (y, m) = p.view;
            let idx = y * 12 + i64::from(m) - 1 + i64::from(delta);
            p.view = (idx.div_euclid(12), (idx.rem_euclid(12) + 1) as u32);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ repetition

    fn pick_preset(&mut self, p: Preset, cx: &mut Context<Self>) {
        self.rep = Rep::Preset(p);
        self.rep_touched = true;
        self.close_pop(cx);
        cx.notify();
    }

    fn pick_custom(&mut self, cx: &mut Context<Self>) {
        let day = self.rep_day();
        if !matches!(self.rep, Rep::Custom(_)) {
            let from = match &self.rep {
                Rep::Preset(p) => p.rrule(day).and_then(|r| Repeat::from_rrule(&r, day)),
                _ => None,
            };
            let mut r = from.unwrap_or_else(|| default_custom(day));
            if r.freq == Freq::Weekly && r.weekdays.is_empty() {
                r.weekdays = vec![weekday(day)];
            }
            self.rep = Rep::Custom(r);
            self.custom_epoch += 1;
        }
        self.rep_touched = true;
        self.close_pop(cx);
        cx.notify();
    }

    fn edit_custom(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Repeat, i64)) {
        let day = self.rep_day();
        if let Rep::Custom(r) = &mut self.rep {
            f(r, day);
            r.interval = r.interval.clamp(1, 99);
            self.rep_touched = true;
            self.custom_epoch += 1;
            cx.notify();
        }
    }

    // ------------------------------------------------------------ reminders

    fn add_alarm(&mut self, v: Option<u32>, cx: &mut Context<Self>) {
        match v {
            Some(v) => {
                let mut list = self.alarms.clone();
                list.push(v);
                self.alarms = normalize_alarms(list);
                self.fresh_alarm = Some(v);
            }
            None => self.alarms.clear(),
        }
        self.close_pop(cx);
        cx.notify();
    }

    fn remove_alarm(&mut self, v: u32, cx: &mut Context<Self>) {
        if self.removing_alarm.is_some() {
            self.alarms.retain(|x| Some(*x) != self.removing_alarm);
        }
        let t = tokens(cx).clone();
        if t.reduce_motion {
            self.alarms.retain(|x| *x != v);
            cx.notify();
            return;
        }
        self.removing_alarm = Some(v);
        let hold = t.motion_fast;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold).await;
            this.update(cx, |this, cx| {
                if this.removing_alarm == Some(v) {
                    this.removing_alarm = None;
                    this.alarms.retain(|x| *x != v);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ------------------------------------------------------------ actions

    fn build_data(&self, cx: &gpui::App) -> (ItemData, bool) {
        let mut data = self.input.data.clone();
        data.title = self.title.read(cx).value().trim().to_string();
        data.location = self.location.read(cx).value().trim().to_string();
        let notes_in = clean_for(Mode::Notes, &self.input.data.notes);
        let notes_now = self.notes.read(cx).value().to_string();
        // Untouched notes stay byte for byte as they came (`\r\n`, tabs).
        if notes_now != notes_in {
            data.notes = notes_now.trim().to_string();
        }
        let same_times = self.span.fixed() == self.initial_span;
        if !(same_times && !self.span.all_day && matches!(self.input.data.start, When::Instant(_))) {
            let (start, end) = self.span.to_when();
            data.start = start;
            data.end = end;
        }
        let touched = self.rep_touched.then(|| self.rep.rule(self.rep_day()));
        let (rule, changed) = rule_to_save(self.input.data.rrule.as_deref(), touched);
        data.rrule = rule;
        data.alarms = normalize_alarms(self.alarms.iter().copied().filter(|x| Some(*x) != self.removing_alarm).collect());
        if self.one_alarm() {
            data.alarms.truncate(1);
        }
        (data, changed)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        self.commit_time(PopKind::StartTime, cx);
        self.commit_time(PopKind::EndTime, cx);
        if self.title.read(cx).value().trim().is_empty() {
            self.confirm_discard = false;
            self.title_error = true;
            self.error_epoch += 1;
            self.title.update(cx, |f, cx| f.fail(cx));
            let h = self.title.focus_handle(cx);
            window.focus(&h, cx);
            self.body_scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
            return;
        }
        let (data, rule_changed) = self.build_data(cx);
        self.close_pop(cx);
        cx.emit(SheetEvent::Save {
            id: self.input.id.clone(),
            calendar_id: self.calendar_id.clone(),
            data,
            occurrence: self.input.occurrence,
            rule_changed,
        });
    }

    pub(super) fn try_close(&mut self, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        self.close_pop(cx);
        if self.dirty(cx) {
            if !self.confirm_discard {
                self.confirm_discard = true;
                self.discard_epoch += 1;
            }
            cx.notify();
        } else {
            cx.emit(SheetEvent::Close);
        }
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.input.id.clone() else { return };
        // A series asks its own question in the view («Solo este / …»): no second confirmation here.
        if self.input.occurrence.is_some() || self.arm_delete {
            cx.emit(SheetEvent::Delete { id, occurrence: self.input.occurrence });
            return;
        }
        self.arm_delete = true;
        self.arm_token += 1;
        let token = self.arm_token;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARM_DELETE).await;
            this.update(cx, |this, cx| {
                if this.arm_token == token {
                    this.arm_delete = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn meeting(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.input.id.clone() {
            cx.emit(SheetEvent::Meeting { id });
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let cmd = if crate::keys::mac() { m.platform } else { m.control };
        match ev.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                if self.pop_open() {
                    self.close_pop(cx);
                } else if self.confirm_discard {
                    self.confirm_discard = false;
                    cx.notify();
                } else {
                    self.try_close(cx);
                }
            }
            "enter" if cmd => {
                cx.stop_propagation();
                self.save(window, cx);
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------------------ rendering

/// A probe that records the bounds of its (relative) parent while painting.
fn probe(cell: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    let cell = cell.clone();
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// A field-like button (date, repetition).
fn field_button(id: impl Into<gpui::ElementId>, t: &Tokens, open: bool, warn: bool) -> folio_ui::Tap {
    let hover = t.border_strong;
    folio_ui::tap(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(t.space_2)
        .h(px(34.))
        .px(px(11.))
        .rounded(t.radius_md)
        .border_1()
        .border_color(if open { t.accent } else if warn { t.warning_border } else { t.border })
        .bg(if warn { t.warning_soft } else { t.surface_sunken })
        .text_size(t.text_md)
        .text_color(t.text_strong)
        .whitespace_nowrap()
        .cursor_pointer()
        .when(!open, |d| d.hover(move |s| s.border_color(hover)))
}

/// A row of the form: label on the left, content on the right.
fn form_row(label: String, t: &Tokens, content: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap(px(14.))
        .child(div().w(px(104.)).flex_none().h(px(34.)).flex().items_center().text_size(t.text_sm).text_color(t.text_muted).child(label))
        .child(div().flex_1().min_w_0().child(content))
}

/// A − N + stepper.
pub fn stepper(id: &'static str, value: u32, t: &Tokens, on: impl Fn(i32, &mut Window, &mut gpui::App) + 'static) -> impl IntoElement {
    let on = Rc::new(on);
    let (dec, inc) = (on.clone(), on);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(t.space_0_5)
        .h(px(30.))
        .px(t.space_0_5)
        .rounded(t.radius_full)
        .border_1()
        .border_color(t.border)
        .bg(t.bg_content)
        .child(IconButton::new((id, 0usize), IconName::Minus).sm().tooltip(tr!("cal-sheet-less")).on_click(move |_, w, cx| dec(-1, w, cx)))
        .child(div().min_w(px(26.)).flex().justify_center().text_size(t.text_md).text_color(t.text_strong).child(value.to_string()))
        .child(IconButton::new((id, 1usize), IconName::Plus).sm().tooltip(tr!("cal-sheet-more")).on_click(move |_, w, cx| inc(1, w, cx)))
}

/// Two or more choices as joined pills (used where the labels are too long for `Segmented`).
pub fn choice_pill(id: impl Into<gpui::ElementId>, label: String, on: bool, t: &Tokens) -> folio_ui::Tap {
    let hover = t.surface_hover;
    folio_ui::tap(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(30.))
        .px(t.space_3)
        .rounded(t.radius_md)
        .border_1()
        .border_color(if on { t.accent_border } else { t.border })
        .bg(if on { t.accent_faint } else { t.bg_content })
        .text_size(t.text_sm)
        .text_color(if on { t.text_strong } else { t.text_muted })
        .font_weight(if on { FontWeight::MEDIUM } else { FontWeight::NORMAL })
        .whitespace_nowrap()
        .cursor_pointer()
        .when(!on, |d| d.hover(move |s| s.bg(hover)))
        .child(label)
}

impl EventSheet {
    /// A weak-entity callback for components that hand out plain values.
    fn cb<A: 'static>(cx: &Context<Self>, f: impl Fn(&mut Self, A, &mut Window, &mut Context<Self>) + 'static) -> impl Fn(A, &mut Window, &mut gpui::App) + 'static {
        let me = cx.entity().downgrade();
        move |a, w, cx| {
            me.update(cx, |this, cx| f(this, a, w, cx)).ok();
        }
    }

    fn render_times(&self, t: &Tokens, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let s = self.span;
        let bad = s.invalid();
        let open = |k: PopKind| self.pop.is_some_and(|p| p.kind == k) && self.pop_presence.is_open();
        let date_btn = |kind: PopKind, day: i64, warn: bool, cx: &mut Context<Self>| {
            let id = if kind == PopKind::StartDate { "fs-sdate" } else { "fs-edate" };
            field_button(id, t, open(kind), warn)
                .child(Icon::new(IconName::Calendar).size(t.icon_sm).color(t.text_faint))
                .child(date_label(day))
                .child(probe(self.anchors.of(kind)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_pop(kind, cx)))
        };
        let time_box = |kind: PopKind, field: &Entity<TextField>, cx: &mut Context<Self>| {
            let id = if kind == PopKind::StartTime { "fs-stime-box" } else { "fs-etime-box" };
            let el = div()
                .id(id)
                .relative()
                .w(px(84.))
                .flex_none()
                .text_size(t.text_md)
                .child(field.clone())
                .child(probe(self.anchors.of(kind)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !(this.pop.is_some_and(|p| p.kind == kind) && this.pop_presence.is_open()) {
                        this.toggle_pop(kind, cx);
                    }
                }));
            slide_in(el, replay_id(SharedString::from(format!("{id}-in")), self.allday_epoch), t, Edge::Left, px(6.), t.motion_base)
        };
        let start = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .min_h(px(34.))
            .child(date_btn(PopKind::StartDate, s.start_day, false, cx))
            .when(!s.all_day, |d| d.child(time_box(PopKind::StartTime, &self.start_time, cx)));
        let dur = s.duration_label();
        let end_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .min_h(px(34.))
            .child(date_btn(PopKind::EndDate, s.end_day, bad, cx))
            .when(!s.all_day, |d| d.child(time_box(PopKind::EndTime, &self.end_time, cx)))
            .when(!dur.is_empty(), |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(dur)));
        let warn = bad.then(|| {
            let text = if s.all_day {
                tr!("cal-sheet-warn-days")
            } else {
                tr!("cal-sheet-warn-time")
            };
            let el = div()
                .mt(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2_5)
                .py(px(7.))
                .rounded(t.radius_md)
                .bg(t.warning_soft)
                .border_1()
                .border_color(t.warning_border)
                .text_size(t.text_sm)
                .text_color(t.text)
                .child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.warning))
                .child(div().flex_1().min_w_0().child(text))
                .child(Button::new("fs-fix", tr!("cal-sheet-fix")).sm().outline().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.fix_end(cx))));
            slide_in(el, "fs-warn-in", t, Edge::Top, px(4.), t.motion_slow)
        });
        let end = div().flex().flex_col().child(end_row).children(warn);
        (start.into_any_element(), end.into_any_element())
    }

    fn render_repeat(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let day = self.rep_day();
        let open = self.pop.is_some_and(|p| p.kind == PopKind::Repeat) && self.pop_presence.is_open();
        let button = field_button("fs-rep", t, open, false)
            .w_full()
            .child(Icon::new(IconName::RefreshCw).size(t.icon_sm).color(t.text_faint))
            .child(div().flex_1().min_w_0().truncate().child(self.rep.label(day)))
            .child(Icon::new(IconName::ChevronDown).size(t.icon_sm).color(t.text_faint))
            .child(probe(&self.anchors.repeat))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_pop(PopKind::Repeat, cx)));
        let mut col = div().flex().flex_col().child(button);
        match &self.rep {
            Rep::Advanced(_) => {
                let note = div()
                    .mt(t.space_2)
                    .flex()
                    .items_start()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::Info).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().child(
                        tr!("cal-sheet-advanced-note"),
                    ));
                col = col.child(fade_in(note, "fs-adv-in", t));
            }
            Rep::Custom(r) => col = col.child(self.render_custom(r, day, t, cx)),
            Rep::Preset(_) => {}
        }
        col.into_any_element()
    }

    fn render_custom(&self, r: &Repeat, day: i64, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let lbl = |s: String| div().min_w(px(62.)).flex_none().text_size(t.text_sm).text_color(t.text_muted).child(s);
        let cr = || div().flex().flex_wrap().items_center().gap(t.space_2_5).min_h(px(30.));
        let freqs = [Freq::Daily, Freq::Weekly, Freq::Monthly, Freq::Yearly];
        let sel = freqs.iter().position(|f| *f == r.freq).unwrap_or(1);
        let units = Segmented::new(
            "fs-unit",
            freqs.iter().map(|f| (SharedString::from(unit_label(*f, r.interval)), None)).collect(),
            sel,
        )
        .on_select(Self::cb(cx, move |this, i: usize, _, cx| this.edit_custom(cx, |r, d| set_freq(r, freqs[i.min(3)], d))));
        let every = cr()
            .child(lbl(tr!("cal-sheet-every")))
            .child(stepper("fs-n", r.interval, t, Self::cb(cx, |this, d: i32, _, cx| {
                this.edit_custom(cx, |r, _| r.interval = (r.interval as i32 + d).clamp(1, 99) as u32)
            })))
            .child(units);
        let mut panel = div()
            .mt(t.space_2_5)
            .flex()
            .flex_col()
            .gap(t.space_3)
            .px(t.space_3_5)
            .pt(t.space_3)
            .pb(t.space_3_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .child(every);
        match r.freq {
            Freq::Weekly => {
                let letters: [&str; 7] = [folio_i18n::tr_static!("common-weekday-letter-1"), folio_i18n::tr_static!("common-weekday-letter-2"), folio_i18n::tr_static!("common-weekday-letter-3"), folio_i18n::tr_static!("common-weekday-letter-4"), folio_i18n::tr_static!("common-weekday-letter-5"), folio_i18n::tr_static!("common-weekday-letter-6"), folio_i18n::tr_static!("common-weekday-letter-7")];
                let first = self.input.week_start % 7;
                let chips = div().flex().gap(px(5.)).children((0..7u32).map(move |i| (i + first) % 7).map(|wd| {
                    let on = r.weekdays.contains(&wd);
                    let hover = t.border_strong;
                    folio_ui::tap(("fs-wd", wd as usize))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(32.))
                        .h(px(30.))
                        .rounded(t.radius_full)
                        .border_1()
                        .border_color(if on { t.accent } else { t.border })
                        .bg(if on { t.accent } else { t.bg_content })
                        .text_size(t.text_sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if on { t.on_accent } else { t.text_secondary })
                        .cursor_pointer()
                        .when(!on, |d| d.hover(move |s| s.border_color(hover)))
                        .tooltip(Tooltip::text(capitalize(weekdays()[wd as usize])))
                        .child(letters[wd as usize])
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_custom(cx, |r, _| toggle_weekday(r, wd))))
                }));
                panel = panel.child(slide_in(cr().child(lbl(tr!("cal-sheet-days"))).child(chips), "fs-wk-in", t, Edge::Top, px(4.), t.motion_base));
            }
            Freq::Monthly => {
                let (a, b) = month_mode_labels(day);
                let nth = matches!(r.month_day, MonthDay::NthWeekday(..));
                let row = cr()
                    .child(lbl(tr!("cal-sheet-every-month")))
                    .child(choice_pill("fs-mm-day", a, !nth, t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.edit_custom(cx, |r, _| r.month_day = MonthDay::SameDay)
                    })))
                    .child(choice_pill("fs-mm-nth", b, nth, t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.edit_custom(cx, |r, d| r.month_day = MonthDay::NthWeekday(nth_of(d), weekday(d)))
                    })));
                panel = panel.child(slide_in(row, "fs-mo-in", t, Edge::Top, px(4.), t.motion_base));
            }
            Freq::Yearly => {
                let (_, m, d) = civil_from_days(day);
                let row = cr().child(lbl(tr!("cal-sheet-every-year"))).child(div().text_size(t.text_sm).text_color(t.text_strong).child(tr!("cal-sheet-year-date", date = crate::clock::day_month(d as u32, m as u32))));
                panel = panel.child(slide_in(row, "fs-yr-in", t, Edge::Top, px(4.), t.motion_base));
            }
            Freq::Daily => {}
        }
        let end_sel = match r.ends {
            Ends::Never => 0,
            Ends::Until(_) => 1,
            Ends::Count(_) => 2,
        };
        let first = self.span.start_day;
        let ends = Segmented::new("fs-ends", vec![(tr!("cal-sheet-end-never").into(), None), (tr!("cal-sheet-end-on").into(), None), (tr!("cal-sheet-end-after").into(), None)], end_sel).on_select(
            Self::cb(cx, move |this, i: usize, _, cx| {
                this.edit_custom(cx, |r, _| {
                    r.ends = match (i, r.ends) {
                        (0, _) => Ends::Never,
                        (1, Ends::Until(d)) => Ends::Until(d),
                        (1, _) => Ends::Until(first + 90),
                        (_, Ends::Count(c)) => Ends::Count(c),
                        _ => Ends::Count(10),
                    }
                })
            }),
        );
        let mut end_row = cr().child(lbl(tr!("cal-sheet-ends"))).child(ends);
        match r.ends {
            Ends::Until(d) => {
                let open = self.pop.is_some_and(|p| p.kind == PopKind::UntilDate) && self.pop_presence.is_open();
                end_row = end_row.child(
                    field_button("fs-until", t, open, false)
                        .h(px(30.))
                        .bg(t.bg_content)
                        .child(Icon::new(IconName::Calendar).size(t.icon_sm).color(t.text_faint))
                        .child(date_label(d))
                        .child(probe(&self.anchors.until_date))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_pop(PopKind::UntilDate, cx))),
                );
            }
            Ends::Count(c) => {
                // The stepper and its word stay together when the row wraps.
                end_row = end_row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(stepper("fs-count", c, t, Self::cb(cx, |this, d: i32, _, cx| {
                            this.edit_custom(cx, |r, _| {
                                if let Ends::Count(c) = r.ends {
                                    r.ends = Ends::Count((c as i32 + d).clamp(1, 99) as u32);
                                }
                            })
                        })))
                        .child(div().text_size(t.text_sm).text_color(t.text_faint).child(tr!("cal-sheet-times", n = c))),
                );
            }
            Ends::Never => {}
        }
        panel = panel.child(end_row);
        let hint = first_time_hint(r, day);
        let summary = div()
            .flex()
            .items_start()
            .gap(t.space_2_5)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .bg(t.accent_faint)
            .border_1()
            .border_color(t.accent_border)
            .text_size(t.text_md)
            .text_color(t.text_strong)
            .child(div().mt(px(2.)).child(Icon::new(IconName::RefreshCw).size(t.icon_sm).color(t.accent)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(fade_in(div().child(r.summary(day)), replay_id("fs-sum", self.custom_epoch), t))
                    .children(hint.map(|h| div().mt(px(2.)).text_size(t.text_xs).text_color(t.text_faint).child(h))),
            );
        panel = panel.child(summary);
        slide_in(panel, replay_id("fs-cust-in", 0), t, Edge::Top, px(6.), t.motion_slow).into_any_element()
    }

    /// The chosen calendar keeps a single reminder (Outlook).
    fn one_alarm(&self) -> bool {
        self.input.one_alarm.contains(&self.calendar_id)
    }

    fn render_alarms(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let all_day = self.span.all_day;
        let one = self.one_alarm();
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.)).min_h(px(34.));
        if self.alarms.is_empty() {
            row = row.child(div().mr(t.space_1).text_size(t.text_md).text_color(t.text_faint).child(tr!("cal-sheet-no-alarm")));
        }
        for &v in &self.alarms {
            let label = alarm_label(v, all_day);
            let chip = div()
                .id(("fs-alarm", v as usize))
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_1)
                .h(px(28.))
                .pl(px(11.))
                .pr(px(6.))
                .rounded(t.radius_full)
                .bg(t.chip)
                .text_size(t.text_sm)
                .text_color(t.text_strong)
                .whitespace_nowrap()
                .child(label.clone())
                .child(
                    IconButton::new(("fs-alarm-x", v as usize), IconName::X)
                        .sm()
                        .tooltip(tr!("cal-sheet-remove-alarm", label = label.as_str()))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_alarm(v, cx))),
                );
            let el = if self.removing_alarm == Some(v) {
                leave(chip, ("fs-alarm-out", v as usize), t, Edge::Bottom, px(4.)).into_any_element()
            } else if self.fresh_alarm == Some(v) {
                pop_in(chip, ("fs-alarm-in", v as usize), t).into_any_element()
            } else {
                chip.into_any_element()
            };
            row = row.child(el);
        }
        if one && !self.alarms.is_empty() {
            // Outlook keeps one reminder: no second chip; with more (the calendar was changed), only the first stays.
            let note = if self.alarms.len() > 1 { tr!("cal-sheet-outlook-first") } else { tr!("cal-sheet-outlook-one") };
            let note = div().text_size(t.text_xs).text_color(t.text_faint).child(note);
            return row.child(fade_in(note, ("fs-alarm-one", self.alarms.len()), t)).into_any_element();
        }
        let open = self.pop.is_some_and(|p| p.kind == PopKind::Alarm) && self.pop_presence.is_open();
        let add = div()
            .relative()
            .child(
                Pill::new("fs-alarm-add", if self.alarms.is_empty() { tr!("cal-sheet-add-alarm") } else { tr!("cal-sheet-add-another") })
                    .leading(Icon::new(IconName::Plus).size(t.icon_xs).color(if open { t.accent_text } else { t.text_muted }))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_pop(PopKind::Alarm, cx))),
            )
            .child(probe(&self.anchors.alarm));
        row.child(add).into_any_element()
    }

    fn render_calendars(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.input.calendars.is_empty() {
            return div().h(px(34.)).flex().items_center().text_size(t.text_sm).text_color(t.text_faint).child(tr!("cal-sheet-no-calendars")).into_any_element();
        }
        div()
            .flex()
            .flex_wrap()
            .gap(t.space_1_5)
            .min_h(px(34.))
            .items_center()
            .children(self.input.calendars.iter().enumerate().map(|(i, c)| {
                let on = c.id == self.calendar_id;
                let col = cal_color(t, &c.color);
                let hover = t.surface_hover;
                let id = c.id.clone();
                folio_ui::tap(("fs-cal", i))
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .h(px(28.))
                    .px(t.space_2_5)
                    .rounded(t.radius_full)
                    .text_size(t.text_sm)
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { mix(col, t.surface_raised, 0.5) } else { t.border })
                    .bg(if on { mix(col, t.surface_raised, 0.16) } else { t.surface_raised })
                    .text_color(if on { t.text_strong } else { t.text_muted })
                    .when(!on, |d| d.hover(move |s| s.bg(hover)))
                    .child(div().size(t.space_2).rounded(t.radius_full).bg(col))
                    .child(c.name.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.calendar_id = id.clone();
                        cx.notify();
                    }))
            }))
            .into_any_element()
    }

    fn render_meeting(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let saved = !self.is_new();
        let has = saved && self.input.has_meeting;
        let (title, detail) = if !saved {
            (tr!("cal-sheet-meet-create"), tr!("cal-sheet-meet-save-first"))
        } else if has {
            (tr!("cal-sheet-meet-open"), tr!("cal-sheet-meet-open-detail"))
        } else {
            (tr!("cal-sheet-meet-create"), tr!("cal-sheet-meet-create-detail"))
        };
        let hover = t.surface_hover;
        let card = folio_ui::tap("fs-meet")
            .flex()
            .items_center()
            .gap(t.space_3)
            .w_full()
            .px(t.space_3_5)
            .py(px(11.))
            .rounded(t.radius_lg)
            .border_1()
            .when(!has, |d| d.border_dashed())
            .border_color(if has { t.accent_border } else { t.border_strong })
            .when(has, |d| d.bg(t.accent_faint))
            .when(!saved, |d| d.opacity(0.55))
            .when(saved, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(30.))
                    .rounded(t.radius_md)
                    .bg(t.accent_soft)
                    .child(Icon::new(if has { IconName::FileText } else { IconName::Video }).size(t.icon_md).color(t.accent)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail)),
            )
            .when(saved, |d| d.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.meeting(cx))));
        card.into_any_element()
    }

    fn render_footer(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.confirm_discard {
            let row = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(Icon::new(IconName::CircleAlert).size(t.icon_md).color(t.warning))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(tr!("cal-sheet-discard-title")))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(if self.is_new() {
                            tr!("cal-sheet-discard-new")
                        } else {
                            tr!("cal-sheet-discard-edit")
                        })),
                )
                .child(Button::new("fs-keep", tr!("cal-sheet-keep-editing")).outline().on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.confirm_discard = false;
                    let h = this.title.focus_handle(cx);
                    window.focus(&h, cx);
                    cx.notify();
                })))
                .child(Button::new("fs-drop", tr!("cal-sheet-discard")).danger().on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(SheetEvent::Close))));
            return slide_in(row, replay_id("fs-discard-in", self.discard_epoch), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element();
        }
        let delete = self.input.id.as_ref().map(|_| {
            let b = if self.arm_delete {
                Button::new("fs-del", tr!("cal-sheet-delete-confirm")).danger().icon(IconName::Trash2)
            } else {
                Button::new("fs-del", tr!("common-delete")).outline().icon(IconName::Trash2)
            };
            b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.delete(cx)))
        });
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(t.space_2)
            .children(delete)
            .child(div().flex_1())
            // (no keyboard on a phone, and no room)
            .children(t.phone.is_none().then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .mr(t.space_2)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Kbd::new(crate::wording::shortcut("Mod+Intro")))
                    .child(tr!("cal-sheet-saves-hint"))
            }))
            .child(Button::new("fs-cancel", tr!("common-cancel")).outline().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.try_close(cx))))
            .child(Button::new("fs-save", tr!("common-save")).primary().on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.save(window, cx))))
            .into_any_element()
    }

    fn subtitle(&self) -> String {
        // the calendar chosen now: an account's says where the event goes
        let service = self.input.services.iter().find(|(id, _)| *id == self.calendar_id).map(|(_, s)| s.clone());
        if self.is_new() {
            return match service {
                Some(svc) => tr!("cal-sheet-subtitle-new-svc", service = svc.as_str()),
                None => tr!("cal-sheet-subtitle-own"),
            };
        }
        if let Some(occ) = self.input.occurrence {
            let rep = Rep::of(self.input.data.rrule.as_deref(), self.initial_span.start_day);
            return tr!("cal-sheet-subtitle-occurrence", rep = rep.label(self.initial_span.start_day), day = day_short(occ.day));
        }
        let cal = self.input.calendars.iter().find(|c| c.id == self.calendar_id).map(|c| c.name.clone()).unwrap_or_else(|| tr!("cal-sheet-event"));
        match service {
            Some(svc) => tr!("cal-sheet-subtitle-svc", cal = cal.as_str(), service = svc.as_str(), day = day_title(self.initial_span.start_day)),
            None => tr!("cal-sheet-subtitle-cal", cal = cal.as_str(), day = day_title(self.initial_span.start_day)),
        }
    }

    // ------------------------------------------------------------ popover contents

    fn render_pop(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pop = self.pop?;
        if !self.pop_presence.mounted() {
            return None;
        }
        let content = match pop.kind {
            PopKind::StartDate | PopKind::EndDate | PopKind::UntilDate => self.date_pop(pop, cx),
            PopKind::StartTime | PopKind::EndTime => self.time_pop(pop.kind, t, cx),
            PopKind::Repeat => self.repeat_menu(cx),
            PopKind::Alarm => self.alarm_menu(cx),
        };
        let b = self.anchors.of(pop.kind).get();
        let pos = point(b.left(), b.bottom() + px(6.));
        let epoch = self.pop_presence.epoch();
        let me = cx.entity().downgrade();
        let wrapper = div()
            .id("fs-pop")
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(content);
        let wrapper = if self.pop_presence.is_open() {
            pop_in(
                wrapper.on_mouse_down_out(move |_, _, cx| {
                    me.update(cx, |this, cx| this.close_pop(cx)).ok();
                }),
                replay_id("fs-pop-in", epoch),
                t,
            )
            .into_any_element()
        } else {
            leave(wrapper, replay_id("fs-pop-out", epoch), t, Edge::Bottom, px(6.)).into_any_element()
        };
        Some(
            deferred(anchored().position(pos).anchor(Anchor::TopLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(wrapper))
                .with_priority(3)
                .into_any_element(),
        )
    }

    fn date_pop(&self, pop: Pop, cx: &mut Context<Self>) -> AnyElement {
        let (y, m) = pop.view;
        let selected = match pop.kind {
            PopKind::StartDate => self.span.start_day,
            PopKind::EndDate => self.span.end_day,
            _ => match &self.rep {
                Rep::Custom(Repeat { ends: Ends::Until(d), .. }) => *d,
                _ => self.span.start_day,
            },
        };
        let today = crate::clock::Clock::now().today();
        let in_month = |day: i64| {
            let (yy, mm, dd) = civil_from_days(day);
            (yy == y && mm == m).then_some(dd)
        };
        let kind = pop.kind;
        let cal = MiniCalendar::new("fs-mini", y as i32, m)
            .week_start(self.input.week_start)
            .selected(in_month(selected))
            .today(in_month(today))
            .on_prev(cx.listener(|this, _: &ClickEvent, _, cx| this.shift_view(-1, cx)))
            .on_next(cx.listener(|this, _: &ClickEvent, _, cx| this.shift_view(1, cx)))
            .on_select(Self::cb(cx, move |this, d: u32, _, cx| {
                let dim = days_in_month(y, m);
                let day = days_from_civil(y, i64::from(m), i64::from(d.clamp(1, dim)));
                this.pick_date(kind, day, cx);
            }));
        Popover::new().width(px(260.)).padding(px(10.)).child(cal).into_any_element()
    }

    fn time_pop(&self, kind: PopKind, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = self.span;
        let cur = if kind == PopKind::StartTime { s.start_min } else { s.end_min };
        let rows = (0..1440 / TIME_STEP).map(|i| {
            let min = i * TIME_STEP;
            let on = min == cur;
            let note = (kind == PopKind::EndTime && s.end_day == s.start_day && min >= s.start_min)
                .then(|| duration_text(i64::from(min - s.start_min)));
            let hover = t.surface_raised_hover;
            div()
                .id(("fs-trow", i as usize))
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .h(px(TIME_ROW))
                .px(t.space_2_5)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(if on { t.text_strong } else { t.text })
                .when(on, |d| d.bg(t.accent_faint))
                .when(!on, |d| d.hover(move |st| st.bg(hover)))
                .cursor_pointer()
                .child(hm(min))
                .children(note.map(|n| div().text_size(t.text_xs).text_color(t.text_faint).child(n)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_time(kind, min, cx);
                    this.close_pop(cx);
                }))
        });
        let list = div()
            .id("fs-tlist")
            .track_scroll(&self.time_scroll)
            .flex()
            .flex_col()
            .max_h(px(TIME_LIST_H))
            .overflow_y_scroll()
            .child(div().flex().flex_col().flex_none().children(rows));
        Popover::new().width(px(178.)).padding(px(5.)).child(list).into_any_element()
    }

    fn repeat_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let day = self.rep_day();
        let custom = matches!(self.rep, Rep::Custom(_));
        let mut menu = Menu::new().width(px(280.));
        if let Rep::Advanced(_) = self.rep {
            menu = menu.entry(MenuItem::new(tr!("cal-sheet-rep-advanced")).id("fs-rep-adv").checked(true).disabled(true)).entry(MenuSeparator);
        }
        for (i, (p, label)) in Preset::menu(day).into_iter().enumerate() {
            let on = !custom && self.rep == Rep::Preset(p.clone());
            menu = menu.entry(
                MenuItem::new(label).id(("fs-rep-item", i)).checked(on).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_preset(p.clone(), cx))),
            );
        }
        menu = menu.entry(MenuSeparator).entry(
            MenuItem::new(tr!("cal-sheet-custom"))
                .id("fs-rep-custom")
                .icon(IconName::SlidersHorizontal)
                .checked(custom)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_custom(cx))),
        );
        menu.into_any_element()
    }

    fn alarm_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let all_day = self.span.all_day;
        let left = alarm_choices(all_day, &self.alarms);
        let mut menu = Menu::new().width(px(220.));
        if !self.alarms.is_empty() {
            menu = menu
                .entry(MenuItem::new(tr!("cal-sheet-no-alarm")).id("fs-al-none").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.add_alarm(None, cx))))
                .entry(MenuSeparator);
        }
        if left.is_empty() {
            menu = menu.entry(MenuLabel::new(tr!("cal-sheet-all-reminders")));
        }
        for v in left {
            menu = menu.entry(
                MenuItem::new(alarm_label(v, all_day))
                    .id(("fs-al", v as usize))
                    .icon(IconName::Bell)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.add_alarm(Some(v), cx))),
            );
        }
        menu.into_any_element()
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl Render for EventSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.want_focus {
            self.want_focus = false;
            let title = self.title.clone();
            let new = self.is_new();
            title.update(cx, |f, cx| {
                f.focus(window, cx);
                if new {
                    f.select_all(cx);
                }
            });
        }
        if !self.pop_presence.mounted() && self.pop.is_some() {
            self.pop = None;
        }

        let title_error = self.title_error.then(|| {
            slide_in(
                div().mt(t.space_1_5).text_size(t.text_sm).text_color(t.danger_text).child(tr!("cal-sheet-title-needed")),
                replay_id("fs-title-err", self.error_epoch),
                &t,
                Edge::Top,
                px(4.),
                t.motion_base,
            )
        });
        let title = div()
            .flex()
            .flex_col()
            // The field shakes and turns red by itself (`TextArea::fail`).
            .child(div().font_family(t.title_family()).text_size(t.text_lg).child(self.title.clone()))
            .children(title_error);

        let all_day = Switch::new("fs-allday", self.span.all_day).on_change(Self::cb(cx, |this, on: bool, window, cx| {
            this.toggle_all_day(on, cx);
            // A time field that was focused is gone now: keep the keyboard in the sheet (Esc, save).
            window.focus(&this.focus, cx);
        }));
        let (start, end) = self.render_times(&t, cx);
        let grid = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(form_row(tr!("cal-sheet-row-all-day"), &t, div().h(px(34.)).flex().items_center().child(all_day)))
            .child(form_row(tr!("cal-sheet-row-start"), &t, start))
            .child(form_row(tr!("cal-sheet-row-end"), &t, end))
            .child(form_row(
                tr!("cal-sheet-row-repeat"),
                &t,
                match self.input.repeat_note {
                    Some(note) => div().flex_1().min_w_0().min_h(px(34.)).flex().items_center().text_size(t.text_sm).text_color(t.text_muted).child(note).into_any_element(),
                    None => self.render_repeat(&t, cx),
                },
            ))
            .child(form_row(tr!("cal-sheet-row-alarms"), &t, self.render_alarms(&t, cx)))
            .child(form_row(tr!("cal-sheet-row-location"), &t, div().text_size(t.text_md).child(self.location.clone())))
            .child(form_row(tr!("cal-sheet-row-notes"), &t, div().text_size(t.text_md).child(self.notes.clone())))
            .child(form_row(tr!("cal-sheet-row-calendar"), &t, self.render_calendars(&t, cx)));

        let body = div().flex().flex_col().flex_none().gap(t.space_4).pb(t.space_2).child(title).child(grid).when(self.input.offer_meeting, |d| d.child(self.render_meeting(&t, cx)));
        // The card has no scroll of its own: the body scrolls inside a height that fits the window.
        let max_h = (f32::from(window.viewport_size().height) - 230.).max(220.);
        let scroll = div()
            .id("fs-scroll")
            .track_scroll(&self.body_scroll)
            .flex()
            .flex_col()
            .max_h(px(max_h))
            .overflow_y_scroll()
            .pr(t.space_1)
            .child(body);

        let dlg = Dialog::new(if self.is_new() { tr!("cal-sheet-new-event") } else { tr!("cal-sheet-edit-event") })
            .subtitle(self.subtitle())
            .icon(IconName::Calendar, false)
            .layer(true)
            .leaving(self.leaving)
            .epoch(self.epoch)
            .width(px(520.))
            .side(t.space_2, t.space_2)
            .on_backdrop_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                // The press that closed a popover is not also a «Cancelar».
                if this.pop_closed.is_some_and(|(_, at)| at.elapsed() < REOPEN_GUARD) {
                    return;
                }
                this.try_close(cx);
            }))
            .child(scroll)
            .action(self.render_footer(&t, cx));

        let pop = self.render_pop(&t, cx);
        div()
            .id("cal-event-sheet")
            .key_context("EventSheet")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .w(relative(1.))
            .child(dlg)
            .children(pop)
    }
}

// ------------------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    const D: i64 = 20_797; // 2026-12-10, a Thursday

    fn timed(sd: i64, sm: u32, ed: i64, em: u32) -> Span {
        Span { all_day: false, start_day: sd, end_day: ed, start_min: sm, end_min: em }
    }

    #[test]
    fn cal_sheet_reference_day() {
        assert_eq!(civil_from_days(D), (2026, 12, 10));
        assert_eq!(weekday(D), 3);
    }

    #[test]
    fn cal_sheet_duration_texts() {
        assert_eq!(duration_text(60), "1 h");
        assert_eq!(duration_text(45), "45 min");
        assert_eq!(duration_text(90), "1 h 30 min");
        assert_eq!(duration_text(0), "0 min");
        assert_eq!(duration_text(1440), "1 día");
        assert_eq!(duration_text(2 * 1440 + 120), "2 días 2 h");
        assert_eq!(timed(D, 900, D, 960).duration_label(), "1 h");
        assert_eq!(timed(D, 900, D, 945).duration_label(), "45 min");
        // backwards: nothing
        assert_eq!(timed(D, 900, D, 840).duration_label(), "");
        let mut s = timed(D, 900, D, 960);
        s.set_all_day(true);
        assert_eq!(s.duration_label(), "");
        s.set_end(D + 1, 0);
        assert_eq!(s.duration_label(), "2 días");
    }

    #[test]
    fn cal_sheet_moving_the_start_keeps_the_duration() {
        let mut s = timed(D, 900, D, 960);
        s.set_start(D, 1000);
        assert_eq!((s.end_day, s.end_min), (D, 1060));
        // across midnight
        s.set_start(D, 23 * 60 + 30);
        assert_eq!((s.end_day, s.end_min), (D + 1, 30));
        // another day
        s.set_start(D + 3, 600);
        assert_eq!((s.start_day, s.end_day, s.end_min), (D + 3, D + 3, 660));
        // the end alone
        s.set_end(D + 3, 615);
        assert_eq!(s.end().minutes_since(s.start()), 15);
        s.set_end(D + 2, 615);
        assert!(s.invalid());
        assert_eq!(s.fixed().end(), s.start().plus_minutes(60));
        // all day: days move together
        let mut a = Span { all_day: true, start_day: D, end_day: D + 2, start_min: 540, end_min: 600 };
        a.set_start(D + 5, 0);
        assert_eq!((a.start_day, a.end_day), (D + 5, D + 7));
        a.set_end(D + 4, 0);
        assert!(a.invalid());
        assert_eq!(a.fixed().end_day, D + 5);
    }

    #[test]
    fn cal_sheet_all_day_round_trips() {
        let off = |_: i64| 0;
        // one all-day event on the 10th: «10 → 10» on screen, exclusive in the data
        let d = ItemData::new("x", When::Date(D), Some(When::Date(D + 1)));
        let s = Span::from_data(&d, &off);
        assert!(s.all_day && s.start_day == D && s.end_day == D);
        assert_eq!(s.to_when(), (When::Date(D), Some(When::Date(D + 1))));
        // back to timed from a date: 09:00–10:00
        let mut t = s;
        t.set_all_day(false);
        assert_eq!((t.start_min, t.end_day, t.end_min), (540, D, 600));
        assert_eq!(t.to_when(), (When::Floating(Wall::new(D, 540)), Some(When::Floating(Wall::new(D, 600)))));
        // a timed event keeps its hours through all day and back
        let mut u = timed(D, 900, D, 960);
        u.set_all_day(true);
        assert_eq!(u.to_when(), (When::Date(D), Some(When::Date(D + 1))));
        u.set_all_day(false);
        assert_eq!(u, timed(D, 900, D, 960));
        // an end at midnight is the day before, and comes back
        let mut n = timed(D, 22 * 60, D + 1, 0);
        n.set_all_day(true);
        assert_eq!(n.end_day, D);
        n.set_all_day(false);
        assert_eq!(n, timed(D, 22 * 60, D + 1, 0));
        // a date item without an end is one day; a timed one without an end lasts an hour
        assert_eq!(Span::from_data(&ItemData::new("x", When::Date(D), None), &off).end_day, D);
        let f = Span::from_data(&ItemData::new("x", When::Floating(Wall::new(D, 600)), None), &off);
        assert_eq!(f.end(), Wall::new(D, 660));
        // multi-day all day
        let m = Span::from_data(&ItemData::new("x", When::Date(D), Some(When::Date(D + 3))), &off);
        assert_eq!((m.start_day, m.end_day), (D, D + 2));
        // an instant is read with the offset
        let i = Span::from_data(&ItemData::new("x", When::Instant(Wall::new(D, 600).to_ms()), None), &|_| 3_600_000);
        assert_eq!(i.start(), Wall::new(D, 660));
    }

    #[test]
    fn cal_sheet_alarms() {
        assert_eq!(normalize_alarms(vec![30, 10, 30, 0]), vec![0, 10, 30]);
        assert_eq!(alarms_for_all_day(&[10, 60, 1440, 2880]), vec![0, 1440]);
        assert_eq!(alarm_choices(false, &[10, 0]), vec![5, 15, 30, 60, 1440]);
        assert_eq!(alarm_choices(true, &[0]), vec![1440]);
        assert!(alarm_choices(true, &[0, 1440]).is_empty());
        assert_eq!(alarm_label(0, false), "A la hora");
        assert_eq!(alarm_label(10, false), "10 min antes");
        assert_eq!(alarm_label(60, false), "1 h antes");
        assert_eq!(alarm_label(90, false), "90 min antes");
        assert_eq!(alarm_label(1440, false), "1 día antes");
        assert_eq!(alarm_label(2880, false), "2 días antes");
        assert_eq!(alarm_label(0, true), "El mismo día");
        assert_eq!(alarm_label(1440, true), "1 día antes");
    }

    #[test]
    fn cal_sheet_typed_times() {
        assert_eq!(parse_time("14:20"), Some(860));
        assert_eq!(parse_time(" 14.20 "), Some(860));
        assert_eq!(parse_time("14h20"), Some(860));
        assert_eq!(parse_time("14h"), Some(840));
        assert_eq!(parse_time("1420"), Some(860));
        assert_eq!(parse_time("920"), Some(560));
        assert_eq!(parse_time("9"), Some(540));
        assert_eq!(parse_time("09:05"), Some(545));
        assert_eq!(parse_time("9pm"), Some(21 * 60));
        assert_eq!(parse_time("12am"), Some(0));
        assert_eq!(parse_time("12 pm"), Some(720));
        assert_eq!(parse_time("0:00"), Some(0));
        assert_eq!(parse_time("23:59"), Some(1439));
        for bad in ["", "24:00", "12:60", "9:5", "abc", "13pm", "123456", ":30", "1:2:3"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn cal_sheet_repeat_helpers() {
        // 10 Dec 2026 is the second Thursday; the 31st is the last (fifth) Thursday
        assert_eq!(nth_of(D), 2);
        assert_eq!(nth_of(D + 21), -1);
        assert_eq!(month_mode_labels(D), ("el día 10".to_string(), "el segundo jueves".to_string()));
        assert_eq!(month_mode_labels(D + 21).1, "el último jueves");
        let mut r = default_custom(D);
        assert_eq!((r.freq, r.interval, r.weekdays.clone(), r.ends), (Freq::Weekly, 1, vec![3], Ends::Never));
        toggle_weekday(&mut r, 0);
        assert_eq!(r.weekdays, vec![0, 3]);
        toggle_weekday(&mut r, 3);
        toggle_weekday(&mut r, 0); // the last one stays
        assert_eq!(r.weekdays, vec![0]);
        assert_eq!(first_time_hint(&r, D).as_deref(), Some("La primera vez será el lun 14 dic."));
        toggle_weekday(&mut r, 3);
        assert_eq!(first_time_hint(&r, D), None);
        r.weekdays.clear();
        set_freq(&mut r, Freq::Monthly, D);
        assert!(r.weekdays.is_empty());
        set_freq(&mut r, Freq::Weekly, D);
        assert_eq!(r.weekdays, vec![3]);
        assert_eq!(unit_label(Freq::Weekly, 1), "semana");
        assert_eq!(unit_label(Freq::Monthly, 2), "meses");
        assert_eq!(date_label(D), "jue 10 dic 2026");
    }

    #[test]
    fn cal_sheet_rule_change_is_only_what_the_user_changed() {
        assert_eq!(rule_to_save(Some("FREQ=WEEKLY;BYDAY=TH"), None), (Some("FREQ=WEEKLY;BYDAY=TH".into()), false));
        assert_eq!(rule_to_save(Some("FREQ=WEEKLY;BYDAY=TH"), Some(Some("FREQ=WEEKLY;BYDAY=TH".into()))).1, false);
        assert_eq!(rule_to_save(Some("FREQ=WEEKLY"), Some(None)), (None, true));
        assert_eq!(rule_to_save(None, Some(Some("FREQ=DAILY".into()))), (Some("FREQ=DAILY".into()), true));
        assert_eq!(rule_to_save(None, None), (None, false));
        // an advanced rule is stored back unchanged
        assert_eq!(Rep::Advanced("FREQ=HOURLY".into()).rule(D), Some("FREQ=HOURLY".into()));
    }
}
