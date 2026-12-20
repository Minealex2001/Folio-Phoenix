//! Change tools added after the first registry (docs/QUILL_ARQUITECTURA.md, «Herramientas»): reorder blocks,
//! turn a block into another text kind, bring a page back from the trash, the page header (description, tags,
//! full width, property values), restore a version, and events of the notebook's own calendars.
//!
//! A child module of [`super`] (`actions.rs`): same plan → apply → undo / redo contract, same helpers. Each tool
//! does what the app's own control does, with the same store call:
//! - «Convertir en» of the editor changes the block's kind and keeps its text (a to-do gets its box).
//! - The trash screen's «Restaurar» (`restore_trashed_page`), only for what the trash lists (a root).
//! - The page header writes `extra` with `set_page_field`; tags live in the «Etiquetas» property once the header
//!   moved them there, else in the old `tags` field (`page_props.rs`).
//! - The history panel's «Restaurar» (`restore_snapshot`, which keeps what there was as a snapshot).
//! - The calendar's event sheet: own events with `cal_put_event` / `cal_delete_event`, a series split with
//!   `folio_core::calendar::series` («Solo este / Este y los siguientes / Todos»). Calendars of accounts are not
//!   changed: the app sends their changes to the server from the calendar screen (`cal_sync`), which a tool
//!   cannot reach, so Quill says to change them there.
//!
//! The previews reuse the card's existing shapes (no new [`Preview`] variant: the app and the MCP glue render
//! every variant): block lists for blocks and versions, «Ahora → Después» ([`Preview::Icon`]) for the header and
//! events, and a move from «Papelera» to the page's place ([`Preview::Move`]) for a restore.

use std::collections::{HashMap, HashSet};

use folio_core::Block;
use folio_core::calendar::date::civil_from_days;
use folio_core::calendar::expand::expand;
use folio_core::calendar::repeat::{Preset, Repeat};
use folio_core::calendar::series::{self, Scope};
use folio_core::calendar::{Calendar, ItemData, OwnEvent, Wall, When};
use folio_store::{BlockChange, Store};
use serde_json::{Map, Value, json};

use super::{
    Applied, BlockChangeKind, BlockPreview, Op, Plan, Preview, Undo, UndoCtx, UndoOutcome, applied, arg, conflict, current_block, db_err, done, find_block,
    has, live_page_title, local_offset, page_live, parent_path, short, snapshot, TEXT_KINDS,
};
use crate::chunk::day_loc;
use crate::read_tools::{block_readable, parse_day, resolve_page};
use crate::tools;

const DAY_MS: i64 = 86_400_000;
/// Block changes a version preview lists (the card shows the first ones and «y N más»).
const MAX_PREVIEW: usize = 200;

/// What a plan of this module gives `actions::plan`: summary, preview, main page, operation.
type Planned = (String, Preview, Option<String>, Op);

pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        tools::T_MOVE_BLOCKS
            | tools::T_SET_BLOCK_TYPE
            | tools::T_RESTORE_PAGE
            | tools::T_SET_PAGE_PROPERTIES
            | tools::T_RESTORE_VERSION
            | tools::T_CREATE_EVENT
            | tools::T_EDIT_EVENT
            | tools::T_DELETE_EVENT
    )
}

pub(super) fn plan(store: &Store, name: &str, m: &Map<String, Value>) -> Result<Planned, String> {
    match name {
        tools::T_MOVE_BLOCKS => plan_move_blocks(store, m),
        tools::T_SET_BLOCK_TYPE => plan_block_kind(store, m),
        tools::T_RESTORE_PAGE => plan_restore_page(store, m),
        tools::T_SET_PAGE_PROPERTIES => plan_page_fields(store, m),
        tools::T_RESTORE_VERSION => plan_restore_version(store, m),
        tools::T_CREATE_EVENT => plan_create_event(store, m),
        tools::T_EDIT_EVENT => plan_edit_event(store, m),
        tools::T_DELETE_EVENT => plan_delete_event(store, m),
        other => Err(format!("\"{}\" is not a change tool.", other)),
    }
}

fn failed<E: std::fmt::Debug>(op: &'static str, what: impl FnOnce() -> String) -> impl FnOnce(E) -> String {
    move |e| {
        folio_log::warn("quill: actions: notebook error", &[("op", op.into()), ("error", folio_log::text(format!("{e:?}")))]);
        what()
    }
}

/// Where moved blocks go.
enum Dest {
    Start,
    End,
    After(String),
}

// ------------------------------------------------------------------ blocks: order

fn ids_arg(m: &Map<String, Value>, key: &str) -> Vec<String> {
    let mut v: Vec<String> = match m.get(key) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        Some(Value::String(s)) => s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        _ => Vec::new(),
    };
    let mut seen = HashSet::new();
    v.retain(|x| seen.insert(x.clone()));
    v
}

fn where_es(prev: Option<&Block>) -> String {
    match prev {
        Some(b) => folio_i18n::tr!("quillcore-actions-dest-after", block = short(&block_readable(b)).as_str()),
        None => folio_i18n::tr!("quillcore-actions-dest-start"),
    }
}

fn plan_move_blocks(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let wanted = ids_arg(m, "blocks");
    if wanted.is_empty() {
        return Err(String::from("Missing \"blocks\" (a list of ids).").into());
    }
    let first = find_block(store, &wanted[0])?;
    let page_id = first.page_id;
    let title = live_page_title(store, &page_id)?;
    let all = store.load_blocks(&page_id).map_err(db_err)?;
    for id in &wanted {
        if !all.iter().any(|b| &b.id == id) {
            find_block(store, id)?;
            return Err(String::from("All the blocks must be on the same page.").into());
        }
    }
    let set: HashSet<&str> = wanted.iter().map(String::as_str).collect();
    // In page order: they keep the order they had.
    let moved: Vec<(usize, &Block)> = all.iter().enumerate().filter(|(_, b)| set.contains(b.id.as_str())).collect();
    let rest: Vec<&Block> = all.iter().filter(|b| !set.contains(b.id.as_str())).collect();
    if rest.is_empty() {
        return Err(String::from("There is no other block left on the page to move them next to.").into());
    }
    let (to_after, dest) = match arg(m, "after") {
        "start" | "principio" => (None, Dest::Start),
        "" | "end" | "final" => (rest.last().map(|b| b.id.clone()), Dest::End),
        a => {
            if set.contains(a) {
                return Err(String::from("\"after\" cannot be one of the blocks being moved.").into());
            }
            let b = rest.iter().find(|b| b.id == a).ok_or_else(|| String::from("\"after\" is not a block of that page (nor \"start\" or \"end\")."))?;
            (Some(b.id.clone()), Dest::After(short(&block_readable(b))))
        }
    };
    // Where they would end up: is it any different?
    let mut order: Vec<&str> = rest.iter().map(|b| b.id.as_str()).collect();
    let at = match &to_after {
        Some(a) => order.iter().position(|x| x == a).map(|i| i + 1).unwrap_or(order.len()),
        None => 0,
    };
    for (k, (_, b)) in moved.iter().enumerate() {
        order.insert(at + k, b.id.as_str());
    }
    if order.iter().zip(all.iter()).all(|(a, b)| *a == b.id) {
        return Err(String::from("The blocks are already there.").into());
    }
    let from: Vec<(Option<String>, Option<String>)> =
        moved.iter().map(|(i, _)| (i.checked_sub(1).map(|j| all[j].id.clone()), all.get(i + 1).map(|x| x.id.clone()))).collect();
    let dest_cap = match &dest {
        Dest::Start => folio_i18n::tr!("quillcore-actions-dest-start"),
        Dest::End => folio_i18n::tr!("quillcore-actions-dest-end"),
        Dest::After(b) => folio_i18n::tr!("quillcore-actions-dest-after", block = b.as_str()),
    };
    let changes = moved
        .iter()
        .map(|(i, b)| {
            let text = block_readable(b);
            BlockPreview {
                change: BlockChangeKind::Changed,
                block_kind: b.kind.clone(),
                before: Some(format!("{}: {text}", where_es(i.checked_sub(1).map(|j| &all[j])))),
                after: Some(format!("{dest_cap}: {text}")),
            }
        })
        .collect();
    let n = moved.len();
    let page = short(&title);
    let place = match &dest {
        Dest::Start => folio_i18n::tr!("quillcore-actions-move-start", page = page.as_str()),
        Dest::End => folio_i18n::tr!("quillcore-actions-move-end", page = page.as_str()),
        Dest::After(b) => folio_i18n::tr!("quillcore-actions-move-after", block = b.as_str(), page = page.as_str()),
    };
    let summary = folio_i18n::tr!("quillcore-actions-move-blocks", count = n, place = place.as_str());
    let preview = Preview::Blocks { page_id: page_id.clone(), page_title: title, changes };
    let ids = moved.iter().map(|(_, b)| b.id.clone()).collect();
    Ok((summary, preview, Some(page_id.clone()), Op::MoveBlocks { page_id, ids, from, to_after }))
}

/// The block before each block of the page, by id.
fn prevs(store: &Store, page_id: &str) -> Result<(Vec<String>, HashMap<String, Option<String>>), String> {
    let all: Vec<String> = store.load_blocks(page_id).map_err(db_err)?.into_iter().map(|b| b.id).collect();
    let map = all.iter().enumerate().map(|(i, id)| (id.clone(), i.checked_sub(1).map(|j| all[j].clone()))).collect();
    Ok((all, map))
}

fn move_err<E: std::fmt::Debug>(e: E) -> String {
    failed("move_blocks", || String::from("Could not move the blocks."))(e)
}

/// Put `ids` one after the other after `after` (`None`: at the start of the page).
fn place_chain(store: &mut Store, page_id: &str, ids: &[String], after: Option<&str>) -> Result<(), String> {
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            store.move_block(page_id, id, Some(&ids[i - 1]), None).map_err(move_err)?;
            continue;
        }
        match after {
            Some(a) => {
                store.move_block(page_id, id, Some(a), None).map_err(move_err)?;
            }
            None => {
                let (all, _) = prevs(store, page_id)?;
                if let Some(first) = all.iter().find(|x| *x != id) {
                    store.move_block(page_id, id, None, Some(first)).map_err(move_err)?;
                }
            }
        }
    }
    Ok(())
}

/// Where Quill put them: the first after `to_after` (or first of the page), each next after the one before.
fn chain_in_place(store: &Store, page_id: &str, ids: &[String], to_after: &Option<String>) -> Result<bool, String> {
    let (_, prev) = prevs(store, page_id)?;
    for (i, id) in ids.iter().enumerate() {
        let want = if i == 0 { to_after.clone() } else { Some(ids[i - 1].clone()) };
        match prev.get(id) {
            Some(p) if *p == want => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

// ------------------------------------------------------------------ blocks: kind

/// (argument, stored kind, id of the name in the .ftl) of the kinds a text block may become.
const KINDS: [(&str, &str, &str); 11] = [
    ("paragraph", "paragraph", "quillcore-actions-kind-paragraph"),
    ("heading1", "h1", "quillcore-actions-kind-h1"),
    ("heading2", "h2", "quillcore-actions-kind-h2"),
    ("heading3", "h3", "quillcore-actions-kind-h3"),
    ("bulleted_list", "bullet", "quillcore-actions-kind-bullet"),
    ("numbered_list", "numbered", "quillcore-actions-kind-numbered"),
    ("checkbox", "todo", "quillcore-actions-kind-todo"),
    ("quote", "quote", "quillcore-actions-kind-quote"),
    ("callout", "callout", "quillcore-actions-kind-callout"),
    ("toggle", "toggle", "quillcore-actions-kind-toggle"),
    ("code", "code", "quillcore-actions-kind-code"),
];

/// A stored kind with its old spellings folded (`heading1` is `h1`, `text` is a paragraph…).
fn canonical(kind: &str) -> &str {
    match kind {
        "text" => "paragraph",
        "heading1" => "h1",
        "heading2" => "h2",
        "heading3" => "h3",
        "bulleted" => "bullet",
        k => k,
    }
}

fn kind_name(kind: &str) -> &'static str {
    let k = canonical(kind);
    KINDS.iter().find(|x| x.1 == k).map(|x| folio_i18n::tr_static(x.2)).unwrap_or(folio_i18n::tr_static!("quillcore-actions-kind-block"))
}

fn plan_block_kind(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let f = find_block(store, arg(m, "block"))?;
    let title = live_page_title(store, &f.page_id)?;
    let want = arg(m, "type").to_lowercase().replace('í', "i").replace('ó', "o").replace(' ', "_");
    let (_, kind, name_id) = KINDS.iter().find(|k| k.0 == want).ok_or_else(|| format!("Unknown type. Use one of: {}.", tools::BLOCK_TYPES.join(", ")))?;
    let name = folio_i18n::tr_static(name_id);
    if f.block.kind == "task" {
        return Err(String::from("That block is a task: it cannot be turned into text.").into());
    }
    if !TEXT_KINDS.contains(&f.block.kind.as_str()) && f.block.kind != "code" {
        return Err(format!("A block of type \"{}\" cannot be converted: only text blocks can.", f.block.kind.as_str()));
    }
    if canonical(&f.block.kind) == *kind {
        return Err(String::from("The block is already of that type.").into());
    }
    let mut after = f.block.clone();
    after.kind = kind.to_string();
    if *kind == "todo" {
        // As the editor: a to-do has its box (unticked if it had none).
        after.checked = Some(f.block.checked.unwrap_or(false));
    }
    let text = block_readable(&f.block);
    let preview = Preview::Blocks {
        page_id: f.page_id.clone(),
        page_title: title.clone(),
        changes: vec![BlockPreview {
            change: BlockChangeKind::Changed,
            block_kind: kind.to_string(),
            before: Some(format!("{} · {text}", kind_name(&f.block.kind))),
            after: Some(format!("{name} · {text}")),
        }],
    };
    let summary = folio_i18n::tr!("quillcore-actions-convert-block", page = short(&title).as_str(), kind = name.to_lowercase().as_str());
    Ok((summary, preview, Some(f.page_id.clone()), Op::EditBlock { page_id: f.page_id, before: f.block, after }))
}

// ------------------------------------------------------------------ trash: restore

fn plan_restore_page(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let page = resolve_page(store, arg(m, "page"), true)?;
    if !page.trashed {
        return Err(String::from("That page is not in the Trash.").into());
    }
    let roots = store.list_trashed_pages().map_err(failed("read_trash", || String::from("Could not read the Trash.")))?;
    let Some(entry) = roots.iter().find(|r| r.id == page.id) else {
        // It went to the trash with a page above it: that one is what the trash lists (and restores).
        let mut cur = page.parent_id.clone();
        let mut seen = HashSet::new();
        while let Some(p) = cur {
            if !seen.insert(p.clone()) {
                break;
            }
            if let Some(r) = roots.iter().find(|r| r.id == p) {
                return Err(format!("That page went to the Trash together with \"{}\" (id: {}): restore that one and both come back.", r.title.as_str(), r.id.as_str()));
            }
            cur = store.quill_page_info(&p).map_err(db_err)?.and_then(|i| i.parent_id);
        }
        return Err(String::from("That page cannot be restored on its own.").into());
    };
    let to = match (&entry.parent_title, &entry.parent_id) {
        (Some(_), Some(p)) => parent_path(store, Some(p))?,
        _ => Vec::new(),
    };
    let summary = if entry.child_count > 0 {
        folio_i18n::tr!("quillcore-actions-restore-with-subpages", page = short(&page.title).as_str(), count = entry.child_count)
    } else {
        folio_i18n::tr!("quillcore-actions-restore", page = short(&page.title).as_str())
    };
    let preview = Preview::Move { page_id: page.id.clone(), page_title: page.title.clone(), from: vec![folio_i18n::tr!("quillcore-actions-trash-name")], to };
    Ok((summary, preview, Some(page.id.clone()), Op::RestorePage { page_id: page.id }))
}

fn live_subtree_is(store: &Store, page_id: &str, ids: &[String]) -> Result<bool, String> {
    let now: HashSet<String> = store.quill_live_subtree(page_id).map_err(db_err)?.into_iter().collect();
    Ok(now == ids.iter().cloned().collect::<HashSet<_>>())
}

// ------------------------------------------------------------------ page header

/// What `set_page_field` stores for a value (the store's own normalising: blank description, no tags, `false`
/// flags and no properties are no key at all).
fn normalised(key: &str, v: Option<Value>) -> Option<Value> {
    match (key, v) {
        (_, None | Some(Value::Null)) => None,
        ("description", Some(Value::String(s))) => Some(s.trim().to_string()).filter(|s| !s.is_empty()).map(Value::String),
        ("isFolder" | "fullWidth" | "propsCollapsed" | "locked", Some(Value::Bool(false))) => None,
        ("tags", Some(Value::Array(a))) => {
            let mut seen = Vec::<String>::new();
            for t in a.into_iter().filter_map(|t| t.as_str().map(|s| s.trim().to_string())) {
                if !t.is_empty() && !seen.contains(&t) {
                    seen.push(t);
                }
            }
            (!seen.is_empty()).then(|| Value::Array(seen.into_iter().map(Value::String).collect()))
        }
        ("properties", Some(Value::Array(a))) if a.is_empty() => None,
        (_, v) => v,
    }
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => Vec::new(),
    }
}

fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

/// A property value as the header shows it (for the card).
fn prop_display(p: &Map<String, Value>) -> String {
    let ty = p.get("type").and_then(Value::as_str).unwrap_or("text");
    match (ty, p.get("value")) {
        (_, None | Some(Value::Null)) => "—".into(),
        ("checkbox", Some(v)) => if v.as_bool().unwrap_or(false) { folio_i18n::tr!("common-yes") } else { folio_i18n::tr!("common-no") },
        ("multi_select", Some(v)) => {
            let l = str_list(Some(v));
            if l.is_empty() { "—".into() } else { l.join(", ") }
        }
        ("date", Some(v)) => match v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)) {
            Some(ms) => {
                let (y, mo, d) = civil_from_days((ms + local_offset(ms)).div_euclid(DAY_MS));
                format!("{y:04}-{mo:02}-{d:02}")
            }
            None => "—".into(),
        },
        (_, Some(Value::String(s))) => if s.trim().is_empty() { "—".into() } else { s.clone() },
        (_, Some(v)) => v.to_string(),
    }
}

/// The value the header would store for `text` typed into a property of type `ty` (options grow like the
/// header's «Buscar o crear una opción»; a status keeps its own options). `Ok(None)`: no value.
fn prop_value(p: &mut Map<String, Value>, text: &str) -> Result<Option<Value>, String> {
    let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let ty = p.get("type").and_then(Value::as_str).unwrap_or("text").to_string();
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let mut options = str_list(p.get("options"));
    let v = match ty.as_str() {
        "number" => {
            let n: f64 = text.replace(',', ".").parse().map_err(|_| format!("\"{}\" is a number.", name.as_str()))?;
            serde_json::Number::from_f64(n).map(Value::Number).ok_or_else(|| format!("\"{}\" is a number.", name.as_str()))?
        }
        "checkbox" => match fold(text).as_str() {
            "yes" | "sí" | "si" | "true" | "1" | "checked" | "marcada" => Value::Bool(true),
            "no" | "false" | "0" | "unchecked" | "desmarcada" => Value::Bool(false),
            _ => return Err(format!("\"{}\" is a checkbox: yes or no.", name.as_str())),
        },
        "date" => {
            let day = parse_day(text).ok_or_else(|| format!("\"{}\" is a date: YYYY-MM-DD.", name.as_str()))?;
            // Local midnight, as the header's calendar stores it.
            let ms = day * DAY_MS;
            Value::from(ms - local_offset(ms - local_offset(ms)))
        }
        "status" => {
            if options.is_empty() {
                options = folio_store::default_status();
            }
            let o = options.iter().find(|o| fold(o) == fold(text)).or_else(|| options.iter().zip(folio_store::DEFAULT_STATUS).find(|(_, es)| fold(es) == fold(text)).map(|(o, _)| o)).ok_or_else(|| format!("\"{}\" can only be: {}.", name.as_str(), options.join(", ")))?;
            Value::String(o.clone())
        }
        "select" => {
            let o = match options.iter().find(|o| fold(o) == fold(text)) {
                Some(o) => o.clone(),
                None => {
                    options.push(text.to_string());
                    text.to_string()
                }
            };
            p.insert("options".into(), json!(options));
            Value::String(o)
        }
        "multi_select" => {
            let mut chosen = Vec::<String>::new();
            for t in text.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                let o = match options.iter().find(|o| fold(o) == fold(t)) {
                    Some(o) => o.clone(),
                    None => {
                        options.push(t.to_string());
                        t.to_string()
                    }
                };
                if !chosen.contains(&o) {
                    chosen.push(o);
                }
            }
            p.insert("options".into(), json!(options));
            if chosen.is_empty() {
                return Ok(None);
            }
            json!(chosen)
        }
        _ => Value::String(text.to_string()),
    };
    Ok(Some(v))
}

fn plan_page_fields(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let page = resolve_page(store, arg(m, "page"), false)?;
    let meta = store.page_meta(&page.id).map_err(db_err)?.ok_or_else(|| String::from("That page no longer exists."))?;
    let extra = meta.extra;
    let mut new: Map<String, Value> = extra.clone();
    // (label, before, after) lines of the card
    let mut rows: Vec<(String, String, String)> = Vec::new();

    if has(m, "description") {
        let d = arg(m, "description");
        let old = extra.get("description").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if d != old {
            rows.push((folio_i18n::tr!("quillcore-actions-field-description"), if old.is_empty() { "—".into() } else { old }, if d.is_empty() { "—".into() } else { d.to_string() }));
            new.insert("description".into(), Value::String(d.to_string()));
        }
    }

    let mut props: Vec<Map<String, Value>> = extra.get("properties").and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_object().cloned()).collect()).unwrap_or_default();
    let mut props_changed = false;

    let add = str_list(m.get("add_tags"));
    let remove: Vec<String> = str_list(m.get("remove_tags")).iter().map(|t| fold(t)).collect();
    if !add.is_empty() || !remove.is_empty() {
        // The header moves the old `tags` into the «Etiquetas» property; until then they stay in `tags`.
        let in_prop = props.iter().position(|p| p.get("id").and_then(Value::as_str) == Some("tags"));
        let old: Vec<String> = match in_prop {
            Some(i) => str_list(props[i].get("value")),
            None => str_list(extra.get("tags")),
        };
        let mut tags: Vec<String> = old.iter().filter(|t| !remove.contains(&fold(t))).cloned().collect();
        for t in add {
            if !tags.iter().any(|x| fold(x) == fold(&t)) {
                tags.push(t);
            }
        }
        if tags != old {
            let show = |v: &[String]| if v.is_empty() { "—".to_string() } else { v.join(", ") };
            rows.push((folio_i18n::tr!("quillcore-actions-field-tags"), show(&old), show(&tags)));
            match in_prop {
                Some(i) => {
                    let p = &mut props[i];
                    let mut options = str_list(p.get("options"));
                    for t in &tags {
                        if !options.contains(t) {
                            options.push(t.clone());
                        }
                    }
                    p.insert("options".into(), json!(options));
                    if tags.is_empty() {
                        p.remove("value");
                    } else {
                        p.insert("value".into(), json!(tags));
                    }
                    props_changed = true;
                }
                None => {
                    new.insert("tags".into(), json!(tags));
                }
            }
        }
    }

    if let Some(Value::Array(list)) = m.get("properties") {
        for item in list {
            let name = item.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
            let text = match item.get("value") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Bool(b)) => if *b { "yes".into() } else { "no".into() },
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            if name.is_empty() {
                return Err(String::from("Each property needs its \"name\"."));
            }
            let Some(i) = props.iter().position(|p| p.get("name").and_then(Value::as_str).is_some_and(|n| fold(n) == fold(name))) else {
                let names: Vec<&str> = props.iter().filter_map(|p| p.get("name").and_then(Value::as_str)).collect();
                return Err(if names.is_empty() {
                    String::from("This page has no properties; the user creates them in its header.").into()
                } else {
                    format!("The page has no property \"{}\". It has: {}.", name, names.join(", "))
                });
            };
            let before = prop_display(&props[i]);
            let p = &mut props[i];
            let v = prop_value(p, &text)?;
            match v {
                Some(v) => {
                    p.insert("value".into(), v);
                }
                None => {
                    p.remove("value");
                }
            }
            let after = prop_display(p);
            let label = p.get("name").and_then(Value::as_str).unwrap_or(name).to_string();
            if before != after {
                rows.push((label, before, after));
            }
            props_changed = true;
        }
    }
    if props_changed {
        new.insert("properties".into(), Value::Array(props.into_iter().map(Value::Object).collect()));
    }

    if let Some(w) = m.get("full_width").and_then(Value::as_bool) {
        let old = extra.get("fullWidth").and_then(Value::as_bool).unwrap_or(false);
        if w != old {
            let yn = |b: bool| if b { folio_i18n::tr!("common-yes") } else { folio_i18n::tr!("common-no") };
            rows.push((folio_i18n::tr!("quillcore-actions-field-width"), yn(old), yn(w)));
            new.insert("fullWidth".into(), Value::Bool(w));
        }
    }

    let mut before = Vec::new();
    let mut after = Vec::new();
    for key in ["description", "tags", "properties", "fullWidth"] {
        let a = normalised(key, extra.get(key).cloned());
        let b = normalised(key, new.get(key).cloned());
        if a != b {
            before.push((key.to_string(), a));
            after.push((key.to_string(), b));
        }
    }
    if before.is_empty() || rows.is_empty() {
        let asked = ["description", "add_tags", "remove_tags", "properties", "full_width"].iter().any(|k| has(m, k));
        return Err(if asked { String::from("The page is already like that.").into() } else { String::from("You did not say what to change (description, add_tags, remove_tags, properties or full_width).").into() });
    }
    let lines = |pick: fn(&(String, String, String)) -> &String| rows.iter().map(|r| format!("{}: {}", r.0, pick(r))).collect::<Vec<_>>().join("\n");
    let preview = Preview::Icon { page_id: page.id.clone(), page_title: page.title.clone(), before: Some(lines(|r| &r.1)), after: Some(lines(|r| &r.2)) };
    let what: Vec<String> = rows.iter().map(|r| r.0.to_lowercase()).collect();
    let summary = folio_i18n::tr!("quillcore-actions-change-fields", what = what.join(", ").as_str(), page = short(&page.title).as_str());
    Ok((summary, preview, Some(page.id.clone()), Op::PageFields { page_id: page.id, before, after }))
}

/// Every key has the value given (`None`: absent).
fn fields_are(store: &Store, page_id: &str, fields: &[(String, Option<Value>)]) -> Result<bool, String> {
    let Some(meta) = store.page_meta(page_id).map_err(db_err)? else { return Ok(false) };
    if meta.trashed_at.is_some() {
        return Ok(false);
    }
    Ok(fields.iter().all(|(k, v)| normalised(k, meta.extra.get(k).cloned()) == *v))
}

fn set_fields(store: &mut Store, page_id: &str, fields: &[(String, Option<Value>)]) -> Result<(), String> {
    for (k, v) in fields {
        match store.set_page_field(page_id, k, v.clone()) {
            Ok(true) => {}
            Ok(false) => return Err(String::from("That page no longer exists.").into()),
            Err(e) => return Err(failed("page_field", || String::from("Could not change the page header."))(e)),
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ history: restore a version

/// «16 de diciembre de 2026 a las 10:05» of a UTC instant, in the user's zone.
fn when_es(ms: i64) -> String {
    let local = ms + local_offset(ms);
    let min = local.rem_euclid(DAY_MS) / 60_000;
    crate::chunk::day_at_loc(local.div_euclid(DAY_MS), min as u32)
}

/// The page is as the snapshot (its blocks, title, icon and header; its place is not part of a version).
fn page_is_version(store: &Store, version: i64) -> Result<bool, String> {
    let d = store.diff_snapshot_to_current(version).map_err(db_err)?;
    Ok(d.changes.is_empty() && d.meta_fields.iter().all(|f| *f == "parent_id"))
}

fn plan_restore_version(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let version = m
        .get("version")
        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches("version").trim_start_matches("versión").trim().parse().ok())))
        .ok_or_else(|| String::from("Missing \"version\" (the id page_history gives)."))?;
    let info = store.snapshot_info(version).map_err(db_err)?.ok_or_else(|| String::from("That version does not exist. See the available ones with page_history."))?;
    let title = live_page_title(store, &info.page_id)?;
    let diff = store.diff_snapshot_to_current(version).map_err(db_err)?;
    if diff.changes.is_empty() && diff.meta_fields.iter().all(|f| *f == "parent_id") {
        return Err(String::from("The page is already as in that version.").into());
    }
    let mut changes = Vec::new();
    if diff.meta_fields.contains(&"title") {
        changes.push(BlockPreview { change: BlockChangeKind::Changed, block_kind: "title".into(), before: Some(title.clone()), after: Some(info.title.clone()) });
    }
    // The diff goes from the version to now: restoring goes the other way.
    for c in &diff.changes {
        if changes.len() >= MAX_PREVIEW {
            break;
        }
        match c {
            BlockChange::Added { block, .. } => changes.push(BlockPreview { change: BlockChangeKind::Removed, block_kind: block.kind.clone(), before: Some(block_readable(block)), after: None }),
            BlockChange::Removed { block, .. } => changes.push(BlockPreview { change: BlockChangeKind::Added, block_kind: block.kind.clone(), before: None, after: Some(block_readable(block)) }),
            BlockChange::Changed { before, after, .. } => changes.push(BlockPreview {
                change: BlockChangeKind::Changed,
                block_kind: before.kind.clone(),
                before: Some(block_readable(after)),
                after: Some(block_readable(before)),
            }),
            BlockChange::Moved { .. } => {}
        }
    }
    let summary = folio_i18n::tr!("quillcore-actions-restore-version", page = short(&title).as_str(), when = when_es(info.created_at_ms).as_str());
    let preview = Preview::Blocks { page_id: info.page_id.clone(), page_title: title, changes };
    Ok((summary, preview, Some(info.page_id.clone()), Op::RestoreVersion { page_id: info.page_id, version }))
}

// ------------------------------------------------------------------ calendar

const ACCOUNT_REFUSAL: &str = "That calendar belongs to an account or a subscription: Quill cannot change it yet (changes to accounts \
are sent by Folio's Calendar). Tell the user to change it in Calendar. Quill can change the notebook's own calendars.";

/// A moment of the same kind as `like` at the local `wall` time (as the event sheet keeps the kind of time).
fn when_like(like: When, wall: Wall) -> When {
    match like {
        When::Date(_) => When::Date(wall.day),
        When::Floating(_) => When::Floating(wall),
        When::Instant(_) => {
            let ms = wall.to_ms();
            let guess = ms - local_offset(ms);
            When::Instant(ms - local_offset(guess))
        }
    }
}

fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

fn parse_hm(s: &str, what: &str) -> Result<u32, String> {
    let bad = || format!("\"{}\" must be a time in HH:MM format.", what);
    let (h, mi) = s.trim().split_once(':').ok_or_else(bad)?;
    let (h, mi): (u32, u32) = (h.trim().parse().map_err(|_| bad())?, mi.trim().parse().map_err(|_| bad())?);
    if h > 23 || mi > 59 {
        return Err(bad());
    }
    Ok(h * 60 + mi)
}

fn day_arg(m: &Map<String, Value>, k: &str) -> Result<Option<i64>, String> {
    match arg(m, k) {
        "" => Ok(None),
        v => parse_day(v).map(Some).ok_or_else(|| format!("\"{}\" must be a date in YYYY-MM-DD format.", k)),
    }
}

/// An event in a few lines for the card (title, when, where, repetition, calendar).
fn event_text(d: &ItemData, calendar: &str) -> String {
    let s = d.start.to_wall(&local_offset);
    let mut lines = vec![if d.title.trim().is_empty() { folio_i18n::tr!("quillcore-actions-untitled-event") } else { d.title.trim().to_string() }];
    let when = if d.all_day() {
        let last = d.end.map(|e| e.to_wall(&local_offset).day - 1).unwrap_or(s.day).max(s.day);
        if last > s.day { folio_i18n::tr!("quillcore-actions-ev-days", from = day_loc(s.day).as_str(), to = day_loc(last).as_str()) } else { folio_i18n::tr!("quillcore-actions-ev-all-day", day = day_loc(s.day).as_str()) }
    } else {
        match d.end.map(|e| e.to_wall(&local_offset)) {
            Some(e) if e.day == s.day => folio_i18n::tr!("quillcore-actions-ev-same-day", day = day_loc(s.day).as_str(), from = hhmm(s.min).as_str(), to = hhmm(e.min).as_str()),
            Some(e) => folio_i18n::tr!("quillcore-actions-ev-span", from_day = day_loc(s.day).as_str(), from = hhmm(s.min).as_str(), to_day = day_loc(e.day).as_str(), to = hhmm(e.min).as_str()),
            None => folio_i18n::tr!("quillcore-actions-ev-at", day = day_loc(s.day).as_str(), time = hhmm(s.min).as_str()),
        }
    };
    lines.push(when);
    if let Some(r) = &d.rrule {
        lines.push(Repeat::from_rrule(r, s.day).map(|r| r.summary(s.day)).unwrap_or_else(|| folio_i18n::tr!("quillcore-actions-ev-repeats")));
    }
    if !d.location.trim().is_empty() {
        lines.push(folio_i18n::tr!("quillcore-actions-ev-where", value = d.location.trim()));
    }
    if !calendar.is_empty() {
        lines.push(folio_i18n::tr!("quillcore-actions-ev-calendar", value = calendar));
    }
    lines.join("\n")
}

fn is_account_item(store: &Store, id: &str) -> Result<bool, String> {
    if let Some((src, ext)) = id.split_once(folio_store::QUILL_ITEM_SEP) {
        return Ok(store.cal_source_item(src, ext).map_err(db_err)?.is_some());
    }
    Ok(false)
}

/// An own calendar named by id or name; an account's calendar is refused. Empty: the first visible one (as the
/// sheet's default).
fn own_calendar(store: &Store, name: &str) -> Result<Calendar, String> {
    let cals = store.cal_calendars().map_err(db_err)?;
    let name = name.trim();
    if name.is_empty() {
        return cals.iter().find(|c| c.visible).or(cals.first()).cloned().ok_or_else(|| String::from("The notebook has no calendars of its own: the user can create one in Calendar.").into());
    }
    if let Some(c) = cals.iter().find(|c| c.id == name) {
        return Ok(c.clone());
    }
    let by_name: Vec<&Calendar> = cals.iter().filter(|c| fold(&c.name) == fold(name)).collect();
    match by_name.len() {
        1 => return Ok(by_name[0].clone()),
        n if n > 1 => return Err(String::from("Several calendars have that name: use its id (list_calendars).").into()),
        _ => {}
    }
    let sources = store.cal_sources().map_err(db_err)?;
    if sources.iter().any(|s| s.id == name || fold(&s.name) == fold(name)) {
        return Err(ACCOUNT_REFUSAL.into());
    }
    Err(String::from("That calendar does not exist. See them with list_calendars.").into())
}

fn calendar_name(store: &Store, id: &str) -> Result<String, String> {
    Ok(store.cal_calendars().map_err(db_err)?.into_iter().find(|c| c.id == id).map(|c| c.name).unwrap_or_default())
}

fn new_event_id() -> String {
    folio_core::database::new_id("ev")
}

fn plan_create_event(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let title = arg(m, "title");
    if title.is_empty() {
        return Err(crate::read_tools::missing_arg("title"));
    }
    let day = day_arg(m, "date")?.ok_or(String::from("Missing \"date\" (YYYY-MM-DD)."))?;
    let cal = own_calendar(store, arg(m, "calendar"))?;
    let (start, end) = match (arg(m, "start_time"), arg(m, "end_time")) {
        ("", "") => {
            let last = day_arg(m, "end_date")?.unwrap_or(day);
            if last < day {
                return Err(String::from("\"end_date\" is before \"date\"."));
            }
            (When::Date(day), Some(When::Date(last + 1)))
        }
        ("", _) => return Err(String::from("\"end_time\" needs \"start_time\".").into()),
        (hi, hf) => {
            if !arg(m, "end_date").is_empty() {
                return Err(String::from("\"end_date\" is only for all-day events (no times).").into());
            }
            let s = Wall::new(day, parse_hm(hi, "start_time")?);
            let e = if hf.is_empty() {
                s.plus_minutes(60)
            } else {
                let e = Wall::new(day, parse_hm(hf, "end_time")?);
                if e <= s {
                    return Err(String::from("\"end_time\" must be after \"start_time\".").into());
                }
                e
            };
            (When::Floating(s), Some(When::Floating(e)))
        }
    };
    let mut d = ItemData::new(title, start, end);
    d.location = arg(m, "location").to_string();
    d.notes = m.get("notes").and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    d.rrule = match arg(m, "repeat") {
        "" | "none" | "no" => None,
        "daily" => Preset::Daily.rrule(day),
        "weekdays" => Preset::Weekdays.rrule(day),
        "weekly" => Preset::Weekly.rrule(day),
        "monthly" => Preset::MonthlyDay.rrule(day),
        "yearly" => Preset::Yearly.rrule(day),
        other => return Err(format!("\"repeat\" cannot be \"{}\": use {}.", other, tools::REPEATS.join(", "))),
    };
    let ev = OwnEvent { id: new_event_id(), calendar_id: cal.id.clone(), data: d };
    let preview = Preview::Icon { page_id: ev.id.clone(), page_title: cal.name.clone(), before: Some(folio_i18n::tr!("quillcore-actions-ev-absent")), after: Some(event_text(&ev.data, &cal.name)) };
    let summary = folio_i18n::tr!("quillcore-actions-create-event", title = short(title).as_str(), calendar = short(&cal.name).as_str());
    Ok((summary, preview, None, Op::Events { ids: vec![ev.id.clone()], before: vec![None], after: vec![Some(ev)] }))
}

/// The own event a call names (accounts' events are refused).
fn own_event(store: &Store, m: &Map<String, Value>) -> Result<OwnEvent, String> {
    let id = arg(m, "event");
    if id.is_empty() {
        return Err(String::from("Missing \"event\" (the event=… attribute from list_events).").into());
    }
    match store.cal_get_event(id).map_err(db_err)? {
        Some(e) => Ok(e),
        None if is_account_item(store, id)? => Err(ACCOUNT_REFUSAL.into()),
        None => Err(String::from("That event does not exist. Look it up with list_events to get its id.").into()),
    }
}

/// The scope a call gives for an event (`None`: it does not repeat, so the whole event) and the occurrence it
/// names. A series never guesses: without «alcance» it asks for it.
fn scope_of(ev: &OwnEvent, m: &Map<String, Value>) -> Result<(Scope, Option<folio_core::calendar::expand::Occurrence>), String> {
    if ev.data.rrule.is_none() {
        return Ok((Scope::All, None));
    }
    let scope = match arg(m, "scope") {
        "series" => Scope::All,
        "this_one" => Scope::One,
        "this_and_following" => Scope::Following,
        "" => return Err(String::from("That event repeats: give \"scope\" (series, this_one or this_and_following) and, unless it is the series, \"occurrence\" with the day of that occurrence.")),
        other => return Err(format!("\"scope\" cannot be \"{}\": use {}.", other, tools::EVENT_SCOPES.join(", "))),
    };
    if scope == Scope::All {
        return Ok((scope, None));
    }
    let day = day_arg(m, "occurrence")?.ok_or(String::from("That \"scope\" needs \"occurrence\": the day of the occurrence, YYYY-MM-DD."))?;
    let occ = expand(&ev.data, day, day + 1, &local_offset).into_iter().find(|o| o.start.day == day).ok_or_else(|| format!("That event does not repeat on {}.", crate::chunk::day_loc(day)))?;
    Ok((scope, Some(occ)))
}

fn scope_es(scope: Scope) -> &'static str {
    match scope {
        Scope::One => folio_i18n::tr_static!("quillcore-actions-scope-one"),
        Scope::Following => folio_i18n::tr_static!("quillcore-actions-scope-following"),
        Scope::All => "",
    }
}

fn plan_edit_event(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let ev = own_event(store, m)?;
    let (scope, occ) = scope_of(&ev, m)?;
    let master = &ev.data;
    // What the change applies to: the event (or the series), or that one occurrence.
    let base = match occ {
        Some(o) => {
            let mut d = master.clone();
            d.start = when_like(master.start, o.start);
            d.end = Some(when_like(master.end.unwrap_or(master.start), o.end));
            d
        }
        None => master.clone(),
    };
    let mut d = base.clone();
    let t = arg(m, "title");
    if !t.is_empty() {
        d.title = t.to_string();
    }
    if has(m, "location") {
        d.location = arg(m, "location").to_string();
    }
    if has(m, "notes") {
        d.notes = arg(m, "notes").to_string();
    }
    let day = day_arg(m, "date")?;
    let (hi, hf) = (arg(m, "start_time"), arg(m, "end_time"));
    let all_day = m.get("all_day").and_then(Value::as_bool);
    let s = base.start.to_wall(&local_offset);
    if all_day == Some(true) {
        if !hi.is_empty() || !hf.is_empty() {
            return Err(String::from("An all-day event has no times: remove start_time and end_time.").into());
        }
        let span = if base.all_day() { base.end.map(|e| (e.to_wall(&local_offset).day - s.day).max(1)).unwrap_or(1) } else { 1 };
        let start = day.unwrap_or(s.day);
        d.start = When::Date(start);
        d.end = Some(When::Date(start + span));
    } else if !hi.is_empty() || (all_day == Some(false)) || (!base.all_day() && (!hf.is_empty() || day.is_some())) {
        if base.all_day() && hi.is_empty() {
            return Err(String::from("To give an all-day event times you need \"start_time\".").into());
        }
        let new_day = day.unwrap_or(s.day);
        let start_min = if hi.is_empty() { s.min } else { parse_hm(hi, "start_time")? };
        let start = Wall::new(new_day, start_min);
        let old_len = if base.all_day() { None } else { base.end.map(|e| e.to_wall(&local_offset).minutes_since(s)) };
        let end = if !hf.is_empty() {
            let e = Wall::new(new_day, parse_hm(hf, "end_time")?);
            if e <= start {
                return Err(String::from("\"end_time\" must be after \"start_time\".").into());
            }
            Some(e)
        } else if base.all_day() {
            Some(start.plus_minutes(60))
        } else {
            old_len.map(|l| start.plus_minutes(l))
        };
        let like = if base.all_day() { When::Floating(start) } else { base.start };
        d.start = when_like(like, start);
        d.end = end.map(|e| when_like(like, e));
    } else if let Some(nd) = day {
        // All day, moved: the same number of days.
        let span = base.end.map(|e| (e.to_wall(&local_offset).day - s.day).max(1)).unwrap_or(1);
        d.start = When::Date(nd);
        d.end = Some(When::Date(nd + span));
    }
    let cal = match arg(m, "calendar") {
        "" => None,
        c => Some(own_calendar(store, c)?),
    };
    let cal_id = cal.as_ref().map(|c| c.id.clone()).unwrap_or_else(|| ev.calendar_id.clone());
    if d == base && cal_id == ev.calendar_id {
        return Err(String::from("The event is already like that.").into());
    }
    let mut ids = vec![ev.id.clone()];
    let mut before = vec![Some(ev.clone())];
    let mut after = Vec::new();
    match occ {
        Some(o) => {
            let edit = series::edit_occurrence(master, o.start, &d, scope, &local_offset);
            // As the sheet: the calendar goes with the change (the whole series, or the new event).
            let master_cal = if scope == Scope::All { cal_id.clone() } else { ev.calendar_id.clone() };
            after.push(edit.master.map(|data| OwnEvent { id: ev.id.clone(), calendar_id: master_cal, data }));
            if let Some(data) = edit.extra {
                let id = new_event_id();
                ids.push(id.clone());
                before.push(None);
                after.push(Some(OwnEvent { id, calendar_id: cal_id.clone(), data }));
            }
        }
        None => after.push(Some(OwnEvent { id: ev.id.clone(), calendar_id: cal_id.clone(), data: d.clone() })),
    }
    let from_name = calendar_name(store, &ev.calendar_id)?;
    let to_name = cal.map(|c| c.name).unwrap_or_else(|| from_name.clone());
    let preview = Preview::Icon {
        page_id: ev.id.clone(),
        page_title: from_name,
        before: Some(event_text(&base, &calendar_name(store, &ev.calendar_id)?)),
        after: Some(format!("{}{}", event_text(&d, &to_name), if scope == Scope::All { "" } else { scope_es(scope) })),
    };
    let summary = folio_i18n::tr!("quillcore-actions-edit-event", title = short(&base.title).as_str(), scope = scope_es(scope));
    Ok((summary, preview, None, Op::Events { ids, before, after }))
}

fn plan_delete_event(store: &Store, m: &Map<String, Value>) -> Result<Planned, String> {
    let ev = own_event(store, m)?;
    let (scope, occ) = scope_of(&ev, m)?;
    let after = match occ {
        Some(o) => series::delete_occurrence(&ev.data, o.start, scope, &local_offset).master.map(|data| OwnEvent { data, ..ev.clone() }),
        None => None,
    };
    let shown = match occ {
        Some(o) => {
            let mut d = ev.data.clone();
            d.start = when_like(ev.data.start, o.start);
            d.end = Some(when_like(ev.data.end.unwrap_or(ev.data.start), o.end));
            if scope == Scope::One {
                d.rrule = None;
            }
            d
        }
        None => ev.data.clone(),
    };
    let name = calendar_name(store, &ev.calendar_id)?;
    let preview = Preview::Icon {
        page_id: ev.id.clone(),
        page_title: name.clone(),
        before: Some(format!("{}{}", event_text(&shown, &name), scope_es(scope))),
        after: Some(folio_i18n::tr!("quillcore-actions-ev-deleted")),
    };
    let summary = folio_i18n::tr!("quillcore-actions-delete-event", title = short(&ev.data.title).as_str(), scope = scope_es(scope));
    Ok((summary, preview, None, Op::Events { ids: vec![ev.id.clone()], before: vec![Some(ev)], after: vec![after] }))
}

/// Every id is as given (`None`: absent).
fn events_are(store: &Store, ids: &[String], want: &[Option<OwnEvent>]) -> Result<bool, String> {
    for (id, w) in ids.iter().zip(want) {
        if store.cal_get_event(id).map_err(db_err)? != *w {
            return Ok(false);
        }
    }
    Ok(true)
}

fn set_events(store: &mut Store, ids: &[String], to: &[Option<OwnEvent>]) -> Result<(), String> {
    for (id, e) in ids.iter().zip(to) {
        let r = match e {
            Some(e) => store.cal_put_event(e),
            None => store.cal_delete_event(id).map(|_| ()),
        };
        r.map_err(failed("write_event", || String::from("Could not save the event.")))?;
    }
    Ok(())
}

// ------------------------------------------------------------------ apply

pub(super) fn apply(store: &mut Store, plan: &Plan) -> Result<Applied, String> {
    match &plan.op {
        Op::MoveBlocks { page_id, ids, from, to_after } => {
            live_page_title(store, page_id)?;
            for id in ids {
                match current_block(store, id)? {
                    Some(_) if store.find_block(id).map_err(db_err)?.is_some_and(|(p, _)| p == *page_id) => {}
                    _ => return Err(String::from("One of the blocks is no longer on the page: read it again.").into()),
                }
            }
            if let Some(a) = to_after {
                if current_block(store, a)?.is_none() {
                    return Err(String::from("The reference block no longer exists.").into());
                }
            }
            let snap = snapshot(store, page_id, &plan.summary)?;
            place_chain(store, page_id, ids, to_after.as_deref())?;
            let undo = Undo::MovedBlocks { page_id: page_id.clone(), ids: ids.clone(), from: from.clone(), to_after: to_after.clone() };
            Ok(applied(plan, undo, snap, Some(page_id.clone()), json!({"moved_blocks": ids.len()})))
        }
        Op::RestorePage { page_id } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if p.trashed => {}
                Some(_) => return Err(String::from("That page is no longer in the Trash.").into()),
                None => return Err(String::from("That page no longer exists.").into()),
            }
            let r = store.restore_trashed_page(page_id).map_err(failed("restore_page", || String::from("Could not take the page out of the Trash.")))?;
            let undo = Undo::Restored { page_id: page_id.clone(), ids: r.ids.clone() };
            Ok(applied(plan, undo, None, Some(page_id.clone()), json!({"pages": r.ids.len(), "to_root": r.to_root, "inside": r.parent_id})))
        }
        Op::PageFields { page_id, before, after } => {
            if !fields_are(store, page_id, before)? {
                return Err(String::from("The page header changed in the meantime: try again.").into());
            }
            let snap = snapshot(store, page_id, &plan.summary)?;
            set_fields(store, page_id, after)?;
            let undo = Undo::PageFields { page_id: page_id.clone(), before: before.clone(), after: after.clone() };
            Ok(applied(plan, undo, snap, Some(page_id.clone()), json!({})))
        }
        Op::RestoreVersion { page_id, version } => {
            live_page_title(store, page_id)?;
            let r = store.restore_snapshot(*version).map_err(failed("restore_version", || String::from("Could not restore the version.")))?;
            let undo = Undo::RestoredVersion { page_id: page_id.clone(), version: *version, before: r.before.id };
            // The snapshot of what there was is the store's own (as the history panel's «Restaurar»).
            Ok(applied(plan, undo, Some(r.before.id), Some(page_id.clone()), json!({"version": version, "before": r.before.id})))
        }
        Op::Events { ids, before, after } => {
            if !events_are(store, ids, before)? {
                return Err(String::from("The event changed in the meantime: look at it again with list_events.").into());
            }
            set_events(store, ids, after)?;
            let undo = Undo::Events { ids: ids.clone(), before: before.clone(), after: after.clone() };
            let kept: Vec<&String> = ids.iter().zip(after).filter(|(_, e)| e.is_some()).map(|(i, _)| i).collect();
            Ok(applied(plan, undo, None, None, json!({"events": kept})))
        }
        _ => Err(String::from("That is not a change of this part.").into()),
    }
}

// ------------------------------------------------------------------ undo / redo

/// Put moved blocks back where they were, in their order (a block's previous one may be one put back before).
fn put_back(store: &mut Store, page_id: &str, ids: &[String], from: &[(Option<String>, Option<String>)]) -> Result<(), String> {
    for (i, id) in ids.iter().enumerate() {
        let (all, _) = prevs(store, page_id)?;
        let here = |x: &String| all.contains(x);
        let (prev, next) = from.get(i).cloned().unwrap_or((None, None));
        match (&prev, &next) {
            (Some(p), _) if here(p) => {
                store.move_block(page_id, id, Some(p), None).map_err(move_err)?;
            }
            (None, _) => {
                if let Some(first) = all.iter().find(|x| *x != id) {
                    store.move_block(page_id, id, None, Some(first)).map_err(move_err)?;
                }
            }
            (_, Some(n)) if here(n) && !ids[i + 1..].contains(n) => {
                store.move_block(page_id, id, None, Some(n)).map_err(move_err)?;
            }
            _ => {
                if let Some(last) = all.iter().rev().find(|x| *x != id) {
                    store.move_block(page_id, id, Some(last), None).map_err(move_err)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn undo(store: &mut Store, u: &Undo, ctx: &UndoCtx) -> Result<UndoOutcome, String> {
    match u {
        Undo::MovedBlocks { page_id, ids, from, to_after } => {
            if !page_live(store, page_id)? || !chain_in_place(store, page_id, ids, to_after)? {
                return conflict(ctx, Some(page_id));
            }
            put_back(store, page_id, ids, from)?;
            done(u)
        }
        Undo::Restored { page_id, ids } => {
            if !page_live(store, page_id)? || !live_subtree_is(store, page_id, ids)? {
                return conflict(ctx, Some(page_id));
            }
            store.trash_page(page_id).map_err(db_err)?;
            done(u)
        }
        Undo::PageFields { page_id, before, after } => {
            if !fields_are(store, page_id, after)? {
                return conflict(ctx, Some(page_id));
            }
            set_fields(store, page_id, before)?;
            done(u)
        }
        Undo::RestoredVersion { page_id, version, before } => {
            if !page_live(store, page_id)? || !page_is_version(store, *version)? {
                return conflict(ctx, Some(page_id));
            }
            store.restore_snapshot(*before).map_err(failed("restore_version", || String::from("Could not restore the version.")))?;
            done(u)
        }
        Undo::Events { ids, before, after } => {
            if !events_are(store, ids, after)? {
                return conflict(ctx, None);
            }
            set_events(store, ids, before)?;
            done(u)
        }
        _ => Ok(UndoOutcome::NotUndoable),
    }
}

pub(super) fn redo(store: &mut Store, u: &Undo, ctx: &UndoCtx) -> Result<UndoOutcome, String> {
    match u {
        Undo::MovedBlocks { page_id, ids, from, to_after } => {
            let (_, prev) = prevs(store, page_id)?;
            let back = ids.iter().zip(from).all(|(id, (p, _))| prev.get(id) == Some(p));
            let anchor_ok = to_after.as_ref().is_none_or(|a| prev.contains_key(a));
            if !page_live(store, page_id)? || !back || !anchor_ok {
                return conflict(ctx, Some(page_id));
            }
            place_chain(store, page_id, ids, to_after.as_deref())?;
            done(u)
        }
        Undo::Restored { page_id, .. } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if p.trashed => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            store.restore_trashed_page(page_id).map_err(db_err)?;
            done(u)
        }
        Undo::PageFields { page_id, before, after } => {
            if !fields_are(store, page_id, before)? {
                return conflict(ctx, Some(page_id));
            }
            set_fields(store, page_id, after)?;
            done(u)
        }
        Undo::RestoredVersion { page_id, version, before } => {
            if !page_live(store, page_id)? || !page_is_version(store, *before)? {
                return conflict(ctx, Some(page_id));
            }
            store.restore_snapshot(*version).map_err(failed("restore_version", || String::from("Could not restore the version.")))?;
            done(u)
        }
        Undo::Events { ids, before, after } => {
            if !events_are(store, ids, before)? {
                return conflict(ctx, None);
            }
            set_events(store, ids, after)?;
            done(u)
        }
        _ => Ok(UndoOutcome::NotUndoable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_and_kinds() {
        assert_eq!(parse_hm("09:30", "h"), Ok(570));
        assert!(parse_hm("25:00", "h").is_err() && parse_hm("9", "h").is_err());
        assert_eq!(canonical("heading2"), "h2");
        assert_eq!(kind_name("bulleted"), "Lista");
        assert_eq!(KINDS.iter().map(|k| k.0).collect::<Vec<_>>(), tools::BLOCK_TYPES.to_vec());
    }

    #[test]
    fn header_values_are_normalised_like_the_store() {
        assert_eq!(normalised("description", Some(json!("  "))), None);
        assert_eq!(normalised("tags", Some(json!(["a", " a", "", "b"]))), Some(json!(["a", "b"])));
        assert_eq!(normalised("fullWidth", Some(json!(false))), None);
        let mut p: Map<String, Value> = serde_json::from_value(json!({"id": "s", "name": "Estado", "type": "status"})).unwrap();
        assert_eq!(prop_value(&mut p, "en curso").unwrap(), Some(json!("En curso")));
        assert!(prop_value(&mut p, "raro").is_err());
        let mut p: Map<String, Value> = serde_json::from_value(json!({"id": "m", "name": "Plataformas", "type": "multi_select", "options": ["Windows"]})).unwrap();
        assert_eq!(prop_value(&mut p, "windows, Linux").unwrap(), Some(json!(["Windows", "Linux"])));
        assert_eq!(p["options"], json!(["Windows", "Linux"]));
    }
}
