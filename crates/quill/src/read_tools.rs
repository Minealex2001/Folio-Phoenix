//! The read tools of the registry (`search`, `read_page`, `list_pages`, `list_tasks`, `list_events`,
//! `search_memory`), run against the store. What they return is read by the model only: English. They never ask and never change anything.
//!
//! A result is one line of compact JSON with ids and counts (never notebook text), then the notebook text
//! wrapped as data exactly like the question's sources: citable passages as `<source n="k" …>` numbered from 1
//! (the loop renumbers them into the turn's numbering with [`crate::prompt::renumber_sources`]), the rest
//! (lists of pages) inside `<data>`. Every result says which [`Source`]s it read (citations) and its
//! [`Taint`] (a meeting transcript was read).
//!
//! `can_read` (an MCP client's read list) hides the CONTENT of the pages the client may not read yet, never that they
//! exist: `list_pages` lists every page (marking those it would have to ask for), `search` names the pages that
//! match without their text and `list_tasks` counts their tasks per page. Reading one of them (`read_page`, or
//! `list_tasks` with that page) is what makes the host ask the user (owner, 2026-12-16: «el MCP tiene que poder
//! ver todas las páginas y cuando intente leer una, ahí pide permiso»).

use std::collections::HashMap;

use folio_core::Block;
use folio_core::calendar::date::days_from_civil;
use folio_core::calendar::expand::expand;
use folio_llm::{CancelToken, Embedder, ToolCall};
use folio_store::queries::iso_date;
use folio_store::{QuillPageInfo, Store, TaskFilter, TaskItem, TaskKind};
use serde_json::{Value, json};

use crate::agent::{ToolOutcome, object_args};
use crate::chunk::{ChunkCtx, chunk_page, day_en};
use crate::prompt::{data_block, sources_block_ids};
use crate::retrieve::{RetrieveOptions, retrieve};
use crate::tools::{self, Taint};
use crate::{Source, SourceKind};

/// Characters of page text one `read_page` call returns before it says where to go on.
pub const PAGE_CHARS: usize = 8_000;
/// Pages one `list_pages` call lists.
pub const MAX_LISTED_PAGES: usize = 300;
/// Events one `list_events` call lists, and the longest range in days.
pub const MAX_EVENTS: usize = 60;
pub const MAX_EVENT_DAYS: i64 = 92;

/// What a read needs besides the store.
pub struct ReadCtx<'a> {
    /// Local embedding model for `search` and `search_memory` (none: words only).
    pub embedder: Option<&'a dyn Embedder>,
    /// Today, days since 1970-01-01 in the user's zone.
    pub today: i64,
    /// The local zone's UTC offset (ms) at a UTC instant (ms).
    pub offset_at: &'a dyn Fn(i64) -> i64,
    /// Pages whose content the caller may read (MCP read list). `None`: everything.
    pub can_read: Option<&'a dyn Fn(&str) -> bool>,
    pub cancel: &'a CancelToken,
}

fn utc(_: i64) -> i64 {
    0
}

impl<'a> ReadCtx<'a> {
    /// Everything readable, no embedder, times in UTC (tests; the app sets the zone).
    pub fn new(today: i64, cancel: &'a CancelToken) -> Self {
        Self { embedder: None, today, offset_at: &utc, can_read: None, cancel }
    }

    pub(crate) fn readable(&self, page_id: Option<&str>) -> bool {
        match (self.can_read, page_id) {
            (Some(f), Some(p)) => f(p),
            _ => true,
        }
    }
}

pub(crate) fn arg<'a>(m: &'a serde_json::Map<String, Value>, k: &str) -> &'a str {
    m.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("")
}

pub(crate) fn arg_n(m: &serde_json::Map<String, Value>, k: &str, default: usize, max: usize) -> usize {
    m.get(k)
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        .map(|n| (n as usize).clamp(1, max))
        .unwrap_or(default)
}

/// A page named by the model: its id, or its exact title when exactly one live page has it.
/// `trashed`: also pages in the trash (by id only).
pub fn resolve_page(store: &Store, name: &str, trashed: bool) -> Result<QuillPageInfo, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Missing the page.".into());
    }
    match store.quill_page_info(name) {
        Ok(Some(p)) if !p.trashed || trashed => return Ok(p),
        Ok(Some(_)) => return Err(format!("The page {name} is in the trash.")),
        Ok(None) => {}
        Err(e) => {
            folio_log::warn("quill: reads: could not read a page", &[("error", folio_log::text(format!("{e:?}")))]);
            return Err(ERR_READ_NOTEBOOK.into());
        }
    }
    match store.quill_pages_titled(name) {
        Ok(v) if v.len() == 1 => Ok(v.into_iter().next().unwrap_or_else(|| unreachable!())),
        Ok(v) if v.len() > 1 => Err(format!("Several pages have that title: use its id (find it with {} or {}).", tools::T_SEARCH, tools::T_LIST_PAGES)),
        Ok(_) => Err(format!("That page does not exist. Find it with {} or {} to get its id.", tools::T_SEARCH, tools::T_LIST_PAGES)),
        Err(e) => {
            folio_log::warn("quill: reads: could not search a page by title", &[("error", folio_log::text(format!("{e:?}")))]);
            Err(ERR_READ_NOTEBOOK.into())
        }
    }
}

const ERR_READ_NOTEBOOK: &str = "Could not read the notebook.";
pub(crate) const ERR_NO_PERMISSION_PAGE: &str = "You are not allowed to read that page.";

/// The pages whose content a read call targets by name (`read_page`, and `list_tasks` with a page), so an MCP
/// host can ask before reading one outside its list. Unknown names give nothing. (`list_pages` with a page
/// only shows titles: it reads nothing.)
pub fn pages_targeted(store: &Store, call: &ToolCall) -> Vec<String> {
    let call = &tools::normalized(call);
    let Ok(m) = object_args(call) else { return Vec::new() };
    match call.name.as_str() {
        tools::T_READ_PAGE | tools::T_LIST_TASKS => {
            let p = arg(m, "page");
            if p.is_empty() { Vec::new() } else { resolve_page(store, p, false).map(|p| vec![p.id]).unwrap_or_default() }
        }
        other if crate::read_more::handles(other) => crate::read_more::pages_targeted(store, other, m),
        _ => Vec::new(),
    }
}

/// Readable text of one block (as the index writes it; a meeting gives its summary and transcript).
pub fn block_readable(b: &Block) -> String {
    chunk_page("", "", std::slice::from_ref(b), &ChunkCtx::default()).into_iter().map(|c| c.text).collect::<Vec<_>>().join("\n")
}

pub(crate) fn result(meta: Value, body: String, sources: Vec<Source>) -> ToolOutcome {
    let taint = Taint { meeting_text: sources.iter().any(|s| s.kind == SourceKind::Meeting), ..Taint::NONE };
    ToolOutcome { content: format!("{meta}\n{body}"), ok: true, sources, taint, change: None }
}

pub(crate) fn numbered(mut v: Vec<Source>) -> Vec<Source> {
    crate::renumber(&mut v);
    v
}

/// Run one read tool. Unknown tools and bad arguments come back as `ok: false` with a message for the model.
pub fn run_read(store: &Store, call: &ToolCall, ctx: &ReadCtx) -> ToolOutcome {
    if ctx.cancel.is_cancelled() {
        return ToolOutcome::error("Cancelled.");
    }
    let call = &tools::normalized(call);
    let m = match object_args(call) {
        Ok(m) => m,
        Err(e) => return ToolOutcome::error(e),
    };
    let r = match call.name.as_str() {
        tools::T_SEARCH => buscar(store, m, ctx),
        tools::T_READ_PAGE => leer_pagina(store, m, ctx),
        tools::T_LIST_PAGES => listar_paginas(store, m, ctx),
        tools::T_LIST_TASKS => listar_tareas(store, m, ctx),
        tools::T_LIST_EVENTS => listar_eventos(store, m, ctx),
        tools::T_SEARCH_MEMORY => recordar(store, m, ctx),
        other if crate::read_more::handles(other) => crate::read_more::run(store, other, m, ctx),
        other => Err(match tools::find(other) {
            Some(_) => format!("\"{other}\" changes the notebook: it is not a read tool."),
            None => format!("There is no tool \"{other}\"."),
        }),
    };
    r.unwrap_or_else(ToolOutcome::error)
}

fn buscar(store: &Store, m: &serde_json::Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let q = arg(m, "query");
    if q.is_empty() {
        return Err(missing_arg("query"));
    }
    let limit = arg_n(m, "limit", 8, 20);
    let opts = RetrieveOptions { max_sources: limit * 2, ..RetrieveOptions::default() };
    let found = retrieve(store, ctx.embedder, q, None, &opts, ctx.cancel).map_err(failed("search", || "Could not search the notebook.".to_string()))?;
    // Passages of pages the caller may not read yet: only which pages they are, so it can ask to read them.
    let mut v: Vec<Source> = Vec::new();
    let mut hidden: Vec<(String, String)> = Vec::new();
    for s in found {
        match s.page_id.as_deref() {
            Some(pid) if !ctx.readable(Some(pid)) => {
                if hidden.len() < limit && !hidden.iter().any(|(id, _)| id == pid) {
                    let title = store.quill_page_info(pid).ok().flatten().map(|p| p.title).unwrap_or_else(|| s.title.clone());
                    hidden.push((pid.to_string(), title));
                }
            }
            _ if v.len() < limit => v.push(s),
            _ => {}
        }
    }
    v = numbered(v);
    let meta = json!({"tool": tools::T_SEARCH, "passages": v.len(), "pages_without_permission": hidden.len()});
    if v.is_empty() && hidden.is_empty() {
        return Ok(result(meta, "Nothing found in the notebook.".into(), v));
    }
    let mut body = if v.is_empty() { String::new() } else { sources_block_ids(&v) };
    if !hidden.is_empty() {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(&hidden_pages_block(tools::T_SEARCH, "These pages match too, but you may not read them yet:", &hidden));
    }
    Ok(result(meta, body, v))
}

/// `text` cut to at most `max` bytes at a line boundary when there is one in its second half (else at a char
/// boundary), with a marker saying it was cut.
fn cut_block(text: &str, max: usize) -> String {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if let Some(nl) = text[..end].rfind('\n').filter(|&n| n >= end / 2) {
        end = nl;
    }
    format!("{}\n{CUT_MARK}", &text[..end])
}

const CUT_MARK: &str = "(cut: the meeting goes on; ask about a specific moment)";

/// "Missing «name»." for the model.
pub(crate) fn missing_arg(name: &str) -> String {
    format!("Missing \"{name}\".")
}

/// What a caller sees of pages it may not read yet: title and id, and how to ask (MCP clients).
fn hidden_pages_block(tool: &str, intro: &str, pages: &[(String, String)]) -> String {
    let mut lines = vec![intro.to_string()];
    for (id, title) in pages {
        let title = if title.trim().is_empty() { "Untitled" } else { title.as_str() };
        lines.push(format!("- {title} (id: {id})"));
    }
    lines.push(format!("To see their content, call {} with their id: Folio will ask the user for permission.", tools::T_READ_PAGE));
    data_block(tool, &lines.join("\n"))
}

fn leer_pagina(store: &Store, m: &serde_json::Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let page = resolve_page(store, arg(m, "page"), false)?;
    if !ctx.readable(Some(&page.id)) {
        return Err(ERR_NO_PERMISSION_PAGE.into());
    }
    let blocks = store.load_blocks(&page.id).map_err(failed("read_page", || "Could not read the page.".to_string()))?;
    let from = m.get("from").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(0).min(blocks.len());
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0usize;
    let mut next = None;
    let mut meeting = false;
    for (i, b) in blocks.iter().enumerate().skip(from) {
        let text = block_readable(b);
        let line = format!("[{i}] id={} type={}{}{}", b.id, b.kind, if text.is_empty() { "" } else { "\n" }, text);
        if used > 0 && used + line.len() > PAGE_CHARS {
            next = Some(i);
            break;
        }
        let line = if line.len() > PAGE_CHARS {
            // One block alone is bigger than a whole call (a long meeting transcript): cut it, and go on with
            // the next block if there is one. `from` counts blocks, so the rest of this one cannot be resumed.
            if i + 1 < blocks.len() {
                next = Some(i + 1);
            }
            cut_block(&line, PAGE_CHARS)
        } else {
            line
        };
        used += line.len();
        meeting |= b.kind == "meeting_note";
        lines.push(line);
    }
    let to = next.unwrap_or(blocks.len());
    let src = Source {
        n: 1,
        kind: if meeting { SourceKind::Meeting } else { SourceKind::Page },
        page_id: Some(page.id.clone()),
        block_id: blocks.get(from).map(|b| b.id.clone()),
        event_id: None,
        title: page.title.clone(),
        text: if lines.is_empty() { "(empty page)".into() } else { lines.join("\n") },
        from_open_page: false,
        attached: false,
        dates: crate::retrieve::page_dates_en(store, &page.id),
        notebook: None,
    };
    let meta = json!({"tool": tools::T_READ_PAGE, "page": page.id, "blocks": blocks.len(), "from": from, "to": to, "next": next});
    let mut out = result(meta, sources_block_ids(std::slice::from_ref(&src)), vec![src]);
    out.taint.meeting_text = meeting;
    Ok(out)
}

fn listar_paginas(store: &Store, m: &serde_json::Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let tree = store.page_tree().map_err(failed("read_notebook", || ERR_READ_NOTEBOOK.to_string()))?;
    let parent = arg(m, "page");
    let (parent_id, base_depth) = if parent.is_empty() {
        (None, 0)
    } else {
        let p = resolve_page(store, parent, false)?;
        (Some(p.id), 1)
    };
    let mut lines = Vec::new();
    let mut total = 0usize;
    let mut locked = 0usize;
    for e in &tree {
        let par = e.meta.parent_id.as_deref().filter(|p| !p.is_empty());
        if let Some(pid) = &parent_id {
            if par != Some(pid.as_str()) {
                continue;
            }
        }
        total += 1;
        let ask = !ctx.readable(Some(&e.meta.id));
        locked += usize::from(ask);
        if lines.len() < MAX_LISTED_PAGES {
            let depth = if parent_id.is_some() { 0 } else { e.depth as usize };
            let icon = folio_core::icon::text(e.meta.emoji.as_deref()).map(|i| format!("{i} ")).unwrap_or_default();
            let mark = if ask { " · asks for permission to read it" } else { "" };
            lines.push(format!("{}- {icon}{} (id: {}){mark}", "  ".repeat(depth), e.meta.title, e.meta.id));
        }
    }
    let _ = base_depth;
    let body = if lines.is_empty() { data_block(tools::T_LIST_PAGES, "(no pages)") } else { data_block(tools::T_LIST_PAGES, &lines.join("\n")) };
    let mut meta = json!({"tool": tools::T_LIST_PAGES, "pages": total, "shown": lines.len(), "of": parent_id});
    if ctx.can_read.is_some() {
        meta["without_read_permission"] = json!(locked);
    }
    Ok(result(meta, body, Vec::new()))
}

fn task_filter(s: &str) -> Option<TaskFilter> {
    Some(match s {
        "" | "open" => TaskFilter::Open,
        "done" => TaskFilter::Done,
        "all" => TaskFilter::All,
        "today" => TaskFilter::DueToday,
        "overdue" => TaskFilter::Overdue,
        "next_7_days" => TaskFilter::Next7Days,
        "no_date" => TaskFilter::NoDate,
        _ => return None,
    })
}

fn task_source(t: &TaskItem) -> Source {
    let mut lines = vec![format!("{}: {}", if t.kind == TaskKind::Task { "Task" } else { "Checkbox" }, t.text)];
    lines.push(format!("Status: {}", if t.done { "done" } else { "not done" }));
    if let Some(d) = &t.due {
        lines.push(format!("Due: {d}"));
    }
    if let Some(a) = &t.assignee {
        lines.push(format!("Assigned to: {a}"));
    }
    if !t.tags.is_empty() {
        lines.push(format!("Tags: {}", t.tags.join(", ")));
    }
    Source {
        n: 0,
        kind: SourceKind::Task,
        page_id: Some(t.page_id.clone()),
        block_id: Some(t.block_id.clone()),
        event_id: None,
        title: t.page_title.clone(),
        text: lines.join("\n"),
        from_open_page: false,
        attached: false,
        dates: String::new(),
        notebook: None,
    }
}

fn listar_tareas(store: &Store, m: &serde_json::Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let f = arg(m, "filter");
    let filter = task_filter(f).ok_or_else(|| format!("Unknown filter. Use one of: {}.", tools::TASK_FILTERS.join(", ")))?;
    let limit = arg_n(m, "limit", 30, 100);
    let today = iso_date(ctx.today);
    let page = arg(m, "page");
    let tasks = if page.is_empty() {
        store.tasks(filter, &today, None)
    } else {
        let p = resolve_page(store, page, false)?;
        if !ctx.readable(Some(&p.id)) {
            return Err(ERR_NO_PERMISSION_PAGE.into());
        }
        store.tasks_in_page(&p.id, filter, &today)
    }
    .map_err(failed("read_tasks", || "Could not read the tasks.".to_string()))?;
    let (all, unreadable): (Vec<&TaskItem>, Vec<&TaskItem>) = tasks.iter().partition(|t| ctx.readable(Some(&t.page_id)));
    // Tasks of pages the caller may not read yet: how many, on which page (title and id), never their text.
    let mut hidden: Vec<(String, String, usize)> = Vec::new();
    for t in &unreadable {
        match hidden.iter_mut().find(|h| h.0 == t.page_id) {
            Some(h) => h.2 += 1,
            None => hidden.push((t.page_id.clone(), t.page_title.clone(), 1)),
        }
    }
    let v = numbered(all.iter().take(limit).map(|t| task_source(t)).collect());
    let meta = json!({"tool": tools::T_LIST_TASKS, "tasks": all.len(), "shown": v.len(), "today": today, "tasks_without_permission": unreadable.len()});
    let mut body = if v.is_empty() && hidden.is_empty() { "No tasks with that filter.".to_string() } else if v.is_empty() { String::new() } else { sources_block_ids(&v) };
    if !hidden.is_empty() {
        if !body.is_empty() {
            body.push('\n');
        }
        let pages: Vec<(String, String)> = hidden.iter().take(30).map(|(id, title, n)| (id.clone(), format!("{} ({n} {})", if title.trim().is_empty() { "Untitled" } else { title }, if *n == 1 { "task" } else { "tasks" }))).collect();
        body.push_str(&hidden_pages_block(tools::T_LIST_TASKS, "There are more tasks with that filter in pages you may not read yet:", &pages));
    }
    Ok(result(meta, body, v))
}

/// `YYYY-MM-DD` → days since 1970-01-01.
pub fn parse_day(s: &str) -> Option<i64> {
    let s = s.trim();
    let s = s.get(..10).unwrap_or(s);
    let mut it = s.split('-');
    let (y, mo, d) = (it.next()?.parse::<i64>().ok()?, it.next()?.parse::<i64>().ok()?, it.next()?.parse::<i64>().ok()?);
    if it.next().is_some() || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || !(1900..=2200).contains(&y) {
        return None;
    }
    let day = days_from_civil(y, mo, d);
    (iso_date(day) == format!("{y:04}-{mo:02}-{d:02}")).then_some(day)
}

fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

fn listar_eventos(store: &Store, m: &serde_json::Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let from = parse_day(arg(m, "from")).ok_or_else(|| "\"from\" must be a YYYY-MM-DD date.".to_string())?;
    let to = match arg(m, "to") {
        "" => from + 7,
        h => parse_day(h).ok_or_else(|| "\"to\" must be a YYYY-MM-DD date.".to_string())?,
    };
    if to < from {
        return Err("\"to\" is before \"from\".".into());
    }
    if to - from > MAX_EVENT_DAYS {
        return Err(format!("The range is too long: at most {MAX_EVENT_DAYS} days."));
    }
    let err = |_| ERR_READ_CALENDAR.to_string();
    let cal_names: HashMap<String, String> = store.cal_calendars().map_err(err)?.into_iter().map(|c| (c.id, c.name)).collect();
    let src_names: HashMap<String, String> = store.cal_sources().map_err(err)?.into_iter().map(|s| (s.id, s.name)).collect();
    // (start key, source)
    let mut found: Vec<((i64, u32), Source)> = Vec::new();
    let mut push = |id: String, calendar: &str, d: &folio_core::calendar::ItemData| {
        for o in expand(d, from, to + 1, ctx.offset_at) {
            let title = if d.title.trim().is_empty() { "(untitled)".to_string() } else { d.title.trim().to_string() };
            let when = if o.all_day {
                if o.last_day() > o.start.day { format!("from {} to {} (all day)", day_en(o.start.day), day_en(o.last_day())) } else { format!("{} (all day)", day_en(o.start.day)) }
            } else if o.end.day == o.start.day {
                format!("{}, {} to {}", day_en(o.start.day), hhmm(o.start.min), hhmm(o.end.min))
            } else {
                format!("from {} at {} to {} at {}", day_en(o.start.day), hhmm(o.start.min), day_en(o.end.day), hhmm(o.end.min))
            };
            let mut lines = vec![format!("Event: {title}"), format!("When: {when}")];
            if !d.location.trim().is_empty() {
                lines.push(format!("Where: {}", d.location.trim()));
            }
            if !calendar.is_empty() {
                lines.push(format!("Calendar: {calendar}"));
            }
            if !d.notes.trim().is_empty() {
                lines.push(format!("Notes: {}", d.notes.trim()));
            }
            found.push((
                (o.start.day, o.start.min),
                Source { n: 0, kind: SourceKind::Event, page_id: None, block_id: None, event_id: Some(id.clone()), title, text: lines.join("\n"), from_open_page: false, attached: false, dates: String::new(), notebook: None },
            ));
        }
    };
    for e in store.cal_events_between(from, to + 1).map_err(err)? {
        let cal = cal_names.get(&e.calendar_id).cloned().unwrap_or_default();
        push(e.id.clone(), &cal, &e.data);
    }
    for (src, item) in store.cal_source_items_between(from, to + 1).map_err(err)? {
        let cal = src_names.get(&src).cloned().unwrap_or_default();
        push(format!("{src}{}{}", folio_store::QUILL_ITEM_SEP, item.external_id), &cal, &item.data);
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.title.cmp(&b.1.title)));
    let total = found.len();
    let v = numbered(found.into_iter().take(MAX_EVENTS).map(|x| x.1).collect());
    let meta = json!({"tool": tools::T_LIST_EVENTS, "from": iso_date(from), "to": iso_date(to), "events": total, "shown": v.len()});
    let body = if v.is_empty() { "No events on those dates.".to_string() } else { sources_block_ids(&v) };
    Ok(result(meta, body, v))
}

pub(crate) const ERR_READ_CALENDAR: &str = "Could not read the calendar.";

/// The error mapper that keeps the cause: the model reads `what` (English), the log gets
/// the real error (a database error: technical, never notebook text) under the English word `op`.
fn failed<E: std::fmt::Debug>(op: &'static str, what: impl FnOnce() -> String) -> impl FnOnce(E) -> String {
    move |e| {
        folio_log::warn("quill: reads: notebook error", &[("op", op.into()), ("error", folio_log::text(format!("{e:?}")))]);
        what()
    }
}

fn recordar(store: &Store, m: &serde_json::Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let q = arg(m, "query");
    if q.is_empty() {
        return Err(missing_arg("query"));
    }
    let limit = arg_n(m, "limit", 8, 20);
    let qv = ctx.embedder.and_then(|e| match crate::retrieve::query_vector(e, q, ctx.cancel) {
        Ok(v) => Some(v),
        Err(err) => {
            if err.kind != folio_llm::ErrorKind::Cancelled {
                folio_log::warn("quill: reads: embedding model failed while recalling, searching by text", &[("kind", folio_log::text(format!("{:?}", err.kind))), ("message", folio_log::text(&err.message)), ("detail", err.detail.as_deref().map(folio_log::text).into())]);
            }
            None
        }
    });
    let found = crate::memory::search(store, qv.as_ref(), q, limit).map_err(failed("read_memory", || "Could not read the memory.".to_string()))?;
    let v = numbered(found.iter().map(crate::memory::to_source).collect());
    let meta = json!({"tool": tools::T_SEARCH_MEMORY, "memories": v.len()});
    let body = if v.is_empty() { "Quill remembers nothing about that.".to_string() } else { sources_block_ids(&v) };
    Ok(result(meta, body, v))
}

#[cfg(test)]
mod cut_tests {
    use super::*;

    #[test]
    fn a_huge_block_is_cut_at_a_line_or_char_boundary() {
        let lines: Vec<String> = (0..2_000).map(|i| format!("[{i}] Hablante 1: ñandú está aquí")).collect();
        let big = lines.join("\n");
        let cut = cut_block(&big, PAGE_CHARS);
        assert!(cut.len() < PAGE_CHARS + 100);
        assert!(cut.contains(CUT_MARK));
        // Cut at a line end: the last kept line is whole.
        let kept = cut.split("\n(cut:").next().unwrap_or("");
        assert!(kept.ends_with("ñandú está aquí"));
        // No line boundary: still never inside a char.
        let one = "é".repeat(PAGE_CHARS);
        let cut = cut_block(&one, PAGE_CHARS);
        assert!(cut.starts_with('é') && cut.contains("(cut:"));
    }
}
