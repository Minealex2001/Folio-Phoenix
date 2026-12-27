//! The calendar on the phone: the notebook's own events, made and changed here, and those of the accounts and
//! subscriptions of the person's computers, which are only shown.

use std::collections::HashMap;

use anyhow::{Context as _, Result as Res, bail, ensure};
use folio_core::calendar::alarm::{ALL_DAY_AT, body_of, locked_text, utc_of};
use folio_core::calendar::date::{iso, parse_iso, weekday};
use folio_core::calendar::model::{DAY_MIN, PALETTE, palette_key};
use folio_core::calendar::repeat::{Preset, Repeat};
use folio_core::calendar::series::{delete_occurrence, edit_occurrence};
use folio_core::calendar::recur::Freq;
use folio_core::calendar::{Calendar, Delta, ExternalItem, Fetched, ItemData, ItemKind, OwnEvent, SeriesScope, SyncStatus, Wall, When, WriteOp, expand, find_join};
use folio_interop::cal;
use folio_store::Store;
use folio_store::roles::Action;

use crate::notebook::Notebook;
use crate::page::Reminder;
use crate::Result;

/// How far ahead the phone is given what it will have to say, in days.
const AHEAD: i64 = 45;

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalendarRow {
    pub id: String,
    pub name: String,
    /// A key of [`calendar_colors`].
    pub color: String,
    pub shown: bool,
    /// Of the notebook. The others are of an account, a subscription, another device or another person.
    pub own: bool,
    /// Events may be made in it here: of the notebook, or of an account that lets this phone in.
    pub makes: bool,
    /// The kind of account it is of (`microsoft`…).
    pub service: Option<String>,
    /// Who shows it to the notebook, if it is somebody else's.
    pub of: Option<String>,
    /// Of this person and not of the notebook: whether they show it to the others. `None`: it cannot be.
    pub told: Option<bool>,
}

/// One time an event happens.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CalEvent {
    /// Different for each time of a series.
    pub key: String,
    pub id: String,
    pub calendar: String,
    pub calendar_name: String,
    pub color: String,
    pub title: String,
    pub place: String,
    pub notes: String,
    /// `YYYY-MM-DD` and minutes since midnight, wherever the phone is.
    pub day: String,
    pub minute: u32,
    /// The last day it touches, itself included.
    pub last_day: String,
    /// Of `last_day`; 1440: until the end of the day.
    pub end_minute: u32,
    pub all_day: bool,
    pub rule: Option<String>,
    /// The repetition in words.
    pub repeats: Option<String>,
    /// Minutes before.
    pub alarms: Vec<u32>,
    pub own: bool,
    /// It may be changed here, wherever it is of.
    pub changes: bool,
    /// «Teams», «Zoom»… and its address.
    pub join: Option<String>,
    pub join_url: Option<String>,
}

/// An event as the person has written it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EventDraft {
    pub calendar: String,
    pub title: String,
    pub place: String,
    pub notes: String,
    pub day: String,
    pub minute: u32,
    /// The last day, itself included.
    pub last_day: String,
    pub end_minute: u32,
    pub all_day: bool,
    pub rule: Option<String>,
    pub alarms: Vec<u32>,
}

/// Which time of which event.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Moment {
    pub id: String,
    /// The calendar it is in, when that is not of the notebook.
    #[uniffi(default = "")]
    pub calendar: String,
    pub day: String,
    pub minute: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Reach {
    One,
    Following,
    All,
}

impl From<Reach> for SeriesScope {
    fn from(r: Reach) -> Self {
        match r {
            Reach::One => SeriesScope::One,
            Reach::Following => SeriesScope::Following,
            Reach::All => SeriesScope::All,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RepeatChoice {
    pub rule: Option<String>,
    pub name: String,
}

/// The local offset in milliseconds at that instant, summer time included.
#[cfg(unix)]
pub(crate) fn offset_at(utc_ms: i64) -> i64 {
    let t = utc_ms.div_euclid(1000) as libc::time_t;
    // SAFETY: an all-zero `tm` is valid; localtime_r only writes the `tm` it is given.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64 * 1000
}

/// No phone runs Windows: there it is only built, with the rest of the workspace.
#[cfg(not(unix))]
pub(crate) fn offset_at(_: i64) -> i64 {
    0
}

/// The local day, counted from 1970-01-01.
pub(crate) fn today() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    (now + offset_at(now)).div_euclid(86_400_000)
}

fn uuid() -> String {
    folio_cloud_proto::Uuid::new_v4().to_string()
}

fn day(s: &str) -> Res<i64> {
    parse_iso(s).with_context(|| "not a day")
}

/// The repetition in words; `None`: it does not repeat.
fn repeats(rule: Option<&str>, start: i64) -> Option<String> {
    let rule = rule.map(str::trim).filter(|r| !r.is_empty())?;
    Some(Repeat::from_rrule(rule, start).map_or_else(|| folio_i18n::tr("cal-sheet-rep-advanced"), |r| r.summary(start)))
}

/// What may repeat: the usual ones for an event of that day, and the one it has now if it is another.
#[uniffi::export]
pub fn repeat_choices(on: String, now: Option<String>) -> Vec<RepeatChoice> {
    let d = parse_iso(&on).unwrap_or_default();
    let mut all: Vec<RepeatChoice> = Preset::menu(d).into_iter().map(|(p, name)| RepeatChoice { rule: p.rrule(d), name }).collect();
    if let Some(name) = repeats(now.as_deref(), d)
        && !all.iter().any(|c| c.rule == now)
    {
        // The same one, written in another way.
        match Preset::of(now.as_deref(), d) {
            Some(p) if !matches!(p, Preset::Custom(_)) => {
                if let Some(c) = all.iter_mut().find(|c| c.rule == p.rrule(d)) {
                    c.rule = now;
                }
            }
            _ => all.push(RepeatChoice { rule: now, name }),
        }
    }
    all
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Every {
    Day,
    Week,
    Month,
    Year,
}

/// A repetition, to be changed piece by piece.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Repeating {
    pub every: Every,
    pub interval: u32,
    /// Of a weekly one, Monday 0.
    pub weekdays: Vec<u32>,
    /// Of a monthly one: the second Thursday, not the 10th.
    pub nth: bool,
    /// The last day it may start on, or how many times.
    pub until: Option<String>,
    pub times: Option<u32>,
}

/// How a repetition reads for something that starts on a day.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Repeated {
    pub rule: String,
    pub words: String,
    /// «día», «semanas»: with its number before.
    pub unit: String,
    /// «el día 10» and «el segundo jueves».
    pub same_day: String,
    pub nth_day: String,
    /// When the first time is not that day.
    pub first: Option<String>,
}

fn repeat_of(r: &Repeating, on: i64) -> Repeat {
    use folio_core::calendar::repeat::{Ends, MonthDay};
    let mut out = cal::default_custom(on);
    cal::set_freq(&mut out, freq(r.every), on);
    out.interval = r.interval.clamp(1, 99);
    if !r.weekdays.is_empty() {
        out.weekdays = r.weekdays.iter().copied().filter(|d| *d < 7).collect();
        out.weekdays.sort_unstable();
        out.weekdays.dedup();
    }
    if r.nth && r.every == Every::Month {
        out.month_day = MonthDay::NthWeekday(cal::nth_of(on), weekday(on));
    }
    out.ends = match (r.until.as_deref().and_then(parse_iso), r.times) {
        (Some(d), _) => Ends::Until(d.max(on)),
        (None, Some(n)) => Ends::Count(n.clamp(1, 999)),
        _ => Ends::Never,
    };
    out
}

fn freq(e: Every) -> Freq {
    match e {
        Every::Day => Freq::Daily,
        Every::Week => Freq::Weekly,
        Every::Month => Freq::Monthly,
        Every::Year => Freq::Yearly,
    }
}

/// The pieces of `rule`, or those of a new one: every week, that day.
#[uniffi::export]
pub fn repeat_pieces(on: String, rule: Option<String>) -> Repeating {
    use folio_core::calendar::repeat::{Ends, MonthDay};
    let d = parse_iso(&on).unwrap_or_default();
    let r = rule.as_deref().and_then(|r| Repeat::from_rrule(r, d)).unwrap_or_else(|| cal::default_custom(d));
    Repeating {
        every: match r.freq {
            Freq::Daily => Every::Day,
            Freq::Weekly => Every::Week,
            Freq::Monthly => Every::Month,
            Freq::Yearly => Every::Year,
        },
        interval: r.interval,
        weekdays: r.weekdays.clone(),
        nth: matches!(r.month_day, MonthDay::NthWeekday(..)),
        until: if let Ends::Until(d) = r.ends { Some(iso(d)) } else { None },
        times: if let Ends::Count(n) = r.ends { Some(n) } else { None },
    }
}

#[uniffi::export]
pub fn repeat_words(on: String, pieces: Repeating) -> Repeated {
    let d = parse_iso(&on).unwrap_or_default();
    let r = repeat_of(&pieces, d);
    let (same_day, nth_day) = cal::month_mode_labels(d);
    Repeated { rule: r.to_rrule(), words: r.summary(d), unit: cal::unit_label(r.freq, r.interval).into(), same_day, nth_day, first: cal::first_time_hint(&r, d) }
}

/// A calendar the phone itself has, whoever put it there.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceCalendar {
    pub id: String,
    pub name: String,
    pub account: String,
    /// `#RRGGBB`.
    pub color: String,
}

/// One time of an event of the phone's.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceEvent {
    /// Different for each time of a series, and the same whenever it is read.
    pub id: String,
    pub title: String,
    pub notes: String,
    pub place: String,
    /// Unix time in milliseconds; of a whole day, that day at midnight in UTC.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub people: Vec<String>,
}

/// What of the phone's calendars is in this notebook.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceShown {
    /// Their ids in the phone.
    pub calendars: Vec<String>,
    /// Whether the person's other devices show them too.
    pub far: bool,
}

/// The provider of the calendars of the system, as on a computer.
const SYSTEM: &str = "system";

fn device_item(e: &DeviceEvent) -> ExternalItem {
    let (a, z) = if e.all_day {
        let a = e.start.div_euclid(86_400_000);
        (When::Date(a), When::Date(e.end.div_euclid(86_400_000).max(a + 1)))
    } else {
        (When::Instant(e.start), When::Instant(e.end.max(e.start)))
    };
    let mut data = ItemData::new(e.title.clone(), a, Some(z));
    data.location = e.place.clone();
    data.notes = e.notes.clone();
    // Its reminders are the phone's to give: with them here it would ring twice.
    data.attendees = e.people.clone();
    ExternalItem { external_id: e.id.clone(), kind: ItemKind::Event, data, editable: false, sync: SyncStatus::Synced }
}

fn device_account(s: &Store) -> Res<Option<folio_core::calendar::Account>> {
    Ok(s.cal_accounts()?.into_iter().map(|a| a.account).find(|a| a.provider == SYSTEM))
}

/// Whether events are made in it: of an account that lets write, as the store knows it.
fn makes(c: &folio_core::calendar::Source) -> bool {
    c.provider != SYSTEM && c.provider != folio_store::CAL_JOINT && folio_accounts::writable(c)
}

/// The colours a calendar may have.
#[uniffi::export]
pub fn calendar_colors() -> Vec<String> {
    PALETTE.iter().map(|c| c.to_string()).collect()
}

struct Of<'a> {
    id: &'a str,
    calendar: &'a str,
    name: &'a str,
    color: &'a str,
    own: bool,
    changes: bool,
}

fn times(data: &ItemData, f: Of, from: i64, to: i64) -> Vec<CalEvent> {
    let join = find_join(data.url.as_deref(), &data.location, &data.notes);
    // A place that is only the address of the meeting is its service.
    let place = match &join {
        Some(j) if data.location.trim().trim_matches(['<', '>']) == j.url => j.kind.name().to_string(),
        _ => data.location.clone(),
    };
    let start = data.start.to_wall(&offset_at).day;
    let rep = repeats(data.rrule.as_deref(), start);
    expand(data, from, to, &offset_at)
        .into_iter()
        .map(|o| CalEvent {
            key: format!("{} {} {}", f.calendar, f.id, o.start.to_ms()),
            id: f.id.into(),
            calendar: f.calendar.into(),
            calendar_name: f.name.into(),
            color: palette_key(f.color).into(),
            title: data.title.clone(),
            place: place.clone(),
            notes: data.notes.clone(),
            day: iso(o.start.day),
            minute: o.start.min,
            last_day: iso(o.last_day()),
            end_minute: if o.last_day() == o.end.day { o.end.min } else { DAY_MIN },
            all_day: o.all_day,
            rule: data.rrule.clone(),
            repeats: rep.clone(),
            alarms: data.alarms.clone(),
            own: f.own,
            changes: f.changes,
            join: join.as_ref().map(|j| j.kind.name().into()),
            join_url: join.as_ref().map(|j| j.url.clone()),
        })
        .collect()
}

/// The start and the end the person has written, in the terms of `like` if there was one: what is an instant stays one.
fn span(d: &EventDraft, like: Option<&ItemData>) -> Res<(When, When)> {
    let (a, z) = (day(&d.day)?, day(&d.last_day)?);
    if d.all_day {
        ensure!(z >= a, "it ends before it starts");
        return Ok((When::Date(a), When::Date(z + 1)));
    }
    let s = Wall::new(a, d.minute);
    let e = if d.end_minute >= DAY_MIN { Wall::new(z + 1, 0) } else { Wall::new(z, d.end_minute) };
    ensure!(e >= s, "it ends before it starts");
    Ok(match like.map(|l| l.start) {
        Some(When::Instant(_)) => (When::Instant(utc_of(s, &offset_at)), When::Instant(utc_of(e, &offset_at))),
        _ => (When::Floating(s), When::Floating(e)),
    })
}

fn filled(mut data: ItemData, d: &EventDraft) -> ItemData {
    data.title = d.title.trim().into();
    // The service was shown in place of its address: it is not a new place.
    let service = find_join(data.url.as_deref(), &data.location, &data.notes).is_some_and(|j| j.kind.name() == d.place && data.location.trim().trim_matches(['<', '>']) == j.url);
    if !service {
        data.location = d.place.trim().into();
    }
    data.notes = d.notes.trim_end().into();
    data.rrule = d.rule.clone().filter(|r| !r.trim().is_empty());
    data.alarms = d.alarms.clone();
    data.alarms.sort_unstable();
    data.alarms.dedup();
    data
}

/// The reminders of the events of the calendars that are seen, from `today` on.
pub(crate) fn reminders(s: &Store, today: i64, secret: bool) -> Res<Vec<Reminder>> {
    let to = today + AHEAD;
    let mut all: Vec<(String, ItemData)> = Vec::new();
    let own: HashMap<String, bool> = s.cal_calendars()?.into_iter().map(|c| (c.id, c.visible)).collect();
    all.extend(s.cal_events_between(today - 1, to)?.into_iter().filter(|e| own.get(&e.calendar_id) == Some(&true)).map(|e| (e.id, e.data)));
    let far: HashMap<String, bool> = s.cal_sources()?.into_iter().map(|c| (c.id, c.visible)).collect();
    all.extend(s.cal_source_items_between(today - 1, to)?.into_iter().filter(|(c, _)| far.get(c) == Some(&true)).map(|(c, i)| (format!("{c}/{}", i.external_id), i.data)));
    let mut out = Vec::new();
    for (id, data) in all.iter().filter(|(_, d)| !d.alarms.is_empty()) {
        for o in expand(data, today - 1, to, &offset_at) {
            let base = if o.all_day { Wall::new(o.start.day, ALL_DAY_AT) } else { o.start };
            for &m in &data.alarms {
                let at = base.plus_minutes(-i64::from(m));
                if at.day < today {
                    continue;
                }
                let (text, note) = if secret {
                    locked_text(m, o.start, o.all_day, at.day)
                } else {
                    let title = data.title.trim();
                    (if title.is_empty() { folio_i18n::tr("cal-alarms-event-untitled") } else { title.into() }, body_of(m, o.start, o.all_day, at.day, &data.location))
                };
                out.push(Reminder { page: String::new(), block: format!("{id} {}", o.start.to_ms()), text, note: Some(note), on: Some(iso(o.start.day)), day: iso(at.day), minute: at.min });
            }
        }
    }
    Ok(out)
}

#[uniffi::export]
impl Notebook {
    /// The calendars, those of the notebook first. A new notebook gets its first ones here.
    pub fn calendars(&self) -> Result<Vec<CalendarRow>> {
        let (own, may) = self.read(|s| Ok((s.cal_calendars()?, s.may(Action::Edit))))?;
        let own = if own.is_empty() && may {
            self.write(|s| {
                s.cal_ensure_defaults()?;
                s.cal_calendars()
            })?
        } else {
            own
        };
        self.read(|s| {
            let far = s.cal_sources()?;
            let mine = if may && s.cal_joint_allowed()? { Some(s.cal_joint_mine()?) } else { None };
            let of = |c: &folio_core::calendar::Source| (c.provider == folio_store::CAL_JOINT).then(|| c.config["by"].as_str().unwrap_or_default().to_string());
            Ok(own
                .into_iter()
                .map(|c| CalendarRow { id: c.id, name: c.name, color: palette_key(&c.color).into(), shown: c.visible, own: true, makes: may, service: None, of: None, told: None })
                .chain(far.into_iter().map(|c| CalendarRow {
                    of: of(&c),
                    makes: may && makes(&c),
                    service: s.cal_source_link(&c.id).ok().flatten().map(|_| c.provider.clone()),
                    told: mine.as_ref().filter(|_| c.provider != folio_store::CAL_JOINT).map(|m| m.contains(&c.id)),
                    id: c.id, name: c.name, color: palette_key(&c.color).into(), shown: c.visible, own: false }))
                .collect())
        })
    }

    /// What there is from one day to another (`to` not included), of the calendars that are seen.
    pub fn events(&self, from: String, to: String) -> Result<Vec<CalEvent>> {
        self.read(|s| {
            let (from, to) = (day(&from)?, day(&to)?);
            let may = s.may(Action::Edit);
            let mut out = Vec::new();
            let own: HashMap<String, Calendar> = s.cal_calendars()?.into_iter().filter(|c| c.visible).map(|c| (c.id.clone(), c)).collect();
            for e in s.cal_events_between(from, to)? {
                if let Some(c) = own.get(&e.calendar_id) {
                    out.extend(times(&e.data, Of { id: &e.id, calendar: &c.id, name: &c.name, color: &c.color, own: true, changes: may }, from, to));
                }
            }
            let far: HashMap<String, _> = s.cal_sources()?.into_iter().filter(|c| c.visible).map(|c| (c.id.clone(), c)).collect();
            for (c, i) in s.cal_source_items_between(from, to)? {
                if let Some(c) = far.get(&c) {
                    out.extend(times(&i.data, Of { id: &i.external_id, calendar: &c.id, name: &c.name, color: &c.color, own: false, changes: may && i.editable && makes(c) }, from, to));
                }
            }
            out.sort_by(|a, b| (&a.day, !a.all_day, a.minute, &a.last_day, &a.key).cmp(&(&b.day, !b.all_day, b.minute, &b.last_day, &b.key)));
            Ok(out)
        })
    }

    /// A new event. Says its id.
    pub fn add_event(&self, draft: EventDraft) -> Result<String> {
        let id = uuid();
        if self.of_account(&draft.calendar)? {
            let (a, z) = span(&draft, None)?;
            // With its instant: the server puts it in the hour of this phone.
            let (a, z) = (instant(a), instant(z));
            crate::accounts::change(self, &draft.calendar, WriteOp::Create { id: id.clone(), data: filled(ItemData::new("", a, Some(z)), &draft) })?;
            return Ok(id);
        }
        self.write(|s| {
            ensure!(s.cal_calendars()?.iter().any(|c| c.id == draft.calendar), "that calendar is gone");
            let (a, z) = span(&draft, None)?;
            s.cal_put_event(&OwnEvent { id: id.clone(), calendar_id: draft.calendar.clone(), data: filled(ItemData::new("", a, Some(z)), &draft) })
        })?;
        Ok(id)
    }

    /// An event from what was said: an hour long, or all the day when no time was. `calendar` is the one used last.
    pub fn tell_event(&self, line: String, today: String, calendar: Option<String>) -> Result<crate::more::Told> {
        let own: Vec<CalendarRow> = self.calendars()?.into_iter().filter(|c| c.own).collect();
        let to = own.iter().find(|c| Some(&c.id) == calendar.as_ref()).or(own.first()).context("no calendar")?;
        let p = folio_store::dateparse::parse(line.trim(), day(&today)?, &[]);
        let title = if p.title.is_empty() { line.trim().to_string() } else { p.title.clone() };
        let on = p.due_day.map_or(today, iso);
        let minute = p.time.map(|(h, m)| h * 60 + m);
        let start = minute.unwrap_or(0);
        // One that ends after midnight ends the next day.
        let end = start + 60;
        let last_day = if end >= 1440 { iso(day(&on)? + 1) } else { on.clone() };
        let id = self.add_event(EventDraft {
            calendar: to.id.clone(),
            title: title.clone(),
            place: String::new(),
            notes: String::new(),
            day: on.clone(),
            minute: start,
            last_day,
            end_minute: end % 1440,
            all_day: minute.is_none(),
            rule: None,
            alarms: Vec::new(),
        })?;
        Ok(crate::more::Told { page: String::new(), id, title, day: Some(on), minute, into: to.name.clone() })
    }

    /// The event as it must be now. `reach` says how much of a series; for one that does not repeat it is the same.
    pub fn change_event(&self, at: Moment, draft: EventDraft, reach: Reach) -> Result<()> {
        if !at.calendar.is_empty() && self.of_account(&at.calendar)? {
            let Some(e) = self.read(|s| folio_accounts::find_item(s, &at.calendar, &at.id))? else { return Err(crate::Problem::Other { text: folio_i18n::tr("mobile-event-gone") }) };
            let (a, z) = span(&draft, Some(&e.data))?;
            let mut to = filled(e.data.clone(), &draft);
            (to.start, to.end) = (a, Some(z));
            return crate::accounts::change_part(self, &at.calendar, &e, Wall::new(day(&at.day)?, at.minute), Some(to), reach.into());
        }
        self.write(|s| {
            let Some(e) = s.cal_get_event(&at.id)? else { bail!(folio_i18n::tr("mobile-event-gone")) };
            ensure!(s.cal_calendars()?.iter().any(|c| c.id == draft.calendar), "that calendar is gone");
            let (a, z) = span(&draft, Some(&e.data))?;
            let mut to = filled(e.data.clone(), &draft);
            (to.start, to.end) = (a, Some(z));
            let edit = edit_occurrence(&e.data, Wall::new(day(&at.day)?, at.minute), &to, reach.into(), &offset_at);
            // Only what leaves the series goes to another calendar, if it was changed.
            let alone = edit.extra.is_some();
            keep(s, &e, edit, if alone { e.calendar_id.clone() } else { draft.calendar.clone() }, draft.calendar.clone())
        })
    }

    pub fn delete_event(&self, at: Moment, reach: Reach) -> Result<()> {
        if !at.calendar.is_empty() && self.of_account(&at.calendar)? {
            let Some(e) = self.read(|s| folio_accounts::find_item(s, &at.calendar, &at.id))? else { return Ok(()) };
            return crate::accounts::change_part(self, &at.calendar, &e, Wall::new(day(&at.day)?, at.minute), None, reach.into());
        }
        self.write(|s| {
            let Some(e) = s.cal_get_event(&at.id)? else { return Ok(()) };
            let edit = delete_occurrence(&e.data, Wall::new(day(&at.day)?, at.minute), reach.into(), &offset_at);
            keep(s, &e, edit, e.calendar_id.clone(), e.calendar_id.clone())
        })
    }

    /// A new calendar, or one with another name or colour.
    pub fn put_calendar(&self, id: Option<String>, name: String, color: String) -> Result<()> {
        self.write(|s| {
            let name = name.trim();
            ensure!(!name.is_empty(), "a calendar needs a name");
            let all = s.cal_calendars()?;
            let color = palette_key(&color).to_string();
            let c = match id {
                Some(id) => {
                    let c = all.into_iter().find(|c| c.id == id).context("that calendar is gone")?;
                    Calendar { name: name.into(), color, ..c }
                }
                None => Calendar { id: uuid(), name: name.into(), color, visible: true, sort: all.iter().map(|c| c.sort + 1).max().unwrap_or(0) },
            };
            s.cal_put_calendar(&c)
        })
    }

    /// Whether its events are seen.
    pub fn show_calendar(&self, id: String, on: bool) -> Result<()> {
        self.write(|s| {
            if let Some(c) = s.cal_calendars()?.into_iter().find(|c| c.id == id) {
                return s.cal_put_calendar(&Calendar { visible: on, ..c });
            }
            let mut c = s.cal_sources()?.into_iter().find(|c| c.id == id).context("that calendar is gone")?;
            c.visible = on;
            s.cal_put_source(&c)
        })
    }

    /// Events that say this, the next time of each.
    pub fn find_events(&self, text: String) -> Result<Vec<CalEvent>> {
        self.read(|s| {
            let may = s.may(Action::Edit);
            let far = s.cal_sources()?;
            let can: Vec<String> = far.iter().filter(|c| makes(c)).map(|c| c.id.clone()).collect();
            let names: HashMap<String, String> = s.cal_calendars()?.into_iter().map(|c| (c.id, c.name)).chain(far.into_iter().map(|c| (c.id, c.name))).collect();
            Ok(cal::find(s, &text, today(), &offset_at, 30)?
                .into_iter()
                .filter_map(|f| {
                    let name = names.get(&f.group).map_or("", String::as_str);
                    let d = f.start.day;
                    let on = iso(d);
                    times(&f.data, Of { id: &f.id, calendar: &f.group, name, color: &f.color, own: f.own, changes: may && (f.own || can.contains(&f.group)) }, d, d + 1).into_iter().find(|e| e.day == on && e.minute == f.start.min)
                })
                .collect())
        })
    }

    /// The notebook's events, or its tasks with a date, as an `.ics` file in `room`. Says where, or nothing if there was none.
    pub fn calendar_file(&self, tasks: bool, room: String) -> Result<Option<String>> {
        self.read(|s| {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
            let (n, text) = if tasks {
                let all = s.tasks(folio_store::TaskFilter::All, &iso(today()), None)?;
                (all.iter().filter(|t| t.raw.is_some()).count(), cal::export_tasks(&all, now))
            } else {
                let all = s.cal_all_events()?;
                (all.len(), cal::export_events(&all, now))
            };
            if n == 0 {
                return Ok(None);
            }
            let at = std::path::Path::new(&room).join(if tasks { "folio-tareas.ics" } else { "folio-calendario.ics" });
            std::fs::write(&at, text)?;
            Ok(Some(at.to_string_lossy().into_owned()))
        })
    }

    /// The phone's calendars that are shown here.
    pub fn device_shown(&self) -> Result<DeviceShown> {
        self.read(|s| {
            let Some(a) = device_account(s)? else { return Ok(DeviceShown { calendars: Vec::new(), far: false }) };
            let far = a.config["share"].as_bool() == Some(true);
            Ok(DeviceShown { calendars: s.cal_account_sources(&a.id)?.into_iter().map(|(_, l)| l.remote_id).collect(), far })
        })
    }

    /// Show these calendars of the phone and no other of its. `name`: how the phone calls itself.
    pub fn show_device(&self, name: String, calendars: Vec<DeviceCalendar>) -> Result<()> {
        self.write(|s| {
            let was = device_account(s)?;
            if calendars.is_empty() {
                return was.map_or(Ok(()), |a| s.cal_delete_account(&a.id));
            }
            let account = match was {
                Some(a) => a,
                None => {
                    let a = folio_core::calendar::Account { id: format!("acc_{}", uuid()), provider: SYSTEM.into(), display: name, config: serde_json::json!({}) };
                    s.cal_put_account(&a, s.cal_accounts()?.len() as i64)?;
                    a
                }
            };
            let have = s.cal_account_sources(&account.id)?;
            for (c, l) in &have {
                if !calendars.iter().any(|n| n.id == l.remote_id) {
                    s.cal_delete_source(&c.id)?;
                }
            }
            let sort = s.cal_sources()?.iter().map(|c| c.sort + 1).max().unwrap_or(0);
            for (i, c) in calendars.iter().enumerate().filter(|(_, c)| !have.iter().any(|(_, l)| l.remote_id == c.id)) {
                let name = if c.account.is_empty() || c.account == c.name { c.name.clone() } else { format!("{} · {}", c.name, c.account) };
                let source = folio_core::calendar::Source {
                    id: format!("src_{}", uuid()),
                    provider: SYSTEM.into(),
                    name,
                    config: serde_json::json!({ "writable": false }),
                    color: cal::palette_for(&c.color).unwrap_or("info").into(),
                    visible: true,
                    interval_min: 15,
                    last_attempt_ms: None,
                    last_ok_ms: None,
                    last_error: None,
                    sort: sort + i as i64,
                };
                s.cal_put_account_source(&source, &account.id, &c.id)?;
            }
            Ok(())
        })
    }

    /// What there is now in one of the phone's calendars. Says whether anything was different.
    pub fn device_events(&self, calendar: String, events: Vec<DeviceEvent>) -> Result<bool> {
        let items: Vec<ExternalItem> = events.iter().map(device_item).collect();
        let source = self.read(|s| {
            let Some(a) = device_account(s)? else { return Ok(None) };
            let Some((c, _)) = s.cal_account_sources(&a.id)?.into_iter().find(|(_, l)| l.remote_id == calendar) else { return Ok(None) };
            let was: HashMap<String, ItemData> = s.cal_source_items_all()?.into_iter().filter(|(of, _)| *of == c.id).map(|(_, i)| (i.external_id, i.data)).collect();
            let same = c.last_ok_ms.is_some() && was.len() == items.len() && items.iter().all(|i| was.get(&i.external_id) == Some(&i.data));
            Ok((!same).then_some(c.id))
        })?;
        let Some(source) = source else { return Ok(false) };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        self.write(|s| {
            s.cal_apply_delta(&source, &Delta::full_from(Fetched { name: None, items, warnings: Vec::new() }))?;
            s.cal_set_source_status(&source, now, Some(now), None)
        })?;
        Ok(true)
    }

    /// Whether the person's other devices show the phone's calendars.
    pub fn device_far(&self, on: bool) -> Result<()> {
        self.write(|s| device_account(s)?.map_or(Ok(()), |a| s.cal_account_share(&a.id, on)))
    }

    /// Show one of this person's to the others in the notebook ([`CalendarRow::told`]), or stop.
    pub fn tell_calendar(&self, id: String, on: bool) -> Result<()> {
        self.write(|s| s.cal_joint_show(&id, on))
    }

    /// With all its events.
    pub fn delete_calendar(&self, id: String) -> Result<()> {
        self.write(|s| s.cal_delete_calendar(&id))
    }

    /// Whether this person may change things here.
    pub fn writable(&self) -> bool {
        self.read(|s| Ok(s.may(Action::Edit))).unwrap_or(false)
    }
}

impl Notebook {
    /// Whether that calendar is of an account whose events are changed here.
    fn of_account(&self, calendar: &str) -> Result<bool> {
        self.read(|s| Ok(s.may(Action::Edit) && s.cal_sources()?.iter().any(|c| c.id == calendar && makes(c))))
    }
}

/// A time without a zone, as the instant it is on this phone.
fn instant(w: When) -> When {
    match w {
        When::Floating(w) => When::Instant(utc_of(w, &offset_at)),
        w => w,
    }
}

fn keep(s: &mut Store, was: &OwnEvent, edit: folio_core::calendar::series::SeriesEdit, calendar: String, extra: String) -> Res<()> {
    match edit.master {
        Some(data) => s.cal_put_event(&OwnEvent { id: was.id.clone(), calendar_id: calendar, data })?,
        None => {
            s.cal_delete_event(&was.id)?;
        }
    }
    if let Some(data) = edit.extra {
        s.cal_put_event(&OwnEvent { id: uuid(), calendar_id: extra, data })?;
    }
    Ok(())
}
