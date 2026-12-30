//! Read-only queries behind the Home and Tasks screens: recent pages, task-like
//! blocks, edit activity per day and the activity feed.
//!
//! Nothing here writes. "Last edited" comes from the operation log (`ops`), the
//! only place that remembers when something happened: a page that was never
//! edited since the notebook was created or imported has no edit time and is not
//! listed as recent.
//!
//! Performance notes (measured by `examples/queries_bench.rs`):
//! * Per-page "last edit" uses the `ops_page(page_id, id)` index (newest op of
//!   each live page), so it costs one index seek per page, not a scan of the log.
//! * Day buckets find the first op of the range by binary search over the
//!   primary key (op ids grow with time), so a month of edits never scans the
//!   whole log. This assumes the clock did not run backwards; a jump back only
//!   makes a day dot appear or disappear wrongly, never corrupts anything.
//! * Tasks need a scan of `blocks` (there is no index on `kind`).

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::params;
use serde_json::Value;

use crate::store::Store;

const DAY_MS: i64 = 86_400_000;


/// Ops that mean "the page's content or title changed".
pub(crate) const EDIT_KINDS: &str = "'block.text','block.update','block.insert','block.delete','block.move','page.create','page.rename',\
     'page.icon','page.field','history.restore'";

// ---------------------------------------------------------------- dates

/// Days since 1970-01-01 of a civil date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date (year, month, day) of a day count since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `YYYY-MM-DD` of a day count since 1970-01-01.
pub fn iso_date(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The date part of a stored due date (`2026-03-05`, `2026-03-05T10:00:00Z`), or
/// `None` when it does not start with a valid `YYYY-MM-DD`.
pub fn normalize_due(raw: &str) -> Option<String> {
    let s = raw.trim().get(..10)?;
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |a: usize, n: usize| s.get(a..a + n).filter(|t| t.bytes().all(|c| c.is_ascii_digit())).and_then(|t| t.parse::<i64>().ok());
    let (y, m, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    ((1..=12).contains(&m) && (1..=31).contains(&d) && y > 0).then(|| s.to_string())
}

/// `date` (`YYYY-MM-DD`) moved by `days`; unchanged if it does not parse.
pub fn shift_date(date: &str, days: i64) -> String {
    let n = |a: usize, l: usize| date.get(a..a + l).and_then(|s| s.parse::<i64>().ok());
    match (n(0, 4), n(5, 2), n(8, 2)) {
        (Some(y), Some(m), Some(d)) => iso_date(days_from_civil(y, m, d) + days),
        _ => date.to_string(),
    }
}

// ---------------------------------------------------------------- types

/// A live page with the time of its last edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentPage {
    pub page_id: String,
    pub title: String,
    pub emoji: Option<String>,
    /// Unix milliseconds of the newest edit op.
    pub last_edit_ms: i64,
}

/// Which block type a task came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// A to-do block (`checked` column) that carries a due date or a priority. A plain checklist item is not a
    /// task and never becomes a [`TaskItem`].
    Todo,
    /// The richer `task` block: JSON in `text` with `status`, `dueDate`, `priority`.
    Task,
}

/// Importance of a task (Jira-compatible names, as the old app stores them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskPriority {
    Highest,
    High,
    Medium,
    Low,
    Lowest,
}

impl TaskPriority {
    /// Parse the stored name (`high`, `Medium`, ...).
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "highest" | "urgent" | "critical" => Self::Highest,
            "high" => Self::High,
            "medium" | "normal" => Self::Medium,
            "low" => Self::Low,
            "lowest" => Self::Lowest,
            _ => return None,
        })
    }
}

/// A to-do or task block of the notebook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskItem {
    pub block_id: String,
    pub page_id: String,
    pub page_title: String,
    pub kind: TaskKind,
    /// What to show: the to-do text, or the task's title.
    pub text: String,
    /// Done (checked to-do, or task with status `done`).
    pub done: bool,
    /// Due date as `YYYY-MM-DD`.
    pub due: Option<String>,
    pub priority: Option<TaskPriority>,
    /// For 	ask blocks: the block's JSON text as stored (to rewrite its status without losing fields).
    pub raw: Option<String>,
    /// `tags` of a task block (searched by the Tasks screen).
    pub tags: Vec<String>,
    /// `assignee` of a task block.
    pub assignee: Option<String>,
}

/// Which tasks a query returns, with the old hub's presets. Date filters look at open tasks only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskFilter {
    All,
    Open,
    Done,
    /// Open and due today.
    DueToday,
    /// Open, due before today. As in the old app only `task` blocks count (to-dos have no due date there).
    Overdue,
    /// Open and due from today up to 7 days ahead (inclusive), as the old hub's "next 7 days".
    Next7Days,
    /// Open without a due date.
    NoDate,
}

impl TaskFilter {
    /// Whether `t` passes this filter; `today` is `YYYY-MM-DD` (ISO dates compare as strings).
    pub fn matches(self, t: &TaskItem, today: &str) -> bool {
        let due = t.due.as_deref();
        match self {
            TaskFilter::All => true,
            TaskFilter::Done => t.done,
            TaskFilter::Open => !t.done,
            TaskFilter::DueToday => !t.done && due == Some(today),
            TaskFilter::Overdue => !t.done && t.kind == TaskKind::Task && due.is_some_and(|d| d < today),
            TaskFilter::Next7Days => !t.done && due.is_some_and(|d| d >= today && d <= shift_date(today, 7).as_str()),
            TaskFilter::NoDate => !t.done && due.is_none(),
        }
    }
}

/// A block and the page it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub page_id: String,
    pub page_title: String,
    pub block_id: String,
    pub text: String,
    /// Its other fields, as JSON.
    pub extra: String,
}

/// What happened, for the activity feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    PageEdited,
    PageCreated,
    PageTrashed,
    /// A to-do was checked.
    TaskCompleted,
}

/// One line of the activity feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub kind: ActivityKind,
    pub page_id: String,
    pub page_title: String,
    pub ts_ms: i64,
    /// For `TaskCompleted`: the to-do's text.
    pub text: Option<String>,
}

// ---------------------------------------------------------------- task rows

fn task_from_row(
    block_id: String,
    page_id: String,
    page_title: String,
    kind: &str,
    text: String,
    checked: Option<i64>,
    extra: Option<String>,
) -> Option<TaskItem> {
    if kind == "task" {
        let v: Option<Value> = serde_json::from_str(&text).ok().filter(Value::is_object);
        let get = |k: &str| v.as_ref().and_then(|v| v.get(k)).and_then(Value::as_str);
        // As in the old hub: a task whose JSON cannot be read is skipped, and so are subtasks.
        v.as_ref()?;
        if !get("parentTaskId").unwrap_or("").is_empty() {
            return None;
        }
        let title = get("title").unwrap_or("").to_string();
        if title.trim().is_empty() {
            return None;
        }
        let tags = v.as_ref().and_then(|v| v.get("tags")).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let assignee = get("assignee").map(str::to_string).filter(|a| !a.is_empty());
        return Some(TaskItem {
            block_id,
            page_id,
            page_title,
            kind: TaskKind::Task,
            text: title,
            done: get("status") == Some("done"),
            due: get("dueDate").and_then(normalize_due),
            priority: get("priority").and_then(TaskPriority::parse),
            raw: Some(text),
            tags,
            assignee,
        });
    }
    if text.trim().is_empty() {
        return None; // a to-do block just created, nothing written yet
    }
    let extra: Option<Value> = extra.and_then(|e| serde_json::from_str(&e).ok());
    let get = |k: &str| extra.as_ref().and_then(|v| v.get(k)).and_then(Value::as_str);
    let due = get("dueDate").and_then(normalize_due);
    let priority = get("priority").and_then(TaskPriority::parse);
    if due.is_none() && priority.is_none() {
        return None; // a plain checklist item, not a task
    }
    Some(TaskItem {
        block_id,
        page_id,
        page_title,
        kind: TaskKind::Todo,
        text,
        done: checked.unwrap_or(0) != 0,
        due,
        priority,
        raw: None,
        tags: Vec::new(),
        assignee: None,
    })
}

impl Store {
    // ------------------------------------------------------------ recent pages

    /// Newest edit time of every live page that has one, most recent first.
    pub fn recent_pages(&self, limit: usize) -> Result<Vec<RecentPage>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT p.id, p.title, p.emoji,
                    COALESCE(
                      (SELECT o.ts FROM ops o WHERE o.page_id = p.id AND o.kind IN ({EDIT_KINDS})
                        ORDER BY o.id DESC LIMIT 1),
                      -- imported pages have no ops yet: fall back to the v1 meta times
                      CAST(strftime('%s', COALESCE(json_extract(p.extra, '$.updatedAt'), json_extract(p.extra, '$.createdAt'))) AS INTEGER) * 1000
                    ) AS last
               FROM pages p WHERE p.trashed_at IS NULL AND last IS NOT NULL
              ORDER BY last DESC LIMIT ?1"
        ))?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(RecentPage { page_id: r.get(0)?, title: r.get(1)?, emoji: r.get(2)?, last_edit_ms: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// When page `page_id` was last edited (Unix ms): its newest edit operation, or for an imported page
    /// without history the `updatedAt` / `createdAt` of its v1 meta. `None` if nothing says.
    pub fn page_last_edit_ms(&self, page_id: &str) -> Result<Option<i64>> {
        use rusqlite::OptionalExtension;
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT COALESCE(
                      (SELECT o.ts FROM ops o WHERE o.page_id = p.id AND o.kind IN ({EDIT_KINDS})
                        ORDER BY o.id DESC LIMIT 1),
                      CAST(strftime('%s', COALESCE(json_extract(p.extra, '$.updatedAt'), json_extract(p.extra, '$.createdAt'))) AS INTEGER) * 1000
                    )
               FROM pages p WHERE p.id = ?1"
        ))?;
        Ok(st.query_row([page_id], |r| r.get::<_, Option<i64>>(0)).optional()?.flatten())
    }

    /// Live pages edited in `[from_ms, to_ms)`, newest first (the Home calendar's day filter).
    pub fn pages_edited_between(&self, from_ms: i64, to_ms: i64, limit: usize) -> Result<Vec<RecentPage>> {
        let first = self.first_op_id_since(from_ms)?;
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT p.id, p.title, p.emoji, MAX(o.ts) AS last
               FROM ops o JOIN pages p ON p.id = o.page_id
              WHERE o.id >= ?1 AND o.ts >= ?2 AND o.ts < ?3 AND o.kind IN ({EDIT_KINDS}) AND p.trashed_at IS NULL
              GROUP BY p.id ORDER BY last DESC LIMIT ?4"
        ))?;
        let rows = st.query_map(params![first, from_ms, to_ms, limit as i64], |r| {
            Ok(RecentPage { page_id: r.get(0)?, title: r.get(1)?, emoji: r.get(2)?, last_edit_ms: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Number of live pages edited in `[from_ms, to_ms)`.
    pub fn count_pages_edited_between(&self, from_ms: i64, to_ms: i64) -> Result<i64> {
        let first = self.first_op_id_since(from_ms)?;
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT o.page_id) FROM ops o JOIN pages p ON p.id = o.page_id
                  WHERE o.id >= ?1 AND o.ts >= ?2 AND o.ts < ?3 AND o.kind IN ({EDIT_KINDS}) AND p.trashed_at IS NULL"
            ),
            params![first, from_ms, to_ms],
            |r| r.get(0),
        )?)
    }

    /// A lower bound for the ids of ops at or after `ts_ms`: every op with an
    /// id below the result is older (binary search over the primary key; op times
    /// grow with ids). One past the newest id when every op is older.
    fn first_op_id_since(&self, ts_ms: i64) -> Result<i64> {
        let (min, max): (i64, i64) =
            self.conn.query_row("SELECT COALESCE(MIN(id), 1), COALESCE(MAX(id), 0) FROM ops", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut st = self.conn.prepare_cached("SELECT ts FROM ops WHERE id >= ?1 ORDER BY id LIMIT 1")?;
        // The answer lies in min..=max+1; ids may have gaps, so "the first row at or after mid" decides.
        let (mut lo, mut hi) = (min, max + 1);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let ts: i64 = st.query_row([mid], |r| r.get(0))?;
            if ts >= ts_ms {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Ok(lo)
    }
    /// For a calendar: how many live pages were edited on each local day of
    /// `first_day .. first_day + n_days` (days since 1970-01-01 in local time;
    /// `utc_offset_ms` is the local offset from UTC). Days without edits are omitted.
    pub fn pages_edited_per_day(&self, first_day: i64, n_days: u32, utc_offset_ms: i64) -> Result<Vec<(i64, u32)>> {
        let from = first_day * DAY_MS - utc_offset_ms;
        let to = (first_day + i64::from(n_days)) * DAY_MS - utc_offset_ms;
        let first = self.first_op_id_since(from)?;
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT (o.ts + ?4) / {DAY_MS} AS day, COUNT(DISTINCT o.page_id)
               FROM ops o JOIN pages p ON p.id = o.page_id
              WHERE o.id >= ?1 AND o.ts >= ?2 AND o.ts < ?3 AND o.kind IN ({EDIT_KINDS}) AND p.trashed_at IS NULL
              GROUP BY day ORDER BY day"
        ))?;
        let rows = st.query_map(params![first, from, to, utc_offset_ms], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------ tasks

    /// Every task of live pages that passes `filter`, in notebook order: the `task` blocks, and the to-dos with
    /// a date or a priority (plain checklist items are not tasks). `today` is `YYYY-MM-DD` (local). `limit` caps the result.
    pub fn tasks(&self, filter: TaskFilter, today: &str, limit: Option<usize>) -> Result<Vec<TaskItem>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.id, b.page_id, p.title, b.kind, b.text, b.checked, b.extra
               FROM blocks b JOIN pages p ON p.id = b.page_id
              WHERE (b.kind = 'task' OR (b.kind = 'todo' AND (b.extra LIKE '%\"dueDate\"%' OR b.extra LIKE '%\"priority\"%'))) AND p.trashed_at IS NULL
              ORDER BY b.seq",
        )?;
        let mut q = st.query([])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            let Some(t) = task_from_row(r.get(0)?, r.get(1)?, r.get(2)?, &r.get::<_, String>(3)?, r.get(4)?, r.get(5)?, r.get(6)?)
            else {
                continue;
            };
            if filter.matches(&t, today) {
                out.push(t);
                if limit.is_some_and(|l| out.len() >= l) {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// How many tasks pass `filter`.
    pub fn count_tasks(&self, filter: TaskFilter, today: &str) -> Result<i64> {
        Ok(self.tasks(filter, today, None)?.len() as i64)
    }

    // ------------------------------------------------------------ activity

    /// The newest things that happened, newest first: page edits (one line per page),
    /// page creations, pages sent to the trash and to-dos checked. Pages that are
    /// trashed or gone only appear in their "trashed" line.
    pub fn recent_activity(&self, limit: usize) -> Result<Vec<Activity>> {
        const SCAN_CAP: usize = 50_000;
        let mut st = self.conn.prepare_cached(
            "SELECT o.id, o.ts, o.page_id, o.block_id, o.kind,
                    CASE WHEN o.kind = 'block.update' AND json_valid(o.payload)
                         THEN json_extract(o.payload, '$.checked')
                         -- a rich `task` block is completed by rewriting its JSON text with status done
                         WHEN o.kind = 'block.text' AND json_valid(o.payload)
                              AND json_valid(json_extract(o.payload, '$.text'))
                              AND json_extract(json_extract(o.payload, '$.text'), '$.status') = 'done'
                         THEN 1 END
               FROM ops o
              WHERE o.page_id IS NOT NULL AND o.kind IN
                    ('block.text','block.update','block.insert','block.delete','block.move',
                     'page.create','page.rename','page.trash','history.restore')
              ORDER BY o.id DESC",
        )?;
        let mut page_info = self.conn.prepare_cached("SELECT title, trashed_at IS NOT NULL FROM pages WHERE id = ?1")?;
        let mut block_text = self.conn.prepare_cached("SELECT text FROM blocks WHERE id = ?1")?;
        let mut seen_edit: HashSet<String> = HashSet::new();
        let mut seen_create: HashSet<String> = HashSet::new();
        let mut seen_trash: HashSet<String> = HashSet::new();
        let mut info: HashMap<String, Option<(String, bool)>> = HashMap::new();
        let mut out = Vec::new();
        let mut q = st.query([])?;
        let mut scanned = 0;
        while let Some(r) = q.next()? {
            scanned += 1;
            if out.len() >= limit || scanned > SCAN_CAP {
                break;
            }
            let (ts, page, block, kind): (i64, String, Option<String>, String) = (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
            let checked: Option<i64> = r.get(5)?;
            let mk = match kind.as_str() {
                "page.trash" => ActivityKind::PageTrashed,
                "page.create" => ActivityKind::PageCreated,
                "block.update" | "block.text" if checked == Some(1) => ActivityKind::TaskCompleted,
                _ => ActivityKind::PageEdited,
            };
            // One line per page for edits, creations and trashings.
            let fresh = match mk {
                ActivityKind::PageEdited => seen_edit.insert(page.clone()),
                ActivityKind::PageCreated => seen_create.insert(page.clone()),
                ActivityKind::PageTrashed => seen_trash.insert(page.clone()),
                ActivityKind::TaskCompleted => true,
            };
            if !fresh {
                continue;
            }
            let entry = match info.get(&page) {
                Some(e) => e.clone(),
                None => {
                    let e = page_info
                        .query_row([&page], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
                        .ok();
                    info.insert(page.clone(), e.clone());
                    e
                }
            };
            let Some((title, trashed)) = entry else { continue };
            if trashed != (mk == ActivityKind::PageTrashed) {
                continue;
            }
            let text = if mk == ActivityKind::TaskCompleted {
                block.as_deref().and_then(|b| block_text.query_row([b], |r| r.get::<_, String>(0)).ok()).map(|t| {
                    // A rich task stores JSON: show its title.
                    match serde_json::from_str::<Value>(&t) {
                        Ok(v) if v.is_object() => v.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
                        _ => t,
                    }
                })
            } else {
                None
            };
            out.push(Activity { kind: mk, page_id: page, page_title: title, ts_ms: ts, text });
        }
        Ok(out)
    }

    /// The latest `limit` blocks of a kind, outside the trash.
    pub fn blocks_of_kind(&self, kind: &str, limit: usize) -> Result<Vec<Placed>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.page_id, p.title, b.id, b.text, coalesce(b.extra, '{}') FROM blocks b JOIN pages p ON p.id = b.page_id
              WHERE b.kind = ?1 AND p.trashed_at IS NULL ORDER BY b.seq DESC LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![kind, limit as i64], |r| Ok(Placed { page_id: r.get(0)?, page_title: r.get(1)?, block_id: r.get(2)?, text: r.get(3)?, extra: r.get(4)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The boards that hold a `link` to another service, outside the trash: `(page, block, text)`.
    pub fn linked_boards(&self) -> Result<Vec<(String, String, String)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.page_id, b.id, b.text FROM blocks b JOIN pages p ON p.id = b.page_id
              WHERE b.kind = 'kanban' AND b.text LIKE '%\"link\"%' AND p.trashed_at IS NULL ORDER BY b.seq",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The tasks of one page that pass `filter`, in block order.
    pub fn tasks_in_page(&self, page_id: &str, filter: TaskFilter, today: &str) -> Result<Vec<TaskItem>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.id, b.page_id, p.title, b.kind, b.text, b.checked, b.extra
               FROM blocks b JOIN pages p ON p.id = b.page_id
              WHERE b.page_id = ?1 AND (b.kind = 'task' OR (b.kind = 'todo' AND (b.extra LIKE '%\"dueDate\"%' OR b.extra LIKE '%\"priority\"%'))) AND p.trashed_at IS NULL
              ORDER BY b.ord",
        )?;
        let mut q = st.query([page_id])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            if let Some(t) = task_from_row(r.get(0)?, r.get(1)?, r.get(2)?, &r.get::<_, String>(3)?, r.get(4)?, r.get(5)?, r.get(6)?)
                && filter.matches(&t, today)
            {
                out.push(t);
            }
        }
        Ok(out)
    }

    /// Number of live (not trashed) pages.
    pub fn count_live_pages(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM pages WHERE trashed_at IS NULL", [], |r| r.get(0))?)
    }

    /// How many of them are folders.
    pub fn count_live_folders(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM pages WHERE trashed_at IS NULL AND IFNULL(json_extract(extra, '$.isFolder'), 0) = 1", [], |r| r.get(0))?)
    }

    // ------------------------------------------------------------ lookups

    /// The first live page with exactly this title at the top: with no parent, or right in a section.
    pub fn find_root_page_by_title(&self, title: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id FROM pages WHERE title = ?1 AND trashed_at IS NULL AND IFNULL(json_extract(extra, '$.isSection'), 0) != 1
                    AND (parent_id IS NULL OR parent_id = ''
                      OR parent_id IN (SELECT id FROM pages WHERE trashed_at IS NULL AND json_extract(extra, '$.isSection') = 1))
                  ORDER BY sort_key LIMIT 1",
            )?
            .query_row([title], |r| r.get(0))
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreOptions;
    use folio_core::Block;
    use tempfile::TempDir;

    fn store() -> (TempDir, Store) {
        let dir = TempDir::new().unwrap();
        let s = Store::create(dir.path().join("n.db"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    fn blk(id: &str, kind: &str, text: &str, checked: Option<bool>, extra: serde_json::Value) -> Block {
        Block {
            id: id.into(),
            kind: kind.into(),
            text: text.into(),
            depth: 0,
            checked,
            extra: extra.as_object().cloned().unwrap_or_default(),
        }
    }

    fn set_ts(s: &Store, page: &str, ts: i64) {
        s.conn.execute("UPDATE ops SET ts = ?1 WHERE page_id = ?2", params![ts, page]).unwrap();
    }

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(iso_date(days_from_civil(2026, 12, 10)), "2026-12-10");
        assert_eq!(iso_date(days_from_civil(2024, 2, 29)), "2024-02-29");
        for d in [-800, -1, 0, 1, 365, 11_000, 20_000, 40_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m as i64, dd as i64), d);
        }
    }

    #[test]
    fn due_dates_are_normalised() {
        assert_eq!(normalize_due("2026-03-05").as_deref(), Some("2026-03-05"));
        assert_eq!(normalize_due(" 2026-03-05T10:00:00Z ").as_deref(), Some("2026-03-05"));
        assert_eq!(normalize_due("2026-13-05"), None);
        assert_eq!(normalize_due("mañana"), None);
        assert_eq!(normalize_due("5/3/2026"), None);
        assert_eq!(normalize_due(""), None);
    }

    #[test]
    fn filters() {
        let mk = |done: bool, due: Option<&str>| TaskItem {
            block_id: "b".into(),
            page_id: "p".into(),
            page_title: "t".into(),
            kind: TaskKind::Todo,
            text: "x".into(),
            done,
            due: due.map(Into::into),
            priority: None,
            raw: None,
            tags: Vec::new(),
            assignee: None,
        };
        let today = "2026-12-10";
        let cases = [
            (mk(false, Some("2026-12-10")), [true, true, false, true, false, true, false]),
            (mk(false, Some("2026-12-01")), [true, true, false, false, false, false, false]), // to-dos are never overdue
            (mk(false, Some("2026-12-17")), [true, true, false, false, false, true, false]),
            (mk(false, Some("2026-12-18")), [true, true, false, false, false, false, false]),
            (mk(false, None), [true, true, false, false, false, false, true]),
            (mk(true, Some("2026-12-01")), [true, false, true, false, false, false, false]),
        ];
        use TaskFilter::*;
        for (t, want) in &cases {
            let got: Vec<bool> =
                [All, Open, Done, DueToday, Overdue, Next7Days, NoDate].iter().map(|f| f.matches(t, today)).collect();
            assert_eq!(&got[..], &want[..], "{t:?}");
        }
    }

    #[test]
    fn tasks_cover_todos_and_task_blocks() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "Proyecto").unwrap();
        let b0 = format!("{}_b0", p.id);
        s.insert_block(&p.id, Some(&b0), None, &blk("t1", "todo", "Comprar **pan**", Some(false), serde_json::json!({"dueDate": "2026-12-10", "priority": "high"}))).unwrap();
        s.insert_block(&p.id, None, None, &blk("t2", "todo", "Hecha", Some(true), serde_json::json!({}))).unwrap();
        s.insert_block(&p.id, None, None, &blk("t3", "todo", "   ", Some(false), serde_json::json!({}))).unwrap();
        s.insert_block(&p.id, None, None, &blk("t3b", "todo", "\t \n", Some(false), serde_json::json!({}))).unwrap(); // whitespace only, as Rust sees it
        s.insert_block(&p.id, None, None, &blk("t4", "paragraph", "no es tarea", None, serde_json::json!({}))).unwrap();
        let task = r#"{"dueDate":"2026-12-01T09:00:00","priority":"medium","status":"in_progress","title":"Escribir informe"}"#;
        s.insert_block(&p.id, None, None, &blk("t5", "task", task, None, serde_json::json!({}))).unwrap();
        let done = r#"{"status":"done","title":"Enviar"}"#;
        s.insert_block(&p.id, None, None, &blk("t6", "task", done, None, serde_json::json!({}))).unwrap();
        s.insert_block(&p.id, None, None, &blk("t7", "todo", "Sin fecha", Some(false), serde_json::json!({}))).unwrap();
        s.insert_block(&p.id, None, None, &blk("t9", "task", "not json at all", None, serde_json::json!({}))).unwrap();
        s.insert_block(&p.id, None, None, &blk("t10", "task", r#"{"parentTaskId":"t5","title":"subtarea"}"#, None, serde_json::json!({}))).unwrap();
        let other = s.create_page(None, "Papelera").unwrap();
        s.insert_block(&other.id, None, None, &blk("t8", "todo", "en papelera", Some(false), serde_json::json!({}))).unwrap();
        s.trash_page(&other.id).unwrap();

        let today = "2026-12-10";
        let all = s.tasks(TaskFilter::All, today, None).unwrap();
        let ids: Vec<&str> = all.iter().map(|t| t.block_id.as_str()).collect();
        assert_eq!(ids, ["t1", "t5", "t6"], "plain checklist items are not tasks");
        assert_eq!(all[0].priority, Some(TaskPriority::High));
        assert_eq!(all[0].page_title, "Proyecto");
        assert_eq!(all[1].text, "Escribir informe");
        assert_eq!(all[1].due.as_deref(), Some("2026-12-01"));
        assert!(!all[1].done && all[2].done);

        let open = s.tasks(TaskFilter::Open, today, None).unwrap();
        assert_eq!(open.len(), 2);
        assert_eq!(s.tasks(TaskFilter::DueToday, today, None).unwrap().len(), 1);
        assert_eq!(s.tasks(TaskFilter::Overdue, today, None).unwrap()[0].block_id, "t5");
        assert!(s.tasks(TaskFilter::NoDate, today, None).unwrap().is_empty());
        assert_eq!(s.tasks(TaskFilter::All, today, Some(2)).unwrap().len(), 2);

        // the count-only variants agree with the full ones
        for f in [TaskFilter::All, TaskFilter::Open, TaskFilter::Done, TaskFilter::DueToday, TaskFilter::Overdue, TaskFilter::NoDate] {
            assert_eq!(s.count_tasks(f, today).unwrap(), s.tasks(f, today, None).unwrap().len() as i64, "{f:?}");
        }
    }

    #[test]
    fn recent_pages_and_day_buckets() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "A").unwrap();
        let b = s.create_page(None, "B").unwrap();
        let c = s.create_page(None, "C").unwrap();
        let never = s.create_page(None, "D").unwrap();
        s.conn.execute("DELETE FROM ops WHERE page_id = ?1", [&never.id]).unwrap(); // imported-like: no history
        let day = days_from_civil(2026, 12, 10) * DAY_MS;
        set_ts(&s, &a.id, day - 3 * DAY_MS + 5_000); // 7 Dec
        set_ts(&s, &b.id, day + 3_600_000); // 10 Dec 01:00 UTC
        set_ts(&s, &c.id, day + 23 * 3_600_000 + 1_800_000); // 10 Dec 23:30 UTC
        let recent = s.recent_pages(10).unwrap();
        let titles: Vec<&str> = recent.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["C", "B", "A"]);
        assert_eq!(s.recent_pages(2).unwrap().len(), 2);
        assert_eq!(s.page_last_edit_ms(&c.id).unwrap(), Some(day + 23 * 3_600_000 + 1_800_000));
        assert_eq!(s.page_last_edit_ms(&never.id).unwrap(), None);
        assert_eq!(s.page_last_edit_ms("nope").unwrap(), None);
        s.trash_page(&b.id).unwrap();
        assert_eq!(s.recent_pages(10).unwrap().len(), 2);

        // per day, UTC and a UTC+2 offset (23:30 UTC is already the 11th there)
        let d7 = days_from_civil(2026, 12, 7);
        let d10 = days_from_civil(2026, 12, 10);
        s.conn.execute("UPDATE ops SET ts = ?1 WHERE page_id = ?2 AND kind = 'page.trash'", params![day + 5, b.id]).unwrap();
        let utc = s.pages_edited_per_day(days_from_civil(2026, 12, 1), 31, 0).unwrap();
        assert_eq!(utc, vec![(d7, 1), (d10, 1)]); // B is trashed: not counted
        let plus2 = s.pages_edited_per_day(days_from_civil(2026, 12, 1), 31, 2 * 3_600_000).unwrap();
        assert_eq!(plus2, vec![(d7, 1), (d10 + 1, 1)]);
        assert!(s.pages_edited_per_day(days_from_civil(2027, 1, 1), 31, 0).unwrap().is_empty());
        assert_eq!(s.pages_edited_between(day, day + DAY_MS, 10).unwrap().len(), 1);
        assert_eq!(s.count_pages_edited_between(day - 4 * DAY_MS, day + DAY_MS).unwrap(), 2);
    }

    #[test]
    fn first_op_search_handles_edges() {
        let (_d, s) = store();
        assert_eq!(s.first_op_id_since(0).unwrap(), 1); // no ops yet
        for ts in [100, 200, 300, 300, 400] {
            s.conn.execute("INSERT INTO ops(ts, actor, kind) VALUES (?1, 'x', 'k')", [ts]).unwrap();
        }
        assert_eq!(s.first_op_id_since(0).unwrap(), 1);
        assert_eq!(s.first_op_id_since(100).unwrap(), 1);
        assert_eq!(s.first_op_id_since(101).unwrap(), 2);
        assert_eq!(s.first_op_id_since(300).unwrap(), 3);
        assert_eq!(s.first_op_id_since(400).unwrap(), 5);
        assert_eq!(s.first_op_id_since(401).unwrap(), 6);
    }

    #[test]
    fn activity_feed() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "Alfa").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        let b0 = format!("{}_b0", a.id);
        s.insert_block(&a.id, Some(&b0), None, &blk("t1", "todo", "Llamar a Ana", Some(false), serde_json::json!({}))).unwrap();
        for i in 0..5 {
            s.update_block_text(&a.id, &b0, &format!("edit {i}")).unwrap();
        }
        s.update_block_fields(&a.id, "t1", &crate::BlockPatch { checked: Some(Some(true)), ..Default::default() }).unwrap();
        s.update_block_text(&b.id, &format!("{}_b0", b.id), "algo").unwrap();
        let gone = s.create_page(None, "Gamma").unwrap();
        s.trash_page(&gone.id).unwrap();

        let feed = s.recent_activity(20).unwrap();
        let kinds: Vec<(ActivityKind, &str)> = feed.iter().map(|a| (a.kind, a.page_title.as_str())).collect();
        assert_eq!(
            kinds,
            vec![
                (ActivityKind::PageTrashed, "Gamma"),
                (ActivityKind::PageEdited, "Beta"),
                (ActivityKind::TaskCompleted, "Alfa"),
                (ActivityKind::PageEdited, "Alfa"),
                (ActivityKind::PageCreated, "Beta"),
                (ActivityKind::PageCreated, "Alfa"),
            ]
        );
        assert_eq!(feed[2].text.as_deref(), Some("Llamar a Ana"));
        assert_eq!(s.recent_activity(3).unwrap().len(), 3);
    }

    #[test]
    fn rich_task_completion_shows_in_the_feed() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "Alfa").unwrap();
        let open = r#"{"status":"todo","title":"Escribir informe"}"#;
        s.insert_block(&a.id, None, None, &blk("k1", "task", open, None, serde_json::json!({}))).unwrap();
        let done = r#"{"status":"done","title":"Escribir informe"}"#;
        s.update_block_text(&a.id, "k1", done).unwrap();
        let feed = s.recent_activity(10).unwrap();
        assert_eq!(feed[0].kind, ActivityKind::TaskCompleted);
        assert_eq!(feed[0].text.as_deref(), Some("Escribir informe"));
    }

    #[test]
    fn recent_pages_fall_back_to_meta_times_for_imported_pages() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "Importada").unwrap();
        s.conn.execute("DELETE FROM ops WHERE page_id = ?1", [&a.id]).unwrap();
        s.conn
            .execute("UPDATE pages SET extra = '{\"updatedAt\":\"2026-03-05T10:00:00.000Z\"}' WHERE id = ?1", [&a.id])
            .unwrap();
        let r = s.recent_pages(5).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].last_edit_ms, days_from_civil(2026, 3, 5) * DAY_MS + 10 * 3_600_000);
    }

    #[test]
    fn finds_root_pages_by_title() {
        let (_d, mut s) = store();
        let root = s.create_page(None, "Bandeja de entrada").unwrap();
        let child = s.create_page(Some(&root.id), "Bandeja de entrada").unwrap();
        assert_eq!(s.find_root_page_by_title("Bandeja de entrada").unwrap().as_deref(), Some(root.id.as_str()));
        s.trash_page(&root.id).unwrap();
        assert_eq!(s.find_root_page_by_title("Bandeja de entrada").unwrap(), None);
        let _ = child;
        // With sections, what was at the top is in one.
        let section = s.create_section("Trabajo").unwrap();
        let inbox = s.create_page(Some(&section.id), "Bandeja de entrada").unwrap();
        s.create_page(Some(&inbox.id), "Bandeja de entrada").unwrap();
        assert_eq!(s.find_root_page_by_title("Bandeja de entrada").unwrap().as_deref(), Some(inbox.id.as_str()));
        assert_eq!(s.find_root_page_by_title("Trabajo").unwrap(), None, "a section is not a page");
    }
}
