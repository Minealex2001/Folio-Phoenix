//! The Meetings hub: every meeting of the notebook by date, with its conversation fingerprint, a summary
//! line and open actions; search across transcripts with highlighted hits that jump to the minute;
//! filters; the empty state; and the strip of the meeting in progress. Built as the "Centro de reuniones"
//! frame of the approved mockup. It only shows data: `meetings_glue.rs` loads it and carries out events.

use folio_store::MeetingRow;
use folio_ui::motion::{Edge, Presence, slide_in};
use folio_ui::prelude::*;
use folio_ui::surfaces::EmptyState;
use folio_ui::tokens;
use gpui::{
    AnyElement, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div, prelude::*, px,
};

use crate::clock::{Clock, DAY_MS, compact_date, weekday};
use crate::field::{FieldEvent, TextField};
use crate::meeting::{Filter, Meeting, clock, fingerprint, length_label, search_transcript, speaker_shares};
use crate::meetings_ui::{fingerprint_row, highlighted, minute_link, open_actions_label, speaker_colors};

/// What the hub asks the app to do.
#[derive(Clone)]
pub enum HubEvent {
    /// Open a meeting's page; `at_ms` jumps the transcript to that minute, `segment` to that turn.
    Open { page_id: String, segment: Option<usize> },
    /// "Nueva reunión": the pre-flight sheet.
    New,
    /// "Abrir la reunión" of the one in progress.
    OpenLive,
    /// A row's «⋯» menu: open the meeting with its name being edited.
    Rename { page_id: String },
    /// A row's «⋯» menu: delete its audio (`audio_only`, already asked) or the meeting.
    Delete { page_id: String, audio_only: bool },
}

/// One meeting of the list.
#[derive(Clone, Debug)]
pub struct Entry {
    pub page_id: String,
    pub page_title: String,
    pub meeting: Meeting,
    /// Unix ms of when it happened (recording start, else the page's date), if known.
    pub when_ms: Option<i64>,
}

impl Entry {
    pub fn from_row(r: MeetingRow) -> Option<Self> {
        let meeting = Meeting::from_block(&r.block)?;
        let when_ms = meeting.started_at_ms.or(r.page_created_ms).or(r.page_edited_ms);
        Some(Self { page_id: r.page_id, page_title: r.page_title, meeting, when_ms })
    }

    /// The name shown: the meeting's own title, else the page's.
    pub fn title(&self) -> String {
        self.meeting.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| {
            if self.page_title.trim().is_empty() { folio_i18n::tr!("meet-hub-untitled") } else { self.page_title.clone() }
        })
    }
}

/// Date section of a meeting, newest first (`order` sorts the sections).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub order: i64,
    pub label: String,
}

/// Which section a day belongs to, relative to `today` (days since the epoch).
pub fn section_of(day: Option<i64>, today: i64) -> Section {
    let Some(day) = day else { return Section { order: i64::MIN, label: folio_i18n::tr!("meet-hub-no-date") } };
    let monday = today - weekday(today) as i64;
    let (label, order) = if day == today {
        (folio_i18n::tr!("common-today"), 1_000_000_000)
    } else if day == today - 1 {
        (folio_i18n::tr!("common-yesterday"), 999_999_999)
    } else if day >= monday && day < today {
        (folio_i18n::tr!("meet-hub-this-week"), 999_999_998)
    } else if day > today {
        (folio_i18n::tr!("meet-hub-upcoming"), 1_000_000_001)
    } else {
        let (y, m, _) = folio_store::queries::civil_from_days(day);
        let month = folio_i18n::tr(&format!("common-month-{m}"));
        let mut chars = month.chars();
        let month: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
        (folio_i18n::tr!("meet-hub-month-year", month = month.as_str(), year = y), y * 12 + m as i64)
    };
    Section { order, label }
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Header { label: String, count: usize },
    /// Index into the entries.
    Meeting(usize),
}

/// The entries passing `f`, newest first, as headers and meeting rows.
pub fn build_rows(entries: &[Entry], f: &Filter, today: i64, offset_ms: i64) -> Vec<Row> {
    let mut idx: Vec<usize> = (0..entries.len()).filter(|&i| f.accepts(&entries[i].meeting, &entries[i].page_title)).collect();
    idx.sort_by(|&a, &b| entries[b].when_ms.cmp(&entries[a].when_ms).then(entries[a].page_title.cmp(&entries[b].page_title)));
    let day = |i: usize| entries[i].when_ms.map(|ms| (ms + offset_ms).div_euclid(DAY_MS));
    let mut rows = Vec::new();
    let mut cur: Option<Section> = None;
    for i in idx {
        let s = section_of(day(i), today);
        if cur.as_ref() != Some(&s) {
            rows.push(Row::Header { label: s.label.clone(), count: 0 });
            cur = Some(s);
        }
        if let Some(Row::Header { count, .. }) = rows.iter_mut().rev().find(|r| matches!(r, Row::Header { .. })) {
            *count += 1;
        }
        rows.push(Row::Meeting(i));
    }
    rows
}

/// Totals for the subtitle: meetings, hours recorded.
pub fn totals(entries: &[Entry]) -> (usize, i64) {
    (entries.len(), entries.iter().filter_map(|e| e.meeting.duration_ms).sum())
}

/// A meeting being recorded, as the hub's top strip shows it.
#[derive(Clone, Debug)]
pub struct LiveInfo {
    pub title: String,
    pub elapsed_ms: i64,
    pub bookmarks: usize,
    pub level: f32,
    pub paused: bool,
    /// Muted tracks (only those recorded).
    pub mic_muted: bool,
    pub system_muted: bool,
    pub page_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecState {
    Recording,
    Interrupted,
    /// On another device (`true`: a phone).
    Elsewhere(bool),
    Done,
}

/// How many meetings are drawn before "Mostrar más".
const PAGE_SIZE: usize = 60;

/// Window width (px) below which the rows go compact. The sidebar takes about 264 and the row's fixed
/// date and fingerprint columns about 345 more, so under ~1100 the title column would get under 450 px.
const NARROW_BELOW: gpui::Pixels = px(1100.);

pub struct MeetingsHub {
    entries: Vec<Entry>,
    loaded: bool,
    rows: Vec<Row>,
    filter: Filter,
    search: Entity<TextField>,
    limit: usize,
    live: Option<LiveInfo>,
    /// The notebook goes to other devices: its meetings do not «stay here».
    synced: bool,
    /// Whether an audio engine exists (the "Transcribir un audio" button needs one).
    engine_ready: bool,
    clock: Clock,
    /// The open filter menu ("person" / "tag"); kept while it leaves. A floating layer, so it paints
    /// over the rows and takes the clicks and the wheel that would reach them.
    menu_kind: &'static str,
    menu_at: gpui::Point<gpui::Pixels>,
    /// The row whose «⋯» menu is open (`menu_kind == "row"`): its page and whether it has audio.
    menu_row: Option<(String, bool)>,
    /// «Borrar el audio» of that menu is asking.
    ask_audio: bool,
    menu: Presence,
    /// Which menu a press outside just closed and when: that press's release is the pill's click and
    /// must not open it again.
    menu_dismissed: Option<(&'static str, web_time::Instant)>,
    focus: gpui::FocusHandle,
    /// Window narrower than `NARROW_BELOW`: the rows stack their side blocks under the title.
    narrow: bool,
    scroll: gpui::ScrollHandle,
    epoch: usize,
    _sub: Subscription,
}

impl EventEmitter<HubEvent> for MeetingsHub {}

impl MeetingsHub {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextField::plain("meetings-search", &folio_i18n::tr!("meet-hub-search-placeholder"), cx).icon(IconName::Search).max_chars(200));
        let sub = cx.subscribe(&search, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => {
                this.filter.query = f.read(cx).value().to_string();
                this.limit = PAGE_SIZE;
                this.rebuild();
                cx.notify();
            }
            FieldEvent::Escape => this.close_menu(cx),
            _ => {}
        });
        Self {
            entries: Vec::new(),
            loaded: false,
            rows: Vec::new(),
            filter: Filter::default(),
            search,
            limit: PAGE_SIZE,
            live: None,
            synced: false,
            engine_ready: false,
            clock: Clock::now(),
            menu_kind: "",
            menu_at: gpui::Point::default(),
            menu_row: None,
            ask_audio: false,
            menu: Presence::new(false),
            menu_dismissed: None,
            focus: cx.focus_handle(),
            narrow: false,
            scroll: gpui::ScrollHandle::new(),
            epoch: 0,
            _sub: sub,
        }
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.entries.clear();
        self.loaded = false;
        self.rows.clear();
        cx.notify();
    }

    pub fn set_entries(&mut self, entries: Vec<Entry>, synced: bool, clock: Clock, cx: &mut Context<Self>) {
        self.entries = entries;
        self.synced = synced;
        self.clock = clock;
        self.loaded = true;
        self.rebuild();
        cx.notify();
    }

    /// The search text.
    pub fn query(&self) -> String {
        self.filter.query.trim().to_string()
    }

    /// The date the hub knows for a page's meeting.
    pub fn when_of(&self, page_id: &str) -> Option<i64> {
        self.entries.iter().find(|e| e.page_id == page_id).and_then(|e| e.when_ms)
    }

    pub fn set_live(&mut self, live: Option<LiveInfo>, cx: &mut Context<Self>) {
        self.live = live;
        cx.notify();
    }

    pub fn set_engine_ready(&mut self, ready: bool, cx: &mut Context<Self>) {
        if self.engine_ready != ready {
            self.engine_ready = ready;
            cx.notify();
        }
    }

    /// Replace one entry (after an edit on its page) without reloading the list.
    pub fn replace(&mut self, e: Entry, cx: &mut Context<Self>) {
        if let Some(slot) = self.entries.iter_mut().find(|x| x.page_id == e.page_id) {
            *slot = e;
            self.rebuild();
            cx.notify();
        }
    }

    /// The meetings of these pages are gone (deleted, or their page went to the trash).
    pub fn remove_page(&mut self, page_ids: &[String], cx: &mut Context<Self>) {
        let n = self.entries.len();
        self.entries.retain(|e| !page_ids.contains(&e.page_id));
        if self.entries.len() != n {
            self.rebuild();
            cx.notify();
        }
    }

    /// One meeting was deleted from a page that stays: out of the list, and given back for «Undo».
    pub fn take(&mut self, block_id: &str, cx: &mut Context<Self>) -> Option<Entry> {
        let i = self.entries.iter().position(|e| e.meeting.block_id == block_id)?;
        let e = self.entries.remove(i);
        self.rebuild();
        cx.notify();
        Some(e)
    }

    /// «Undo»: back in the list at once, without waiting for the notebook to be written.
    pub fn put_back(&mut self, e: Entry, cx: &mut Context<Self>) {
        if self.entries.iter().all(|x| x.meeting.block_id != e.meeting.block_id) {
            self.entries.push(e);
            self.rebuild();
            cx.notify();
        }
    }

    fn rebuild(&mut self) {
        self.rows = build_rows(&self.entries, &self.filter, self.clock.today(), self.clock.offset_ms);
    }

    /// All distinct speakers and tags of the notebook, for the filter menus.
    fn people(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for e in &self.entries {
            for s in e.meeting.speakers() {
                if !v.contains(&s) {
                    v.push(s);
                }
            }
        }
        v.sort();
        v
    }

    fn tags(&self) -> Vec<String> {
        let mut v: Vec<String> = self.entries.iter().flat_map(|e| e.meeting.tags.clone()).collect();
        v.sort();
        v.dedup();
        v
    }

    fn pill(&self, id: &'static str, label: String, on: bool, cx: &mut Context<Self>, f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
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

    /// A pill that opens a menu of choices (person, tag).
    fn menu_pill(&self, id: &'static str, label: String, icon: IconName, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let (bg, fg) = if on { (t.accent_soft, t.text_strong) } else { (t.chip, t.text_secondary) };
        div()
            .id(id)
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2_5)
            .py(t.space_1)
            .rounded(t.radius_full)
            .bg(bg)
            .text_color(fg)
            .text_size(t.text_sm)
            .cursor_pointer()
            .child(Icon::new(icon).size(t.icon_xs).color(fg))
            .child(SharedString::from(label))
            .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
            // the hub tracks focus (Escape): a press on the pill must not pull it from the search field
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                if this.menu.is_open() && this.menu_kind == id {
                    this.close_menu(cx);
                } else if this.menu_dismissed.is_some_and(|(k, at)| k == id && at.elapsed() < web_time::Duration::from_millis(900)) {
                    // the press that closed it was this pill's own
                    this.menu_dismissed = None;
                } else {
                    // under the pill: the click is on it
                    this.menu_kind = id;
                    this.menu_at = ev.position() + gpui::point(px(-12.), px(16.));
                    let hold = tokens(cx).motion_base;
                    if this.menu.is_open() {
                        this.menu.set(false, web_time::Duration::ZERO, cx);
                    }
                    this.menu.set(true, hold, cx);
                    // Escape needs a focused element inside the hub; never take it from the search field.
                    if !this.focus.contains_focused(window, cx) {
                        this.focus.focus(window, cx);
                    }
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.is_open() {
            let hold = tokens(cx).motion_base;
            self.menu.set(false, hold, cx);
        }
    }

    /// A press outside the menu or Escape.
    fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.is_open() {
            self.menu_dismissed = Some((self.menu_kind, web_time::Instant::now()));
            self.close_menu(cx);
        }
    }

    /// The «⋯» menu of a meeting row.
    fn row_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let Some((page_id, has_audio)) = self.menu_row.clone() else { return div().into_any_element() };
        let mut col = div()
            .id("menu-row")
            .min_w(px(220.))
            .max_w(px(280.))
            .flex()
            .flex_col()
            .p(t.space_1)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            .capture_any_mouse_down(|_, window, _| window.prevent_default());
        let item = |id: &'static str, label: &'static str, icon: IconName, danger: bool, ev: HubEvent, cx: &mut Context<Self>| {
            let hover = t.surface_hover;
            folio_ui::tap(id)
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2)
                .py(t.space_1_5)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(if danger { t.danger_text } else { t.text })
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(Icon::new(icon).size(t.icon_sm).color(if danger { t.danger } else { t.text_muted }))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    cx.emit(ev.clone());
                }))
        };
        col = col.child(item("row-rename", folio_i18n::tr_static!("meet-hub-rename"), IconName::Pencil, false, HubEvent::Rename { page_id: page_id.clone() }, cx));
        if has_audio {
            col = col.child(if self.ask_audio {
                crate::ask::ask_row(
                    "row-ask-audio",
                    folio_i18n::tr!("meet-glue-del-audio-ask"),
                    folio_i18n::tr!("meet-glue-del-audio-msg"),
                    Button::new("row-audio-no", folio_i18n::tr!("common-cancel")).sm().on_click(cx.listener(|this, _, _, cx| {
                        this.ask_audio = false;
                        cx.notify();
                    })),
                    Button::new("row-audio-yes", folio_i18n::tr!("common-delete")).sm().danger().on_click(cx.listener({
                        let page_id = page_id.clone();
                        move |this, _, _, cx| {
                            this.close_menu(cx);
                            cx.emit(HubEvent::Delete { page_id: page_id.clone(), audio_only: true });
                        }
                    })),
                    true,
                    &t,
                )
            } else {
                let hover = t.surface_hover;
                folio_ui::tap("row-del-audio")
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_2)
                    .py(t.space_1_5)
                    .rounded(t.radius_sm)
                    .text_size(t.text_sm)
                    .text_color(t.text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(Icon::new(IconName::VolumeX).size(t.icon_sm).color(t.text_muted))
                    .child(folio_i18n::tr_static!("meet-hub-delete-audio"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ask_audio = true;
                        cx.notify();
                    }))
                    .into_any_element()
            });
        }
        col = col.child(div().h(px(1.)).my(t.space_1).bg(t.border_subtle));
        col = col.child(item("row-del", folio_i18n::tr_static!("meet-hub-delete"), IconName::Trash2, true, HubEvent::Delete { page_id, audio_only: false }, cx));
        col.into_any_element()
    }

    fn choices_menu(&self, kind: &'static str, items: Vec<String>, current: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let none_label = if kind == "person" { folio_i18n::tr!("meet-hub-any-person") } else { folio_i18n::tr!("meet-hub-any-tag") };
        let mut col = div()
            .id(SharedString::from(format!("menu-{kind}")))
            .min_w(px(190.))
            .max_h(px(260.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(t.space_1)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            // A real press must not close it before the release (see page_ext.rs).
            .capture_any_mouse_down(|_, window, _| window.prevent_default());
        let mut item = |id: String, label: String, on: bool, value: Option<String>, cx: &mut Context<Self>| {
            let hover = t.surface_hover;
            folio_ui::tap(SharedString::from(id))
                .px(t.space_2)
                .py(t.space_1_5)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(if on { t.accent_text } else { t.text })
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(SharedString::from(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if kind == "person" {
                        this.filter.person = value.clone();
                    } else {
                        this.filter.tag = value.clone();
                    }
                    this.close_menu(cx);
                    this.rebuild();
                    cx.notify();
                }))
        };
        col = col.child(item(format!("{kind}-none"), none_label.into(), current.is_none(), None, cx));
        for (i, v) in items.into_iter().enumerate() {
            let on = current.as_deref() == Some(v.as_str());
            col = col.child(item(format!("{kind}-{i}"), v.clone(), on, Some(v), cx));
        }
        col.into_any_element()
    }

    fn live_row(&self, l: &LiveInfo, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let danger = t.danger;
        div()
            .id("hub-live")
            .w_full()
            .flex()
            .when(t.phone.is_some(), |d| d.flex_wrap())
            .items_center()
            .gap(t.space_4)
            .p(t.space_4)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.accent_border)
            .bg(t.accent_faint)
            .child(
                div()
                    .w(px(84.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_sm)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(StatusDot::new(Tone::Danger).pulsing(!l.paused))
                            .child(if l.paused { folio_i18n::tr!("meet-hub-paused") } else { folio_i18n::tr!("meet-hub-live") }),
                    )
                    .child(div().font_family(t.mono.clone()).text_size(t.text_xs).text_color(danger).child(SharedString::from(clock(l.elapsed_ms)))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(div().font_family(t.serif.clone()).text_size(t.text_xl).text_color(t.text_strong).truncate().child(SharedString::from(l.title.clone())))
                    .child(
                        div()
                            .text_size(t.text_sm)
                            .text_color(t.text_muted)
                            .child(SharedString::from(folio_i18n::tr!(
                                "meet-hub-recording",
                                count = l.bookmarks as i64,
                                muted = match (l.mic_muted, l.system_muted) {
                                    (true, true) => format!(" · {}", folio_i18n::tr!("meet-hub-muted-both")),
                                    (true, false) => format!(" · {}", folio_i18n::tr!("meet-hub-muted-mic")),
                                    (false, true) => format!(" · {}", folio_i18n::tr!("meet-hub-muted-system")),
                                    _ => String::new(),
                                }
                            ))),
                    ),
            )
            // at rest while paused: the engine's last level would otherwise stay lit
            .child(crate::meetings_ui::level_bars(t, if l.paused { 0. } else { l.level }, 26, Tone::Danger, px(22.)))
            .child(Button::new("hub-open-live", folio_i18n::tr!("meet-hub-open-live")).outline().sm().icon(IconName::ArrowRight).on_click(cx.listener(|_, _, _, cx| cx.emit(HubEvent::OpenLive))))
            .into_any_element()
    }

    /// Whether an empty meeting is being recorded now, was cut short, or is an ordinary one. A meeting is
    /// born with its start time and gets its duration when the recording ends, so a start without a
    /// duration (and no audio) that is not the meeting in progress was interrupted.
    fn state_of(&self, e: &Entry) -> RecState {
        let m = &e.meeting;
        if self.live.as_ref().is_some_and(|l| l.page_id == e.page_id) {
            RecState::Recording
        } else if let Some(r) = m.elsewhere(&crate::meetings_glue::this_device(), crate::keys::now_ms()) {
            RecState::Elsewhere(r.phone)
        } else if m.unfinished() {
            RecState::Interrupted
        } else {
            RecState::Done
        }
    }

    fn meeting_row(&self, i: usize, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let e = &self.entries[i];
        let m = &e.meeting;
        let q = self.filter.query.trim().to_string();
        let page_id = e.page_id.clone();
        let speakers = m.speakers();
        let colors = speaker_colors(t, &speakers);
        let fp = fingerprint(&m.segments, 36);
        let when = e.when_ms.map(|ms| {
            let day = (ms + self.clock.offset_ms).div_euclid(DAY_MS);
            let mins = ((ms + self.clock.offset_ms).rem_euclid(DAY_MS) / 60_000) as i64;
            let (y, ..) = folio_store::queries::civil_from_days(self.clock.today());
            (compact_date(day, y), format!("{:02}:{:02}", mins / 60, mins % 60), m.started_at_ms.is_some())
        });
        let open_n = m.open_actions();
        let line = m.summary_line();
        let hits = if q.is_empty() { Vec::new() } else { search_transcript(&m.segments, &q) };
        let pid = page_id.clone();
        let phone = t.phone.is_some();
        let mut col = div().flex().flex_col().gap(t.space_1_5).flex_1().min_w_0();
        if phone {
            // Day, hour and length in a line over the title: a column of their own took a third of the screen.
            let mut line: Vec<String> = Vec::new();
            if let Some((d, h, has_time)) = &when {
                line.push(d.clone());
                line.extend(has_time.then(|| h.clone()));
            }
            line.extend(m.duration_ms.map(length_label));
            col = col.child(div().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(line.join(" · "))));
        }
        col = col.child(div().font_family(t.serif.clone()).text_size(t.text_xl).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).truncate().child(SharedString::from(e.title())));
        // People
        if !speakers.is_empty() || !m.tags.is_empty() {
            let shares = speaker_shares(&m.segments);
            col = col.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_1_5)
                    .children(speakers.iter().take(4).enumerate().map(|(k, s)| {
                        let pct = shares.get(k).map(|x| (x.1 * 100.).round() as i32).unwrap_or(0);
                        crate::meetings_ui::speaker_chip(t, s, colors[k]).child(div().text_color(t.text_faint).child(SharedString::from(format!("{pct} %"))))
                    }))
                    .when(speakers.len() > 4, |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(folio_i18n::tr!("meet-hub-more-speakers", n = (speakers.len() - 4) as i64)))))
                    .children(m.tags.iter().map(|g| Chip::new(format!("#{g}")))),
            );
        }
        if !line.is_empty() {
            col = col.child(div().text_size(t.text_md).text_color(t.text_secondary).line_height(t.text_md * t.line_relaxed).max_h(t.text_md * t.line_relaxed * 2.).overflow_hidden().child(SharedString::from(line)));
        } else if !m.transcription_enabled {
            col = col.child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr!("meet-hub-audio-only")));
        } else if m.segments.is_empty() {
            let (text, color) = match self.state_of(e) {
                RecState::Recording => (folio_i18n::tr!("meet-hub-rec-now"), t.danger_text),
                RecState::Elsewhere(phone) => (if phone { folio_i18n::tr!("meet-hub-rec-phone") } else { folio_i18n::tr!("meet-hub-rec-elsewhere") }, t.text_muted),
                RecState::Interrupted => (folio_i18n::tr!("meet-hub-rec-interrupted"), t.warning),
                RecState::Done => (folio_i18n::tr!("meet-hub-no-transcript"), t.text_faint),
            };
            col = col.child(div().text_size(t.text_sm).text_color(color).child(text));
        }
        // Search hits: up to three, each a minute link and the line with the words marked.
        for (k, h) in hits.iter().take(3).enumerate() {
            let seg = &m.segments[h.segment];
            let (page2, idx2) = (pid.clone(), h.segment);
            col = col.child(
                div()
                    .id(SharedString::from(format!("hit-{i}-{k}")))
                    .flex()
                    .items_baseline()
                    .gap(t.space_2)
                    .px(t.space_2)
                    .py(t.space_1)
                    .rounded(t.radius_sm)
                    .bg(t.surface_sunken)
                    .text_size(t.text_sm)
                    .text_color(t.text_secondary)
                    .cursor_pointer()
                    .hover({
                        let c = t.surface_hover;
                        move |s| s.bg(c)
                    })
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(HubEvent::Open { page_id: page2.clone(), segment: Some(idx2) })))
                    .child(match h.at_ms {
                        Some(ms) => minute_link(t, SharedString::from(format!("hit-min-{i}-{k}")), ms, None),
                        None => div().flex_none().w(px(8.)).into_any_element(),
                    })
                    .child(div().flex_none().text_color(t.text_faint).child(SharedString::from(format!("{}:", if seg.speaker.is_empty() { "—" } else { &seg.speaker }))))
                    .child(div().flex_1().min_w_0().child(highlighted(t, &seg.text, &q, 140))),
            );
        }
        if hits.len() > 3 {
            col = col.child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(folio_i18n::tr!("meet-hub-more-hits", n = (hits.len() - 3) as i64))));
        }

        // Wide: a column of its own on the right. Narrow: a line under the title, so the title keeps the width.
        let narrow = self.narrow;
        let mut right = if narrow { div().flex().flex_wrap().items_center().gap(t.space_3) } else { div().w(px(236.)).flex_none().flex().flex_col().items_end().gap(t.space_2) };
        if !fp.iter().all(|b| b.is_none()) {
            right = right.child(fingerprint_row(t, &fp, &colors, px(26.)));
        }
        let mut badges = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        if open_n > 0 {
            badges = badges.child(
                div()
                    .px(t.space_2)
                    .py(px(1.))
                    .rounded(t.radius_sm)
                    .border_1()
                    .border_color(t.warning_border)
                    .bg(t.warning_soft)
                    .text_size(t.text_xs)
                    .text_color(t.warning)
                    .child(SharedString::from(open_actions_label(open_n))),
            );
        }
        if !m.bookmarks.is_empty() {
            badges = badges.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .px(t.space_2)
                    .py(px(1.))
                    .rounded(t.radius_sm)
                    .bg(t.chip)
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .child(Icon::new(IconName::Pin).size(t.icon_xs).color(t.text_faint))
                    .child(SharedString::from(m.bookmarks.len().to_string())),
            );
        }
        right = right.child(badges);

        let left = div().w(px(76.)).flex_none().flex().flex_col().gap(t.space_0_5).pt(px(3.)).text_size(t.text_xs).text_color(t.text_muted).children(when.map(|(d, h, has_time)| {
            div()
                .flex()
                .flex_col()
                .gap(t.space_0_5)
                .child(div().child(SharedString::from(d)))
                .children(has_time.then(|| div().font_size_mono(t).child(SharedString::from(h))))
        })).children(m.duration_ms.map(|d| div().text_color(t.text_faint).child(SharedString::from(length_label(d)))));

        let (col, right) = if narrow { (col.child(right), None) } else { (col, Some(right)) };
        let hover = t.surface_hover;
        let (menu_page, has_audio) = (page_id.clone(), m.audio.is_some());
        let menu_open = self.menu.is_open() && self.menu_kind == "row" && self.menu_row.as_ref().is_some_and(|(p, _)| *p == page_id);
        let more = div()
            .flex_none()
            .opacity(if menu_open || phone { 1. } else { 0. })
            .group_hover("meeting-row", |s| s.opacity(1.))
            .child(
                folio_ui::tap(SharedString::from(format!("meeting-more-{i}")))
                    .size(t.control_sm)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.surface_raised_hover))
                    .tooltip(folio_ui::primitives::Tooltip::text(folio_i18n::tr!("common-more")))
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if this.menu.is_open() && this.menu_kind == "row" && this.menu_row.as_ref().is_some_and(|(p, _)| *p == menu_page) {
                            this.close_menu(cx);
                            return;
                        }
                        if this.menu_dismissed.is_some_and(|(k, at)| k == "row" && at.elapsed() < web_time::Duration::from_millis(900)) && this.menu_row.as_ref().is_some_and(|(p, _)| *p == menu_page) {
                            this.menu_dismissed = None;
                            return;
                        }
                        this.menu_kind = "row";
                        this.ask_audio = false;
                        this.menu_row = Some((menu_page.clone(), has_audio));
                        this.menu_at = ev.position() + gpui::point(px(-200.), px(14.));
                        let hold = tokens(cx).motion_base;
                        if this.menu.is_open() {
                            this.menu.set(false, web_time::Duration::ZERO, cx);
                        }
                        this.menu.set(true, hold, cx);
                        if !this.focus.contains_focused(window, cx) {
                            this.focus.focus(window, cx);
                        }
                        cx.notify();
                    }))
                    .child(Icon::new(IconName::Ellipsis).size(t.icon_sm).color(t.text_muted)),
            );
        div()
            .id(SharedString::from(format!("meeting-{i}")))
            .group("meeting-row")
            .w_full()
            .flex()
            .items_start()
            .gap(if phone { t.space_2 } else { t.space_4 })
            .when(!phone, |d| d.px(t.space_3))
            .py(t.space_3)
            .rounded(t.radius_lg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(HubEvent::Open { page_id: page_id.clone(), segment: None })))
            .children((!phone).then_some(left))
            .child(col)
            .children(right)
            .child(more)
            .into_any_element()
    }
}

/// Mono small text helper for the hour.
trait MonoSize {
    fn font_size_mono(self, t: &folio_ui::Tokens) -> Self;
}

impl MonoSize for gpui::Div {
    fn font_size_mono(self, t: &folio_ui::Tokens) -> Self {
        self.font_family(t.mono.clone()).text_size(t.text_md).text_color(t.text_strong)
    }
}

impl Render for MeetingsHub {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        self.narrow = px(folio_ui::tokens(cx).plain_width(window.viewport_size().width)) < NARROW_BELOW;
        let (n, total_ms) = totals(&self.entries);
        let subtitle = if !self.loaded {
            folio_i18n::tr!("meet-hub-searching")
        } else if n == 0 {
            folio_i18n::tr!("meet-hub-none-yet")
        } else {
            let mut s = folio_i18n::tr!("meet-hub-count", count = n as i64);
            if total_ms > 0 {
                s += &format!(" · {}", folio_i18n::tr!("meet-hub-recorded", length = length_label(total_ms)));
            }
            if !self.synced {
                s += &format!(" · {}", folio_i18n::tr!("meet-hub-stays-local"));
            }
            s
        };
        let f = self.filter.clone();
        let chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_1_5)
            .child(self.pill("m-all", folio_i18n::tr!("meet-hub-all"), f.is_empty(), cx, |v, cx| {
                v.filter = Filter { query: v.filter.query.clone(), ..Default::default() };
                v.rebuild();
                cx.notify();
            }))
            .child(self.pill("m-open", folio_i18n::tr!("meet-hub-open-actions"), f.open_actions, cx, |v, cx| {
                v.filter.open_actions = !v.filter.open_actions;
                v.rebuild();
                cx.notify();
            }))
            .child(self.pill("m-marks", folio_i18n::tr!("meet-hub-with-markers"), f.bookmarks, cx, |v, cx| {
                v.filter.bookmarks = !v.filter.bookmarks;
                v.rebuild();
                cx.notify();
            }))
            .children(t.phone.is_none().then(|| div().w(px(1.)).h(px(18.)).bg(t.border)))
            .child(self.menu_pill("person", f.person.clone().unwrap_or_else(|| folio_i18n::tr!("meet-hub-person")), IconName::Users, f.person.is_some(), cx))
            .child(self.menu_pill("tag", f.tag.clone().map(|g| format!("#{g}")).unwrap_or_else(|| folio_i18n::tr!("meet-hub-tag")), IconName::Hash, f.tag.is_some(), cx));
        // The open menu is a floating layer (above the rows, blocks the mouse behind it, closes on a
        // press outside or Escape) with its own entrance and exit.
        let menu_layer = if self.menu.mounted() {
            let content = if self.menu_kind == "row" {
                self.row_menu(cx)
            } else {
                let (items, current) = if self.menu_kind == "person" { (self.people(), f.person.clone()) } else { (self.tags(), f.tag.clone()) };
                self.choices_menu(self.menu_kind, items, current, cx)
            };
            let view = cx.entity();
            folio_ui::overlays::floating_presence_passive(self.menu_at, content, &self.menu, move |_, cx| view.update(cx, |v, cx| v.dismiss_menu(cx)))
        } else {
            None
        };

        let engine_ready = self.engine_ready;
        let phone = t.phone.is_some();
        let new_button = Button::new("meetings-new", folio_i18n::tr!("meet-hub-new")).primary().icon(IconName::Plus).on_click(cx.listener(|_, _, _, cx| cx.emit(HubEvent::New)));
        let header = div()
            .flex()
            .when(phone, |d| d.flex_col())
            .items_start()
            .justify_between()
            .gap(t.space_4)
            // min_w_0: the subtitle wraps inside the space the button leaves instead of pushing it out
            .child(div().map(|d| if phone { d.w_full() } else { d.flex_1() }).min_w_0().child(PageHeader::new(folio_i18n::tr!("meet-hub-title")).subtitle(subtitle)))
            .child(div().flex_none().when(!phone, |d| d.pt(t.space_2)).child(new_button));

        let mut list = div().flex().flex_col().gap(t.space_0_5).w_full();
        let mut shown = 0usize;
        if let Some(l) = self.live.clone() {
            list = list.child(div().text_size(t.text_xs).text_color(t.text_muted).pt(t.space_3).pb(t.space_1).child(folio_i18n::tr!("meet-hub-live-header"))).child(self.live_row(&l, &t, cx));
        }
        for r in self.rows.clone() {
            match r {
                Row::Header { label, count } => {
                    if shown >= self.limit {
                        break;
                    }
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .pt(t.space_5)
                            .pb(t.space_1)
                            .text_size(t.text_xs)
                            .text_color(t.text_muted)
                            .child(SharedString::from(label.to_uppercase()))
                            .child(Counter::new(count.to_string())),
                    );
                }
                Row::Meeting(i) => {
                    if shown >= self.limit {
                        break;
                    }
                    shown += 1;
                    list = list.child(self.meeting_row(i, &t, cx));
                }
            }
        }
        let total_rows = self.rows.iter().filter(|r| matches!(r, Row::Meeting(_))).count();
        if total_rows > shown {
            list = list.child(
                div().flex().justify_center().pt(t.space_3).child(
                    Button::new("meetings-more", SharedString::from(folio_i18n::tr!("meet-hub-show-more", n = (total_rows - shown) as i64)))
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.limit += PAGE_SIZE;
                            cx.notify();
                        })),
                ),
            );
        }

        let body: AnyElement = if !self.loaded {
            div().into_any_element()
        } else if self.entries.is_empty() && self.live.is_none() {
            let _ = engine_ready;
            div()
                .flex()
                .flex_col()
                .items_center()
                .pt(t.space_10)
                .child(
                    EmptyState::new(IconName::Video, folio_i18n::tr!("meet-hub-empty-title"))
                        .description(folio_i18n::tr!("meet-hub-empty-desc"))
                        .action(Button::new("empty-new", folio_i18n::tr!("meet-hub-new")).primary().icon(IconName::Plus).on_click(cx.listener(|_, _, _, cx| cx.emit(HubEvent::New)))),
                )
                .into_any_element()
        } else if self.rows.is_empty() && self.live.is_none() {
            EmptyState::new(IconName::Search, folio_i18n::tr!("meet-hub-nothing")).description(folio_i18n::tr!("meet-hub-nothing-desc")).into_any_element()
        } else {
            list.into_any_element()
        };

        let epoch = self.epoch;
        let _ = epoch;
        div()
            .id("meetings-hub")
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    this.dismiss_menu(cx);
                }
            }))
            .children(menu_layer)
            .child(
                div()
                    .w_full()
                    .max_w(t.content_max_width + t.space_10 * 2.)
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .px(if phone { t.space_4 } else { t.space_6 })
                    .pt(if phone { t.space_4 } else { t.space_8 })
                    .pb(t.space_8)
                    .child(header)
                    .child(self.search.clone())
                    .child(chips)
                    .child(slide_in(div().w_full().child(body), SharedString::from("hub-body"), &t, Edge::Bottom, t.space_1, t.motion_base)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Block;
    use folio_store::queries::days_from_civil;

    fn entry(id: &str, when_day: Option<i64>, tags: &[&str], extra: serde_json::Value) -> Entry {
        let mut b: Block = serde_json::from_value(serde_json::json!({"id": id, "type": "meeting_note", "text": "Marta: hola\nLuis: adiós"})).unwrap();
        if let serde_json::Value::Object(m) = extra {
            b.extra.extend(m);
        }
        if !tags.is_empty() {
            b.extra.insert("meetingNoteTags".into(), serde_json::json!(tags));
        }
        let meeting = Meeting::from_block(&b).unwrap();
        Entry { page_id: id.into(), page_title: format!("P {id}"), meeting, when_ms: when_day.map(|d| d * DAY_MS + 9 * 3_600_000) }
    }

    #[test]
    fn sections_follow_the_calendar() {
        let today = days_from_civil(2026, 12, 10); // a Thursday
        assert_eq!(weekday(today), 3);
        assert_eq!(section_of(Some(today), today).label, "Hoy");
        assert_eq!(section_of(Some(today - 1), today).label, "Ayer");
        assert_eq!(section_of(Some(today - 2), today).label, "Esta semana"); // Tuesday
        assert_eq!(section_of(Some(today - 3), today).label, "Esta semana"); // Monday
        assert_eq!(section_of(Some(today - 4), today).label, "Diciembre 2026"); // Sunday before
        assert_eq!(section_of(Some(days_from_civil(2026, 11, 3)), today).label, "Noviembre 2026");
        assert_eq!(section_of(None, today).label, "Sin fecha");
        assert!(section_of(Some(today), today).order > section_of(Some(today - 1), today).order);
        assert!(section_of(Some(today - 4), today).order > section_of(Some(days_from_civil(2026, 11, 3)), today).order);
    }

    #[test]
    fn rows_are_grouped_newest_first_and_filtered() {
        let today = days_from_civil(2026, 12, 10);
        let es = vec![
            entry("a", Some(today - 1), &[], serde_json::json!({})),
            entry("b", Some(today), &["equipo"], serde_json::json!({"meetingNoteSummary": {"actionItems": [{"title": "x", "taskBlockId": null}]}})),
            entry("c", None, &[], serde_json::json!({})),
            entry("d", Some(today - 40), &[], serde_json::json!({"meetingNoteBookmarks": [{"id": "1", "timestampMs": 5, "type": "note"}]})),
        ];
        let rows = build_rows(&es, &Filter::default(), today, 0);
        let heads: Vec<_> = rows.iter().filter_map(|r| if let Row::Header { label, count } = r { Some((label.as_str(), *count)) } else { None }).collect();
        assert_eq!(heads, [("Hoy", 1), ("Ayer", 1), ("Octubre 2026", 1), ("Sin fecha", 1)]);
        let open = build_rows(&es, &Filter { open_actions: true, ..Default::default() }, today, 0);
        assert_eq!(open, vec![Row::Header { label: "Hoy".into(), count: 1 }, Row::Meeting(1)]);
        let marks = build_rows(&es, &Filter { bookmarks: true, ..Default::default() }, today, 0);
        assert!(marks.contains(&Row::Meeting(3)) && marks.len() == 2);
        let tag = build_rows(&es, &Filter { tag: Some("equipo".into()), ..Default::default() }, today, 0);
        assert!(tag.contains(&Row::Meeting(1)) && tag.len() == 2);
        let q = build_rows(&es, &Filter { query: "ADIÓS".into(), ..Default::default() }, today, 0);
        assert_eq!(q.iter().filter(|r| matches!(r, Row::Meeting(_))).count(), 4);
        assert!(build_rows(&es, &Filter { query: "zzz".into(), ..Default::default() }, today, 0).is_empty());
    }

    #[test]
    fn local_offset_moves_late_meetings_to_the_next_day() {
        let today = days_from_civil(2026, 12, 10);
        let mut e = entry("a", Some(today - 1), &[], serde_json::json!({}));
        e.when_ms = Some((today - 1) * DAY_MS + 23 * 3_600_000); // 23:00 UTC yesterday
        let rows = build_rows(&[e], &Filter::default(), today, 2 * 3_600_000); // UTC+2: already today
        assert_eq!(rows[0], Row::Header { label: "Hoy".into(), count: 1 });
    }

    #[test]
    fn titles_fall_back_to_the_page() {
        let e = entry("a", None, &[], serde_json::json!({"meetingNoteTitle": "  "}));
        assert_eq!(e.title(), "P a");
        let e = entry("a", None, &[], serde_json::json!({"meetingNoteTitle": "Mi reunión"}));
        assert_eq!(e.title(), "Mi reunión");
    }
}
