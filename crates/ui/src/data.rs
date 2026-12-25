//! Data and media widgets: things that are always running or come from
//! integrations. Media player, meeting recording, mini calendar, events, quick
//! capture, integrations, issues and sync status.
//!
//! Everything here is stateless: data comes in through builder methods and
//! clicks go out through `on_click`-style callbacks.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::*, transparent_black,
};

use crate::interact::{Feel, Handler, interactive, alive, lively};
use crate::motion::{blend, glided_bool, tween_bool};
use crate::primitives::{Button, ButtonVariant, ControlSize, IconButton, Pill, ProgressBar, StatusChip, StatusDot, Tone};
use crate::{Icon, IconName, Tokens, mix, tokens};

type ClickHandler = Handler;
type DayHandler = Rc<dyn Fn(u32, &mut Window, &mut App)>;

// ---------------------------------------------------------------------------
// Private helpers
// ---------------------------------------------------------------------------

/// Child id derived from a parent id.
fn sub(id: &ElementId, name: &str) -> ElementId {
    ElementId::from((id.clone(), SharedString::from(name.to_string())))
}

/// Forward an optional shared handler to a builder's `on_click`.
fn forward(h: &Option<ClickHandler>) -> Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static> {
    h.clone().map(|h| move |e: &ClickEvent, w: &mut Window, cx: &mut App| h(e, w, cx))
}

/// Small icon button; dimmed and inert when there is no handler.
fn icon_button(id: ElementId, name: IconName, h: &Option<ClickHandler>) -> IconButton {
    let b = IconButton::new(id, name).sm().disabled(h.is_none());
    match forward(h) {
        Some(f) => b.on_click(f),
        None => b,
    }
}

/// Seconds as `m:ss`, or `h:mm:ss` from one hour on.
pub fn format_clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

// ---------------------------------------------------------------------------
// MediaPlayer
// ---------------------------------------------------------------------------

/// Playback state of the [`MediaPlayer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackState {
    Playing,
    Paused,
    /// Nothing is playing: the player renders as an empty, collapsed element.
    Stopped,
}

/// Compact media card for the sidebar foot, or a thin bar with `.wide(true)`.
#[derive(IntoElement)]
pub struct MediaPlayer {
    id: ElementId,
    title: SharedString,
    artist: Option<SharedString>,
    source: Option<SharedString>,
    state: PlaybackState,
    artwork: Option<AnyElement>,
    elapsed: u64,
    duration: Option<u64>,
    wide: bool,
    on_prev: Option<ClickHandler>,
    on_play_pause: Option<ClickHandler>,
    on_next: Option<ClickHandler>,
}

impl MediaPlayer {
    /// A player for the track `title`; state defaults to playing.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            artist: None,
            source: None,
            state: PlaybackState::Playing,
            artwork: None,
            elapsed: 0,
            duration: None,
            wide: false,
            on_prev: None,
            on_play_pause: None,
            on_next: None,
        }
    }
    /// Artist name, shown before the source.
    pub fn artist(mut self, v: impl Into<SharedString>) -> Self {
        self.artist = Some(v.into());
        self
    }
    /// Free-text source label (Spotify, YouTube Music, system media).
    pub fn source(mut self, v: impl Into<SharedString>) -> Self {
        self.source = Some(v.into());
        self
    }
    /// Playing, paused or stopped.
    pub fn state(mut self, v: PlaybackState) -> Self {
        self.state = v;
        self
    }
    /// Custom artwork element; a placeholder with a music icon is used otherwise.
    pub fn artwork(mut self, v: impl IntoElement) -> Self {
        self.artwork = Some(v.into_any_element());
        self
    }
    /// Elapsed seconds and, when known, total duration (drives the progress bar).
    pub fn position(mut self, elapsed: u64, duration: Option<u64>) -> Self {
        self.elapsed = elapsed;
        self.duration = duration;
        self
    }
    /// Lay out as a thin horizontal bar for the bottom of the window.
    pub fn wide(mut self, v: bool) -> Self {
        self.wide = v;
        self
    }
    /// Called when "previous" is pressed.
    pub fn on_prev(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_prev = Some(Rc::new(f));
        self
    }
    /// Called when play/pause is pressed.
    pub fn on_play_pause(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_play_pause = Some(Rc::new(f));
        self
    }
    /// Called when "next" is pressed.
    pub fn on_next(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_next = Some(Rc::new(f));
        self
    }
}

/// Play/pause button: both glyphs stacked, cross-fading (and scaling a little) on change.
fn play_pause(id: ElementId, playing: bool, t: &Tokens, h: &Option<ClickHandler>, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let v = glided_bool(sub(&id, "fade"), t, playing, t.motion_base, 0., window, cx).clamp(0., 1.);
    let el = div()
        .id(id)
        .size(t.control_sm)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius_sm);
    let (el, live) = alive(el, t, h.is_none(), h.clone(), Feel::neutral(t), window, cx);
    let layer = |name: IconName, o: f32| {
        let icon = Icon::new(name).size(t.icon_sm).color(t.text_strong).opacity(o).scale((0.8 + 0.2 * o) * (1. - 0.12 * live.press));
        div().absolute().size_full().flex().items_center().justify_center().child(icon)
    };
    el.child(div().relative().size(t.icon_sm).flex_none().child(layer(IconName::Play, 1. - v)).child(layer(IconName::Pause, v)))
}

impl RenderOnce for MediaPlayer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.state == PlaybackState::Stopped {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        let playing = self.state == PlaybackState::Playing;

        let art_size = if self.wide { t.control_md } else { t.artwork_size };
        let artwork = self.artwork.unwrap_or_else(|| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(mix(t.accent, t.surface_sunken, 0.30))
                .child(Icon::new(IconName::Music).size(t.icon_md).color(t.accent))
                .into_any_element()
        });
        let art = div().size(art_size).flex_none().rounded(t.radius_sm).overflow_hidden().child(artwork);

        let meta = match (&self.artist, &self.source) {
            (Some(a), Some(s)) => Some(format!("{a} · {s}")),
            (Some(a), None) => Some(a.to_string()),
            (None, Some(s)) => Some(s.to_string()),
            _ => None,
        };
        let title_color = if playing { t.text_strong } else { t.text_secondary };
        let text = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(div().truncate().text_size(t.text_meta).text_color(title_color).child(self.title.clone()))
            .when_some(meta, |d, m| d.child(div().truncate().text_size(t.text_2xs).text_color(t.text_faint).child(m)));

        let prev = icon_button(sub(&self.id, "prev"), IconName::SkipBack, &self.on_prev);
        let next = icon_button(sub(&self.id, "next"), IconName::SkipForward, &self.on_next);
        let pp = play_pause(sub(&self.id, "pp"), playing, &t, &self.on_play_pause, window, cx);

        let fraction = match self.duration {
            Some(d) if d > 0 => self.elapsed as f32 / d as f32,
            _ => 0.,
        };
        let tone = if playing { Tone::Accent } else { Tone::Neutral };
        let bar = |id: ElementId| ProgressBar::new(fraction).tone(tone).animated(id);
        let time_text = |s: String| div().flex_none().text_size(t.text_2xs).text_color(t.text_faint).child(s);

        if self.wide {
            div()
                .id(self.id.clone())
                .w_full()
                .flex()
                .items_center()
                .gap(t.space_3)
                .px(t.space_3)
                .py(t.space_1_5)
                .bg(t.surface_sunken)
                .border_1()
                .border_color(t.border)
                .rounded(t.radius_lg)
                .child(art)
                .child(div().w(t.sidebar_width).flex_none().flex().child(text))
                .child(div().flex().items_center().gap(t.space_0_5).child(prev).child(pp).child(next))
                .child(time_text(format_clock(self.elapsed)))
                .child(div().flex_1().min_w_0().child(bar(sub(&self.id, "bar"))))
                .when_some(self.duration, |d, total| d.child(time_text(format_clock(total))))
                .into_any_element()
        } else {
            div()
                .id(self.id.clone())
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .p(t.space_2_5)
                .bg(t.surface_sunken)
                .border_1()
                .border_color(t.border)
                .rounded(t.radius_lg)
                .child(div().flex().items_center().gap(t.space_2_5).child(art).child(text))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_0_5)
                        .child(prev)
                        .child(pp)
                        .child(next)
                        .child(div().flex_1().min_w_0().px(t.space_1_5).child(bar(sub(&self.id, "bar"))))
                        .child(time_text(format_clock(self.elapsed))),
                )
                .into_any_element()
        }
    }
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

/// State of a meeting recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingState {
    Recording,
    Paused,
    /// Recording finished, transcript being produced.
    Transcribing,
}

/// The meeting-in-progress pill for the tab strip ("Reunión · 12:34").
#[derive(IntoElement)]
pub struct RecordingIndicator {
    id: ElementId,
    state: RecordingState,
    elapsed: u64,
    label: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl RecordingIndicator {
    /// A pill in `state` showing `elapsed` seconds.
    pub fn new(id: impl Into<ElementId>, state: RecordingState, elapsed: u64) -> Self {
        Self { id: id.into(), state, elapsed, label: None, on_click: None }
    }
    /// Replace the leading word ("Reunión").
    pub fn label(mut self, v: impl Into<SharedString>) -> Self {
        self.label = Some(v.into());
        self
    }
    /// Called when the pill is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for RecordingIndicator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let clock = format_clock(self.elapsed);
        let pill = match self.state {
            RecordingState::Recording => {
                Pill::new(self.id, format!("{} · {clock}", self.label.clone().unwrap_or_else(|| folio_i18n::tr!("ui-recording-meeting").into()))).tone(Tone::Danger).pulsing(true)
            }
            RecordingState::Paused => Pill::new(self.id, folio_i18n::tr!("ui-recording-paused-pill", clock = clock.as_str()))
                .tone(Tone::Danger)
                .leading(Icon::new(IconName::Pause).size(t.icon_xs).color(t.danger_text)),
            RecordingState::Transcribing => Pill::new(self.id, folio_i18n::tr!("ui-recording-transcribing-pill"))
                .leading(Icon::new(IconName::LoaderCircle).size(t.icon_xs).color(t.info).spin(true)),
        };
        match forward(&self.on_click) {
            Some(f) => pill.on_click(f),
            None => pill,
        }
    }
}

/// Larger bar for the active meeting: title, time, level meter, pause and stop.
#[derive(IntoElement)]
pub struct MeetingBar {
    id: ElementId,
    title: SharedString,
    state: RecordingState,
    elapsed: u64,
    level: f32,
    on_pause: Option<ClickHandler>,
    on_stop: Option<ClickHandler>,
}

impl MeetingBar {
    /// A bar for the meeting `title`, recording, at 0 s.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            state: RecordingState::Recording,
            elapsed: 0,
            level: 0.,
            on_pause: None,
            on_stop: None,
        }
    }
    /// Recording, paused or transcribing.
    pub fn state(mut self, v: RecordingState) -> Self {
        self.state = v;
        self
    }
    /// Elapsed seconds.
    pub fn elapsed(mut self, secs: u64) -> Self {
        self.elapsed = secs;
        self
    }
    /// Input level, 0.0 to 1.0.
    pub fn level(mut self, v: f32) -> Self {
        self.level = v.clamp(0., 1.);
        self
    }
    /// Called on pause / resume.
    pub fn on_pause(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_pause = Some(Rc::new(f));
        self
    }
    /// Called on stop.
    pub fn on_stop(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_stop = Some(Rc::new(f));
        self
    }
}

/// Number of bars in the level meter.
const METER_BARS: usize = 18;

impl RenderOnce for MeetingBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let recording = self.state == RecordingState::Recording;
        let lit = if recording { (self.level * METER_BARS as f32).round() as usize } else { 0 };
        let meter = div().h(t.icon_lg).flex().items_center().gap(t.space_0_5).children((0..METER_BARS).map(|i| {
            // Fixed wobble so the bars look like a voice, not a ramp.
            let shape = 0.35 + 0.65 * (((i * 7 + 3) % 5) as f32 / 4.);
            let (full, w, r) = (t.icon_lg, t.space_0_5, t.radius_full);
            let (off, on) = (t.border_strong, t.danger);
            // Lit bars grow to their full height and take the danger colour; both glide.
            tween_bool(div().w(w).rounded(r), sub(&self.id, &format!("bar{i}")), &t, i < lit, t.motion_fast, 0., move |d, v| {
                let v = v.clamp(0., 1.);
                d.h(full * (shape * (0.6 + 0.4 * v))).bg(blend(off, on, v))
            })
        }));
        let (status, dot): (String, AnyElement) = match self.state {
            RecordingState::Recording => (folio_i18n::tr!("ui-recording-recording"), StatusDot::new(Tone::Danger).pulsing(true).into_any_element()),
            RecordingState::Paused => {
                (folio_i18n::tr!("ui-recording-paused"), Icon::new(IconName::Pause).size(t.icon_xs).color(t.warning).into_any_element())
            }
            RecordingState::Transcribing => (
                folio_i18n::tr!("ui-recording-transcribing"),
                Icon::new(IconName::LoaderCircle).size(t.icon_xs).color(t.info).spin(true).into_any_element(),
            ),
        };
        let actions = (self.state != RecordingState::Transcribing).then(|| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .child({
                    let b = Button::new(sub(&self.id, "pause"), if recording { folio_i18n::tr!("ui-recording-pause") } else { folio_i18n::tr!("ui-recording-resume") })
                        .sm()
                        .icon(if recording { IconName::Pause } else { IconName::Play })
                        .disabled(self.on_pause.is_none());
                    match forward(&self.on_pause) {
                        Some(f) => b.on_click(f),
                        None => b,
                    }
                })
                .child({
                    let b = Button::new(sub(&self.id, "stop"), folio_i18n::tr!("ui-recording-stop"))
                        .sm()
                        .variant(ButtonVariant::Danger)
                        .icon(IconName::Square)
                        .disabled(self.on_stop.is_none());
                    match forward(&self.on_stop) {
                        Some(f) => b.on_click(f),
                        None => b,
                    }
                })
        });
        div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_4)
            .px(t.space_4)
            .py(t.space_3)
            .bg(t.surface)
            .border_1()
            .border_color(if recording { t.danger_border } else { t.border })
            .rounded(t.radius_lg)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().truncate().text_size(t.text_md).text_color(t.text_strong).child(self.title.clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_muted)
                            .child(dot)
                            .child(format!("{status} · {}", format_clock(self.elapsed))),
                    ),
            )
            .child(meter)
            .children(actions)
    }
}

// ---------------------------------------------------------------------------
// MiniCalendar
// ---------------------------------------------------------------------------

/// `true` for Gregorian leap years.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in `month` (1-12) of `year`.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap_year(year) => 29,
        _ => 28,
    }
}

/// Weekday of the 1st of `month` (1-12), with Monday = 0 and Sunday = 6.
pub fn first_weekday(year: i32, month: u32) -> u32 {
    // Sakamoto's algorithm: 0 = Sunday.
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday_first = (y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + 1).rem_euclid(7) as u32;
    (sunday_first + 6) % 7
}

/// Month as weeks of seven cells, Monday first; `None` pads days outside the month.
pub fn month_grid(year: i32, month: u32) -> Vec<[Option<u32>; 7]> {
    month_grid_from(year, month, 0)
}

/// Month as weeks of seven cells, the week starting on `first` (0 Monday, 5 Saturday, 6 Sunday).
pub fn month_grid_from(year: i32, month: u32, first: u32) -> Vec<[Option<u32>; 7]> {
    let offset = ((first_weekday(year, month) + 7 - first % 7) % 7) as usize;
    let days = days_in_month(year, month) as usize;
    let rows = (offset + days).div_ceil(7);
    let mut grid = vec![[None; 7]; rows];
    for d in 0..days {
        let slot = offset + d;
        grid[slot / 7][slot % 7] = Some(d as u32 + 1);
    }
    grid
}

/// Spanish month name for `month` (1-12).
pub fn month_name_es(month: u32) -> &'static str {
    const IDS: [&str; 12] = [
        "ui-month-1",
        "ui-month-2",
        "ui-month-3",
        "ui-month-4",
        "ui-month-5",
        "ui-month-6",
        "ui-month-7",
        "ui-month-8",
        "ui-month-9",
        "ui-month-10",
        "ui-month-11",
        "ui-month-12",
    ];
    folio_i18n::tr_static(IDS[(month.clamp(1, 12) - 1) as usize])
}

const WEEKDAY_INITIALS: [&str; 7] = [
    "common-weekday-letter-1",
    "common-weekday-letter-2",
    "common-weekday-letter-3",
    "common-weekday-letter-4",
    "common-weekday-letter-5",
    "common-weekday-letter-6",
    "common-weekday-letter-7",
];

/// The weekday initial in column `col` of a week that starts on `first` (0 Monday, 5 Saturday, 6 Sunday).
fn weekday_initial(col: usize, first: u32) -> &'static str {
    folio_i18n::tr_static(WEEKDAY_INITIALS[(col + (first % 7) as usize) % 7])
}

/// Month grid with Spanish header, previous/next buttons and event dots.
#[derive(IntoElement)]
pub struct MiniCalendar {
    id: ElementId,
    year: i32,
    month: u32,
    selected: Option<u32>,
    today: Option<u32>,
    event_days: Vec<u32>,
    note_days: Vec<u32>,
    week_start: u32,
    bare: bool,
    on_prev: Option<ClickHandler>,
    on_next: Option<ClickHandler>,
    on_select: Option<DayHandler>,
}

impl MiniCalendar {
    /// Calendar for `month` (1-12) of `year`.
    pub fn new(id: impl Into<ElementId>, year: i32, month: u32) -> Self {
        Self {
            id: id.into(),
            year,
            month: month.clamp(1, 12),
            selected: None,
            today: None,
            event_days: Vec::new(),
            note_days: Vec::new(),
            week_start: 0,
            bare: false,
            on_prev: None,
            on_next: None,
            on_select: None,
        }
    }
    /// Weekday the week starts on: 0 Monday (default), 5 Saturday, 6 Sunday.
    pub fn week_start(mut self, first: u32) -> Self {
        self.week_start = first % 7;
        self
    }
    /// Without its card (no fill, border or padding), to sit directly on the content. Off by default.
    pub fn bare(mut self, bare: bool) -> Self {
        self.bare = bare;
        self
    }
    /// Selected day of the month (accent fill).
    pub fn selected(mut self, day: Option<u32>) -> Self {
        self.selected = day;
        self
    }
    /// Today's day of the month, if it falls in this month (soft accent fill).
    pub fn today(mut self, day: Option<u32>) -> Self {
        self.today = day;
        self
    }
    /// Days that have events (small dot).
    pub fn event_days(mut self, days: impl IntoIterator<Item = u32>) -> Self {
        self.event_days = days.into_iter().collect();
        self
    }
    /// Days with something worth a quieter mark (edited notes): a small muted dot beside the event dot.
    pub fn note_days(mut self, days: impl IntoIterator<Item = u32>) -> Self {
        self.note_days = days.into_iter().collect();
        self
    }
    /// Called for the previous-month button.
    pub fn on_prev(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_prev = Some(Rc::new(f));
        self
    }
    /// Called for the next-month button.
    pub fn on_next(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_next = Some(Rc::new(f));
        self
    }
    /// Called with the day number when a day is clicked.
    pub fn on_select(mut self, f: impl Fn(u32, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for MiniCalendar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let header = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(Icon::new(IconName::Calendar).size(t.icon_lg).color(t.accent))
            .child(
                div()
                    .flex_1()
                    .text_size(t.text_lg)
                    .text_color(t.text_strong)
                    .child(format!("{} {}", month_name_es(self.month), self.year)),
            )
            .child(icon_button(sub(&self.id, "prev"), IconName::ChevronLeft, &self.on_prev))
            .child(icon_button(sub(&self.id, "next"), IconName::ChevronRight, &self.on_next));

        let weekdays = div().flex().children((0..7).map(|col| weekday_initial(col, self.week_start)).map(|w| {
            div()
                .flex_1()
                .h(t.control_sm)
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child(w)
        }));

        let rows = month_grid_from(self.year, self.month, self.week_start).into_iter().map(|week| {
            div().flex().children(week.into_iter().map(|cell| {
                let slot = div().flex_1().min_w_0().h(t.control_md).flex().items_center().justify_center();
                let Some(day) = cell else { return slot.into_any_element() };
                let selected = self.selected == Some(day);
                let is_today = self.today == Some(day);
                // Resting fill and text; the selected state fades in over it.
                let (base_bg, base_fg) = if is_today { (t.accent_soft, t.accent) } else { (t.accent.opacity(0.), t.text) };
                let (accent, on_accent) = (t.accent, t.on_accent);
                let has_event = self.event_days.contains(&day);
                let has_note = self.note_days.contains(&day);
                let dot = if selected { t.on_accent } else { t.accent };
                let note_dot = if selected { t.on_accent.opacity(0.6) } else { t.text_faint };
                let on_select = self.on_select.clone();
                let click: Option<ClickHandler> = on_select.map(|h| -> ClickHandler { Rc::new(move |_, w, cx| h(day, w, cx)) });
                let feel = if selected { Feel::none() } else { Feel::neutral(&t) };
                let el = div()
                    .id(sub(&self.id, &format!("d{day}")))
                    .relative()
                    // (its own size, or all the column when that is narrower)
                    .w_full()
                    .max_w(t.control_md)
                    .h(t.control_md)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(transparent_black())
                    .text_size(t.text_sm)
                    .when(selected || is_today, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(day.to_string())
                    .when(has_event || has_note, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(t.space_0_5)
                                .left_0()
                                .right_0()
                                .flex()
                                .justify_center()
                                .gap(t.space_0_5)
                                .when(has_event, |r| r.child(div().size(t.space_1).rounded(t.radius_full).bg(dot)))
                                .when(has_note, |r| r.child(div().size(t.space_1).rounded(t.radius_full).bg(note_dot))),
                        )
                    });
                let cell = interactive(el, &t, false, click, feel);
                let cell = tween_bool(cell, sub(&self.id, &format!("s{day}")), &t, selected, t.motion_base, 0., move |d, v| {
                    d.bg(blend(base_bg, accent, v)).text_color(blend(base_fg, on_accent, v))
                });
                slot.child(cell).into_any_element()
            }))
        });

        div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .when(!self.bare, |d| d.p(t.space_4).bg(t.surface).border_1().border_color(t.border_subtle).rounded(t.radius_lg))
            .child(header)
            .child(div().flex().flex_col().child(weekdays).children(rows))
    }
}

// ---------------------------------------------------------------------------
// EventCard
// ---------------------------------------------------------------------------

/// Colour of an event's vertical bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventTone {
    Accent,
    Violet,
    Info,
    Warning,
}

impl EventTone {
    fn color(self, t: &Tokens) -> Hsla {
        match self {
            EventTone::Accent => t.accent,
            EventTone::Violet => t.violet,
            EventTone::Info => t.info,
            EventTone::Warning => t.warning,
        }
    }
}

/// A meeting or event entry: coloured bar, title and time range.
#[derive(IntoElement)]
pub struct EventCard {
    id: ElementId,
    title: SharedString,
    time: SharedString,
    meta: Option<SharedString>,
    tone: EventTone,
    on_click: Option<ClickHandler>,
}

impl EventCard {
    /// An event with `title` and a time range such as "17:00 – 17:30".
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, time: impl Into<SharedString>) -> Self {
        Self { id: id.into(), title: title.into(), time: time.into(), meta: None, tone: EventTone::Accent, on_click: None }
    }
    /// Bar colour.
    pub fn tone(mut self, v: EventTone) -> Self {
        self.tone = v;
        self
    }
    /// Optional extra line (place, link, attendees).
    pub fn meta(mut self, v: impl Into<SharedString>) -> Self {
        self.meta = Some(v.into());
        self
    }
    /// Called when the card is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for EventCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let el = div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .gap(t.space_3)
            .px(t.space_3)
            .py(t.space_2_5)
            .bg(t.surface)
            .border_1()
            .border_color(t.border_subtle)
            .rounded(t.radius_md)
            .child(div().w(t.space_1).flex_none().self_stretch().rounded(t.radius_full).bg(self.tone.color(&t)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().truncate().text_size(t.text_sm).text_color(t.text_strong).child(self.title.clone()))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(self.time.clone()))
                    .when_some(self.meta.clone(), |d, m| {
                        d.child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(m))
                    }),
            );
        alive(el, &t, false, self.on_click, Feel::neutral(&t), window, cx).0
    }
}

// ---------------------------------------------------------------------------
// QuickCapture
// ---------------------------------------------------------------------------

/// Square tile with an icon and a label ("Nota", "Tarea", "Evento").
#[derive(IntoElement)]
pub struct QuickCaptureTile {
    id: ElementId,
    icon: IconName,
    label: SharedString,
    fill: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl QuickCaptureTile {
    /// A tile with `icon` and `label`.
    pub fn new(id: impl Into<ElementId>, icon: IconName, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon, label: label.into(), fill: false, disabled: false, on_click: None }
    }
    /// Dim the tile and ignore input (a capture kind that has no data behind it yet).
    pub fn disabled(mut self, v: bool) -> Self {
        self.disabled = v;
        self
    }
    /// Grow to share the row equally instead of using the fixed square size.
    pub fn fill(mut self, v: bool) -> Self {
        self.fill = v;
        self
    }
    /// Called when the tile is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for QuickCaptureTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let side = t.control_lg * 2.;
        let el = div()
            .id(self.id.clone())
            .h(side)
            .when(self.fill, |d| d.flex_1().min_w_0())
            .when(!self.fill, |d| d.w(side).flex_none())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.space_2)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border_subtle)
            .rounded(t.radius_md)
            .text_color(t.text_secondary);
        let feel = Feel { hover_fg: Some(t.text_strong), hover_border: Some(t.border), ..Feel::neutral(&t) };
        let (el, live) = alive(el, &t, self.disabled, self.on_click, feel, window, cx);
        let ink = blend(t.text_secondary, t.accent, live.hover);
        el.child(lively(Icon::new(self.icon).size(t.icon_xl).color(ink), self.icon, live)).child(div().text_size(t.text_xs).child(self.label.clone()))
    }
}

/// Row of three quick capture tiles: note, task, event.
#[derive(IntoElement)]
pub struct QuickCapture {
    id: ElementId,
    on_note: Option<ClickHandler>,
    on_task: Option<ClickHandler>,
    on_event: Option<ClickHandler>,
    event_disabled: bool,
}

impl QuickCapture {
    /// The standard row.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), on_note: None, on_task: None, on_event: None, event_disabled: false }
    }
    /// Dim the "Evento" tile and ignore input.
    pub fn event_disabled(mut self, v: bool) -> Self {
        self.event_disabled = v;
        self
    }
    /// Called for the "Nota" tile.
    pub fn on_note(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_note = Some(Rc::new(f));
        self
    }
    /// Called for the "Tarea" tile.
    pub fn on_task(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_task = Some(Rc::new(f));
        self
    }
    /// Called for the "Evento" tile.
    pub fn on_event(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_event = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for QuickCapture {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let tile = |name: &str, icon, label, h: Option<ClickHandler>, disabled: bool| {
            let mut tile = QuickCaptureTile::new(sub(&self.id, name), icon, label).fill(true).disabled(disabled);
            tile.on_click = h;
            tile
        };
        div()
            .w_full()
            .flex()
            .gap(t.space_2)
            .child(tile("note", IconName::FileText, folio_i18n::tr!("ui-quick-note"), self.on_note.clone(), false))
            .child(tile("task", IconName::CircleCheck, folio_i18n::tr!("ui-quick-task"), self.on_task.clone(), false))
            .child(tile("event", IconName::Calendar, folio_i18n::tr!("ui-quick-event"), self.on_event.clone(), self.event_disabled))
    }
}

// ---------------------------------------------------------------------------
// Integrations
// ---------------------------------------------------------------------------

/// Connection state of an integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegrationState {
    Connected,
    Disconnected,
    Error,
}

/// Row for the "Apps" tab: glyph, name, status and a chevron or connect button.
#[derive(IntoElement)]
pub struct IntegrationRow {
    id: ElementId,
    name: SharedString,
    letter: SharedString,
    color: Hsla,
    status: Option<SharedString>,
    state: IntegrationState,
    on_click: Option<ClickHandler>,
}

impl IntegrationRow {
    /// A row for the app `name`; the glyph is its first letter in `color`.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, color: Hsla) -> Self {
        let name: SharedString = name.into();
        let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        Self { id: id.into(), name, letter: letter.into(), color, status: None, state: IntegrationState::Connected, on_click: None }
    }
    /// Status line; a default per state is used otherwise.
    pub fn status(mut self, v: impl Into<SharedString>) -> Self {
        self.status = Some(v.into());
        self
    }
    /// Connected, disconnected or error.
    pub fn state(mut self, v: IntegrationState) -> Self {
        self.state = v;
        self
    }
    /// Called when the row (or its connect button) is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IntegrationRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let status = self.status.clone().unwrap_or_else(|| {
            match self.state {
                IntegrationState::Connected => folio_i18n::tr!("ui-integration-connected"),
                IntegrationState::Disconnected => folio_i18n::tr!("ui-integration-disconnected"),
                IntegrationState::Error => folio_i18n::tr!("ui-integration-error"),
            }
            .into()
        });
        let glyph = div()
            .size(t.glyph_size)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(t.radius_md)
            .bg(mix(self.color, t.surface, 0.20))
            .text_size(t.text_md)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(mix(self.color, t.text_strong, 0.55))
            .child(self.letter.clone());
        let status_line = div().flex().items_center().gap(t.space_1).text_size(t.text_xs).map(|d| match self.state {
            IntegrationState::Connected => d
                .text_color(t.text_muted)
                .child(StatusDot::new(Tone::Success))
                .child(status.clone()),
            IntegrationState::Disconnected => d.text_color(t.text_faint).child(status.clone()),
            IntegrationState::Error => d
                .text_color(t.danger_text)
                .child(Icon::new(IconName::CircleAlert).size(t.icon_xs).color(t.danger))
                .child(status.clone()),
        });
        let trailing: AnyElement = match self.state {
            IntegrationState::Disconnected => {
                Button::new(sub(&self.id, "connect"), folio_i18n::tr!("ui-integration-connect")).size(ControlSize::Sm).into_any_element()
            }
            _ => Icon::new(IconName::ChevronRight).size(t.icon_md).color(t.text_faint).into_any_element(),
        };
        let el = div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .p(t.space_2_5)
            .bg(t.surface)
            .border_1()
            .border_color(if self.state == IntegrationState::Error { t.danger_border } else { t.border_subtle })
            .rounded(t.radius_md)
            .child(glyph)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(t.text_md).text_color(t.text_strong).child(self.name.clone()))
                    .child(status_line),
            )
            .child(trailing);
        alive(el, &t, false, self.on_click, Feel::neutral(&t), window, cx).0
    }
}

/// Status of an issue in the tracker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueStatus {
    Todo,
    InProgress,
    Done,
    Blocked,
}

impl IssueStatus {
    fn label(self) -> &'static str {
        match self {
            IssueStatus::Todo => folio_i18n::tr_static!("ui-issue-todo"),
            IssueStatus::InProgress => folio_i18n::tr_static!("ui-issue-in-progress"),
            IssueStatus::Done => folio_i18n::tr_static!("ui-issue-done"),
            IssueStatus::Blocked => folio_i18n::tr_static!("ui-issue-blocked"),
        }
    }
    fn tone(self) -> Tone {
        match self {
            IssueStatus::Todo => Tone::Neutral,
            IssueStatus::InProgress => Tone::Info,
            IssueStatus::Done => Tone::Success,
            IssueStatus::Blocked => Tone::Danger,
        }
    }
}

/// An issue line: key ("FOL-128"), title and status chip.
#[derive(IntoElement)]
pub struct IssueRow {
    id: ElementId,
    key: SharedString,
    title: SharedString,
    status: IssueStatus,
    on_click: Option<ClickHandler>,
}

impl IssueRow {
    /// An issue with its tracker key and title.
    pub fn new(id: impl Into<ElementId>, key: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self { id: id.into(), key: key.into(), title: title.into(), status: IssueStatus::Todo, on_click: None }
    }
    /// Status chip.
    pub fn status(mut self, v: IssueStatus) -> Self {
        self.status = v;
        self
    }
    /// Called when the row is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IssueRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let chip = StatusChip::new(self.status.label()).tone(self.status.tone());
        let el = div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .px(t.space_2_5)
            .py(t.space_2)
            .border_1()
            .border_color(transparent_black())
            .rounded(t.radius_sm)
            .child(
                div()
                    .flex_none()
                    .w(t.space_10 + t.space_6)
                    .font_family(t.mono.clone())
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(self.key.clone()),
            )
            .child(div().min_w_0().flex_1().truncate().text_size(t.text_sm).text_color(t.text).child(self.title.clone()))
            .child(chip);
        interactive(el, &t, false, self.on_click, Feel::neutral(&t))
    }
}

// ---------------------------------------------------------------------------
// SyncStatus
// ---------------------------------------------------------------------------

/// What the sync indicator reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState {
    Saved,
    Saving,
    /// Synced and `n` other devices are connected.
    Synced(u32),
    Offline,
    Error,
}

/// Small inline indicator: icon plus text.
#[derive(IntoElement)]
pub struct SyncStatus {
    state: SyncState,
}

impl SyncStatus {
    /// An indicator for `state`.
    pub fn new(state: SyncState) -> Self {
        Self { state }
    }
}

impl RenderOnce for SyncStatus {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (icon, icon_color, text_color, label) = match self.state {
            SyncState::Saved => (IconName::Check, t.text_faint, t.text_faint, folio_i18n::tr!("ui-sync-saved")),
            SyncState::Saving => (IconName::LoaderCircle, t.text_muted, t.text_muted, folio_i18n::tr!("ui-sync-saving")),
            SyncState::Synced(n) => (
                IconName::Cloud,
                t.success,
                t.text_muted,
                folio_i18n::tr!("ui-sync-synced", count = n),
            ),
            SyncState::Offline => (IconName::WifiOff, t.warning, t.text_muted, folio_i18n::tr!("ui-sync-offline")),
            SyncState::Error => (IconName::CircleAlert, t.danger, t.danger_text, folio_i18n::tr!("ui-sync-error")),
        };
        div()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .text_size(t.text_xs)
            .text_color(text_color)
            .child(Icon::new(icon).size(t.icon_xs).color(icon_color).spin(self.state == SyncState::Saving))
            .child(label)
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

fn group(t: &Tokens, title: &str, children: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_2_5)
        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(title.to_string()))
        .child(div().flex().flex_wrap().items_start().gap(t.space_5).children(children))
}

fn captioned(t: &Tokens, caption: &str, width: Option<gpui::Pixels>, child: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(t.space_1_5)
        .when_some(width, |d, w| d.w(w).flex_none())
        .child(div().text_size(t.text_2xs).text_color(t.text_faint).child(caption.to_string()))
        .child(child)
        .into_any_element()
}

/// Pane with the chrome background, like the sidebar or side panel.
fn chrome(t: &Tokens, width: gpui::Pixels, child: impl IntoElement) -> Div {
    div().w(width).flex_none().flex().flex_col().gap(t.space_3).p(t.space_3).bg(t.bg_chrome).border_1().border_color(t.border_subtle).rounded(t.radius_lg).child(child)
}

/// Everything this module offers, laid out for the gallery.
pub fn gallery(_window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(cx).clone();
    let side = t.sidebar_width;
    let panel = t.side_panel_width;
    let player = |id: &'static str, state| {
        MediaPlayer::new(id, "Nuvole bianche (piano en directo)")
            .artist("Ludovico Einaudi")
            .source("Spotify")
            .state(state)
            .position(84, Some(224))
            .on_play_pause(|_, _, _| {})
    };

    let media = group(
        &t,
        "Reproductor",
        vec![
            captioned(&t, "Reproduciendo", Some(side), chrome(&t, side, player("mp-play", PlaybackState::Playing))),
            captioned(&t, "En pausa", Some(side), chrome(&t, side, player("mp-pause", PlaybackState::Paused))),
            captioned(
                &t,
                "Sin reproducción (colapsado, no ocupa espacio)",
                Some(side),
                chrome(&t, side, player("mp-none", PlaybackState::Stopped)),
            ),
            captioned(
                &t,
                "Título largo, sistema",
                Some(side),
                chrome(
                    &t,
                    side,
                    MediaPlayer::new("mp-long", "Un título de canción extraordinariamente largo que no cabe")
                        .artist("Artista con nombre largo")
                        .source("Medios del sistema")
                        .position(5, None),
                ),
            ),
        ],
    );
    let wide = group(
        &t,
        "Reproductor ancho (barra inferior)",
        vec![
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .child(player("mpw-play", PlaybackState::Playing).wide(true))
                .child(player("mpw-pause", PlaybackState::Paused).wide(true).source("YouTube Music"))
                .into_any_element(),
        ],
    );
    let rec = group(
        &t,
        "Indicador de reunión",
        vec![
            captioned(&t, "Grabando", None, RecordingIndicator::new("ri-rec", RecordingState::Recording, 754).on_click(|_, _, _| {})),
            captioned(&t, "En pausa", None, RecordingIndicator::new("ri-pause", RecordingState::Paused, 754).on_click(|_, _, _| {})),
            captioned(&t, "Transcribiendo", None, RecordingIndicator::new("ri-tr", RecordingState::Transcribing, 0)),
        ],
    );
    let meeting = group(
        &t,
        "Barra de reunión",
        vec![
            captioned(
                &t,
                "Grabando",
                Some(panel + side),
                MeetingBar::new("mb-rec", "Revisión de progreso").elapsed(754).level(0.6).on_pause(|_, _, _| {}).on_stop(|_, _, _| {}),
            ),
            captioned(
                &t,
                "En pausa",
                Some(panel + side),
                MeetingBar::new("mb-pause", "Planning del sprint").state(RecordingState::Paused).elapsed(3725).on_pause(|_, _, _| {}).on_stop(|_, _, _| {}),
            ),
            captioned(
                &t,
                "Transcribiendo",
                Some(panel + side),
                MeetingBar::new("mb-tr", "Reunión con el cliente").state(RecordingState::Transcribing).elapsed(1800),
            ),
        ],
    );
    let calendars = group(
        &t,
        "Calendario",
        vec![
            captioned(
                &t,
                "Diciembre 2026 (hoy 10, seleccionado 14, 5 filas)",
                Some(panel),
                MiniCalendar::new("cal-dec", 2026, 12)
                    .today(Some(10))
                    .selected(Some(14))
                    .event_days([3, 10, 14, 17, 22])
                    .on_prev(|_, _, _| {})
                    .on_next(|_, _, _| {})
                    .on_select(|_, _, _| {}),
            ),
            captioned(&t, "Marzo 2025 (6 filas, sin selección)", Some(panel), MiniCalendar::new("cal-mar", 2025, 3).event_days([6, 20])),
            captioned(&t, "Febrero 2021 (4 filas)", Some(panel), MiniCalendar::new("cal-feb", 2021, 2).today(Some(1))),
            captioned(
                &t,
                "Sin tarjeta (bare)",
                Some(panel),
                MiniCalendar::new("cal-bare", 2026, 12).bare(true).today(Some(10)).event_days([3, 14]).note_days([3, 9]).on_select(|_, _, _| {}),
            ),
        ],
    );
    let events = group(
        &t,
        "Tarjetas de evento",
        vec![
            captioned(&t, "Acento", Some(panel), EventCard::new("ev-1", "Revisión de progreso", "17:00 – 17:30").on_click(|_, _, _| {})),
            captioned(&t, "Violeta", Some(panel), EventCard::new("ev-2", "Planning del sprint", "18:00 – 18:30").tone(EventTone::Violet).on_click(|_, _, _| {})),
            captioned(&t, "Info, con detalle", Some(panel), EventCard::new("ev-3", "Demo con el cliente", "10:00 – 11:00").tone(EventTone::Info).meta("Sala 2 · 4 personas")),
            captioned(&t, "Aviso, título largo", Some(panel), EventCard::new("ev-4", "Cierre trimestral con todo el equipo de producto y diseño", "12:00 – 13:00").tone(EventTone::Warning)),
        ],
    );
    let capture = group(
        &t,
        "Captura rápida",
        vec![
            captioned(
                &t,
                "Mosaicos sueltos",
                None,
                div()
                    .flex()
                    .gap(t.space_2)
                    .child(QuickCaptureTile::new("qt-1", IconName::FileText, "Nota").on_click(|_, _, _| {}))
                    .child(QuickCaptureTile::new("qt-2", IconName::CircleCheck, "Tarea").on_click(|_, _, _| {}))
                    .child(QuickCaptureTile::new("qt-3", IconName::Calendar, "Evento").on_click(|_, _, _| {})),
            ),
            captioned(
                &t,
                "Fila de tres",
                Some(panel),
                QuickCapture::new("qc").on_note(|_, _, _| {}).on_task(|_, _, _| {}).on_event(|_, _, _| {}),
            ),
        ],
    );
    let green = gpui::rgb(0x2eb67d).into();
    let blue = gpui::rgb(0x5e6ad2).into();
    let orange = gpui::rgb(0xf5871f).into();
    let integrations = group(
        &t,
        "Integraciones y tareas",
        vec![
            captioned(
                &t,
                "Conectada / desconectada / error",
                Some(panel),
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(IntegrationRow::new("ir-1", "Linear", blue).status("3 incidencias asignadas").on_click(|_, _, _| {}))
                    .child(IntegrationRow::new("ir-2", "Slack", green).state(IntegrationState::Disconnected).on_click(|_, _, _| {}))
                    .child(IntegrationRow::new("ir-3", "GitHub", orange).state(IntegrationState::Error).status("Token caducado").on_click(|_, _, _| {})),
            ),
            captioned(
                &t,
                "Incidencias",
                Some(panel),
                div()
                    .flex()
                    .flex_col()
                    .child(IssueRow::new("is-1", "FOL-128", "Migrar el editor a GPUI").status(IssueStatus::InProgress).on_click(|_, _, _| {}))
                    .child(IssueRow::new("is-2", "FOL-131", "Sincronización entre dispositivos con un título larguísimo").status(IssueStatus::Todo).on_click(|_, _, _| {}))
                    .child(IssueRow::new("is-3", "FOL-97", "Exportar a Markdown").status(IssueStatus::Done).on_click(|_, _, _| {}))
                    .child(IssueRow::new("is-4", "FOL-140", "Fallo al abrir adjuntos").status(IssueStatus::Blocked).on_click(|_, _, _| {})),
            ),
        ],
    );
    let sync = group(
        &t,
        "Estado de sincronización",
        vec![
            SyncStatus::new(SyncState::Saved).into_any_element(),
            SyncStatus::new(SyncState::Saving).into_any_element(),
            SyncStatus::new(SyncState::Synced(1)).into_any_element(),
            SyncStatus::new(SyncState::Synced(3)).into_any_element(),
            SyncStatus::new(SyncState::Offline).into_any_element(),
            SyncStatus::new(SyncState::Error).into_any_element(),
        ],
    );

    // Assembled examples.
    let section_title = |text: &str| {
        div().px(t.space_1).pt(t.space_2).text_size(t.text_lg).text_color(t.text_strong).child(text.to_string())
    };
    let apps_tab = chrome(
        &t,
        panel,
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(IntegrationRow::new("a-1", "Linear", blue).status("3 incidencias asignadas").on_click(|_, _, _| {}))
            .child(IntegrationRow::new("a-2", "GitHub", orange).status("Conectado").on_click(|_, _, _| {}))
            .child(IntegrationRow::new("a-3", "Slack", green).state(IntegrationState::Disconnected).on_click(|_, _, _| {}))
            .child(section_title("Mis incidencias"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(IssueRow::new("a-i1", "FOL-128", "Migrar el editor a GPUI").status(IssueStatus::InProgress).on_click(|_, _, _| {}))
                    .child(IssueRow::new("a-i2", "FOL-131", "Sincronización entre dispositivos").on_click(|_, _, _| {}))
                    .child(IssueRow::new("a-i3", "FOL-140", "Fallo al abrir adjuntos").status(IssueStatus::Blocked).on_click(|_, _, _| {})),
            ),
    );
    let home = chrome(
        &t,
        panel,
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(MiniCalendar::new("h-cal", 2026, 12).today(Some(10)).selected(Some(10)).event_days([10, 14, 17]).on_prev(|_, _, _| {}).on_next(|_, _, _| {}).on_select(|_, _, _| {}))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .p(t.space_3)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_subtle)
                    .rounded(t.radius_lg)
                    .child(section_title("Reuniones de hoy"))
                    .child(EventCard::new("h-e1", "Revisión de progreso", "17:00 – 17:30").on_click(|_, _, _| {}))
                    .child(EventCard::new("h-e2", "Planning del sprint", "18:00 – 18:30").tone(EventTone::Violet).on_click(|_, _, _| {})),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .p(t.space_3)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_subtle)
                    .rounded(t.radius_lg)
                    .child(section_title("Captura rápida"))
                    .child(QuickCapture::new("h-qc").on_note(|_, _, _| {}).on_task(|_, _, _| {}).on_event(|_, _, _| {})),
            ),
    );
    let assembled = group(
        &t,
        "Ejemplos ensamblados",
        vec![
            captioned(&t, "Pestaña «Apps»", Some(panel + t.space_6), apps_tab),
            captioned(&t, "Columna lateral de Inicio", Some(panel + t.space_6), home),
        ],
    );

    div()
        .flex()
        .flex_col()
        .gap(t.space_6)
        .child(media)
        .child(wide)
        .child(rec)
        .child(meeting)
        .child(calendars)
        .child(events)
        .child(capture)
        .child(integrations)
        .child(sync)
        .child(assembled)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_years() {
        assert!(is_leap_year(2024));
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert!(!is_leap_year(2025));
    }

    #[test]
    fn month_lengths() {
        assert_eq!(days_in_month(2025, 1), 31);
        assert_eq!(days_in_month(2025, 4), 30);
        assert_eq!(days_in_month(2025, 2), 28);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn first_weekdays() {
        assert_eq!(first_weekday(2025, 1), 2); // Wednesday
        assert_eq!(first_weekday(2025, 3), 5); // Saturday
        assert_eq!(first_weekday(2021, 2), 0); // Monday
        assert_eq!(first_weekday(2026, 12), 1); // Tuesday
        assert_eq!(first_weekday(2024, 9), 6); // Sunday
    }

    #[test]
    fn row_counts() {
        assert_eq!(month_grid(2021, 2).len(), 4);
        assert_eq!(month_grid(2025, 1).len(), 5);
        assert_eq!(month_grid(2025, 3).len(), 6);
    }

    #[test]
    fn grid_contents() {
        let g = month_grid(2025, 1);
        assert_eq!(g[0], [None, None, Some(1), Some(2), Some(3), Some(4), Some(5)]);
        assert_eq!(g[4][4], Some(31));
        assert_eq!(g[4][5], None);
        let days: usize = month_grid(2024, 2).iter().flatten().flatten().count();
        assert_eq!(days, 29);
    }

    #[test]
    fn grid_with_another_week_start() {
        // 1 Jan 2025 is a Wednesday.
        let sun = month_grid_from(2025, 1, 6);
        assert_eq!(sun[0], [None, None, None, Some(1), Some(2), Some(3), Some(4)]);
        let sat = month_grid_from(2025, 1, 5);
        assert_eq!(sat[0], [None, None, None, None, Some(1), Some(2), Some(3)]);
        assert_eq!(month_grid_from(2025, 1, 0), month_grid(2025, 1));
        // 1 Feb 2026 is a Sunday: first cell of a Sunday-first grid.
        assert_eq!(month_grid_from(2026, 2, 6)[0][0], Some(1));
        for first in [0, 5, 6] {
            assert_eq!(month_grid_from(2024, 2, first).iter().flatten().flatten().count(), 29);
        }
        assert_eq!(weekday_initial(0, 6), "D");
        assert_eq!(weekday_initial(1, 6), "L");
        assert_eq!(weekday_initial(0, 5), "S");
        assert_eq!(weekday_initial(6, 5), "V");
        assert_eq!(weekday_initial(6, 0), "D");
    }

    #[test]
    fn clock_format() {
        assert_eq!(format_clock(0), "0:00");
        assert_eq!(format_clock(84), "1:24");
        assert_eq!(format_clock(754), "12:34");
        assert_eq!(format_clock(3725), "1:02:05");
    }

    #[test]
    fn month_names() {
        assert_eq!(month_name_es(1), "Enero");
        assert_eq!(month_name_es(12), "Diciembre");
    }
}
