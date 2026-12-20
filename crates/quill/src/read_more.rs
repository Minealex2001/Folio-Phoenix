//! Read tools added after the first registry (owned by the «more tools» work; see docs/QUILL_ARQUITECTURA.md,
//! «Herramientas»): `list_trash`, `page_links`, `page_history` and `list_calendars`.
//! [`crate::read_tools::run_read`] sends here every read tool it does not know itself.
//!
//! Like the other reads they never ask and never change anything, and the notebook text they return (titles,
//! labels) goes inside `<data>`. What they write is for the model only, so it is in English. Titles and ids of pages may be shown to anyone; what a page holds (its links,
//! the labels of its versions) only when [`ReadCtx`] lets the caller read that page.

use std::collections::HashSet;

use folio_store::{SnapshotReason, Store, TargetState};
use serde_json::{Map, Value, json};

use crate::agent::ToolOutcome;
use crate::chunk::day_en;
use crate::prompt::data_block;
use crate::read_tools::{ReadCtx, arg, arg_n, resolve_page, result};
use crate::tools;

const DAY_MS: i64 = 86_400_000;

/// Links listed per direction in one `page_links` call.
pub const MAX_LINKS: usize = 200;

/// This module runs the read tool `name`.
pub fn handles(name: &str) -> bool {
    matches!(name, tools::T_LIST_TRASH | tools::T_PAGE_LINKS | tools::T_PAGE_HISTORY | tools::T_LIST_CALENDARS)
}

/// Run one of the tools [`handles`] says yes to.
pub fn run(store: &Store, name: &str, m: &Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    match name {
        tools::T_LIST_TRASH => list_trash(store, ctx),
        tools::T_PAGE_LINKS => page_links(store, m, ctx),
        tools::T_PAGE_HISTORY => page_history(store, m, ctx),
        tools::T_LIST_CALENDARS => list_calendars(store),
        _ => Err(format!("There is no tool called \"{}\".", name)),
    }
}

/// The pages such a call reads by name (an MCP host asks before reading one outside its list).
pub fn pages_targeted(store: &Store, name: &str, m: &Map<String, Value>) -> Vec<String> {
    match name {
        tools::T_PAGE_LINKS | tools::T_PAGE_HISTORY => {
            let p = arg(m, "page");
            if p.is_empty() { Vec::new() } else { resolve_page(store, p, false).map(|p| vec![p.id]).unwrap_or_default() }
        }
        _ => Vec::new(),
    }
}

fn failed<E: std::fmt::Debug>(op: &'static str, what: impl FnOnce() -> String) -> impl FnOnce(E) -> String {
    move |e| {
        folio_log::warn("quill: reads: notebook error", &[("op", op.into()), ("error", folio_log::text(format!("{e:?}")))]);
        what()
    }
}

/// «Wednesday, December 16, 2026 at 10:05» of a UTC instant, in the user's zone.
pub(crate) fn when_en(ms: i64, ctx: &ReadCtx) -> String {
    let local = ms + (ctx.offset_at)(ms);
    let day = local.div_euclid(DAY_MS);
    let min = local.rem_euclid(DAY_MS) / 60_000;
    format!("{} at {:02}:{:02}", day_en(day), min / 60, min % 60)
}

fn icon(e: &Option<String>) -> String {
    e.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(|e| format!("{e} ")).unwrap_or_default()
}

fn title_or(t: &str) -> &str {
    if t.trim().is_empty() { "Untitled" } else { t }
}

fn list_trash(store: &Store, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let trashed = store.list_trashed_pages().map_err(failed("read_trash", || String::from("Could not read the Trash.")))?;
    let mut lines = Vec::new();
    for p in &trashed {
        let mut line = format!("- {}{} (id: {})", icon(&p.emoji), title_or(&p.title), p.id);
        if let Some(ms) = p.trashed_at_ms {
            line.push_str(&format!(" · trashed on {}", when_en(ms, ctx)));
        }
        if p.child_count > 0 {
            line.push_str(&format!(" · with {} {}", p.child_count, if p.child_count == 1 { "subpage" } else { "subpages" }));
        }
        match &p.parent_title {
            Some(t) => line.push_str(&format!(" · would come back inside \"{}\"", title_or(t))),
            None if p.parent_id.is_some() => line.push_str(" · would come back at the root (its parent page is gone)"),
            None => {}
        }
        lines.push(line);
    }
    let text = if lines.is_empty() { "(the Trash is empty)".to_string() } else { lines.join("\n") };
    let body = data_block(tools::T_LIST_TRASH, &text);
    Ok(result(json!({"tool": tools::T_LIST_TRASH, "pages": trashed.len()}), body, Vec::new()))
}

fn page_links(store: &Store, m: &Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let page = resolve_page(store, arg(m, "page"), false)?;
    if !ctx.readable(Some(&page.id)) {
        return Err(String::from("You are not allowed to read that page.").into());
    }
    let back = store.backlinks(&page.id, MAX_LINKS).map_err(failed("read_links", || String::from("Could not read the links.")))?;
    let out = store.outgoing(&page.id).map_err(failed("read_links", || String::from("Could not read the links.")))?;
    let mut lines = vec![format!("Pages that link to \"{}\":", title_or(&page.title))];
    if back.is_empty() {
        lines.push("(none)".into());
    }
    for g in &back {
        let n = g.links.len();
        let times = if n == 1 { String::new() } else { format!(" · {n} links") };
        let trash = if g.trashed { " · in the Trash" } else { "" };
        lines.push(format!("- {}{} (id: {}){times}{trash}", icon(&g.emoji), title_or(&g.title), g.page_id));
    }
    lines.push(format!("Pages that \"{}\" links to:", title_or(&page.title)));
    let mut seen = HashSet::new();
    let mut targets = 0usize;
    for l in &out {
        if !seen.insert(l.target.clone()) {
            continue;
        }
        targets += 1;
        let line = match (l.state, &l.title) {
            (TargetState::Missing, _) | (_, None) => format!("- (a page that no longer exists, id: {})", l.target),
            (TargetState::Trashed, Some(t)) => format!("- {}{} (id: {}) · in the Trash", icon(&l.emoji), title_or(t), l.target),
            (TargetState::Live, Some(t)) => format!("- {}{} (id: {})", icon(&l.emoji), title_or(t), l.target),
        };
        lines.push(line);
    }
    if targets == 0 {
        lines.push("(none)".into());
    }
    let meta = json!({"tool": tools::T_PAGE_LINKS, "page": page.id, "linked_from": back.len(), "links_to": targets});
    Ok(result(meta, data_block(tools::T_PAGE_LINKS, &lines.join("\n")), Vec::new()))
}

fn reason_en(r: SnapshotReason) -> &'static str {
    match r {
        SnapshotReason::Manual => "saved by hand",
        SnapshotReason::Auto => "automatic",
        SnapshotReason::BeforeRestore => "before restoring another version",
        SnapshotReason::Quill => "before a change by Quill or another app",
    }
}

fn page_history(store: &Store, m: &Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let page = resolve_page(store, arg(m, "page"), false)?;
    if !ctx.readable(Some(&page.id)) {
        return Err(String::from("You are not allowed to read that page.").into());
    }
    let limit = arg_n(m, "limit", 20, 50);
    let mut snaps = store.list_snapshots(&page.id).map_err(failed("read_history", || String::from("Could not read the history.")))?;
    snaps.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms).then(b.id.cmp(&a.id)));
    let total = snaps.len();
    let mut lines = Vec::new();
    for s in snaps.iter().take(limit) {
        let mut line = format!("- version {} · {} · {} · {} {}", s.id, when_en(s.created_at_ms, ctx), reason_en(s.reason), s.n_blocks, if s.n_blocks == 1 { "block" } else { "blocks" });
        if let Some(l) = s.label.as_deref().map(str::trim).filter(|l| !l.is_empty() && *l != "before restore") {
            line.push_str(&format!(" · \"{l}\""));
        }
        if s.title != page.title {
            line.push_str(&format!(" · then called \"{}\"", title_or(&s.title)));
        }
        if s.pinned {
            line.push_str(" · pinned");
        }
        lines.push(line);
    }
    let text = if lines.is_empty() { "(this page has no saved versions)".to_string() } else { lines.join("\n") };
    let body = data_block(tools::T_PAGE_HISTORY, &text);
    Ok(result(json!({"tool": tools::T_PAGE_HISTORY, "page": page.id, "versions": total, "shown": lines.len()}), body, Vec::new()))
}

/// The provider of a calendar source, for the model.
fn provider_en(p: &str) -> &str {
    match p {
        "ics" => "subscription",
        "caldav" => "CalDAV account",
        "icloud" => "iCloud account",
        "microsoft" => "Microsoft account",
        "google" => "Google account",
        "system" => "system calendar",
        other => other,
    }
}

fn list_calendars(store: &Store) -> Result<ToolOutcome, String> {
    let cals = store.cal_calendars().map_err(failed("read_calendars", || String::from("Could not read the calendar.")))?;
    let sources = store.cal_sources().map_err(failed("read_calendars", || String::from("Could not read the calendar.")))?;
    let mut lines = vec!["The notebook's own calendars (Quill can create, change and delete their events):".to_string()];
    if cals.is_empty() {
        lines.push("(none: the user can create one in Calendar)".into());
    }
    for c in &cals {
        lines.push(format!("- {} (id: {}){}", title_or(&c.name), c.id, if c.visible { "" } else { " · hidden" }));
    }
    if !sources.is_empty() {
        lines.push("Calendars of accounts and subscriptions (Quill only reads them; changes are made in Calendar):".into());
        for s in &sources {
            lines.push(format!("- {} (id: {}) · {}{}", title_or(&s.name), s.id, provider_en(&s.provider), if s.visible { "" } else { " · hidden" }));
        }
    }
    let meta = json!({"tool": tools::T_LIST_CALENDARS, "own": cals.len(), "from_accounts": sources.len()});
    Ok(result(meta, data_block(tools::T_LIST_CALENDARS, &lines.join("\n")), Vec::new()))
}
