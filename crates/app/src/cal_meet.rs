//! Meetings from the calendar (phase 3 of the calendar; mockup `crates/ui/mockup/calendario`, section 11):
//! «Unirse y grabar» on an event, the card and system notice when an event with a meeting link starts,
//! the question when its end passes during its recording, the note prepared a few minutes before, and
//! «Grabar sin preguntar» for the calendars the user marks (off by default: Folio never records without
//! asking otherwise).
//!
//! Provider-agnostic: an event is an [`EventRef`] built from what the calendar shows (own events,
//! subscriptions and accounts alike); a meeting keeps the event's provider, calendar and id
//! ([`crate::meeting::External`]) and the start of the occurrence, so each occurrence of a series has its
//! own note. Every 15 s the app reads the events of the coming hours and the meetings of the notebook
//! off the UI thread (nothing while the notebook is locked) and acts on what fell due since the last
//! look, like `cal_alarms.rs`: what fell due while Folio was closed is not done late, except within
//! [`LATE_MS`].

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use web_time::{Duration, Instant};

use anyhow::Result;
use folio_core::Block;
use folio_core::calendar::{ItemData, ItemKind, JoinKind, JoinLink, Wall};
use folio_store::BlockPatch;
use folio_ui::motion::{Edge, Presence, present};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{AnyElement, App, Context, Global, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Task, div, prelude::*, px};

use crate::app::{Dest, FolioApp};
use crate::cal_model::{day_short, hm};
use crate::clock::Clock;
use crate::edit::BlockOp;
use crate::engine::StartConfig;
use crate::meeting::{External, Meeting};
use crate::meetings_glue::Target;

/// How often the coming events are looked at.
const EVERY: Duration = Duration::from_secs(15);
/// Something this late is still done (a sleeping computer wakes up late).
const LATE_MS: i64 = 5 * 60_000;
/// «Seguir 15 min».
const SNOOZE_MS: i64 = 15 * 60_000;
/// The provider of Folio's own events.
pub const PROVIDER_OWN: &str = "folio";

// ------------------------------------------------------------------------------ the event

/// An occurrence of a calendar event, as a meeting can come from it.
#[derive(Clone, Debug, PartialEq)]
pub struct EventRef {
    /// [`PROVIDER_OWN`], or the provider of the calendar's source (`ics`, `caldav`, `microsoft`…).
    pub provider: String,
    /// The calendar (own) or source (subscription, account calendar) id.
    pub calendar: String,
    pub calendar_name: String,
    /// The event id (own) or the source's id of the item.
    pub id: String,
    pub title: String,
    /// Local start and end of this occurrence.
    pub start: Wall,
    pub end: Wall,
    pub all_day: bool,
    pub recurring: bool,
    pub location: String,
    pub notes: String,
    pub join: Option<JoinLink>,
}

impl EventRef {
    /// What the meeting keeps of the event.
    pub fn external(&self) -> External {
        External { provider: self.provider.clone(), id: self.id.clone(), calendar: Some(self.calendar.clone()), start_ms: Some(self.start.to_ms()) }
    }

    /// The event, whatever occurrence (the index groups notes by it).
    fn series_key(&self) -> String {
        series_key(&self.provider, Some(&self.calendar), &self.id)
    }

    /// This occurrence.
    pub fn key(&self) -> String {
        format!("{}@{}", self.series_key(), self.start.to_ms())
    }

    /// The title, never empty.
    pub fn title_text(&self) -> String {
        if self.title.trim().is_empty() { tr!("cal-meet-untitled") } else { self.title.trim().to_string() }
    }

    /// «Microsoft Teams», or the place, or nothing.
    pub fn where_text(&self) -> String {
        match &self.join {
            Some(j) => service_name(j.kind).to_string(),
            None => self.location.trim().to_string(),
        }
    }
}

fn series_key(provider: &str, calendar: Option<&str>, id: &str) -> String {
    format!("{provider}|{}|{id}", calendar.unwrap_or(""))
}

/// The full name of a meeting service, as the notice and the note say it.
pub fn service_name(kind: JoinKind) -> &'static str {
    match kind {
        JoinKind::Teams => "Microsoft Teams",
        JoinKind::Zoom => "Zoom",
        JoinKind::Meet => "Google Meet",
        JoinKind::Webex => "Webex",
        JoinKind::Jitsi => "Jitsi Meet",
    }
}

/// A meeting was recorded in it (or is being recorded): it is not a prepared note any more.
pub fn is_recorded(m: &Meeting) -> bool {
    m.started_at_ms.is_some() || m.audio.is_some() || !m.segments.is_empty() || m.duration_ms.is_some()
}

// ------------------------------------------------------------------------------ the note

/// The first line of the note: «jue 10 dic · 16:00 – 17:00 · Microsoft Teams · [Unirse](…) · Trabajo».
pub fn info_line(ev: &EventRef) -> String {
    let mut parts = vec![if ev.all_day { tr!("cal-meet-all-day", day = day_short(ev.start.day)) } else { format!("{} · {} – {}", day_short(ev.start.day), hm(ev.start.min), hm(ev.end.min)) }];
    if let Some(j) = &ev.join {
        parts.push(service_name(j.kind).to_string());
        parts.push(format!("[{}]({})", tr!("cal-meet-join-link"), j.url));
    }
    let place = ev.location.trim();
    // a place that is only the meeting's address is already said
    if !place.is_empty() && !ev.join.as_ref().is_some_and(|j| place.contains(&j.url)) {
        parts.push(place.to_string());
    }
    if !ev.calendar_name.trim().is_empty() {
        parts.push(ev.calendar_name.trim().to_string());
    }
    parts.join(" · ")
}

/// The lines of the event's description that make its agenda (the meeting link and empty lines left out).
pub fn agenda(notes: &str, join: Option<&JoinLink>) -> Vec<String> {
    notes
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim())
        .filter(|l| !l.is_empty() && !join.is_some_and(|j| l.contains(&j.url)))
        .map(str::to_string)
        .collect()
}

/// The blocks of an event's note after its first one: the meeting card, «Orden del día» with the
/// description, and «Notas» with an empty line. `page_id` prefixes the ids.
pub fn note_blocks(page_id: &str, title: &str, ev: &EventRef, started: Option<i64>) -> (String, Vec<Block>) {
    let blk = |kind: &str, text: String| Block { id: format!("{page_id}_{}", crate::ids::uuid_v4()), kind: kind.into(), text, depth: 0, checked: None, extra: Default::default() };
    let meeting_id = format!("{page_id}_{}", crate::ids::uuid_v4());
    let mut m = crate::meeting::new_block(meeting_id.clone(), title, Some(&ev.external()));
    if let Some(s) = started {
        crate::meetings_glue::starting(&mut m.extra, s);
    }
    let mut v = vec![m, blk("h2", tr!("cal-meet-agenda"))];
    let items = agenda(&ev.notes, ev.join.as_ref());
    if items.is_empty() {
        v.push(blk("bullet", String::new()));
    } else {
        v.extend(items.into_iter().map(|l| blk("bullet", l)));
    }
    v.push(blk("h2", tr!("cal-meet-notes")));
    v.push(blk("paragraph", String::new()));
    (meeting_id, v)
}

/// Fill a page just created (its first block is `{page}_b0`) with the event's note: (page, meeting block).
/// Blocking.
pub fn write_note(writer: &crate::writer::WriterHandle, page_id: &str, title: &str, ev: &EventRef, started: Option<i64>) -> (String, String) {
    let b0 = format!("{page_id}_b0");
    let (meeting_id, blocks) = note_blocks(page_id, title, ev, started);
    let mut ops = vec![BlockOp::Fields { id: b0.clone(), patch: BlockPatch { kind: Some("paragraph".into()), text: Some(info_line(ev)), ..Default::default() }, base: None }];
    let mut prev = b0;
    for b in blocks {
        let id = b.id.clone();
        ops.push(BlockOp::Insert { prev: Some(prev), next: None, block: b });
        prev = id;
    }
    writer.send_ops(page_id, ops);
    writer.flush(Duration::from_secs(10));
    (page_id.to_string(), meeting_id)
}

// ------------------------------------------------------------------------------ notes linked to events

/// A meeting linked to an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRef {
    pub page_id: String,
    pub block_id: String,
    pub start_ms: Option<i64>,
    /// Recorded (or recording): no longer only prepared.
    pub recorded: bool,
}

/// The notebook's meetings by the event they came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteIndex {
    map: HashMap<String, Vec<NoteRef>>,
}

impl NoteIndex {
    pub fn from_meetings<'a>(rows: impl IntoIterator<Item = (&'a str, &'a Meeting)>) -> Self {
        let mut ix = Self::default();
        for (page_id, m) in rows {
            if let Some(e) = &m.external {
                let r = NoteRef { page_id: page_id.to_string(), block_id: m.block_id.clone(), start_ms: e.start_ms, recorded: is_recorded(m) };
                ix.map.entry(series_key(&e.provider, e.calendar.as_deref(), &e.id)).or_default().push(r);
            }
        }
        ix
    }

    pub fn insert(&mut self, ev: &EventRef, r: NoteRef) {
        self.insert_at(ev.series_key(), r);
    }

    fn insert_at(&mut self, key: String, r: NoteRef) {
        let v = self.map.entry(key).or_default();
        v.retain(|x| x.block_id != r.block_id);
        v.push(r);
    }

    /// The note of this occurrence: one made for its start; for a single event, any of its notes (it
    /// may have been moved since). A recorded one wins over a prepared one.
    pub fn find(&self, ev: &EventRef) -> Option<&NoteRef> {
        let v = self.map.get(&ev.series_key())?;
        let start = ev.start.to_ms();
        let fits = |r: &&NoteRef| r.start_ms == Some(start) || (!ev.recurring && r.start_ms.is_none());
        let exact: Vec<&NoteRef> = v.iter().filter(fits).collect();
        let pool: Vec<&NoteRef> = if exact.is_empty() && !ev.recurring { v.iter().collect() } else { exact };
        pool.iter().find(|r| r.recorded).or(pool.first()).copied()
    }
}

/// A calendar «Grabar sin preguntar» can be set for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalChoice {
    pub id: String,
    pub name: String,
    /// Palette key.
    pub color: String,
}

/// What the calendar screen and Ajustes read: the notes linked to events, whether something records
/// (and for which event), and the notebook's calendars. Kept by the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    pub notes: NoteIndex,
    pub busy: bool,
    /// The occurrence being recorded ([`EventRef::key`]), when the recording came from one.
    pub recording: Option<String>,
    pub calendars: Vec<CalChoice>,
    /// Quill can be asked.
    pub quill: bool,
}

impl Global for Links {}

/// The links as they are now (empty when the app has not set them).
pub fn links(cx: &App) -> Links {
    cx.try_global::<Links>().cloned().unwrap_or_default()
}

/// Where an event's meeting notes open (Ajustes › Reuniones › «Abrir las notas en»).
pub fn notes_dest(cx: &App) -> Dest {
    if crate::meeting_prefs::get(cx).cal_notes_new_tab { Dest::NewTab } else { Dest::Current }
}

/// How far from its old time a moved occurrence is looked for.
const MOVED_DAYS: i64 = 60;

/// A time taken out of a series with «Solo este» (moved or changed) becomes an event of its own, with a
/// new id: the note made for that time follows it. Among `candidates` (calendar, id, data: events that
/// do not repeat, of the same calendar or account), the one with the series' title closest to the old
/// time `was`; only if that time really was taken out of the series (`master`). Its calendar, id and start.
pub fn replacement<'a>(master: &ItemData, was: Wall, candidates: impl IntoIterator<Item = (&'a str, &'a str, &'a ItemData)>, offset_at: &dyn Fn(i64) -> i64) -> Option<(String, String, Wall)> {
    master.rrule.as_ref()?;
    if !master.exdates.iter().any(|w| w.to_wall(offset_at) == was) {
        return None;
    }
    let title = master.title.trim();
    candidates
        .into_iter()
        .filter(|(_, _, d)| d.rrule.is_none() && d.title.trim() == title)
        .map(|(cal, id, d)| (cal.to_string(), id.to_string(), d.start.to_wall(offset_at)))
        .filter(|(_, _, start)| (start.day - was.day).abs() <= MOVED_DAYS)
        .min_by_key(|(_, _, start)| (start.to_ms() - was.to_ms()).abs())
}

/// The notebook's meetings by event, with the notes of times taken out of their series given to the
/// event that replaced each ([`replacement`]). Blocking.
fn note_index(store: &folio_store::Store) -> Result<NoteIndex> {
    let rows = store.meeting_blocks()?;
    let metas: Vec<(String, Meeting)> = rows.iter().filter_map(|r| Meeting::from_block(&r.block).map(|m| (r.page_id.clone(), m))).collect();
    let mut ix = NoteIndex::from_meetings(metas.iter().map(|(p, m)| (p.as_str(), m)));
    let off = &crate::cal_data::offset_at;
    for (page_id, m) in &metas {
        let Some(e) = &m.external else { continue };
        let Some(was) = e.start_ms.map(Wall::from_ms) else { continue };
        let (from, to) = (was.day - MOVED_DAYS, was.day + MOVED_DAYS + 1);
        let found = if e.provider == PROVIDER_OWN {
            let Some(master) = store.cal_get_event(&e.id)? else { continue };
            let events = store.cal_events_between(from, to)?;
            replacement(&master.data, was, events.iter().map(|x| (x.calendar_id.as_str(), x.id.as_str(), &x.data)), off)
        } else {
            let Some(cal) = e.calendar.as_deref() else { continue };
            let items: Vec<(String, folio_core::calendar::ExternalItem)> = store.cal_source_items_between(from, to)?.into_iter().filter(|(sid, _)| sid == cal).collect();
            let Some(master) = items.iter().find(|(_, it)| it.external_id == e.id).map(|(_, it)| it.data.clone()) else { continue };
            replacement(&master, was, items.iter().filter(|(_, it)| it.kind == ItemKind::Event).map(|(sid, it)| (sid.as_str(), it.external_id.as_str(), &it.data)), off)
        };
        if let Some((cal, id, start)) = found {
            let r = NoteRef { page_id: page_id.clone(), block_id: m.block_id.clone(), start_ms: Some(start.to_ms()), recorded: is_recorded(m) };
            ix.insert_at(series_key(&e.provider, Some(&cal), &id), r);
        }
    }
    Ok(ix)
}

/// The people invited to the event a meeting came from (names to offer for its speakers). Folio's own
/// events have none; an event no longer in the calendar gives none. Blocking.
pub fn attendees(store: &folio_store::Store, e: &External) -> Vec<String> {
    if e.provider == PROVIDER_OWN {
        return Vec::new();
    }
    let Some(cal) = e.calendar.as_deref() else { return Vec::new() };
    let items = match e.start_ms.map(Wall::from_ms) {
        Some(w) => store.cal_source_items_between(w.day - MOVED_DAYS, w.day + MOVED_DAYS + 1),
        None => store.cal_source_items_all(),
    };
    items.ok().into_iter().flatten().find(|(sid, it)| sid == cal && it.external_id == e.id).map(|(_, it)| it.data.attendees).unwrap_or_default()
}

// ------------------------------------------------------------------------------ what falls due

/// An occurrence of the coming hours, with its UTC start and end.
#[derive(Clone, Debug, PartialEq)]
pub struct Upcoming {
    pub ev: EventRef,
    pub start_utc: i64,
    pub end_utc: i64,
    /// Its own reminders (`cal_alarms.rs`), so the same notice is not sent twice.
    pub alarms: Vec<u32>,
}

/// What the settings ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Minutes before the start of the card and system notice; `None`: off.
    pub warn: Option<u32>,
    /// Minutes before the start the note is prepared; `None`: off.
    pub prep: Option<u32>,
    /// Calendars recorded without asking; empty: never.
    pub auto: Vec<String>,
}

impl Plan {
    pub fn from_prefs(p: &crate::meeting_prefs::MeetingPrefs) -> Self {
        Self {
            warn: p.cal_warn.then_some(p.cal_warn_min),
            prep: p.cal_prep.then_some(p.cal_prep_min),
            auto: if p.cal_auto { p.cal_auto_calendars.clone() } else { Vec::new() },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The card in Folio and the system notice (`lead` minutes before).
    Notice { lead: u32 },
    /// Prepare the note.
    Prepare,
    /// Start recording without asking.
    Record,
}

/// What is due at `until_ms` (UTC) for events that had not started at `after_ms` (the last look), in time
/// order: index into `list` and what to do. The notice and the note come as soon as their time is
/// reached (the caller does each once); recording without asking only in `(after_ms, until_ms]`, at the
/// start. Only timed events with a meeting link.
pub fn due_between(list: &[Upcoming], after_ms: i64, until_ms: i64, plan: &Plan) -> Vec<(usize, Act)> {
    let mut out: Vec<(i64, usize, Act)> = Vec::new();
    let fell = |at: i64| at > after_ms && at <= until_ms;
    for (i, u) in list.iter().enumerate() {
        if u.ev.all_day || u.ev.join.is_none() {
            continue;
        }
        // the card and the note also come late (an event made a minute before it starts), never once it began
        let before_start = |at: i64| at <= until_ms && u.start_utc > after_ms;
        if let Some(lead) = plan.warn {
            let at = u.start_utc - i64::from(lead) * 60_000;
            if before_start(at) {
                let left = ((u.start_utc - until_ms).max(0) + 59_999) / 60_000;
                out.push((at, i, Act::Notice { lead: lead.min(left as u32) }));
            }
        }
        if let Some(lead) = plan.prep {
            let at = u.start_utc - i64::from(lead) * 60_000;
            if before_start(at) {
                out.push((at, i, Act::Prepare));
            }
        }
        if plan.auto.contains(&u.ev.calendar) && fell(u.start_utc) {
            out.push((u.start_utc, i, Act::Record));
        }
    }
    out.sort_by_key(|(at, i, a)| (*at, *i, !matches!(a, Act::Notice { .. })));
    out.into_iter().map(|(_, i, a)| (i, a)).collect()
}

/// «Empieza ahora» / «Empieza en 5 min».
pub fn lead_text(lead: u32) -> String {
    if lead == 0 { tr!("cal-meet-starts-now") } else { tr!("cal-meet-starts-in", n = lead) }
}

/// The hour and minute of a UTC instant, local.
fn local_hm(utc_ms: i64) -> String {
    let local = utc_ms + crate::cal_data::offset_at(utc_ms);
    hm((local.rem_euclid(86_400_000) / 60_000) as u32)
}

// ------------------------------------------------------------------------------ the end of the event

/// The question at the end of an event recorded from the calendar.
#[derive(Clone, Debug, PartialEq)]
pub struct EndWatch {
    pub block_id: String,
    /// When the question is asked next (UTC); `None`: never again in this meeting («Seguir»).
    pub ask_at: Option<i64>,
    pub asking: bool,
    /// «17:00»: the end of the event, and «16:00»: when the recording began (local).
    pub end_hm: String,
    pub since_hm: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Stop,
    Snooze,
    Keep,
}

impl EndWatch {
    /// Whether to start asking at `now`.
    pub fn due(&self, now_ms: i64) -> bool {
        !self.asking && self.ask_at.is_some_and(|a| now_ms >= a)
    }

    /// Take an answer given at `now`.
    pub fn answer(&mut self, a: Answer, now_ms: i64) {
        self.asking = false;
        self.ask_at = match a {
            Answer::Snooze => Some(now_ms + SNOOZE_MS),
            Answer::Keep | Answer::Stop => None,
        };
    }
}

/// What the floating window shows of the question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub title: String,
    pub detail: String,
}

// ------------------------------------------------------------------------------ the app's state

/// A card in Folio about an event that starts.
pub struct Notice {
    id: usize,
    ev: EventRef,
    lead: u32,
    /// Its recording already started without asking.
    recording: bool,
    /// «Grabar sin preguntar» could not start (no model or device): the card says so.
    auto_failed: bool,
    end_utc: i64,
    presence: Presence,
}

pub struct CalMeet {
    db: Option<PathBuf>,
    checked_ms: i64,
    next: Option<Instant>,
    job: Option<Task<()>>,
    /// What was already done, per occurrence and kind (`n:`, `p:`, `a:` + key).
    done: HashSet<String>,
    /// Notes being made now (their event keys): never two for one event.
    preparing: HashSet<String>,
    /// The events of the coming hours as read last (the meeting card's «Grabar reunión» finds its event here).
    upcoming: Vec<Upcoming>,
    notices: Vec<Notice>,
    notice_seq: usize,
    /// The event of the recording in progress.
    rec: Option<EventRef>,
    end: Option<EndWatch>,
    ask_presence: Presence,
    /// The question as last asked (drawn while its card leaves).
    last_ask: Option<Ask>,
    shown: Links,
}

impl Default for CalMeet {
    fn default() -> Self {
        Self {
            db: None,
            checked_ms: 0,
            next: None,
            job: None,
            done: HashSet::new(),
            preparing: HashSet::new(),
            upcoming: Vec::new(),
            notices: Vec::new(),
            notice_seq: 0,
            rec: None,
            end: None,
            ask_presence: Presence::new(false),
            last_ask: None,
            shown: Links::default(),
        }
    }
}

/// What a look at the notebook found.
struct Look {
    upcoming: Vec<Upcoming>,
    notes: NoteIndex,
    calendars: Vec<CalChoice>,
}

/// Read the events of the coming hours and the meetings of the notebook. Blocking.
fn read(db: &Path, today: i64, offset_at: &dyn Fn(i64) -> i64) -> Result<Look> {
    let store = crate::opener::open_reader(db)?;
    let (from, to) = (today - 1, today + 2);
    let cals: Vec<_> = store.cal_calendars()?;
    let sources: Vec<_> = store.cal_sources()?;
    let mut calendars: Vec<CalChoice> = cals.iter().map(|c| CalChoice { id: c.id.clone(), name: c.name.clone(), color: c.color.clone() }).collect();
    calendars.extend(sources.iter().map(|s| CalChoice { id: s.id.clone(), name: s.name.clone(), color: s.color.clone() }));
    let mut items: Vec<(String, String, String, String, ItemData)> = Vec::new();
    for e in store.cal_events_between(from, to)? {
        if let Some(c) = cals.iter().find(|c| c.id == e.calendar_id && c.visible) {
            items.push((PROVIDER_OWN.into(), c.id.clone(), c.name.clone(), e.id, e.data));
        }
    }
    for (sid, it) in store.cal_source_items_between(from, to)? {
        if it.kind != ItemKind::Event {
            continue;
        }
        if let Some(s) = sources.iter().find(|s| s.id == sid && s.visible && s.provider != folio_store::CAL_JOINT) {
            items.push((crate::syscal::everywhere(&s.provider).to_string(), s.id.clone(), s.name.clone(), it.external_id, it.data));
        }
    }
    let mut upcoming = Vec::new();
    for (provider, calendar, calendar_name, id, data) in items {
        let join = folio_core::calendar::find_join(data.url.as_deref(), &data.location, &data.notes);
        for o in folio_core::calendar::expand(&data, today - 1, to, offset_at) {
            let ev = EventRef {
                provider: provider.clone(),
                calendar: calendar.clone(),
                calendar_name: calendar_name.clone(),
                id: id.clone(),
                title: data.title.clone(),
                start: o.start,
                end: o.end,
                all_day: o.all_day,
                recurring: o.recurring,
                location: data.location.clone(),
                notes: data.notes.clone(),
                join: join.clone(),
            };
            upcoming.push(Upcoming { start_utc: crate::cal_alarms::utc_of(o.start, offset_at), end_utc: crate::cal_alarms::utc_of(o.end, offset_at), alarms: data.alarms.clone(), ev });
        }
    }
    let notes = note_index(&store)?;
    Ok(Look { upcoming, notes, calendars })
}

impl FolioApp {
    /// Called from the app's tick (every 120 ms): the end-of-event question, the cards that end, and
    /// every 15 s a look at the coming events.
    /// The timed event on at `now` (UTC ms; from five minutes before its start), for a call: one with a link of
    /// `service`'s first, then one with any meeting link, then any.
    pub(crate) fn cal_meet_event_now(&self, now: i64, service: Option<crate::call_detect::Service>) -> Option<EventRef> {
        let on: Vec<&Upcoming> = self.calmeet.upcoming.iter().filter(|u| !u.ev.all_day && u.start_utc - 5 * 60_000 <= now && now <= u.end_utc).collect();
        let rank = |u: &Upcoming| match (&u.ev.join, service) {
            (Some(j), Some(s)) if s.matches(j.kind) => 0,
            (Some(_), _) => 1,
            (None, _) => 2,
        };
        on.into_iter().min_by_key(|u| (rank(u), (u.start_utc - now).abs())).map(|u| u.ev.clone())
    }

    pub(crate) fn cal_meet_tick(&mut self, cx: &mut Context<Self>) {
        let now = Clock::now().now_ms;
        self.cal_meet_end_tick(now, cx);
        // the cards of events that are over leave by themselves
        let hold = tokens(cx).motion_base;
        let mut gone = false;
        for n in self.calmeet.notices.iter_mut() {
            if n.presence.is_open() && now >= n.end_utc {
                n.presence.set(false, hold, cx);
            }
            gone |= !n.presence.mounted();
        }
        if gone {
            self.calmeet.notices.retain(|n| n.presence.mounted());
        }

        let db = self.db.clone().filter(|_| !self.in_memory && !self.is_locked());
        let c = &mut self.calmeet;
        if c.db != db {
            // another notebook, or locked: start over from now (nothing old is done), forget its cards
            c.db = db.clone();
            c.checked_ms = now - 60_000;
            c.next = None;
            c.job = None;
            c.done.clear();
            c.upcoming.clear();
            c.notices.clear();
            c.shown.notes = NoteIndex::default();
            c.shown.calendars.clear();
            self.cal_meet_publish(cx);
        }
        let Some(db) = db else { return };
        let c = &mut self.calmeet;
        let t = Instant::now();
        if c.job.is_some() || c.next.is_some_and(|n| t < n) {
            return;
        }
        c.next = Some(t + EVERY);
        let clock = Clock::now();
        let after = c.checked_ms.max(clock.now_ms - LATE_MS);
        c.job = Some(cx.spawn(async move |this, cx| {
            let d = db.clone();
            let res = cx.background_executor().spawn(async move { read(&d, clock.today(), &crate::cal_data::offset_at) }).await;
            let _ = this.update(cx, |this, cx| {
                this.calmeet.job = None;
                if this.calmeet.db.as_ref() != Some(&db) || this.is_locked() {
                    return;
                }
                match res {
                    Ok(look) => this.cal_meet_looked(look, after, clock.now_ms, cx),
                    Err(e) => crate::diag::warn("calendar: could not check the calendar meetings", &[("error", crate::diag::err(&e))]),
                }
            });
        }));
    }

    /// Look again soon (a note was made or removed, the settings changed).
    pub(crate) fn cal_meet_refresh(&mut self) {
        self.calmeet.next = None;
    }

    fn cal_meet_looked(&mut self, look: Look, after: i64, now: i64, cx: &mut Context<Self>) {
        let c = &mut self.calmeet;
        c.checked_ms = now;
        c.upcoming = look.upcoming;
        // notes made since the look began are kept until the next look sees them
        let mut notes = look.notes;
        if let Some(ev) = &c.rec
            && let Some(r) = c.shown.notes.find(ev).cloned()
            && notes.find(ev).is_none()
        {
            notes.insert(ev, r);
        }
        c.shown.notes = notes;
        c.shown.calendars = look.calendars;
        let plan = Plan::from_prefs(&crate::meeting_prefs::get(cx));
        let due = due_between(&self.calmeet.upcoming, after, now, &plan);
        for (i, act) in due {
            let u = self.calmeet.upcoming[i].clone();
            let key = u.ev.key();
            let tag = match act {
                Act::Notice { .. } => "n",
                Act::Prepare => "p",
                Act::Record => "a",
            };
            // once per occurrence, also across a restart of Folio (`notified.rs`); the note counts as done
            // only once it was made (or failed with a toast), so a look without a writer tries again
            if act == Act::Prepare {
                if self.calmeet.done.contains(&format!("p:{key}")) || crate::notified::seen(&format!("meet-p:{key}"), now) {
                    continue;
                }
            } else if !self.calmeet.done.insert(format!("{tag}:{key}")) || !crate::notified::first(&format!("meet-{tag}:{key}"), now) {
                continue;
            }
            crate::diag::info(
                "calendar: calendar meeting, action",
                &[("action", match act { Act::Notice { .. } => "notice", Act::Prepare => "prepare note", Act::Record => "record without asking" }.into()), ("kind", crate::cal_accounts::provider_word(&u.ev.provider).into())],
            );
            match act {
                Act::Notice { lead } => self.cal_meet_notice(&u, lead, cx),
                Act::Prepare => {
                    if self.calmeet.shown.notes.find(&u.ev).is_none() {
                        self.cal_meet_make_note(u.ev.clone(), false, cx);
                    }
                }
                Act::Record => self.cal_meet_auto(&u, cx),
            }
        }
        self.cal_meet_publish(cx);
    }

    // -- notices ---------------------------------------------------------------------------------

    fn cal_meet_notice(&mut self, u: &Upcoming, lead: u32, cx: &mut Context<Self>) {
        let ev = &u.ev;
        if self.calmeet.notices.iter().any(|n| n.presence.is_open() && n.ev.key() == ev.key()) {
            return;
        }
        // the event's own reminder at the same moment already says it in the system
        if !u.alarms.contains(&lead) {
            crate::tray::notify_open(&ev.title_text(), &format!("{} · {}", lead_text(lead), ev.where_text()));
        }
        let hold = tokens(cx).motion_base;
        let mut presence = Presence::new(false);
        presence.set(true, hold, cx);
        self.calmeet.notice_seq += 1;
        let recording = self.calmeet.rec.as_ref().is_some_and(|r| r.key() == ev.key()) && self.meet.busy();
        self.calmeet.notices.push(Notice { id: self.calmeet.notice_seq, ev: ev.clone(), lead, recording, auto_failed: false, end_utc: u.end_utc, presence });
        cx.notify();
    }

    fn cal_meet_dismiss(&mut self, id: usize, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if let Some(n) = self.calmeet.notices.iter_mut().find(|n| n.id == id) {
            n.presence.set(false, hold, cx);
        }
    }

    /// «Grabar sin preguntar» at the start of an event of a marked calendar.
    fn cal_meet_auto(&mut self, u: &Upcoming, cx: &mut Context<Self>) {
        let ev = u.ev.clone();
        let started = !self.meet.busy() && self.meet_ready_now(cx) && {
            let note = self.calmeet.shown.notes.find(&ev).filter(|n| !n.recorded).cloned();
            self.cal_meet_begin(ev.clone(), note, false, cx).is_ok()
        };
        if !started {
            crate::diag::warn("calendar: could not record without asking", &[("kind", crate::cal_accounts::provider_word(&ev.provider).into()), ("busy", self.meet.busy().into())]);
        }
        if started {
            self.toast(tr!("cal-meet-recording-unasked", title = ev.title_text()), folio_ui::overlays::ToastTone::Neutral, Some((tr!("cal-meet-stop").as_str(), std::rc::Rc::new(|app: &mut FolioApp, cx: &mut Context<FolioApp>| app.meet_live_cmd(crate::meeting_page::LiveCmd::Stop, cx)))), cx);
        }
        // the card says what happened (and offers to join); without its own notice, one now
        let key = ev.key();
        if let Some(n) = self.calmeet.notices.iter_mut().find(|n| n.presence.is_open() && n.ev.key() == key) {
            n.recording = started;
            n.auto_failed = !started && !self.meet.busy();
        } else {
            let lead = 0;
            self.calmeet.done.insert(format!("n:{key}"));
            crate::notified::first(&format!("meet-n:{key}"), Clock::now().now_ms);
            self.cal_meet_notice(u, lead, cx);
            if let Some(n) = self.calmeet.notices.last_mut() {
                n.recording = started;
                n.auto_failed = !started && !self.meet.busy();
            }
        }
        cx.notify();
    }

    // -- recording ----------------------------------------------------------------------------------

    /// Start recording the event now: its prepared note's block, or a new note. Never opens the sheet.
    fn cal_meet_begin(&mut self, ev: EventRef, note: Option<NoteRef>, open: bool, cx: &mut Context<Self>) -> Result<(), crate::engine::EngineError> {
        let cfg = StartConfig {
            title: ev.title_text(),
            language: Some(crate::meeting_prefs::get(cx).language).filter(|l| l != "auto"),
            mic: true,
            system: true,
            live_transcript: true, expected_speakers: None, far: false,
        };
        let target = match note {
            Some(n) => Target::Existing { page: n.page_id, block: n.block_id },
            None => Target::NewPage,
        };
        self.meet_begin(cfg, target, Some(ev), open, cx)
    }

    /// «Unirse y grabar» (with `join`) or «Grabar reunión»: one gesture opens the link, makes (or takes)
    /// the note and records. Without a model or devices the sheet opens instead, already filled in.
    /// «Preparar con Quill»: a question of a chat of its own, with what the event says.
    pub(crate) fn cal_meet_prepare(&mut self, ev: &EventRef, cx: &mut Context<Self>) {
        let when = if ev.all_day { crate::clock::long_date(ev.start.day) } else { format!("{}, {}", crate::clock::long_date(ev.start.day), hm(ev.start.min)) };
        let people = self.db.as_ref().and_then(|db| crate::opener::open_reader(db).ok()).map(|s| attendees(&s, &ev.external())).unwrap_or_default();
        let mut q = tr!("cal-meet-prepare-ask", title = ev.title_text().as_str(), when = when.as_str());
        if !people.is_empty() {
            q = format!("{q}\n{}", tr!("cal-meet-prepare-people", people = people.join(", ").as_str()));
        }
        self.quill.hub.update(cx, |h, cx| h.new_chat(cx));
        self.quill_ask(q, cx);
    }

    pub(crate) fn cal_meet_record(&mut self, ev: EventRef, join: bool, cx: &mut Context<Self>) {
        if self.meet.busy() {
            self.toast_info(tr!("cal-meet-busy"), cx);
            return;
        }
        if join && let Some(j) = &ev.join {
            crate::kinds::open_url(cx, &j.url);
        }
        let note = self.calmeet.shown.notes.find(&ev).filter(|n| !n.recorded).cloned();
        if self.meet_ready_now(cx) {
            match self.cal_meet_begin(ev.clone(), note.clone(), false, cx) {
                Ok(()) => {
                    self.toast(
                        tr!("cal-meet-recording", title = ev.title_text()),
                        folio_ui::overlays::ToastTone::Neutral,
                        Some((tr!("cal-meet-view").as_str(), std::rc::Rc::new(|app: &mut FolioApp, cx: &mut Context<FolioApp>| app.meet_open_live(cx)))),
                        cx,
                    );
                    return;
                }
                Err(e) => {
                    crate::diag::warn("calendar: could not start recording the event", &[("kind", crate::cal_accounts::provider_word(&ev.provider).into()), ("error", crate::diag::text(format!("{e:?}")))]);
                }
            }
        }
        self.cal_meet_open_sheet(ev, note, cx);
    }

    /// The «Nueva reunión» sheet for an event: its title, and its prepared note as the page.
    fn cal_meet_open_sheet(&mut self, ev: EventRef, note: Option<NoteRef>, cx: &mut Context<Self>) {
        self.meet_open_sheet(cx);
        let title = ev.title_text();
        self.meet.sheet_title.update(cx, |f, cx| f.set_value(&title, cx));
        let page_title = note.as_ref().map(|n| self.rows.iter().find(|r| r.id == n.page_id).map(|r| r.title.to_string()).unwrap_or_else(|| title.clone()));
        if let Some(s) = self.meet.sheet.as_mut() {
            if let (Some(n), Some(pt)) = (&note, page_title) {
                s.page = Some((n.page_id.clone(), pt));
                s.block = Some((n.page_id.clone(), n.block_id.clone()));
            }
            s.event = Some(ev);
        }
        cx.notify();
    }

    /// The meeting card's «Grabar reunión» in a prepared note (the page shown now).
    pub(crate) fn cal_meet_record_current(&mut self, cx: &mut Context<Self>) {
        let Some(page_id) = self.current_page_id().map(str::to_string) else { return };
        if self.meet.busy() {
            self.toast_info(tr!("cal-meet-busy"), cx);
            return;
        }
        let Some(db) = self.db.clone() else { return };
        cx.spawn(async move |this, cx| {
            let p2 = page_id.clone();
            let block = cx
                .background_spawn(async move { crate::opener::open_reader(&db).and_then(|s| s.load_blocks(&p2)).ok().and_then(|bs| bs.into_iter().find(|b| b.kind == "meeting_note")) })
                .await;
            this.update(cx, |this, cx| {
                let Some(m) = block.as_ref().and_then(Meeting::from_block) else { return };
                if is_recorded(&m) {
                    this.meet_open_current(cx);
                    return;
                }
                let note = NoteRef { page_id: page_id.clone(), block_id: m.block_id.clone(), start_ms: None, recorded: false };
                // its event, when it is one of the coming hours (the end-of-event question needs it)
                let ev = m.external.as_ref().and_then(|e| {
                    this.calmeet
                        .upcoming
                        .iter()
                        .find(|u| u.ev.provider == e.provider && Some(&u.ev.calendar) == e.calendar.as_ref() && u.ev.id == e.id && (e.start_ms.is_none() || e.start_ms == Some(u.ev.start.to_ms())))
                        .map(|u| u.ev.clone())
                });
                let title = m.title.clone().unwrap_or_else(|| this.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or_default());
                if this.meet_ready_now(cx) {
                    let cfg = StartConfig {
                        title: if title.trim().is_empty() { tr!("cal-meet-untitled") } else { title.clone() },
                        language: Some(crate::meeting_prefs::get(cx).language).filter(|l| l != "auto"),
                        mic: true,
                        system: true,
                        live_transcript: true, expected_speakers: None, far: false,
                    };
                    if this.meet_begin(cfg, Target::Existing { page: note.page_id.clone(), block: note.block_id.clone() }, ev.clone(), false, cx).is_ok() {
                        return;
                    }
                }
                // the sheet, with this page and its block chosen
                this.meet_open_sheet(cx);
                this.meet.sheet_title.update(cx, |f, cx| f.set_value(&title, cx));
                if let Some(s) = this.meet.sheet.as_mut() {
                    s.page = Some((page_id.clone(), this.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or(title)));
                    s.block = Some((page_id, note.block_id));
                    s.event = ev;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A recording began (`meet_begin`): remember its event for the card, the index and the question at
    /// the end of the event.
    pub(crate) fn cal_meet_recording(&mut self, ev: Option<EventRef>, page_id: &str, block_id: &str, cx: &mut Context<Self>) {
        let now = Clock::now().now_ms;
        self.calmeet.end = None;
        self.calmeet.rec = ev.clone();
        let Some(ev) = ev else {
            self.cal_meet_publish(cx);
            return;
        };
        self.calmeet.shown.notes.insert(&ev, NoteRef { page_id: page_id.into(), block_id: block_id.into(), start_ms: Some(ev.start.to_ms()), recorded: true });
        let end = crate::cal_alarms::utc_of(ev.end, &crate::cal_data::offset_at);
        if crate::meeting_prefs::get(cx).cal_end_ask && !ev.all_day && end > now {
            self.calmeet.end = Some(EndWatch { block_id: block_id.into(), ask_at: Some(end), asking: false, end_hm: hm(ev.end.min), since_hm: local_hm(now) });
        }
        let key = ev.key();
        for n in self.calmeet.notices.iter_mut().filter(|n| n.ev.key() == key) {
            n.recording = true;
            n.auto_failed = false;
        }
        self.cal_meet_publish(cx);
    }

    // -- notes -------------------------------------------------------------------------------------

    /// Make the event's note (never a second one): prepared before it starts (`open` false: a toast says
    /// so) or «Crear reunión desde este evento» in its sheet (`open`: the note opens).
    pub(crate) fn cal_meet_make_note(&mut self, ev: EventRef, open: bool, cx: &mut Context<Self>) {
        let key = ev.key();
        if let Some(n) = self.calmeet.shown.notes.find(&ev).cloned() {
            if open {
                self.go_to(&n.page_id, notes_dest(cx), None, false, cx);
            }
            return;
        }
        if !self.calmeet.preparing.insert(key.clone()) {
            return;
        }
        let (Some(writer), Some(db)) = (self.writer.clone(), self.db.clone()) else {
            self.calmeet.preparing.remove(&key);
            return;
        };
        cx.spawn(async move |this, cx| {
            let ev2 = ev.clone();
            let made = cx
                .background_spawn(async move {
                    // looked at again on disk: a note made since the last look (another window, a sync) wins
                    let existing = crate::opener::open_reader(&db).and_then(|s| note_index(&s)).ok().and_then(|ix| ix.find(&ev2).cloned());
                    match existing {
                        Some(n) => Ok((n, false)),
                        None => crate::meetings_glue::make_meeting_page(&writer, &db, &ev2.title_text(), None, Some(&ev2))
                            .map(|(page_id, block_id)| (NoteRef { page_id, block_id, start_ms: Some(ev2.start.to_ms()), recorded: false }, true)),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.calmeet.preparing.remove(&ev.key());
                // prepared (or failed, said once): not again for this occurrence, also after a restart
                this.calmeet.done.insert(format!("p:{}", ev.key()));
                crate::notified::first(&format!("meet-p:{}", ev.key()), Clock::now().now_ms);
                match made {
                    Ok((n, fresh)) => {
                        this.calmeet.shown.notes.insert(&ev, n.clone());
                        this.cal_meet_publish(cx);
                        let page = n.page_id.clone();
                        if open {
                            this.after_tree.push(Box::new(move |this, cx| this.go_to(&page, notes_dest(cx), None, false, cx)));
                            this.reload_tree(None, cx);
                        } else if fresh {
                            this.reload_tree(None, cx);
                            this.toast(
                                tr!("cal-meet-note-ready", title = ev.title_text()),
                                folio_ui::overlays::ToastTone::Neutral,
                                Some((tr!("cal-meet-open").as_str(), std::rc::Rc::new(move |app: &mut FolioApp, cx: &mut Context<FolioApp>| app.go_to(&page, notes_dest(cx), None, false, cx)))),
                                cx,
                            );
                        }
                    }
                    Err(e) => this.toast_error(tr!("cal-meet-note-failed", title = ev.title_text(), detail = e.to_string()), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Open an event's note.
    pub(crate) fn cal_meet_open_note(&mut self, page_id: &str, cx: &mut Context<Self>) {
        self.go_to(page_id, notes_dest(cx), None, false, cx);
    }

    // -- the end of the event ---------------------------------------------------------------------------

    fn cal_meet_end_tick(&mut self, now: i64, cx: &mut Context<Self>) {
        let recording = self.meet.is_recording();
        let Some(w) = self.calmeet.end.as_mut() else { return };
        if recording && w.due(now) {
            w.asking = true;
            let hold = tokens(cx).motion_base;
            self.calmeet.ask_presence.set(true, hold, cx);
            self.calmeet.last_ask = self.cal_meet_ask();
            self.cal_meet_push_ask(cx);
            cx.notify();
        }
    }

    /// The end-of-event question is up (the tab strip's pill shows it).
    pub(crate) fn cal_meet_asking(&self) -> bool {
        self.calmeet.end.as_ref().is_some_and(|w| w.asking)
    }

    /// The question as the floating window shows it.
    fn cal_meet_ask(&self) -> Option<Ask> {
        let w = self.calmeet.end.as_ref().filter(|w| w.asking)?;
        let elapsed = self.meet.live.as_ref().map(|l| crate::meeting::clock(l.elapsed_ms)).unwrap_or_default();
        Some(Ask { title: tr!("cal-meet-ask-title", time = w.end_hm.as_str()), detail: tr!("cal-meet-ask-detail", since = w.since_hm.as_str(), elapsed = elapsed.as_str()) })
    }

    /// Answered in the tab strip or in the floating window (both close: they are one question).
    pub(crate) fn cal_meet_answer(&mut self, a: Answer, cx: &mut Context<Self>) {
        let now = Clock::now().now_ms;
        let Some(w) = self.calmeet.end.as_mut() else { return };
        if !w.asking {
            return;
        }
        w.answer(a, now);
        let hold = tokens(cx).motion_base;
        self.calmeet.ask_presence.set(false, hold, cx);
        match a {
            Answer::Stop => {
                self.calmeet.end = None;
                self.meet_live_cmd(crate::meeting_page::LiveCmd::Stop, cx);
            }
            Answer::Snooze => self.toast_info(tr!("cal-meet-snoozed", time = local_hm(now + SNOOZE_MS)), cx),
            Answer::Keep => self.toast_info(tr!("cal-meet-keep-going"), cx),
        }
        self.cal_meet_push_ask(cx);
        cx.notify();
    }

    fn cal_meet_push_ask(&mut self, cx: &mut Context<Self>) {
        let ask = self.cal_meet_ask();
        if let Some(h) = self.meet_popup() {
            let a2 = ask.clone();
            if let Ok(Some(at)) = h.update(cx, |v, window, cx| v.set_ask(a2, window, cx)) {
                self.meet_reopen_popup(at, ask, cx);
            }
        }
    }

    // -- what others read ---------------------------------------------------------------------------

    /// Called whenever the recording changes (`meet_sync_views`).
    pub(crate) fn cal_meet_sync(&mut self, cx: &mut Context<Self>) {
        if !self.meet.busy() {
            self.calmeet.rec = None;
            if self.calmeet.end.take().is_some() {
                let hold = tokens(cx).motion_base;
                self.calmeet.ask_presence.set(false, hold, cx);
            }
            for n in self.calmeet.notices.iter_mut() {
                n.recording = false;
            }
        }
        self.cal_meet_publish(cx);
        // the floating window may have just opened: it asks too
        if self.calmeet.end.as_ref().is_some_and(|w| w.asking) {
            self.cal_meet_push_ask(cx);
        }
    }

    /// Put the links where the calendar and Ajustes read them; repaint the calendar when they changed.
    fn cal_meet_publish(&mut self, cx: &mut Context<Self>) {
        let quill = self.quill_available(cx);
        let c = &mut self.calmeet;
        c.shown.busy = self.meet.busy();
        c.shown.quill = quill;
        c.shown.recording = c.rec.as_ref().filter(|_| c.shown.busy).map(EventRef::key);
        if cx.try_global::<Links>() == Some(&c.shown) {
            return;
        }
        cx.set_global(c.shown.clone());
        if let Some(cal) = self.screens.calendar.clone() {
            cal.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    // -- drawing -------------------------------------------------------------------------------------

    /// The question at the end of the event and the cards of events that start, at the top right,
    /// under the tab strip.
    pub(crate) fn cal_meet_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx).clone();
        let mut col = div().w(t.phone.map_or(px(380.), |w| w - t.space_4 * 2.)).flex().flex_col().gap(t.space_2);
        let mut any = false;
        if let Some(el) = self.call_overlay(&t, cx) {
            col = col.child(el);
            any = true;
        }
        if self.calmeet.ask_presence.mounted() {
            let ask = self.cal_meet_ask().or_else(|| self.calmeet.last_ask.clone());
            if let Some(ask) = ask {
                let card = ask_card(&t, "end", &ask, cx.listener(|this, _, _, cx| this.cal_meet_answer(Answer::Stop, cx)), cx.listener(|this, _, _, cx| this.cal_meet_answer(Answer::Snooze, cx)), cx.listener(|this, _, _, cx| this.cal_meet_answer(Answer::Keep, cx)))
                    .id("cal-end-ask")
                    .occlude();
                if let Some(el) = present(&self.calmeet.ask_presence, card, "cal-end-ask-p", &t, Edge::Bottom, px(8.), cx) {
                    col = col.child(el);
                    any = true;
                }
            }
        }
        let busy = self.meet.busy();
        for n in &self.calmeet.notices {
            let card = self.notice_card(&t, n, busy, cx);
            if let Some(el) = present(&n.presence, card, SharedString::from(format!("cal-notice-{}", n.id)), &t, Edge::Bottom, px(8.), cx) {
                col = col.child(el);
                any = true;
            }
        }
        any.then(|| col.into_any_element())
    }

    fn notice_card(&self, t: &folio_ui::Tokens, n: &Notice, busy: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let id = n.id;
        let ev = n.ev.clone();
        let sub = if n.recording {
            tr!("cal-meet-recording-sub", place = ev.where_text())
        } else {
            format!("{} · {}", lead_text(n.lead), ev.where_text())
        };
        let mut buttons = div().flex().flex_wrap().items_center().gap(t.space_2);
        if let Some(j) = ev.join.clone() {
            let url = j.url.clone();
            buttons = buttons.child(
                Button::new(SharedString::from(format!("ntc-join-{id}")), tr!("cal-meet-join"))
                    .sm()
                    .brand(crate::calendar_view::join_color(j.kind))
                    .icon(crate::calendar_view::join_icon(j.kind))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        crate::kinds::open_url(cx, &url);
                        this.cal_meet_dismiss(id, cx);
                    })),
            );
        }
        if !n.recording {
            let ev2 = ev.clone();
            buttons = buttons.child(
                Button::new(SharedString::from(format!("ntc-rec-{id}")), if ev.join.is_some() { tr!("cal-meet-join-record") } else { tr!("cal-meet-record") })
                    .sm()
                    .outline()
                    .icon(IconName::Mic)
                    .disabled(busy)
                    .when(busy, |b| b.tooltip(tr!("cal-view-recording-busy")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cal_meet_dismiss(id, cx);
                        this.cal_meet_record(ev2.clone(), true, cx);
                    })),
            );
        }
        buttons = buttons.child(Button::new(SharedString::from(format!("ntc-no-{id}")), tr!("cal-meet-dismiss")).sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
            this.cal_meet_dismiss(id, cx);
            if !this.calmeet.notices.iter().any(|x| x.id == id && x.recording) {
                this.toast_info(tr!("cal-meet-dismissed"), cx);
            }
        })));
        let icon = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(t.radius_md)
            .bg(if n.recording { t.danger_soft } else { t.accent_soft })
            .child(Icon::new(if n.recording { IconName::Mic } else { IconName::Video }).size(t.icon_md).color(if n.recording { t.danger } else { t.accent }));
        div()
            .id(SharedString::from(format!("cal-notice-card-{id}")))
            .occlude()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2_5)
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(t.text_md).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(SharedString::from(ev.title_text())))
                            .child(div().truncate().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(sub))),
                    )
                    .child(IconButton::new(SharedString::from(format!("ntc-x-{id}")), IconName::X).sm().tooltip(tr!("cal-meet-dismiss-tip")).on_click(cx.listener(move |this, _, _, cx| this.cal_meet_dismiss(id, cx)))),
            )
            .when(n.auto_failed, |d| {
                d.child(
                    div()
                        .text_size(t.text_sm)
                        .text_color(t.warning)
                        .child(tr!("cal-meet-auto-failed")),
                )
            })
            .child(buttons)
    }
}

/// The question card (the tab strip's; the floating window draws its own from [`Ask`]).
pub fn ask_card(
    t: &folio_ui::Tokens,
    id: &str,
    ask: &Ask,
    stop: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static,
    snooze: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static,
    keep: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .p(t.space_3_5)
        .rounded(t.radius_lg)
        .bg(t.surface_raised)
        .border_1()
        .border_color(t.warning_border)
        .shadow_md()
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .child(
            div()
                .flex()
                .items_start()
                .gap(t.space_2_5)
                .child(div().flex_none().pt(px(1.)).child(Icon::new(IconName::Clock).size(t.icon_md).color(t.warning)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_0_5)
                        .child(div().text_size(t.text_md).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(SharedString::from(ask.title.clone())))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(ask.detail.clone()))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(Button::new(SharedString::from(format!("{id}-stop")), tr!("cal-meet-stop")).sm().danger().icon(IconName::Square).on_click(stop))
                .child(Button::new(SharedString::from(format!("{id}-15")), tr!("cal-meet-snooze")).sm().outline().on_click(snooze))
                .child(Button::new(SharedString::from(format!("{id}-keep")), tr!("cal-meet-keep")).sm().outline().on_click(keep)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::find_join;

    const MIN: i64 = 60_000;

    fn ev(cal: &str, id: &str, start: Wall, join: bool) -> EventRef {
        let notes = if join { "Estado del proyecto\n- Presupuesto\n\nUnirse: https://teams.microsoft.com/l/meetup-join/abc".to_string() } else { "Revisar la sala".into() };
        EventRef {
            provider: PROVIDER_OWN.into(),
            calendar: cal.into(),
            calendar_name: "Trabajo".into(),
            id: id.into(),
            title: "Revisión con cliente".into(),
            start,
            end: start.plus_minutes(60),
            all_day: false,
            recurring: false,
            location: String::new(),
            join: find_join(None, "", &notes),
            notes,
        }
    }

    fn up(e: EventRef) -> Upcoming {
        let s = e.start.to_ms();
        Upcoming { start_utc: s, end_utc: s + 60 * MIN, alarms: vec![], ev: e }
    }

    #[test]
    fn notice_note_and_auto_fall_due_once_and_only_with_a_link() {
        let start = Wall::new(20_000, 16 * 60);
        let s = start.to_ms();
        let list = vec![up(ev("cal_a", "e1", start, true)), up(ev("cal_a", "e2", start, false))];
        let plan = Plan { warn: Some(5), prep: Some(10), auto: vec![] };
        assert_eq!(due_between(&list, s - 12 * MIN, s - 11 * MIN, &plan), vec![]);
        assert_eq!(due_between(&list, s - 11 * MIN, s - 10 * MIN, &plan), vec![(0, Act::Prepare)]);
        assert_eq!(due_between(&list, s - 6 * MIN, s - 5 * MIN, &plan), vec![(0, Act::Prepare), (0, Act::Notice { lead: 5 })]);
        // made two minutes before it starts: both at once, the notice saying how long is left
        assert_eq!(due_between(&list, s - 3 * MIN, s - 2 * MIN, &plan), vec![(0, Act::Prepare), (0, Act::Notice { lead: 2 })]);
        // once it started (at the last look), nothing more
        assert!(due_between(&list, s, s + MIN, &plan).is_empty());
        // «Grabar sin preguntar» only for the marked calendars, at the start
        let auto = Plan { warn: Some(0), prep: None, auto: vec!["cal_a".into()] };
        assert_eq!(due_between(&list, s - MIN, s, &auto), vec![(0, Act::Notice { lead: 0 }), (0, Act::Record)]);
        let other = Plan { auto: vec!["cal_b".into()], ..auto.clone() };
        assert_eq!(due_between(&list, s - MIN, s, &other), vec![(0, Act::Notice { lead: 0 })]);
        // everything off: nothing
        assert!(due_between(&list, 0, i64::MAX / 2, &Plan { warn: None, prep: None, auto: vec![] }).is_empty());
        // all-day events never
        let mut a = ev("cal_a", "e3", start, true);
        a.all_day = true;
        assert!(due_between(&[up(a)], s - MIN, s, &auto).is_empty());
    }

    #[test]
    fn the_note_has_the_event_line_the_agenda_and_room_for_notes() {
        let e = ev("cal_a", "e1", Wall::new(20_000, 16 * 60), true);
        let line = info_line(&e);
        assert!(line.contains("16:00 – 17:00 · Microsoft Teams · [Unirse](https://teams.microsoft.com/l/meetup-join/abc) · Trabajo"), "{line}");
        let (mid, blocks) = note_blocks("p", "Revisión con cliente", &e, None);
        let kinds: Vec<(&str, &str)> = blocks.iter().map(|b| (b.kind.as_str(), b.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![("meeting_note", ""), ("h2", "Orden del día"), ("bullet", "Estado del proyecto"), ("bullet", "Presupuesto"), ("h2", "Notas"), ("paragraph", "")]
        );
        let m = Meeting::from_block(&blocks[0]).unwrap();
        assert_eq!(m.block_id, mid);
        assert_eq!(m.external, Some(e.external()));
        assert!(!is_recorded(&m), "a prepared note has no recording");
        let (_, b2) = note_blocks("p", "T", &e, Some(5));
        assert!(is_recorded(&Meeting::from_block(&b2[0]).unwrap()));
        // a place that is not the link is said; no description leaves one empty item
        let mut room = ev("cal_a", "e2", Wall::new(20_000, 600), false);
        room.location = "Sala Goya".into();
        room.notes.clear();
        assert!(info_line(&room).ends_with("10:00 – 11:00 · Sala Goya · Trabajo"));
        let (_, b3) = note_blocks("p", "T", &room, None);
        assert_eq!(b3[2].kind, "bullet");
        assert!(b3[2].text.is_empty());
    }

    #[test]
    fn notes_are_found_per_occurrence() {
        let start = Wall::new(20_000, 600);
        let e = ev("cal_a", "e1", start, true);
        let mk = |ext: External, recorded: bool, block: &str| {
            let mut b = crate::meeting::new_block(block.into(), "T", Some(&ext));
            if recorded {
                b.extra.insert("meetingNoteStartedAtMs".into(), 1.into());
            }
            Meeting::from_block(&b).unwrap()
        };
        let prepared = mk(e.external(), false, "b1");
        let ix = NoteIndex::from_meetings([("p1", &prepared)]);
        assert_eq!(ix.find(&e).map(|n| (n.page_id.as_str(), n.recorded)), Some(("p1", false)));
        // another calendar or id: not this event
        assert!(ix.find(&ev("cal_b", "e1", start, true)).is_none());
        assert!(ix.find(&ev("cal_a", "e9", start, true)).is_none());
        // a single event moved since: still its note; another occurrence of a series: not
        let moved = ev("cal_a", "e1", start.plus_minutes(60), true);
        assert!(ix.find(&moved).is_some());
        let mut next = moved.clone();
        next.recurring = true;
        assert!(ix.find(&next).is_none());
        // a recorded one wins
        let rec = mk(e.external(), true, "b2");
        let ix = NoteIndex::from_meetings([("p1", &prepared), ("p2", &rec)]);
        assert_eq!(ix.find(&e).map(|n| n.page_id.as_str()), Some("p2"));
    }

    #[test]
    fn a_time_moved_out_of_its_series_keeps_its_note() {
        use folio_core::calendar::series::{Scope, edit_occurrence};
        use folio_core::calendar::When;
        let off: &dyn Fn(i64) -> i64 = &|_| 0;
        let day = 20_000;
        let mut master = ItemData::new("Diaria", When::Floating(Wall::new(day, 540)), Some(When::Floating(Wall::new(day, 570))));
        master.rrule = Some("FREQ=DAILY;COUNT=10".into());
        let was = Wall::new(day + 2, 540);
        // «Solo este»: the third time moves to 11:00 the next day
        let mut moved = master.clone();
        moved.rrule = None;
        moved.start = When::Floating(Wall::new(day + 3, 660));
        moved.end = Some(When::Floating(Wall::new(day + 3, 690)));
        let edit = edit_occurrence(&master, was, &moved, Scope::One, off);
        let (series, alone) = (edit.master.unwrap(), edit.extra.unwrap());
        let other = ItemData::new("Otra cosa", When::Floating(Wall::new(day + 2, 540)), None);
        let far = ItemData { start: When::Floating(Wall::new(day + 200, 540)), ..alone.clone() };
        let cands = [("cal", "x1", &other), ("cal", "new", &alone), ("cal", "far", &far), ("cal", "series", &series)];
        assert_eq!(replacement(&series, was, cands, off), Some(("cal".into(), "new".into(), Wall::new(day + 3, 660))));
        // a time still in the series has nothing to follow
        assert_eq!(replacement(&series, Wall::new(day + 4, 540), cands, off), None);
        // the note made for the old time is found from the moved event
        let ext = External { provider: PROVIDER_OWN.into(), id: "series".into(), calendar: Some("cal".into()), start_ms: Some(was.to_ms()) };
        let m = Meeting::from_block(&crate::meeting::new_block("b1".into(), "T", Some(&ext))).unwrap();
        let mut ix = NoteIndex::from_meetings([("p1", &m)]);
        let (cal, id, start) = replacement(&series, was, cands, off).unwrap();
        ix.insert_at(series_key(PROVIDER_OWN, Some(&cal), &id), NoteRef { page_id: "p1".into(), block_id: "b1".into(), start_ms: Some(start.to_ms()), recorded: false });
        let mut e = ev("cal", "new", start, true);
        e.provider = PROVIDER_OWN.into();
        e.recurring = false;
        assert_eq!(ix.find(&e).map(|n| n.page_id.as_str()), Some("p1"));
    }

    #[test]
    fn the_question_at_the_end_never_stops_by_itself() {
        let mut w = EndWatch { block_id: "b".into(), ask_at: Some(1_000), asking: false, end_hm: "17:00".into(), since_hm: "16:00".into() };
        assert!(!w.due(999));
        assert!(w.due(1_000));
        w.asking = true;
        assert!(!w.due(2_000), "asked once at a time");
        w.answer(Answer::Snooze, 2_000);
        assert_eq!(w.ask_at, Some(2_000 + SNOOZE_MS));
        assert!(w.due(2_000 + SNOOZE_MS));
        w.answer(Answer::Keep, 3_000);
        assert!(!w.due(i64::MAX), "«Seguir» does not ask again");
        assert_eq!(lead_text(0), "Empieza ahora");
        assert_eq!(lead_text(5), "Empieza en 5 min");
    }

    /// A meeting made from an account's event offers that event's people; one from an own event, none.
    #[test]
    fn a_meeting_offers_the_people_of_its_event() {
        use folio_core::calendar::{ExternalItem, Source, SyncStatus, When};
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("notebook.db");
        let mut s = folio_store::Store::create(&db, folio_store::StoreOptions::default()).unwrap();
        let src = Source {
            id: "src1".into(),
            provider: "microsoft".into(),
            name: "Trabajo".into(),
            config: serde_json::json!({}),
            color: "info".into(),
            visible: true,
            interval_min: 0,
            last_attempt_ms: None,
            last_ok_ms: None,
            last_error: None,
            sort: 0,
        };
        s.cal_put_source(&src).unwrap();
        let start = Wall::new(20_500, 600);
        let mut data = ItemData::new("Revisión", When::Floating(start), Some(When::Floating(start.plus_minutes(60))));
        data.attendees = vec!["Marta Ruiz".into(), "luis@example.com".into()];
        s.cal_replace_items("src1", &[ExternalItem { external_id: "ev1".into(), kind: ItemKind::Event, data, editable: false, sync: SyncStatus::Synced }]).unwrap();
        let ext = External { provider: "microsoft".into(), id: "ev1".into(), calendar: Some("src1".into()), start_ms: Some(start.to_ms()) };
        assert_eq!(attendees(&s, &ext), vec!["Marta Ruiz".to_string(), "luis@example.com".to_string()]);
        assert!(attendees(&s, &External { id: "gone".into(), ..ext.clone() }).is_empty());
        assert!(attendees(&s, &External { provider: PROVIDER_OWN.into(), ..ext }).is_empty());
    }
}

