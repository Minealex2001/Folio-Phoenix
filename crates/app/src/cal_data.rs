//! Reading what the calendar shows (off the UI thread), writing what it changes, refreshing
//! external sources through their providers, and the `.ics` exports.
//!
//! Nothing here touches GPUI. Reads open their own connection (`opener::open_reader`); writes run
//! on the notebook's writer thread (`WriterHandle::run_job_now`), as the rest of the app does.

use folio_i18n::tr;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use web_time::Duration;

use anyhow::{Result, anyhow};
use folio_core::calendar::ics::{ExportEvent, write_calendar};
use folio_core::calendar::{
    Calendar, ExternalItem, FetchError, FetchErrorKind, HttpGet, IcsProvider, ItemData, OwnEvent, Registry, Source, When,
    date::{iso, parse_iso},
};
use folio_store::{TaskFilter, TaskItem, TaskKind};
use serde_json::Value;

use crate::cal_model::{self as m, CalItem, Origin};
use crate::clock::Clock;
use crate::writer::WriterHandle;

const WAIT: Duration = Duration::from_secs(20);

/// Everything a window of days needs.
#[derive(Clone, Debug, Default)]
pub struct CalData {
    /// Days `[from, to)` the events were expanded for (open tasks before it are included too).
    pub from: i64,
    pub to: i64,
    pub today: i64,
    pub calendars: Vec<Calendar>,
    pub sources: Vec<Source>,
    pub source_counts: HashMap<String, i64>,
    pub items: Vec<CalItem>,
    pub open_tasks: i64,
    pub loaded_ms: i64,
    /// The accounts of the notebook, in order, with the ids of their calendars (the side list groups
    /// them under the account; sources not listed here are subscriptions).
    pub accounts: Vec<(String, Vec<String>)>,
    /// Calendars of one's own may be here. (In a shared notebook, only if who administrates it lets.)
    pub may_own: bool,
    /// People may show theirs to the others, and those this person shows.
    pub joint: Option<std::collections::HashSet<String>>,
    /// Changes to accounts' events that the server refused.
    pub conflicts: Vec<crate::calendar_view::conflict::Conflict>,
}

/// The local zone's UTC offset in milliseconds at the UTC instant `utc_ms` (daylight saving of that
/// date included). Falls back to the current offset outside the years Windows can convert.
#[cfg(windows)]
pub fn offset_at(utc_ms: i64) -> i64 {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct St {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    unsafe extern "system" {
        fn SystemTimeToTzSpecificLocalTime(tz: *const core::ffi::c_void, utc: *const St, local: *mut St) -> i32;
    }
    const DAY: i64 = 86_400_000;
    let days = utc_ms.div_euclid(DAY);
    let (y, mo, d) = folio_core::calendar::date::civil_from_days(days);
    if !(1971..=2200).contains(&y) {
        return Clock::now().offset_ms;
    }
    let rem = utc_ms.rem_euclid(DAY);
    let utc = St { year: y as u16, month: mo as u16, weekday: 0, day: d as u16, hour: (rem / 3_600_000) as u16, minute: (rem / 60_000 % 60) as u16, second: 0, millis: 0 };
    let mut local = St::default();
    // SAFETY: both pointers are to live, correctly laid out SYSTEMTIME values; a null zone means "the current zone".
    let ok = unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
    if ok == 0 {
        return Clock::now().offset_ms;
    }
    let lm = folio_core::calendar::date::days_from_civil(i64::from(local.year), i64::from(local.month), i64::from(local.day)) * DAY
        + (i64::from(local.hour) * 60 + i64::from(local.minute)) * 60_000;
    lm - (days * DAY + (rem / 60_000) * 60_000)
}

#[cfg(not(windows))]
pub fn offset_at(utc_ms: i64) -> i64 {
    crate::clock::unix_offset_ms(utc_ms)
}

/// Read the calendar for days `[from, to)`. Blocking: run on the background executor.
pub fn load(db: &Path, from: i64, to: i64, clock: &Clock, offset: &dyn Fn(i64) -> i64) -> Result<CalData> {
    let store = crate::opener::open_reader(db)?;
    load_store(&store, from, to, clock, offset)
}

/// [`load`] on a connection the caller already has (Home reads the calendar with the rest of its data).
pub fn load_store(store: &folio_store::Store, from: i64, to: i64, clock: &Clock, offset: &dyn Fn(i64) -> i64) -> Result<CalData> {
    let today = clock.today();
    let calendars = store.cal_calendars()?;
    let sources = store.cal_sources()?;
    let source_counts = store.cal_source_item_counts()?.into_iter().collect();
    let mut items: Vec<CalItem> = Vec::new();

    // Own events.
    let cal_color: HashMap<&str, &str> = calendars.iter().map(|c| (c.id.as_str(), c.color.as_str())).collect();
    for e in store.cal_events_between(from, to)? {
        // An event of a calendar that no longer exists is not shown.
        let Some(color) = cal_color.get(e.calendar_id.as_str()) else { continue };
        items.extend(m::occurrence_items(
            Origin::Event,
            &e.id,
            &e.calendar_id,
            color,
            &e.data,
            folio_core::calendar::ItemKind::Event,
            true,
            &folio_core::calendar::SyncStatus::Synced,
            from,
            to,
            offset,
        ));
    }
    // External items (the cached copy).
    let src_color: HashMap<&str, &str> = sources.iter().map(|s| (s.id.as_str(), s.color.as_str())).collect();
    for (sid, it) in store.cal_source_items_between(from, to)? {
        let Some(color) = src_color.get(sid.as_str()) else { continue };
        items.extend(m::occurrence_items(Origin::External, &it.external_id, &sid, color, &it.data, it.kind, crate::cal_sync::may_edit(&it), &it.sync, from, to, offset));
    }
    // Tasks of the notebook with a due date: those in the window, and every open overdue one.
    let today_iso = clock.today_iso();
    let all = store.tasks(TaskFilter::All, &today_iso, None)?;
    let open_tasks = all.iter().filter(|t| !t.done).count() as i64;
    for t in &all {
        let Some(ci) = m::task_item(t, today) else { continue };
        let (a, _) = ci.days();
        if (a >= from && a < to) || ci.overdue {
            items.push(ci);
        }
    }
    let conflicts = crate::calendar_view::conflict::load(store)?;
    let mut accounts = Vec::new();
    for a in store.cal_accounts()? {
        let ids = store.cal_account_sources(&a.account.id)?.into_iter().map(|(s, _)| s.id).collect();
        accounts.push((account_heading(&a.account.provider, &a.account.display), ids));
    }
    let joint = if store.cal_joint_allowed()? && store.may(folio_store::Action::Edit) { Some(store.cal_joint_mine()?) } else { None };
    let may_own = store.may(folio_store::Action::OwnCalendars);
    Ok(CalData { may_own, joint, from, to, today, calendars, sources, source_counts, items, open_tasks, loaded_ms: clock.now_ms, accounts, conflicts })
}

/// How the side list names an account: «ana@icloud.com · iCloud».
pub fn account_heading(provider: &str, display: &str) -> String {
    if crate::syscal::is_system(provider) || crate::syscal::is_far(provider) {
        // Its display is the service already («Calendario de macOS»).
        return display.to_string();
    }
    let service = match provider {
        "icloud" => "iCloud",
        "caldav" => "CalDAV",
        "microsoft" => "Microsoft",
        "google" => "Google",
        other => other,
    };
    format!("{display} · {service}")
}

// ------------------------------------------------------------------ writes (on the writer thread)

fn run<T: Send + 'static>(
    writer: &WriterHandle,
    f: impl FnOnce(&mut folio_store::Store) -> Result<T> + Send + 'static,
) -> Result<T> {
    writer.run_job_now("calendar", f).recv_timeout(WAIT).map_err(|_| anyhow!("timed out talking to the store"))?.map_err(|e| anyhow!(e))
}

/// Make sure the default calendars exist (first use) and return the calendars.
pub fn ensure_defaults(writer: &WriterHandle) -> Result<()> {
    run(writer, |s| s.cal_ensure_defaults())
}

pub fn put_event(writer: &WriterHandle, e: OwnEvent) -> Result<()> {
    run(writer, move |s| s.cal_put_event(&e))
}

pub fn delete_event(writer: &WriterHandle, id: String) -> Result<()> {
    run(writer, move |s| s.cal_delete_event(&id).map(|_| ()))
}

/// Put events back as they were and remove others (the calendar's «Deshacer»), in one job.
pub fn restore_events(writer: &WriterHandle, put: Vec<OwnEvent>, remove: Vec<String>) -> Result<()> {
    run(writer, move |s| {
        for id in &remove {
            s.cal_delete_event(id)?;
        }
        for e in &put {
            s.cal_put_event(e)?;
        }
        Ok(())
    })
}

/// Change an own event on the writer thread and return how it was before (for «Deshacer»).
/// `f` returns `None` when it has nothing to change.
pub fn change_event(writer: &WriterHandle, id: String, f: impl FnOnce(&OwnEvent) -> Option<OwnEvent> + Send + 'static) -> Result<Option<OwnEvent>> {
    run(writer, move |s| {
        let Some(before) = s.cal_get_event(&id)? else { return Ok(None) };
        let Some(after) = f(&before) else { return Ok(None) };
        if after == before {
            return Ok(None);
        }
        s.cal_put_event(&after)?;
        Ok(Some(before))
    })
}

/// Change a series on the writer thread: `f` gets its data and calendar and returns what to store
/// (`folio_core::calendar::series`), the series' calendar and the new event's. The new event, if any,
/// gets `new_id`. Returns how to undo it.
pub fn apply_series(
    writer: &WriterHandle,
    id: String,
    new_id: String,
    f: impl FnOnce(&ItemData, &str) -> (folio_core::calendar::series::SeriesEdit, String, String) + Send + 'static,
) -> Result<Option<crate::calendar_view::CalUndo>> {
    run(writer, move |s| {
        let Some(before) = s.cal_get_event(&id)? else { return Ok(None) };
        let (edit, master_cal, extra_cal) = f(&before.data, &before.calendar_id);
        match edit.master {
            Some(data) => s.cal_put_event(&OwnEvent { id: id.clone(), calendar_id: master_cal, data })?,
            None => {
                s.cal_delete_event(&id)?;
            }
        }
        let mut remove = Vec::new();
        if let Some(data) = edit.extra {
            s.cal_put_event(&OwnEvent { id: new_id.clone(), calendar_id: extra_cal, data })?;
            remove.push(new_id);
        }
        Ok(Some(crate::calendar_view::CalUndo::Events { put: vec![before], remove }))
    })
}

pub fn put_calendar(writer: &WriterHandle, c: Calendar) -> Result<()> {
    run(writer, move |s| s.cal_put_calendar(&c))
}

/// Delete an own calendar; its events go to `move_to` or are deleted with it. Returns the calendar
/// and its events as they were (for «Deshacer»).
pub fn delete_calendar(writer: &WriterHandle, id: String, move_to: Option<String>) -> Result<(Calendar, Vec<OwnEvent>)> {
    run(writer, move |s| {
        let cal = s.cal_calendars()?.into_iter().find(|c| c.id == id).ok_or_else(|| anyhow!(tr!("cal-data-gone")))?;
        let events: Vec<OwnEvent> = s.cal_all_events()?.into_iter().filter(|e| e.calendar_id == id).collect();
        if let Some(to) = &move_to {
            for e in &events {
                s.cal_put_event(&OwnEvent { calendar_id: to.clone(), ..e.clone() })?;
            }
        }
        s.cal_delete_calendar(&id)?;
        Ok((cal, events))
    })
}

/// Put calendars (and events) back as they were and remove a calendar (an undone creation), in one job.
pub fn restore_calendars(writer: &WriterHandle, put: Vec<Calendar>, events: Vec<OwnEvent>, remove: Option<String>) -> Result<()> {
    run(writer, move |s| {
        if let Some(id) = &remove {
            s.cal_delete_calendar(id)?;
        }
        for c in &put {
            s.cal_put_calendar(c)?;
        }
        for e in &events {
            s.cal_put_event(e)?;
        }
        Ok(())
    })
}

pub fn put_source(writer: &WriterHandle, src: Source) -> Result<()> {
    run(writer, move |s| s.cal_put_source(&src))
}

/// Show a calendar of this person to the others in the notebook, or stop.
pub fn show_source(writer: &WriterHandle, id: String, on: bool) -> Result<()> {
    run(writer, move |s| s.cal_joint_show(&id, on))
}

pub fn delete_source(writer: &WriterHandle, id: String) -> Result<()> {
    run(writer, move |s| s.cal_delete_source(&id))
}

/// Fetch one source through its provider and store the result (items on success, the error and the
/// attempt time always). Blocking. The cached copy stays when the fetch fails.
pub fn refresh_source(registry: &Registry, writer: &WriterHandle, source: &Source, now_ms: i64) -> Result<Option<String>, FetchError> {
    let id = source.id.clone();
    let t0 = web_time::Instant::now();
    let host = crate::cal_accounts::host_of(source.config.get("url").and_then(Value::as_str).unwrap_or(""));
    let provider: &'static str = crate::cal_accounts::provider_word(&source.provider);
    crate::diag::info("calendar: syncing a subscription", &[("kind", provider.into()), ("source", crate::diag::text(&source.id)), ("host", host.clone())]);
    let outcome = match registry.get(&source.provider) {
        Some(p) => p.fetch(source),
        None => Err(FetchError::new(FetchErrorKind::Config, tr!("cal-data-no-provider", provider = source.provider.as_str()))),
    };
    match outcome {
        Ok(f) => {
            let (items, name) = (f.items, f.name.filter(|n| !n.trim().is_empty()));
            let (n_items, n_warn) = (items.len(), f.warnings.len());
            // A warning may quote an event title (the log scrubs quotes, but only the technical ones are kept).
            if let Some(w) = f.warnings.iter().find(|w| !w.contains('"')) {
                crate::diag::debug("calendar: warning reading the ICS", &[("source", crate::diag::text(&source.id)), ("warning", crate::diag::text(w))]);
            }
            let r = run(writer, move |s| {
                s.cal_replace_items(&id, &items)?;
                s.cal_set_source_status(&id, now_ms, Some(now_ms), None)
            })
            .map(|_| name)
            .map_err(|e| FetchError::new(FetchErrorKind::Other, format!("{e:#}")));
            match &r {
                Ok(_) => crate::diag::info("calendar: subscription up to date", &[("kind", provider.into()), ("host", host), ("events", n_items.into()), ("read_warnings", n_warn.into()), ("ms", crate::diag::since(t0))]),
                Err(e) => crate::diag::warn("calendar: could not save the subscription", &[("kind", provider.into()), ("error", crate::diag::text(&e.message))]),
            }
            r
        }
        Err(e) => {
            crate::diag::warn("calendar: subscription failed", &[("kind", provider.into()), ("source", crate::diag::text(&source.id)), ("host", host), ("class", crate::cal_accounts::kind_word(e.kind)), ("error", crate::diag::text(&e.message)), ("ms", crate::diag::since(t0))]);
            let packed = m::pack_error(e.kind, &e.message);
            let _ = run(writer, move |s| s.cal_set_source_status(&id, now_ms, None, Some(&packed)));
            Err(e)
        }
    }
}

// ------------------------------------------------------------------ tasks

/// The task JSON with a new due date (and time). Keeps every other field.
pub fn task_with_due(raw: &str, day: i64, min: Option<u32>) -> Option<String> {
    let mut v: Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object_mut()?;
    let value = match min {
        Some(mm) => format!("{}T{}", iso(day), m::hm(mm)),
        None => iso(day),
    };
    obj.insert("dueDate".into(), Value::String(value));
    serde_json::to_string(&v).ok()
}


/// The texts that move every open overdue task in `items` to `today` (keeping a time of day if it had
/// one), as (page, block, new text, old text). Tasks without their JSON (to-dos) are left out.
pub fn reschedule_to(items: &[CalItem], today: i64) -> Vec<(String, String, String, String)> {
    items
        .iter()
        .filter(|i| i.overdue && !i.done)
        .filter_map(|i| {
            let t = i.task.as_ref()?;
            let raw = t.raw.as_deref()?;
            let time = (!i.all_day).then_some(i.start.min);
            Some((t.page_id.clone(), t.block_id.clone(), task_with_due(raw, today, time)?, raw.to_string()))
        })
        .collect()
}

/// Where the export dialog starts: the user's documents folder, else their home, else the current one.
pub fn export_dir() -> std::path::PathBuf {
    dirs::document_dir().filter(|p| folio_store::fs::is_dir(&p)).or_else(dirs::home_dir).unwrap_or_else(|| std::path::PathBuf::from("."))
}

// ------------------------------------------------------------------ moving own events

/// The event moved so that it starts on `day` (at `min` minutes when it is a timed event and a time
/// is given; all-day events keep being all-day and timed ones keep their time when `min` is None).
/// The length stays. Instants (not made by Folio) are left alone.
pub fn move_data(d: &ItemData, day: i64, min: Option<u32>) -> Option<ItemData> {
    let mut out = d.clone();
    match d.start {
        When::Date(s0) => {
            out.start = When::Date(day);
            out.end = match d.end {
                Some(When::Date(e0)) => Some(When::Date(day + (e0 - s0).max(1))),
                _ => Some(When::Date(day + 1)),
            };
        }
        When::Floating(w) => {
            let new = folio_core::calendar::Wall::new(day, min.unwrap_or(w.min));
            let delta = new.minutes_since(w);
            out.start = When::Floating(new);
            out.end = match d.end {
                Some(When::Floating(e)) => Some(When::Floating(e.plus_minutes(delta))),
                _ => None,
            };
        }
        When::Instant(_) => return None,
    }
    Some(out)
}

/// The event with a new end (timed events only).
pub fn resize_data(d: &ItemData, end: folio_core::calendar::Wall) -> Option<ItemData> {
    match d.start {
        When::Floating(s) if end > s => {
            let mut out = d.clone();
            out.end = Some(When::Floating(end));
            Some(out)
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ export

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
pub fn export_events(events: &[OwnEvent], calendars: &[Calendar], now_ms: i64) -> String {
    let list: Vec<ExportEvent> = events
        .iter()
        .map(|e| {
            let _cal = calendars.iter().find(|c| c.id == e.calendar_id);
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

// ------------------------------------------------------------------ network

/// The biggest `.ics` file a subscription may download.
pub const MAX_ICS_BYTES: u64 = 8 * 1024 * 1024;
const GET_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// Downloads an `.ics` address with the same rules as remote pictures: http or https only, a plain
/// GET (nothing else is ever sent: no body, no cookies, no credentials), a time-out, a size cap.
pub struct UreqGet {
    max: u64,
    timeout: Duration,
}

impl UreqGet {
    pub fn new() -> Self {
        Self { max: MAX_ICS_BYTES, timeout: GET_TIMEOUT }
    }
    #[cfg(test)]
    fn with(max: u64, timeout: Duration) -> Self {
        Self { max, timeout }
    }
}

impl HttpGet for UreqGet {
    fn get_text(&self, url: &str) -> Result<String, FetchError> {
        if !crate::attach::is_http_url(url) {
            return Err(FetchError::new(FetchErrorKind::Config, tr!("cal-data-http-only")));
        }
        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(self.timeout))
                .timeout_connect(Some(CONNECT_TIMEOUT))
                .max_redirects(4)
                .user_agent("Folio")
                .build(),
        );
        let t0 = web_time::Instant::now();
        let resp = agent.get(url).header("Accept", "text/calendar, text/plain, */*").call().map_err(|e| {
            let (estado, detalle) = match &e {
                ureq::Error::StatusCode(c) => (Some(*c), crate::diag::text("respuesta con error")),
                ureq::Error::BadUri(_) => (None, crate::diag::text("dirección no válida")),
                other => (None, crate::diag::err(other)),
            };
            crate::diag::warn("calendar: subscription download failed", &[("host", crate::cal_accounts::host_of(url)), ("status", estado.into()), ("detail", detalle), ("ms", crate::diag::since(t0))]);
            map_ureq(e)
        })?;
        if resp.body().content_length().is_some_and(|n| n > self.max) {
            crate::diag::warn("calendar: subscription file is too large", &[("host", crate::cal_accounts::host_of(url)), ("announced_bytes", resp.body().content_length().into()), ("limit", self.max.into())]);
            return Err(FetchError::new(FetchErrorKind::BadData, tr!("cal-data-too-big")));
        }
        let bytes = resp
            .into_body()
            .with_config()
            .limit(self.max)
            .read_to_vec()
            .map_err(|e| {
                crate::diag::warn("calendar: could not read the subscription response", &[("host", crate::cal_accounts::host_of(url)), ("error", crate::diag::err(&e))]);
                FetchError::new(FetchErrorKind::BadData, tr!("cal-data-read-failed", detail = e.to_string()))
            })?;
        crate::diag::debug("calendar: subscription downloaded", &[("host", crate::cal_accounts::host_of(url)), ("bytes", bytes.len().into()), ("ms", crate::diag::since(t0))]);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn map_ureq(e: ureq::Error) -> FetchError {
    use ureq::Error as E;
    match e {
        E::StatusCode(code @ (404 | 410)) => FetchError::new(FetchErrorKind::NotFound, tr!("cal-data-gone-url", code = code.to_string())),
        E::StatusCode(code @ (401 | 403)) => FetchError::new(FetchErrorKind::Auth, tr!("cal-data-private", code = code.to_string())),
        E::StatusCode(code) => FetchError::new(FetchErrorKind::Other, tr!("cal-data-server-error", code = code.to_string())),
        E::BadUri(_) => FetchError::new(FetchErrorKind::Config, tr!("cal-data-bad-url")),
        E::Timeout(_) => FetchError::new(FetchErrorKind::Offline, tr!("cal-data-timeout")),
        E::HostNotFound | E::ConnectionFailed | E::Io(_) => FetchError::new(FetchErrorKind::Offline, tr!("cal-data-offline")),
        other => FetchError::new(FetchErrorKind::Other, tr!("cal-data-download-failed", detail = other.to_string())),
    }
}

/// The providers the app ships: ICS subscriptions today. A future Outlook or Jira provider is added here.
pub fn registry() -> Registry {
    crate::cal_accounts::register(Registry::new().with(Arc::new(IcsProvider::new(Arc::new(UreqGet::new())))))
}

/// A new source for a provider (an id is made here).
pub fn new_source(provider: &str, name: &str, config: Value, color: &str, interval_min: u32, sort: i64) -> Source {
    Source {
        id: format!("src_{}", crate::ids::uuid_v4()),
        provider: provider.to_string(),
        name: name.to_string(),
        config,
        color: color.to_string(),
        visible: true,
        interval_min,
        last_attempt_ms: None,
        last_ok_ms: None,
        last_error: None,
        sort,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Block;
    use folio_core::calendar::date::days_from_civil;
    use folio_core::calendar::{SyncStatus, Wall};
    use folio_store::{Store, StoreOptions};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn day(m: i64, d: i64) -> i64 {
        days_from_civil(2026, m, d)
    }

    fn task_item(page: &str, block: &str, title: &str, raw: &str, done: bool) -> TaskItem {
        TaskItem {
            block_id: block.into(),
            page_id: page.into(),
            page_title: "P".into(),
            kind: TaskKind::Task,
            text: title.into(),
            done,
            due: Some("2026-12-10".into()),
            priority: None,
            raw: Some(raw.into()),
            tags: vec![],
            assignee: None,
        }
    }

    #[test]
    fn reschedule_moves_only_open_overdue_tasks_and_keeps_their_time() {
        let today = day(12, 12);
        let timed = task_item("p", "b1", "Con hora", r#"{"title":"x","dueDate":"2026-12-10T09:30"}"#, false);
        let plain = task_item("p", "b2", "Sin hora", r#"{"title":"x","dueDate":"2026-12-10"}"#, false);
        let done = task_item("p", "b3", "Hecha", r#"{"title":"x","dueDate":"2026-12-10"}"#, true);
        let items: Vec<CalItem> = [timed, plain, done].iter().filter_map(|t| m::task_item(t, today)).collect();
        let out = reschedule_to(&items, today);
        assert_eq!(out.len(), 2, "{out:?}");
        let due = |i: usize| serde_json::from_str::<Value>(&out[i].2).unwrap()["dueDate"].as_str().unwrap().to_string();
        assert_eq!(due(0), "2026-12-12T09:30");
        assert_eq!(due(1), "2026-12-12");
        // the old text comes along, for «Deshacer»
        assert!(out[0].3.contains("2026-12-10T09:30"));
    }

    #[test]
    fn task_due_rewrite_keeps_other_fields() {
        let raw = r#"{"v":4,"title":"x","status":"todo","dueDate":"2026-12-10T09:00","tags":["a"],"futureField":{"k":1}}"#;
        let a = task_with_due(raw, day(12, 12), Some(615)).unwrap();
        let v: Value = serde_json::from_str(&a).unwrap();
        assert_eq!(v["dueDate"], "2026-12-12T10:15");
        assert_eq!((v["tags"][0].as_str(), v["futureField"]["k"].as_i64()), (Some("a"), Some(1)));
        let b = task_with_due(raw, day(12, 12), None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&b).unwrap()["dueDate"], "2026-12-12");
        assert!(task_with_due("not json", 1, None).is_none());
        assert!(task_with_due("[1]", 1, None).is_none());
    }

    #[test]
    fn task_export_matches_the_old_app() {
        let t1 = task_item("p1", "b1", "Entregar; el, informe", r#"{"title":"x","dueDate":"2026-12-10","description":"Notas\nlínea 2","recurringRule":"FREQ=WEEKLY","reminderEnabled":true,"status":"todo"}"#, false);
        let t2 = task_item("p1", "b2", "Con rango", r#"{"title":"x","startDate":"2026-12-08","dueDate":"2026-12-10","status":"done"}"#, true);
        let t3 = task_item("p1", "b3", "Bloqueada", r#"{"title":"x","dueDate":"2026-12-11T09:00","blocked":true}"#, false);
        let mut todo = task_item("p1", "b4", "Un to-do", "", false);
        todo.kind = TaskKind::Todo;
        let nodate = task_item("p1", "b5", "Sin fecha", r#"{"title":"x"}"#, false);
        let out = export_tasks(&[t1, t2, t3, todo, nodate], 0);
        assert!(out.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Folio//Task Export//EN\r\nCALSCALE:GREGORIAN\r\nMETHOD:PUBLISH\r\n"));
        assert_eq!(out.matches("BEGIN:VEVENT").count(), 3, "{out}");
        assert!(out.contains("UID:folio-p1-b1@folio.local"));
        assert!(out.contains("DTSTART;VALUE=DATE:20261210\r\nDTEND;VALUE=DATE:20261211\r\n"));
        assert!(out.contains("SUMMARY:Entregar\\; el\\, informe"));
        assert!(out.contains("DESCRIPTION:Notas\\nlínea 2"));
        assert!(out.contains("RRULE:FREQ=WEEKLY"));
        assert!(out.contains("TRIGGER:-PT9H"));
        // start 8 Dec and due 10 Dec: the exclusive end is the 11th
        assert!(out.contains("DTSTART;VALUE=DATE:20261208\r\nDTEND;VALUE=DATE:20261211\r\n"));
        assert!(out.contains("STATUS:COMPLETED") && out.contains("STATUS:TENTATIVE") && out.contains("STATUS:CONFIRMED"));
        // and it reads back
        let back = folio_core::calendar::ics::parse(&out).unwrap();
        assert_eq!(back.items.len(), 3);
    }


    #[test]
    fn moving_and_resizing_keep_the_length() {
        use folio_core::calendar::Wall;
        let d = ItemData::new("x", When::Floating(Wall::new(day(12, 10), 600)), Some(When::Floating(Wall::new(day(12, 10), 690))));
        let m = move_data(&d, day(12, 12), Some(900)).unwrap();
        assert_eq!(m.start, When::Floating(Wall::new(day(12, 12), 900)));
        assert_eq!(m.end, Some(When::Floating(Wall::new(day(12, 12), 990))));
        // no time given: same time of day, other day
        assert_eq!(move_data(&d, day(12, 11), None).unwrap().start, When::Floating(Wall::new(day(12, 11), 600)));
        let a = ItemData::new("y", When::Date(day(12, 10)), Some(When::Date(day(12, 13))));
        let m = move_data(&a, day(12, 20), Some(300)).unwrap();
        assert_eq!((m.start, m.end), (When::Date(day(12, 20)), Some(When::Date(day(12, 23)))));
        assert!(move_data(&ItemData::new("z", When::Instant(5), None), 1, None).is_none());
        let r = resize_data(&d, Wall::new(day(12, 10), 720)).unwrap();
        assert_eq!(r.end, Some(When::Floating(Wall::new(day(12, 10), 720))));
        assert!(resize_data(&d, Wall::new(day(12, 10), 600)).is_none());
        assert!(resize_data(&a, Wall::new(day(12, 10), 720)).is_none());
    }


    /// Not a test: fills a notebook with demo events (`FOLIO_CAL_SEED_DB=<notebook.db> FOLIO_CAL_SEED_N=<n>`).
    #[test]
    #[ignore]
    fn seed_demo_events() {
        let Ok(db) = std::env::var("FOLIO_CAL_SEED_DB") else { return };
        let n: i64 = std::env::var("FOLIO_CAL_SEED_N").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        let mut s = Store::open(&db, StoreOptions::default()).unwrap();
        s.cal_ensure_defaults().unwrap();
        let today = Clock::now().today();
        let titles = ["Reunión de equipo", "Comida con Marta", "Dentista", "Revisión de diseño", "Clase de piano", "Llamada con cliente", "Entrega", "Gimnasio"];
        for i in 0..n {
            let day = today - 12 + (i * 7919) % 45;
            let min = (7 + (i * 13) % 12) as u32 * 60 + ((i % 4) as u32) * 15;
            let len = 30 + (i % 5) * 30;
            let (start, end) = if i % 9 == 0 {
                (When::Date(day), Some(When::Date(day + 1 + i % 2)))
            } else {
                (When::Floating(Wall::new(day, min)), Some(When::Floating(Wall::new(day, min).plus_minutes(len))))
            };
            let mut data = ItemData::new(format!("{} {}", titles[(i as usize) % titles.len()], i), start, end);
            if i % 11 == 0 {
                data.rrule = Some("FREQ=WEEKLY".into());
            }
            s.cal_put_event(&OwnEvent { id: format!("seed{i}"), calendar_id: if i % 3 == 0 { "cal_trabajo".into() } else { "cal_personal".into() }, data }).unwrap();
        }
    }


    #[test]
    fn a_busy_month_loads_fast() {
        let (_d, db, mut s) = tmp_store();
        s.cal_ensure_defaults().unwrap();
        for i in 0..500i64 {
            let d = day(12, 1) + (i % 28);
            let w = Wall::new(d, ((8 + i % 10) * 60) as u32);
            let mut data = ItemData::new(format!("Evento {i}"), When::Floating(w), Some(When::Floating(w.plus_minutes(45))));
            if i % 25 == 0 {
                data.rrule = Some("FREQ=DAILY;COUNT=40".into());
            }
            s.cal_put_event(&OwnEvent { id: format!("e{i}"), calendar_id: "cal_personal".into(), data }).unwrap();
        }
        drop(s);
        let clock = Clock { now_ms: day(12, 10) * 86_400_000 + 12 * 3_600_000, offset_ms: 0 };
        let t0 = web_time::Instant::now();
        let data = load(&db, day(11, 30), day(12, 31) + 4, &clock, &|_| 0).unwrap();
        let took = t0.elapsed();
        eprintln!("load of a month with {} items: {took:?}", data.items.len());
        assert!(data.items.len() >= 500);
        assert!(took < Duration::from_millis(500), "{took:?}");
    }

    #[test]
    fn offset_at_is_the_local_offset() {
        // Whatever zone the machine is in, the offset is a whole number of minutes within a day.
        let o = offset_at(days_from_civil(2026, 7, 1) * 86_400_000);
        assert!(o.abs() <= 14 * 3_600_000 && o % 60_000 == 0);
    }

    fn tmp_store() -> (tempfile::TempDir, std::path::PathBuf, Store) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("n.db");
        let s = Store::create(&p, StoreOptions::default()).unwrap();
        (d, p, s)
    }

    #[test]
    fn load_merges_tasks_own_events_and_external_items() {
        let (_d, db, mut s) = tmp_store();
        let page = s.create_page(None, "Mi página").unwrap();
        let task = |id: &str, due: &str, status: &str| Block {
            id: id.into(),
            kind: "task".into(),
            text: format!(r#"{{"title":"T {id}","status":"{status}","dueDate":"{due}"}}"#),
            depth: 0,
            checked: None,
            extra: Default::default(),
        };
        for b in [task("t1", "2026-12-10T18:00", "todo"), task("t2", "2026-12-02", "todo"), task("t3", "2026-12-02", "done"), task("t4", "2027-06-01", "todo")] {
            s.insert_block_between(&page.id, None, None, &b).unwrap();
        }
        s.cal_ensure_defaults().unwrap();
        s.cal_put_event(&OwnEvent {
            id: "e1".into(),
            calendar_id: "cal_personal".into(),
            data: ItemData::new("Comida", When::Floating(Wall::new(day(12, 10), 810)), Some(When::Floating(Wall::new(day(12, 10), 900)))),
        })
        .unwrap();
        // an event of a calendar that was deleted is ignored
        s.cal_put_event(&OwnEvent { id: "e2".into(), calendar_id: "gone".into(), data: ItemData::new("x", When::Date(day(12, 10)), None) }).unwrap();
        let src = new_source("ics", "Facultad", serde_json::json!({"url": "https://a.org/x.ics"}), "success", 60, 0);
        s.cal_put_source(&src).unwrap();
        s.cal_replace_items(
            &src.id,
            &[ExternalItem {
                external_id: "u1".into(),
                kind: folio_core::calendar::ItemKind::Event,
                data: ItemData::new("Clase", When::Floating(Wall::new(day(12, 11), 600)), None),
                editable: false,
                sync: SyncStatus::Synced,
            }],
        )
        .unwrap();
        drop(s);
        let clock = Clock { now_ms: day(12, 10) * 86_400_000 + 12 * 3_600_000, offset_ms: 0 };
        let data = load(&db, day(11, 30), day(12, 7) + 28, &clock, &|_| 0).unwrap();
        let find = |t: &str| data.items.iter().find(|i| i.title == t);
        assert_eq!(data.items.iter().filter(|i| i.origin == Origin::Event).count(), 1);
        assert!(find("Comida").unwrap().editable);
        let clase = find("Clase").unwrap();
        assert_eq!((clase.origin, clase.editable, clase.color.as_str()), (Origin::External, false, "success"));
        assert_eq!(find("T t1").unwrap().start.min, 1080);
        // overdue open task is there, the done one is shown but not overdue, the far future one is not loaded
        assert!(find("T t2").unwrap().overdue && !find("T t3").unwrap().overdue);
        assert!(find("T t4").is_none());
        assert_eq!(data.open_tasks, 3);
        assert_eq!(data.calendars.len(), 2);
        assert_eq!(data.source_counts.get(&src.id), Some(&1));
    }

    /// Serve one canned HTTP response on localhost and return its address.
    fn serve(response: Vec<u8>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(&response);
            }
        });
        format!("http://{addr}/cal.ics")
    }

    fn http(status: &str, body: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Type: text/calendar\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
    }

    #[test]
    fn http_client_maps_statuses_and_enforces_the_cap() {
        let g = UreqGet::new();
        assert_eq!(g.get_text(&serve(http("200 OK", "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"))).unwrap(), "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n");
        assert_eq!(g.get_text(&serve(http("404 Not Found", "nope"))).unwrap_err().kind, FetchErrorKind::NotFound);
        assert_eq!(g.get_text(&serve(http("403 Forbidden", "nope"))).unwrap_err().kind, FetchErrorKind::Auth);
        assert_eq!(g.get_text(&serve(http("500 Server Error", "x"))).unwrap_err().kind, FetchErrorKind::Other);
        let small = UreqGet::with(100, Duration::from_secs(5));
        assert_eq!(small.get_text(&serve(http("200 OK", &"x".repeat(500)))).unwrap_err().kind, FetchErrorKind::BadData);
        // not http at all
        assert_eq!(g.get_text("file:///c:/x.ics").unwrap_err().kind, FetchErrorKind::Config);
        // nobody listening: offline
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.ics", l.local_addr().unwrap());
        drop(l);
        assert_eq!(g.get_text(&url).unwrap_err().kind, FetchErrorKind::Offline);
    }

    #[test]
    fn http_client_times_out() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.ics", l.local_addr().unwrap());
        // accepts and never answers
        let _hold = std::thread::spawn(move || {
            let _c = l.accept();
            std::thread::sleep(Duration::from_secs(3));
        });
        let g = UreqGet::with(1000, Duration::from_millis(400));
        let t0 = web_time::Instant::now();
        let e = g.get_text(&url).unwrap_err();
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
        assert_eq!(e.kind, FetchErrorKind::Offline);
    }
}
