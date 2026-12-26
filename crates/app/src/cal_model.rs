//! What the calendar screen draws: one flat list of [`CalItem`]s (tasks of the notebook, own
//! events and items of external sources, recurring series already expanded), and the pure layout
//! maths around them (periods, month grid, overlapping columns, agenda groups, snapping, privacy
//! redaction for a locked notebook). No GPUI here, so all of it is unit-tested.
//!
//! The screen never asks where an item came from beyond [`Origin`]: an external item is an
//! `External` whatever the provider is.

use std::collections::HashMap;

use folio_i18n::tr;

use folio_core::calendar::date::{civil_from_days, days_from_civil, days_in_month, week_start_of, weekday};
use folio_core::calendar::{self as fc, ItemKind, SyncStatus, Wall};
use folio_store::{TaskItem, TaskKind};

/// Colour key of the notebook's tasks (not a calendar palette key).
pub const TASKS_KEY: &str = "tasks";
/// Duration of a task that has a time of day, in the week grid.
pub const TASK_MIN: i64 = 30;
/// Shortest height an event is drawn with, in minutes.
pub const MIN_EVENT_MIN: i64 = 25;
/// Drag and resize snap to this many minutes.
pub const SNAP_MIN: i64 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A task of a page of the notebook.
    Task,
    /// An event of an own calendar.
    Event,
    /// An item of an external source.
    External,
}

/// One thing on the calendar.
#[derive(Clone, Debug, PartialEq)]
pub struct CalItem {
    /// Unique among the displayed items (a series has one per occurrence).
    pub key: String,
    pub origin: Origin,
    /// Block id (task), event id (own) or external id.
    pub id: String,
    /// Calendar id, source id, or [`TASKS_KEY`]: what the visibility toggles act on.
    pub group: String,
    pub title: String,
    /// Second line: the page of a task, the place of an event.
    pub sub: String,
    pub start: Wall,
    /// All-day: midnight of the day after the last day. Timed: the end.
    pub end: Wall,
    /// Events: lasts whole days. Tasks: has no time of day.
    pub all_day: bool,
    /// Palette key of its calendar ([`TASKS_KEY`] for tasks).
    pub color: String,
    pub done: bool,
    pub editable: bool,
    pub recurring: bool,
    pub kind: ItemKind,
    pub sync: SyncStatus,
    pub location: String,
    pub notes: String,
    pub task: Option<TaskItem>,
    /// Link to join its online meeting (Teams, Zoom, Meet…), found in its URL, place or notes.
    pub join: Option<fc::JoinLink>,
    /// The task is open and its day is before today.
    pub overdue: bool,
}

impl CalItem {
    pub fn is_task(&self) -> bool {
        self.origin == Origin::Task
    }

    /// First and last day (inclusive) the item touches.
    pub fn days(&self) -> (i64, i64) {
        span_days(self.start, self.end, self.all_day)
    }

    /// Duration drawn in a time grid, at least [`MIN_EVENT_MIN`].
    pub fn grid_minutes(&self) -> i64 {
        self.end.minutes_since(self.start).max(MIN_EVENT_MIN)
    }

    /// Whether the user may move it (own events and tasks, not read-only external items).
    pub fn movable(&self) -> bool {
        match self.origin {
            Origin::Task => self.task.as_ref().is_some_and(|t| t.kind == TaskKind::Task),
            Origin::Event => true,
            // A series of an account changes through the sheet, which asks which times it applies to.
            // A series of an account asks which times the change applies to (see `cal_edit.rs`).
            Origin::External => self.editable,
        }
    }

    /// Whether its multi-day bar can be dragged or stretched by its edges: own events and events of an
    /// account that accepts changes; never subscriptions.
    pub fn bar_draggable(&self) -> bool {
        self.editable && matches!(self.origin, Origin::Event | Origin::External)
    }
}

/// `HH:MM`.
pub fn hm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// The time of day in a stored `dueDate` (`2026-12-10T09:30`), as minutes.
pub fn due_time(due: &str) -> Option<u32> {
    let t = due.trim().get(10..)?.strip_prefix('T')?;
    let h: u32 = t.get(0..2)?.parse().ok()?;
    let m: u32 = t.get(3..5)?.parse().ok()?;
    (t.as_bytes().get(2) == Some(&b':') && h < 24 && m < 60).then_some(h * 60 + m)
}

/// The item for a task with a due date; `None` without one.
pub fn task_item(t: &TaskItem, today: i64) -> Option<CalItem> {
    let due = t.due.as_deref()?;
    let day = fc::date::parse_iso(due)?;
    let full = t
        .raw
        .as_deref()
        .and_then(|r| serde_json::from_str::<serde_json::Value>(r).ok())
        .and_then(|v| v.get("dueDate").and_then(|d| d.as_str().map(str::to_string)));
    let time = full.as_deref().and_then(due_time);
    let (start, end, all_day) = match time {
        Some(m) => {
            let s = Wall::new(day, m);
            (s, s.plus_minutes(TASK_MIN), false)
        }
        None => (Wall::new(day, 0), Wall::new(day + 1, 0), true),
    };
    Some(CalItem {
        key: format!("task:{}", t.block_id),
        origin: Origin::Task,
        id: t.block_id.clone(),
        group: TASKS_KEY.into(),
        title: t.text.clone(),
        sub: t.page_title.clone(),
        start,
        end,
        all_day,
        color: TASKS_KEY.into(),
        done: t.done,
        editable: true,
        recurring: false,
        kind: ItemKind::Task,
        sync: SyncStatus::Synced,
        location: String::new(),
        notes: String::new(),
        task: Some(t.clone()),
        join: None,
        overdue: !t.done && day < today,
    })
}

/// Items of an event or external item's occurrences.
#[allow(clippy::too_many_arguments)]
pub fn occurrence_items(
    origin: Origin,
    id: &str,
    group: &str,
    color: &str,
    data: &fc::ItemData,
    kind: ItemKind,
    editable: bool,
    sync: &SyncStatus,
    from: i64,
    to: i64,
    offset_at: &dyn Fn(i64) -> i64,
) -> Vec<CalItem> {
    let join = fc::find_join(data.url.as_deref(), &data.location, &data.notes);
    // A place that is only the meeting's address reads as the service, not as a long URL.
    let place = match &join {
        Some(j) if data.location.trim().trim_matches(['<', '>']) == j.url => tr!("cal-model-join-place", kind = j.kind.name()),
        _ => data.location.clone(),
    };
    fc::expand(data, from, to, offset_at)
        .into_iter()
        .map(|o| CalItem {
            key: format!("{}:{}:{}:{}", if origin == Origin::Event { "ev" } else { "ext" }, group, id, o.start.to_ms()),
            origin,
            id: id.to_string(),
            group: group.to_string(),
            title: data.title.clone(),
            sub: place.clone(),
            start: o.start,
            end: o.end,
            all_day: o.all_day,
            color: color.to_string(),
            done: false,
            editable,
            recurring: o.recurring,
            kind,
            sync: sync.clone(),
            location: place.clone(),
            notes: data.notes.clone(),
            task: None,
            join: join.clone(),
            overdue: false,
        })
        .collect()
}

// ------------------------------------------------------------------ periods

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Month,
    Week,
    Day,
    Agenda,
}

/// Days of the agenda window.
pub const AGENDA_DAYS: i64 = 14;

/// First day of the week of `day`, the week starting on weekday `first` (0 Monday, 5 Saturday, 6 Sunday).
pub fn week_start(day: i64, first: u32) -> i64 {
    week_start_of(day, first)
}

/// Weekday number (Monday = 0) of the column `col` (0..7) of a week that starts on `first`.
pub fn column_weekday(col: usize, first: u32) -> usize {
    (col + (first % 7) as usize) % 7
}

/// (year, month) of a day.
pub fn ym_of(day: i64) -> (i64, u32) {
    let (y, m, _) = civil_from_days(day);
    (y, m)
}

/// First day of the month grid (the first weekday of the week that holds the 1st) and its number of weeks.
pub fn month_grid(year: i64, month: u32, first_wd: u32) -> (i64, i64) {
    let first = days_from_civil(year, i64::from(month), 1);
    let start = week_start(first, first_wd);
    let last = first + i64::from(days_in_month(year, month)) - 1;
    (start, (week_start(last, first_wd) + 7 - start) / 7)
}

/// Days `[from, to)` a view shows around `anchor`, weeks starting on `first_wd`.
pub fn range_of(view: View, anchor: i64, first_wd: u32) -> (i64, i64) {
    match view {
        View::Month => {
            let (y, m) = ym_of(anchor);
            let (s, w) = month_grid(y, m, first_wd);
            (s, s + w * 7)
        }
        View::Week => {
            let s = week_start(anchor, first_wd);
            (s, s + 7)
        }
        View::Day => (anchor, anchor + 1),
        View::Agenda => (anchor, anchor + AGENDA_DAYS),
    }
}

/// The anchor after stepping `dir` (-1 or 1) periods.
pub fn step_anchor(view: View, anchor: i64, dir: i64) -> i64 {
    match view {
        View::Month => {
            let (y, m, d) = civil_from_days(anchor);
            let idx = y * 12 + i64::from(m) - 1 + dir;
            let (ny, nm) = (idx.div_euclid(12), (idx.rem_euclid(12) + 1) as u32);
            days_from_civil(ny, i64::from(nm), i64::from(d.min(days_in_month(ny, nm))))
        }
        View::Week => anchor + 7 * dir,
        View::Day => anchor + dir,
        View::Agenda => anchor + AGENDA_DAYS * dir,
    }
}

pub use crate::clock::{cap, month_names as months, month_names_short as months_short, weekday_names as weekdays, weekday_names_short as weekdays_short};

/// The big title of a view and its small suffix ("Diciembre", "2026").
pub fn title(view: View, anchor: i64, first_wd: u32) -> (String, String) {
    let (y, m, d) = civil_from_days(anchor);
    match view {
        View::Month => (cap(months()[m as usize - 1]), y.to_string()),
        View::Week => {
            let s = week_start(anchor, first_wd);
            let (_, m1, d1) = civil_from_days(s);
            let (y2, m2, d2) = civil_from_days(s + 6);
            let main = if m1 == m2 {
                tr!("cal-model-week-month", d1 = d1, d2 = d2, month = months()[m2 as usize - 1])
            } else {
                tr!("cal-model-range-short", d1 = d1, d2 = d2, m1 = months_short()[m1 as usize - 1], m2 = months_short()[m2 as usize - 1])
            };
            (main, y2.to_string())
        }
        View::Day => (tr!("cal-clock-day-title", weekday = cap(weekdays()[weekday(anchor) as usize]), date = crate::clock::day_month(d as u32, m as u32)), y.to_string()),
        View::Agenda => {
            let (_, m2, d2) = civil_from_days(anchor + AGENDA_DAYS - 1);
            (tr!("cal-model-next-14"), tr!("cal-model-range-short", d1 = d, d2 = d2, m1 = months_short()[m as usize - 1], m2 = months_short()[m2 as usize - 1]))
        }
    }
}

/// "Jueves 10 de diciembre".
pub fn day_title(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    tr!("cal-clock-day-title", weekday = cap(weekdays()[weekday(day) as usize]), date = crate::clock::day_month(d as u32, m as u32))
}

/// "jue 10 dic".
pub fn day_short(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    tr!("cal-clock-day-short", weekday = weekdays_short()[weekday(day) as usize], day = d, month = months_short()[m as usize - 1])
}

// ------------------------------------------------------------------ per-day buckets

/// Display order inside a day: all-day events, then timed items by start, then untimed tasks.
fn order_key(it: &CalItem) -> (u8, u32, &str) {
    let rank = match (it.is_task(), it.all_day) {
        (false, true) => 0,
        (_, false) => 1,
        (true, true) => 2,
    };
    (rank, if it.all_day { 0 } else { it.start.min }, it.title.as_str())
}

/// Item indices per day of `[from, to)`, in display order. An item that spans several days is in each.
pub fn bucket_days(items: &[CalItem], from: i64, to: i64) -> HashMap<i64, Vec<usize>> {
    let mut m: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        let (a, b) = it.days();
        for d in a.max(from)..=b.min(to - 1) {
            m.entry(d).or_default().push(i);
        }
    }
    for v in m.values_mut() {
        v.sort_by(|a, b| order_key(&items[*a]).cmp(&order_key(&items[*b])));
    }
    m
}

/// How many chips of `n` fit in a month cell with room for `fit`: when they do not all fit the last
/// slot is taken by "+N más". Returns (chips shown, hidden).
pub fn month_overflow(n: usize, fit: usize) -> (usize, usize) {
    if n <= fit {
        (n, 0)
    } else if fit == 0 {
        (0, n)
    } else {
        (fit - 1, n - (fit - 1))
    }
}

// ------------------------------------------------------------------ multi-day bars

/// Whether an event is drawn as a bar across days (month, agenda): it touches more than one day.
/// Tasks never are.
pub fn is_multiday(it: &CalItem) -> bool {
    if it.is_task() {
        return false;
    }
    let (a, b) = it.days();
    b > a
}

/// Whether an event goes to the "Todo el día" strip of the week and day views as a bar: whole days
/// over several days, or a timed one that lasts 24 hours or more. A timed event that crosses midnight
/// but lasts less is split by day in the time grid instead.
pub fn is_strip_bar(it: &CalItem) -> bool {
    if it.is_task() {
        return false;
    }
    if it.all_day { is_multiday(it) } else { it.end.minutes_since(it.start) >= 24 * 60 }
}

/// One multi-day bar inside one week row (or the columns of a week/day view).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Index into the input list.
    pub idx: usize,
    /// Row of bars, 0 on top.
    pub lane: usize,
    /// First column the bar covers.
    pub col: usize,
    /// Columns covered (at least 1).
    pub span: usize,
    /// The event started before this row: straight left end, with an arrow.
    pub cut_left: bool,
    /// The event goes on after this row: straight right end, with an arrow.
    pub cut_right: bool,
}

/// Lanes for the bars of one row of `cols` days starting at `from`. `spans` are the first and last day
/// (inclusive) of each event; those that miss the row are left out. Longer bars and earlier starts go
/// first and each takes the first lane that is free along its whole width.
pub fn layout_bars(spans: &[(i64, i64)], from: i64, cols: usize) -> Vec<Bar> {
    let last = from + cols as i64 - 1;
    let mut bars: Vec<Bar> = spans
        .iter()
        .enumerate()
        .filter(|(_, (a, b))| *b >= from && *a <= last && b >= a)
        .map(|(idx, &(a, b))| {
            let (sa, sb) = (a.max(from), b.min(last));
            Bar { idx, lane: 0, col: (sa - from) as usize, span: (sb - sa + 1) as usize, cut_left: a < from, cut_right: b > last }
        })
        .collect();
    bars.sort_by_key(|b| (b.col, std::cmp::Reverse(b.span), b.idx));
    let mut lane_end: Vec<usize> = Vec::new(); // first free column of each lane
    for bar in &mut bars {
        match lane_end.iter().position(|&e| e <= bar.col) {
            Some(l) => {
                bar.lane = l;
                lane_end[l] = bar.col + bar.span;
            }
            None => {
                bar.lane = lane_end.len();
                lane_end.push(bar.col + bar.span);
            }
        }
    }
    bars
}

/// Number of lanes the bars use.
pub fn lane_count(bars: &[Bar]) -> usize {
    bars.iter().map(|b| b.lane + 1).max().unwrap_or(0)
}

/// For each of `cols` columns, how many bars crossing it sit in a lane past `max_lanes` (the "+N").
pub fn hidden_bars(bars: &[Bar], max_lanes: usize, cols: usize) -> Vec<usize> {
    let mut v = vec![0; cols];
    for b in bars.iter().filter(|b| b.lane >= max_lanes) {
        for c in b.col..(b.col + b.span).min(cols) {
            v[c] += 1;
        }
    }
    v
}

/// "Día 2 de 3" for `day` of an item that touches several days; `None` for a one-day item.
pub fn day_of_span(it: &CalItem, day: i64) -> Option<String> {
    if it.is_task() {
        return None;
    }
    let (a, b) = it.days();
    (b > a && (a..=b).contains(&day)).then(|| tr!("cal-model-day-of", n = day - a + 1, total = b - a + 1))
}

// ------------------------------------------------------------------ time grid

/// A timed item placed beside the others it overlaps: column `col` of `cols`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub idx: usize,
    pub col: usize,
    pub cols: usize,
}

/// Side-by-side layout of intervals (`start`, `end` minutes of the day) in one day column. Groups of
/// transitively overlapping intervals share their width; each takes the first free column.
pub fn place_columns(spans: &[(i64, i64)]) -> Vec<Placed> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| (spans[i].0, std::cmp::Reverse(spans[i].1)));
    let mut out: Vec<Placed> = Vec::with_capacity(spans.len());
    let mut cluster: Vec<usize> = Vec::new(); // indices into `out`
    let mut col_ends: Vec<i64> = Vec::new();
    let mut cluster_end = i64::MIN;
    let flush = |out: &mut Vec<Placed>, cluster: &mut Vec<usize>, cols: usize| {
        for &o in cluster.iter() {
            out[o].cols = cols;
        }
        cluster.clear();
    };
    for i in order {
        let (s, e) = spans[i];
        if !cluster.is_empty() && s >= cluster_end {
            let cols = col_ends.len();
            flush(&mut out, &mut cluster, cols);
            col_ends.clear();
            cluster_end = i64::MIN;
        }
        let col = match col_ends.iter().position(|&ce| ce <= s) {
            Some(c) => {
                col_ends[c] = e;
                c
            }
            None => {
                col_ends.push(e);
                col_ends.len() - 1
            }
        };
        cluster_end = cluster_end.max(e);
        out.push(Placed { idx: i, col, cols: 1 });
        cluster.push(out.len() - 1);
    }
    let cols = col_ends.len().max(1);
    flush(&mut out, &mut cluster, cols);
    out
}

/// Round `min` to the nearest multiple of `step`.
pub fn snap(min: i64, step: i64) -> i64 {
    ((min as f64 / step as f64).round() as i64) * step
}

/// New (start, end) after moving an item that lasted `dur` minutes so its top is at `top_min` of
/// `day`: snapped to [`SNAP_MIN`] and kept inside the day.
pub fn drop_span(day: i64, top_min: i64, dur: i64) -> (Wall, Wall) {
    let dur = dur.clamp(0, 1439);
    let top = snap(top_min, SNAP_MIN).clamp(0, 1440 - dur.max(SNAP_MIN));
    let s = Wall::new(day, top as u32);
    (s, s.plus_minutes(dur))
}

/// First and last day (inclusive) of something from `start` to `end` (`all_day`: whole days, `end` is
/// the midnight after the last one).
pub fn span_days(start: Wall, end: Wall, all_day: bool) -> (i64, i64) {
    let last = if all_day || (end > start && end.min == 0) { end.day - 1 } else { end.day };
    (start.day, last.max(start.day))
}

/// What a drag of a multi-day bar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarDrag {
    /// The whole bar moves, keeping its length and times of day.
    Move,
    /// The first day changes.
    Start,
    /// The last day changes.
    End,
}

/// The start and end an item ends up with after dragging its multi-day bar. `grab_day` is the day under the
/// pointer when it was pressed and `day` the one under it now. Times of day are kept; `None` when nothing
/// changes or the result would be empty (an edge dragged past the other one is held at it).
pub fn bar_drag(it: &CalItem, kind: BarDrag, grab_day: i64, day: i64) -> Option<(Wall, Wall)> {
    let (first, last) = it.days();
    let (ns, ne) = match kind {
        BarDrag::Move => {
            let delta = day - grab_day;
            (it.start.plus_minutes(delta * 1440), it.end.plus_minutes(delta * 1440))
        }
        BarDrag::Start => {
            let d = day.min(last);
            (Wall::new(d, if it.all_day { 0 } else { it.start.min }), it.end)
        }
        BarDrag::End => {
            let d = day.max(first);
            // A timed event that ends at midnight "ends" the day before: its last day is `end.day - 1`.
            let end = if it.all_day || it.end.min == 0 { Wall::new(d + 1, 0) } else { Wall::new(d, it.end.min) };
            (it.start, end)
        }
    };
    if ns >= ne || (ns == it.start && ne == it.end) {
        return None;
    }
    Some((ns, ne))
}

/// New end after dragging the bottom edge to `min` of the end's day: at least one step after the start.
pub fn resize_end(start: Wall, day: i64, min: i64) -> Wall {
    let e = Wall { day, min: 0 }.plus_minutes(snap(min, SNAP_MIN).clamp(0, 1440));
    let least = start.plus_minutes(SNAP_MIN);
    if e < least { least } else { e }
}

// ------------------------------------------------------------------ agenda

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgendaRow {
    /// A day with something on it.
    Day(i64),
    /// Consecutive empty days, folded into one line (first, last).
    Gap(i64, i64),
}

/// Rows of the agenda for `[from, from + AGENDA_DAYS)`: days with items, and folded runs of empty
/// days. Today is never folded.
pub fn agenda_rows(buckets: &HashMap<i64, Vec<usize>>, from: i64, today: i64) -> Vec<AgendaRow> {
    let mut rows: Vec<AgendaRow> = Vec::new();
    for d in from..from + AGENDA_DAYS {
        let busy = buckets.get(&d).is_some_and(|v| !v.is_empty()) || d == today;
        if busy {
            rows.push(AgendaRow::Day(d));
        } else {
            match rows.last_mut() {
                Some(AgendaRow::Gap(_, last)) => *last = d,
                _ => rows.push(AgendaRow::Gap(d, d)),
            }
        }
    }
    rows
}

/// Open tasks due before `today`, most overdue first.
pub fn overdue(items: &[CalItem]) -> Vec<usize> {
    let mut v: Vec<usize> = items.iter().enumerate().filter(|(_, i)| i.overdue).map(|(n, _)| n).collect();
    v.sort_by_key(|&n| (items[n].start, items[n].title.clone()));
    v
}

/// The item happening at `now` (timed, started and not ended) and the next timed or untimed one
/// starting later today.
pub fn now_next(items: &[CalItem], now: Wall) -> (Option<usize>, Option<usize>) {
    let mut cur: Option<usize> = None;
    let mut next: Option<usize> = None;
    for (i, it) in items.iter().enumerate() {
        if it.is_task() || it.all_day || it.start.day != now.day {
            continue;
        }
        if it.start <= now && it.end > now {
            if cur.is_none_or(|c| items[c].start < it.start) {
                cur = Some(i);
            }
        } else if it.start > now && next.is_none_or(|n| items[n].start > it.start) {
            next = Some(i);
        }
    }
    // With nothing timed left, the next thing is an open task of today.
    if next.is_none() {
        next = items.iter().position(|t| t.is_task() && !t.done && t.start.day == now.day);
    }
    (cur, next)
}

// ------------------------------------------------------------------ locked notebook

/// What a locked notebook may show: only that a slot is taken. Titles, places, notes, ids and the
/// source are gone; tasks and all-day items keep their day only.
pub fn busy_view(items: &[CalItem]) -> Vec<CalItem> {
    items
        .iter()
        .filter(|i| !i.done)
        .enumerate()
        .map(|(n, i)| CalItem {
            key: format!("busy:{n}"),
            origin: i.origin,
            id: String::new(),
            group: String::new(),
            title: tr!("cal-model-busy"),
            sub: String::new(),
            start: i.start,
            end: i.end,
            all_day: i.all_day,
            color: "neutral".into(),
            done: false,
            editable: false,
            recurring: false,
            kind: i.kind,
            sync: SyncStatus::Synced,
            location: String::new(),
            notes: String::new(),
            task: None,
            join: None,
            overdue: false,
        })
        .collect()
}

// ------------------------------------------------------------------ errors of a source

/// A stored source error is `code|message`; the code tells the UI how to word it.
pub fn pack_error(kind: fc::FetchErrorKind, message: &str) -> String {
    let code = match kind {
        fc::FetchErrorKind::Offline => "offline",
        fc::FetchErrorKind::NotFound => "notfound",
        fc::FetchErrorKind::Auth => "auth",
        fc::FetchErrorKind::BadData => "baddata",
        fc::FetchErrorKind::Config => "config",
        fc::FetchErrorKind::Other | fc::FetchErrorKind::SyncTokenInvalid => "other",
        fc::FetchErrorKind::AuthExpired => "reauth",
        fc::FetchErrorKind::Conflict => "conflict",
        fc::FetchErrorKind::Throttled { .. } => "throttled",
    };
    format!("{code}|{message}")
}

/// Split a stored error into (code, message).
pub fn unpack_error(s: &str) -> (&str, &str) {
    s.split_once('|').unwrap_or(("other", s))
}

/// "hace 3 h", "hace 12 min", "hace 2 d" for an age in milliseconds.
/// An [`age_text`] without its «hace»: for «la copia de 5 min».
pub fn bare_age(s: &str) -> &str {
    ["hace ", "fa ", "hai ", "há ", "duela "].iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s)
}

pub fn age_text(age_ms: i64) -> String {
    let m = (age_ms / 60_000).max(0);
    if m < 1 {
        tr!("cal-model-age-now")
    } else if m < 60 {
        tr!("cal-model-age-min", n = m)
    } else if m < 60 * 48 {
        tr!("cal-model-age-hours", n = m / 60)
    } else {
        tr!("cal-model-age-days", n = m / 1440)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i64, m: i64, dd: i64) -> i64 {
        days_from_civil(y, m, dd)
    }

    fn item(day: i64, s: u32, e: u32, title: &str) -> CalItem {
        CalItem {
            key: title.into(),
            origin: Origin::Event,
            id: title.into(),
            group: "g".into(),
            title: title.into(),
            sub: String::new(),
            start: Wall::new(day, s),
            end: Wall::new(day, e),
            all_day: false,
            color: "info".into(),
            done: false,
            editable: true,
            recurring: false,
            kind: ItemKind::Event,
            sync: SyncStatus::Synced,
            location: String::new(),
            notes: String::new(),
            task: None,
            join: None,
            overdue: false,
        }
    }

    #[test]
    fn month_grids_start_on_monday() {
        // December 2026: the 1st is a Tuesday; the grid runs Mon 30 Nov .. Sun 3 Jan = 5 weeks.
        let (s, w) = month_grid(2026, 12, 0);
        assert_eq!((s, w), (d(2026, 11, 30), 5));
        // February 2027 starts on a Monday and has 28 days: exactly 4 weeks.
        assert_eq!(month_grid(2027, 2, 0).1, 4);
        // August 2026: starts Saturday, 31 days: 6 weeks.
        assert_eq!(month_grid(2026, 8, 0).1, 6);
        assert_eq!(range_of(View::Month, d(2026, 12, 10), 0), (d(2026, 11, 30), d(2027, 1, 4)));
        assert_eq!(range_of(View::Week, d(2026, 12, 10), 0), (d(2026, 12, 7), d(2026, 12, 14)));
        assert_eq!(range_of(View::Agenda, d(2026, 12, 10), 0), (d(2026, 12, 10), d(2026, 12, 24)));
    }

    #[test]
    fn stepping_clamps_the_day_of_month() {
        assert_eq!(step_anchor(View::Month, d(2026, 1, 31), 1), d(2026, 2, 28));
        assert_eq!(step_anchor(View::Month, d(2026, 12, 10), 1), d(2027, 1, 10));
        assert_eq!(step_anchor(View::Month, d(2026, 1, 10), -1), d(2025, 12, 10));
        assert_eq!(step_anchor(View::Week, d(2026, 12, 10), -1), d(2026, 12, 3));
        assert_eq!(step_anchor(View::Day, d(2026, 12, 31), 1), d(2027, 1, 1));
        assert_eq!(step_anchor(View::Agenda, d(2026, 12, 10), 1), d(2026, 12, 24));
    }

    #[test]
    fn titles_in_spanish() {
        assert_eq!(title(View::Month, d(2026, 12, 10), 0), ("Diciembre".into(), "2026".into()));
        assert_eq!(title(View::Week, d(2026, 12, 10), 0).0, "7 – 13 de diciembre");
        assert_eq!(title(View::Week, d(2026, 12, 30), 0).0, "28 dic – 3 ene");
        assert_eq!(title(View::Day, d(2026, 12, 10), 0).0, "Jueves 10 de diciembre");
        assert_eq!(title(View::Agenda, d(2026, 12, 10), 0), ("Próximos 14 días".into(), "10 dic – 23 dic".into()));
        assert_eq!(day_short(d(2026, 12, 10)), "jue 10 dic");
    }

    #[test]
    fn due_times_are_read_from_the_stored_value() {
        assert_eq!(due_time("2026-12-10T09:30"), Some(570));
        assert_eq!(due_time("2026-12-10T24:00"), None);
        assert_eq!(due_time("2026-12-10"), None);
        assert_eq!(due_time("2026-12-10Tab:cd"), None);
    }

    fn task(due: &str, raw_due: &str, kind: TaskKind, done: bool) -> TaskItem {
        TaskItem {
            block_id: "b1".into(),
            page_id: "p1".into(),
            page_title: "Pág".into(),
            kind,
            text: "Hacer".into(),
            done,
            due: Some(due.into()),
            priority: None,
            raw: (kind == TaskKind::Task).then(|| format!(r#"{{"title":"Hacer","dueDate":"{raw_due}"}}"#)),
            tags: vec![],
            assignee: None,
        }
    }

    #[test]
    fn tasks_with_a_time_become_timed_items() {
        let today = d(2026, 12, 10);
        let t = task_item(&task("2026-12-10", "2026-12-10T18:00", TaskKind::Task, false), today).unwrap();
        assert!(!t.all_day);
        assert_eq!((t.start.min, t.end.min), (1080, 1110));
        assert!(!t.overdue && t.movable());
        let t = task_item(&task("2026-12-04", "2026-12-04", TaskKind::Task, false), today).unwrap();
        assert!(t.all_day && t.overdue);
        assert_eq!(t.days(), (d(2026, 12, 4), d(2026, 12, 4)));
        // done tasks are never overdue; to-dos cannot be moved
        assert!(!task_item(&task("2026-12-04", "2026-12-04", TaskKind::Task, true), today).unwrap().overdue);
        assert!(!task_item(&task("2026-12-04", "", TaskKind::Todo, false), today).unwrap().movable());
        let mut none = task("2026-12-04", "", TaskKind::Task, false);
        none.due = None;
        assert!(task_item(&none, today).is_none());
    }

    #[test]
    fn buckets_order_and_span_days() {
        let day = d(2026, 12, 10);
        let mut allday = item(day, 0, 0, "Fiesta");
        allday.all_day = true;
        allday.end = Wall::new(day + 2, 0); // two days
        let items = vec![item(day, 600, 660, "B"), item(day, 540, 600, "A"), allday];
        let b = bucket_days(&items, day, day + 7);
        assert_eq!(b[&day], vec![2, 1, 0]); // all-day first, then by start
        assert_eq!(b[&(day + 1)], vec![2]);
        assert!(!b.contains_key(&(day + 2)));
        // clipped to the window
        let b = bucket_days(&items, day + 1, day + 2);
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn weeks_can_start_on_sunday_or_saturday() {
        // 10 Dec 2026 is a Thursday.
        let thu = d(2026, 12, 10);
        assert_eq!(range_of(View::Week, thu, 6), (d(2026, 12, 6), d(2026, 12, 13)));
        assert_eq!(range_of(View::Week, thu, 5), (d(2026, 12, 5), d(2026, 12, 12)));
        assert_eq!(range_of(View::Week, d(2026, 12, 6), 6), (d(2026, 12, 6), d(2026, 12, 13)), "a Sunday opens its own week");
        assert_eq!(range_of(View::Week, d(2026, 12, 6), 0), (d(2026, 11, 30), d(2026, 12, 7)));
        // December 2026 begins on a Tuesday and ends on a Thursday.
        assert_eq!(month_grid(2026, 12, 6), (d(2026, 11, 29), 5));
        assert_eq!(range_of(View::Month, thu, 6), (d(2026, 11, 29), d(2027, 1, 3)));
        assert_eq!(month_grid(2026, 12, 5), (d(2026, 11, 28), 5));
        // February 2026 starts on a Sunday: four rows with Sunday first, five with Monday first.
        assert_eq!(month_grid(2026, 2, 6), (d(2026, 2, 1), 4));
        assert_eq!(month_grid(2026, 2, 0).1, 5);
        // a month that needs six rows when weeks start on Saturday: 1 Mar 2025 is a Saturday, 31 is a Monday
        assert_eq!(month_grid(2025, 3, 5), (d(2025, 3, 1), 5));
        assert_eq!(month_grid(2025, 3, 0).1, 6);
        // every row is a whole week whatever the start
        for first in [0, 5, 6] {
            let (s, _) = range_of(View::Month, thu, first);
            assert_eq!(weekday(s), first);
        }
        assert_eq!(title(View::Week, thu, 6).0, "6 – 12 de diciembre");
        assert_eq!(title(View::Week, d(2026, 12, 30), 6).0, "27 dic – 2 ene");
        assert_eq!((0..7).map(|c| column_weekday(c, 6)).collect::<Vec<_>>(), vec![6, 0, 1, 2, 3, 4, 5]);
        assert_eq!((0..7).map(|c| column_weekday(c, 5)).collect::<Vec<_>>(), vec![5, 6, 0, 1, 2, 3, 4]);
        assert_eq!(column_weekday(0, 0), 0);
    }

    #[test]
    fn bars_take_lanes_and_are_cut_at_the_week_edges() {
        let w = d(2026, 12, 7); // a Monday
        // trip Fri..next Mon (cut at the right), congress Wed-Thu, meeting-all-week, one before the week
        let spans = [(w + 4, w + 7), (w + 2, w + 3), (w - 2, w + 6), (w - 5, w - 1), (w + 3, w + 3)];
        let bars = layout_bars(&spans, w, 7);
        assert_eq!(bars.len(), 4, "the one before the row is left out");
        let by = |i: usize| *bars.iter().find(|b| b.idx == i).unwrap();
        // the longest-running one (cut on both sides) takes lane 0
        assert_eq!((by(2).lane, by(2).col, by(2).span, by(2).cut_left, by(2).cut_right), (0, 0, 7, true, false));
        assert_eq!((by(1).lane, by(1).col, by(1).span, by(1).cut_left, by(1).cut_right), (1, 2, 2, false, false));
        assert_eq!((by(0).lane, by(0).col, by(0).span, by(0).cut_left, by(0).cut_right), (1, 4, 3, false, true));
        assert_eq!((by(4).lane, by(4).col, by(4).span), (2, 3, 1));
        assert_eq!(lane_count(&bars), 3);
        // the next row sees the same trip continuing
        let next = layout_bars(&spans[..1], w + 7, 7);
        assert_eq!(next, vec![Bar { idx: 0, lane: 0, col: 0, span: 1, cut_left: true, cut_right: false }]);
        assert!(layout_bars(&[], w, 7).is_empty());
        assert_eq!(lane_count(&[]), 0);
    }

    #[test]
    fn bars_that_do_not_overlap_share_a_lane() {
        let w = d(2026, 12, 7);
        let bars = layout_bars(&[(w, w + 1), (w + 2, w + 3), (w + 1, w + 2)], w, 7);
        let lane = |i: usize| bars.iter().find(|b| b.idx == i).unwrap().lane;
        assert_eq!((lane(0), lane(1), lane(2)), (0, 0, 1));
        // a one-column bar ends before the next starts
        assert_eq!(lane_count(&layout_bars(&[(w, w), (w + 1, w + 1)], w, 7)), 1);
    }

    #[test]
    fn hidden_bars_are_counted_per_day() {
        let w = d(2026, 12, 7);
        let spans = [(w, w + 6), (w, w + 6), (w + 1, w + 2), (w + 3, w + 3)];
        let bars = layout_bars(&spans, w, 7);
        assert_eq!(lane_count(&bars), 3);
        assert_eq!(hidden_bars(&bars, 3, 7), vec![0; 7]);
        let h = hidden_bars(&bars, 2, 7);
        // the third lane holds the Tuesday-Wednesday bar and the Thursday one
        assert_eq!(h, vec![0, 1, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn which_events_become_bars() {
        let day = d(2026, 12, 10);
        let mut trip = item(day, 0, 0, "Viaje");
        trip.all_day = true;
        trip.end = Wall::new(day + 3, 0);
        assert!(is_multiday(&trip) && is_strip_bar(&trip));
        let mut one = trip.clone();
        one.end = Wall::new(day + 1, 0);
        assert!(!is_multiday(&one) && !is_strip_bar(&one));
        // night shift 22:00-06:00: two days, but split in the grid, not a strip bar
        let mut night = item(day, 22 * 60, 0, "Guardia");
        night.end = Wall::new(day + 1, 6 * 60);
        assert!(is_multiday(&night) && !is_strip_bar(&night));
        // 24 hours or more goes to the strip
        night.end = Wall::new(day + 1, 22 * 60);
        assert!(is_strip_bar(&night));
        // ends exactly at midnight: one day
        let mut late = item(day, 22 * 60, 0, "Cena");
        late.end = Wall::new(day + 1, 0);
        assert!(!is_multiday(&late));
        assert_eq!(day_of_span(&trip, day + 1).as_deref(), Some("Día 2 de 3"));
        assert_eq!(day_of_span(&trip, day).as_deref(), Some("Día 1 de 3"));
        assert_eq!(day_of_span(&trip, day + 3), None);
        assert_eq!(day_of_span(&one, day), None);
    }

    #[test]
    fn overflow_reserves_the_last_slot_for_the_counter() {
        assert_eq!(month_overflow(3, 4), (3, 0));
        assert_eq!(month_overflow(4, 4), (4, 0));
        assert_eq!(month_overflow(13, 3), (2, 11));
        assert_eq!(month_overflow(2, 0), (0, 2));
        assert_eq!(month_overflow(1, 1), (1, 0));
        assert_eq!(month_overflow(2, 1), (0, 2));
    }

    #[test]
    fn overlapping_items_share_the_width() {
        // A 9-11, B 10-12, C 10:30-11 overlap each other; D 13-14 stands alone.
        let spans = [(540, 660), (600, 720), (630, 660), (780, 840)];
        let p = place_columns(&spans);
        let by = |i: usize| *p.iter().find(|x| x.idx == i).unwrap();
        assert_eq!((by(0).col, by(0).cols), (0, 3));
        assert_eq!((by(1).col, by(1).cols), (1, 3));
        assert_eq!((by(2).col, by(2).cols), (2, 3));
        assert_eq!((by(3).col, by(3).cols), (0, 1));
        // back to back items do not overlap
        let p = place_columns(&[(540, 600), (600, 660)]);
        assert!(p.iter().all(|x| x.cols == 1 && x.col == 0));
        // a column is reused when its item has ended
        let p = place_columns(&[(540, 600), (560, 700), (610, 650)]);
        let by = |i: usize| *p.iter().find(|x| x.idx == i).unwrap();
        assert_eq!((by(2).col, by(2).cols), (0, 2));
        assert!(place_columns(&[]).is_empty());
    }

    #[test]
    fn snapping_and_drops_stay_inside_the_day() {
        assert_eq!(snap(607, 15), 600);
        assert_eq!(snap(608, 15), 615);
        let day = d(2026, 12, 10);
        let (s, e) = drop_span(day, 607, 90);
        assert_eq!((s.min, e.min), (600, 690));
        // dropped too late: it ends at midnight at the latest
        let (s, e) = drop_span(day, 1430, 90);
        assert_eq!((s.min, e.day, e.min), (1350, day + 1, 0));
        let (s, _) = drop_span(day, -50, 60);
        assert_eq!(s.min, 0);
        // resizing: at least one step, snapped
        let start = Wall::new(day, 600);
        assert_eq!(resize_end(start, day, 700).min, 705);
        assert_eq!(resize_end(start, day, 590), start.plus_minutes(15));
        assert_eq!(resize_end(start, day, 5000).min, 0); // clamps to the end of the day
    }

    #[test]
    fn agenda_folds_empty_days_but_never_today() {
        let from = d(2026, 12, 10);
        let mut b: HashMap<i64, Vec<usize>> = HashMap::new();
        b.insert(from + 3, vec![0]);
        b.insert(from + 4, vec![1]);
        let rows = agenda_rows(&b, from, from);
        assert_eq!(
            rows,
            vec![AgendaRow::Day(from), AgendaRow::Gap(from + 1, from + 2), AgendaRow::Day(from + 3), AgendaRow::Day(from + 4), AgendaRow::Gap(from + 5, from + 13)]
        );
        // a window that starts on an empty day which is not today folds it
        let rows = agenda_rows(&b, from, from - 5);
        assert_eq!(rows[0], AgendaRow::Gap(from, from + 2));
    }

    #[test]
    fn now_and_next() {
        let day = d(2026, 12, 10);
        let items = vec![item(day, 780, 900, "Comida"), item(day, 930, 1020, "Maqueta"), item(day, 1050, 1110, "Entreno"), item(day - 1, 780, 900, "Ayer")];
        let (cur, next) = now_next(&items, Wall::new(day, 860));
        assert_eq!((cur, next), (Some(0), Some(1)));
        let (cur, next) = now_next(&items, Wall::new(day, 920));
        assert_eq!((cur, next), (None, Some(1)));
        let (cur, next) = now_next(&items, Wall::new(day, 1200));
        assert_eq!((cur, next), (None, None));
    }

    #[test]
    fn meeting_links_name_their_service() {
        let day = d(2026, 12, 10);
        let mk = |location: &str, notes: &str| {
            let mut data = fc::ItemData::new("Demo", fc::When::Floating(Wall::new(day, 600)), Some(fc::When::Floating(Wall::new(day, 630))));
            data.location = location.into();
            data.notes = notes.into();
            occurrence_items(Origin::Event, "e", "g", "info", &data, ItemKind::Event, true, &SyncStatus::Synced, day, day + 1, &|_| 0)
                .remove(0)
        };
        let zoom = mk("https://zoom.us/j/1", "");
        assert_eq!((zoom.sub.as_str(), zoom.join.map(|j| j.kind)), ("Reunión de Zoom", Some(fc::JoinKind::Zoom)));
        let room = mk("Sala 2", "Meet: https://meet.google.com/abc-defg-hij");
        assert_eq!((room.sub.as_str(), room.join.map(|j| j.kind)), ("Sala 2", Some(fc::JoinKind::Meet)));
        assert!(mk("Sala 2", "").join.is_none());
    }

    #[test]
    fn locked_view_keeps_only_the_slots() {
        let day = d(2026, 12, 10);
        let mut a = item(day, 600, 660, "Consulta médica privada");
        a.location = "Clínica".into();
        a.notes = "secreto".into();
        a.sub = "Clínica".into();
        let mut done = item(day, 700, 720, "Hecha");
        done.done = true;
        let busy = busy_view(&[a.clone(), done]);
        assert_eq!(busy.len(), 1);
        let b = &busy[0];
        assert_eq!((b.start, b.end), (a.start, a.end));
        let dump = format!("{b:?}");
        for secret in ["Consulta", "Clínica", "secreto", "g", "info"] {
            // the group "g" and colour "info" of the source must not survive either
            if secret.len() > 1 {
                assert!(!dump.contains(secret), "{secret} leaked: {dump}");
            }
        }
        assert_eq!((b.title.as_str(), b.id.as_str(), b.group.as_str(), b.editable), ("Ocupado", "", "", false));
        assert!(b.task.is_none());
    }

    #[test]
    fn source_errors_round_trip_and_ages() {
        let p = pack_error(fc::FetchErrorKind::NotFound, "Error 404: la dirección ya no existe");
        assert_eq!(unpack_error(&p), ("notfound", "Error 404: la dirección ya no existe"));
        assert_eq!(unpack_error("plain"), ("other", "plain"));
        assert_eq!(age_text(30_000), "hace un momento");
        assert_eq!(age_text(12 * 60_000), "hace 12 min");
        assert_eq!(age_text(3 * 3_600_000), "hace 3 h");
        assert_eq!(age_text(5 * 86_400_000), "hace 5 d");
    }

    #[test]
    fn bar_drag_moves_and_stretches_by_days() {
        let day = 20_000;
        let mut trip = item(day, 0, 0, "Viaje");
        trip.all_day = true;
        trip.start = Wall::new(day, 0);
        trip.end = Wall::new(day + 3, 0); // days day..=day+2
        // Moving: by the distance between the pressed day and the drop day, keeping the length.
        assert_eq!(bar_drag(&trip, BarDrag::Move, day + 1, day + 8), Some((Wall::new(day + 7, 0), Wall::new(day + 10, 0))));
        assert_eq!(bar_drag(&trip, BarDrag::Move, day + 1, day - 2), Some((Wall::new(day - 3, 0), Wall::new(day, 0))));
        assert_eq!(bar_drag(&trip, BarDrag::Move, day + 1, day + 1), None);
        // Left edge: the first day; held at the last day when dragged past it.
        assert_eq!(bar_drag(&trip, BarDrag::Start, day, day - 2), Some((Wall::new(day - 2, 0), trip.end)));
        assert_eq!(bar_drag(&trip, BarDrag::Start, day, day + 1), Some((Wall::new(day + 1, 0), trip.end)));
        assert_eq!(bar_drag(&trip, BarDrag::Start, day, day + 9), Some((Wall::new(day + 2, 0), trip.end)));
        // Right edge: the last day is inclusive, so the end is the midnight after it.
        assert_eq!(bar_drag(&trip, BarDrag::End, day + 2, day + 5), Some((trip.start, Wall::new(day + 6, 0))));
        assert_eq!(bar_drag(&trip, BarDrag::End, day + 2, day - 4), Some((trip.start, Wall::new(day + 1, 0))));
        assert_eq!(bar_drag(&trip, BarDrag::End, day + 2, day + 2), None);
        // A timed event of 30 hours keeps its times of day.
        let mut long = item(day, 9 * 60, 0, "Guardia");
        long.end = Wall::new(day + 1, 15 * 60);
        assert!(is_strip_bar(&long));
        assert_eq!(bar_drag(&long, BarDrag::Move, day, day + 2), Some((Wall::new(day + 2, 9 * 60), Wall::new(day + 3, 15 * 60))));
        assert_eq!(bar_drag(&long, BarDrag::Start, day, day - 1), Some((Wall::new(day - 1, 9 * 60), long.end)));
        assert_eq!(bar_drag(&long, BarDrag::End, day + 1, day + 3), Some((long.start, Wall::new(day + 3, 15 * 60))));
        // Ending at midnight counts the day before as the last one.
        let mut night = item(day, 22 * 60, 0, "Turno");
        night.end = Wall::new(day + 2, 0);
        assert_eq!(night.days(), (day, day + 1));
        assert_eq!(bar_drag(&night, BarDrag::End, day + 1, day + 3), Some((night.start, Wall::new(day + 4, 0))));
        assert_eq!(span_days(Wall::new(day, 0), Wall::new(day + 3, 0), true), (day, day + 2));
    }

    #[test]
    fn only_editable_events_drag_their_bars() {
        let mut e = item(20_000, 600, 660, "x");
        assert!(e.bar_draggable() && e.movable());
        e.origin = Origin::External;
        assert!(e.bar_draggable() && e.movable());
        // A series of an account moves too (it asks which times first).
        e.recurring = true;
        assert!(e.movable());
        e.editable = false;
        assert!(!e.bar_draggable() && !e.movable());
        e.origin = Origin::Task;
        e.editable = true;
        assert!(!e.bar_draggable());
    }
}
