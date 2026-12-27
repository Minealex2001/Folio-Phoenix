//! What the calendar of every Folio shares: a repetition edited piece by piece, looking for an event, the `.ics` files it writes and
//! the colour that stands for one of a server.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use folio_core::calendar::date::{civil_from_days, parse_iso, weekday};
use folio_core::calendar::ics::{ExportEvent, write_calendar};
use folio_core::calendar::recur::Freq;
use folio_core::calendar::repeat::{Preset, Ends, MonthDay, Repeat};
use folio_core::calendar::{ItemData, ItemKind, OwnEvent, Wall, When, expand};
use folio_i18n::{tr, tr_static};
use folio_store::{Store, TaskItem, TaskKind};
use serde_json::Value;

use crate::dates::{day_short, month_names_short, weekday_names, weekday_names_short};

// ------------------------------------------------------------------ repetition

/// Which week of its month a day falls in (1..=4); the fifth counts as the last one (-1).
pub fn nth_of(day: i64) -> i32 {
    let (_, _, d) = civil_from_days(day);
    let k = (d as i32 + 6) / 7;
    if k >= 5 { -1 } else { k }
}

/// «primer», «segundo», «tercer», «cuarto», «último».
pub fn ordinal_word(n: i32) -> &'static str {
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
    (tr!("cal-sheet-month-day", day = d), tr!("cal-sheet-month-nth", ordinal = ordinal_word(nth_of(day)), weekday = weekday_names()[weekday(day) as usize]))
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

/// How a series that starts on `start_day` repeats, in words.
pub fn repeat_label(rule: Option<&str>, start_day: i64) -> String {
    match Preset::of(rule, start_day) {
        Some(Preset::None) => tr!("cal-sheet-rep-none"),
        Some(Preset::Custom(r)) => r.summary(start_day),
        Some(p) => Preset::menu(start_day).into_iter().find(|(q, _)| *q == p).map_or_else(|| tr!("cal-sheet-rep-yes"), |(_, l)| l),
        None => tr!("cal-sheet-rep-advanced"),
    }
}

/// «día»/«días», «semana»/«semanas», …
pub fn unit_label(freq: Freq, n: u32) -> &'static str {
    // The plural is chosen by the message itself; the two forms are cached per language.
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
    tr!("cal-sheet-date-label", weekday = weekday_names_short()[weekday(day) as usize], day = d, month = month_names_short()[m as usize - 1], year = y)
}

// ------------------------------------------------------------------ looking for one

/// An event that matched, at the time of it worth opening.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundEvent {
    /// Of the notebook; the others are of a subscription or an account.
    pub own: bool,
    pub id: String,
    /// Its calendar.
    pub group: String,
    pub color: String,
    pub kind: ItemKind,
    pub data: ItemData,
    pub start: Wall,
    pub last_day: i64,
    pub all_day: bool,
}

/// Whether every word of `query` (folded) is in one of the `texts` (title, place, notes).
pub fn matches(query: &str, texts: &[&str]) -> bool {
    let q = folio_store::graph_model::fold(query.trim());
    if q.is_empty() {
        return false;
    }
    let hay = folio_store::graph_model::fold(&texts.join(" "));
    q.split_whitespace().all(|w| hay.contains(w))
}

/// Events of visible calendars (own, subscriptions, accounts) whose title, place or notes match `query`: the next time of each (the last
/// one when a series is over), upcoming first, at most `limit`. Reads the whole cache; run it off the UI thread.
pub fn find(store: &Store, query: &str, today: i64, offset: &dyn Fn(i64) -> i64, limit: usize) -> Result<Vec<FoundEvent>> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let own: HashMap<String, String> = store.cal_calendars()?.into_iter().filter(|c| c.visible).map(|c| (c.id, c.color)).collect();
    let far: HashMap<String, String> = store.cal_sources()?.into_iter().filter(|s| s.visible).map(|s| (s.id, s.color)).collect();
    let all = store.cal_all_events()?.into_iter().map(|e| (true, e.id, e.calendar_id, e.data, ItemKind::Event));
    let all = all.chain(store.cal_source_items_all()?.into_iter().map(|(s, i)| (false, i.external_id, s, i.data, i.kind)));
    let mut found = Vec::new();
    for (mine, id, group, data, kind) in all {
        let Some(color) = (if mine { own.get(&group) } else { far.get(&group) }) else { continue };
        if !matches(query, &[&data.title, &data.location, &data.notes]) {
            continue;
        }
        let times = expand(&data, today - 366, today + 731, offset);
        // The next one that has not ended its day yet, else the latest.
        let Some(o) = times.iter().find(|o| o.last_day() >= today).or(times.last()) else { continue };
        found.push(FoundEvent { own: mine, id, group, color: color.clone(), kind, start: o.start, last_day: o.last_day(), all_day: o.all_day, data });
    }
    found.sort_by(|a, b| {
        let (ua, ub) = (a.last_day >= today, b.last_day >= today);
        // Upcoming ones by date; past ones, the most recent first.
        ub.cmp(&ua).then_with(|| if ua { a.start.cmp(&b.start) } else { b.start.cmp(&a.start) }).then_with(|| a.data.title.cmp(&b.data.title))
    });
    // A system that writes each time of a series by itself (`<event>@<start>`) still has one event.
    let mut seen = HashSet::new();
    found.retain(|f| f.own || f.id.rsplit_once('@').is_none_or(|(id, at)| at.parse::<i64>().is_err() || seen.insert((f.group.clone(), id.to_string()))));
    found.truncate(limit);
    Ok(found)
}

// ------------------------------------------------------------------ colours

/// The palette key closest to a server colour (`#RRGGBB` or `#RRGGBBAA`), by hue; grey-ish colours
/// become "neutral". `None` (no colour): the next free one is chosen by the caller.
pub fn palette_for(hex: &str) -> Option<&'static str> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() < 6 || !h.is_char_boundary(6) {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    let (r, g, b) = (p(0)?, p(2)?, p(4)?);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 0.12 {
        return Some("neutral");
    }
    let d = max - min;
    let hue = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    Some(match hue {
        h if !(15.0..345.0).contains(&h) => "danger",
        h if h < 65.0 => "warning",
        h if h < 160.0 => "success",
        h if h < 250.0 => "info",
        h if h < 300.0 => "violet",
        _ => "danger",
    })
}

// ------------------------------------------------------------------ files

fn field(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

/// The tasks with a date as an `.ics` calendar, as the old app's `FolioIcsExport.exportTasks` writes
/// it: one all-day `VEVENT` per `task` block that has a start or due date (to-dos do not count),
/// `UID folio-<page>-<block>@folio.local`, the end an exclusive day after the due date, the rule
/// of `recurringRule`, a `-PT9H` alarm when `reminderEnabled`, and `STATUS` COMPLETED / TENTATIVE
/// (blocked) / CONFIRMED. Unlike the old file, long lines are folded at 75 octets.
pub fn export_tasks(tasks: &[TaskItem], now_ms: i64) -> String {
    let mut events = Vec::new();
    for t in tasks.iter().filter(|t| t.kind == TaskKind::Task) {
        let Some(v) = t.raw.as_deref().and_then(|r| serde_json::from_str::<Value>(r).ok()) else { continue };
        let (start, due) = (field(&v, "startDate"), field(&v, "dueDate"));
        let first = if !start.is_empty() { &start } else { &due };
        let Some(day) = parse_iso(first) else { continue };
        let end = if !due.is_empty() && !start.is_empty() { parse_iso(&due).unwrap_or(day) + 1 } else { day + 1 };
        let status = if t.done || field(&v, "status") == "done" {
            "COMPLETED"
        } else if v.get("blocked").and_then(Value::as_bool) == Some(true) {
            "TENTATIVE"
        } else {
            "CONFIRMED"
        };
        let rule = field(&v, "recurringRule");
        events.push(ExportEvent {
            uid: format!("folio-{}-{}@folio.local", t.page_id, t.block_id),
            title: t.text.clone(),
            notes: field(&v, "description"),
            location: String::new(),
            start: When::Date(day),
            end: Some(When::Date(end)),
            rrule: (!rule.is_empty()).then_some(rule),
            status: Some(status),
            alarm: v.get("reminderEnabled").and_then(Value::as_bool) == Some(true),
            alarms: Vec::new(),
        });
    }
    write_calendar("-//Folio//Task Export//EN", &events, now_ms)
}

/// The own events as an `.ics` calendar (floating times stay floating).
pub fn export_events(events: &[OwnEvent], now_ms: i64) -> String {
    let list: Vec<ExportEvent> = events
        .iter()
        .map(|e| {
            ExportEvent {
                uid: format!("folio-event-{}@folio.local", e.id),
                title: e.data.title.clone(),
                notes: e.data.notes.clone(),
                location: e.data.location.clone(),
                start: e.data.start,
                end: e.data.end,
                rrule: e.data.rrule.clone(),
                status: Some("CONFIRMED"),
                alarm: false,
                alarms: e.data.alarms.clone(),
            }
        })
        .collect();
    write_calendar("-//Folio//Calendar Export//EN", &list, now_ms)
}
