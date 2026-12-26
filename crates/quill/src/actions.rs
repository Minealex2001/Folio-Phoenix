//! The change tools of the registry: plan → (the user allows) → apply → undo / redo.
//!
//! - [`plan`] checks the arguments, resolves pages and blocks, and builds the [`Preview`] the permission card
//!   shows (block differences, before → after, the exact list of pages for a deletion) plus a one-line
//!   summary. Nothing is written.
//! - [`apply`] takes a page history snapshot first (reason `quill`, label «Quill: <resumen>»), makes the change
//!   and returns what undoes it ([`Undo`], stored as JSON in `quill_changes.undo`).
//! - [`undo`] applies the inverse only if what Quill wrote is still as Quill left it (block text and fields, the
//!   title, the place, the icon); otherwise it changes nothing and answers [`UndoOutcome::Conflict`] so the app
//!   offers «Ver historial». [`redo`] is the same check the other way.
//! - Deleting for ever has no undo ([`Undo::None`]). Moving to the trash is undone by restoring. Creating a page
//!   is undone by moving it to the trash.
//! - `cambiar_apariencia` is the app's to apply: Quill validates it and returns the [`AppearanceChange`].
//!
//! New blocks come as simple Markdown ([`markdown_blocks`]). Tasks are `task` blocks (the old app's JSON,
//! version 4) or to-dos (`todo` blocks with `checked`).

use std::collections::HashSet;
use std::sync::OnceLock;

use folio_core::Block;
use folio_core::calendar::OwnEvent;
use folio_llm::ToolCall;
use folio_store::{SnapshotReason, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::agent::object_args;
use crate::read_tools::{block_readable, parse_day, resolve_page};
use crate::tools::{self, AccentChoice, Action, AppearanceChange, ThemeChoice, TitleFontChoice};

/// What a plan or an undo needs besides the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanCtx {
    /// The appearance the app has now (every field set).
    pub appearance: AppearanceChange,
}

/// What an undo or redo needs besides the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UndoCtx {
    /// The snapshot taken before the change (from its `quill_changes` row), for «Ver historial».
    pub snapshot_id: Option<i64>,
    /// The appearance the app has now.
    pub appearance: AppearanceChange,
}

#[path = "actions_more.rs"]
mod more;

// ------------------------------------------------------------------ local time

static LOCAL_OFFSET: OnceLock<fn(i64) -> i64> = OnceLock::new();

/// The local zone's UTC offset (ms) at a UTC instant (ms), for the calendar tools (events at a wall time, an
/// occurrence of a series) and dates of page properties. The app sets it once at start; without it, UTC.
pub fn set_local_offset(f: fn(i64) -> i64) {
    let _ = LOCAL_OFFSET.set(f);
}

pub(crate) fn local_offset(utc_ms: i64) -> i64 {
    LOCAL_OFFSET.get().map(|f| f(utc_ms)).unwrap_or(0)
}

// ------------------------------------------------------------------ types

/// A block with where it was (to put it back): the block before and after it at the time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacedBlock {
    pub prev: Option<String>,
    pub next: Option<String>,
    pub block: Block,
}

/// The resolved change, ready to apply.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Insert `blocks` after the block `after` (`None`: at the end).
    AddBlocks { page_id: String, after: Option<String>, blocks: Vec<Block> },
    EditBlock { page_id: String, before: Block, after: Block },
    DeleteBlocks { page_id: String, blocks: Vec<PlacedBlock> },
    CreatePage { parent: Option<String>, title: String, icon: Option<String>, blocks: Vec<Block>, folder: bool },
    /// A copy of a page, without those under it.
    Duplicate { page_id: String, title: String },
    Rename { page_id: String, before: String, after: String },
    Move { page_id: String, from_parent: Option<String>, from_after: Option<String>, to_parent: Option<String>, to_after: Option<String> },
    Icon { page_id: String, before: Option<String>, after: Option<String> },
    Trash { page_id: String, ids: Vec<String> },
    /// `trashed`: the page is already in the trash (else it is trashed and then purged).
    DeleteForever { page_id: String, ids: Vec<String>, trashed: bool },
    EmptyTrash { ids: Vec<String> },
    Appearance { before: AppearanceChange, after: AppearanceChange },
    /// Reorder blocks of one page: `ids` (in page order) go, in that order, after `to_after` (`None`: at the start).
    /// `from` is where each was: (previous block, next block).
    MoveBlocks { page_id: String, ids: Vec<String>, from: Vec<(Option<String>, Option<String>)>, to_after: Option<String> },
    /// Bring a page (a root of the trash) back.
    RestorePage { page_id: String },
    /// Page header fields (`folio_store::PAGE_FIELDS`): each key with its value before and after (`None`: absent).
    PageFields { page_id: String, before: Vec<(String, Option<Value>)>, after: Vec<(String, Option<Value>)> },
    /// Restore a page to one of its history snapshots.
    RestoreVersion { page_id: String, version: i64 },
    /// Own calendar events: each id as it is now (`before`) and as it will be (`after`); `None`: absent.
    Events { ids: Vec<String>, before: Vec<Option<OwnEvent>>, after: Vec<Option<OwnEvent>> },
}

/// One block in a preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockPreview {
    pub change: BlockChangeKind,
    /// The block type (`paragraph`, `h1`, `task`…).
    pub block_kind: String,
    /// Readable text before (removed / changed).
    pub before: Option<String>,
    /// Readable text after (added / changed).
    pub after: Option<String>,
}

/// A page in a list (deletions): its title and the titles of its ancestors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLine {
    pub id: String,
    pub title: String,
    pub path: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingPreview {
    pub label: &'static str,
    pub before: String,
    pub after: String,
}

/// What the permission card shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    /// Differences in a page.
    Blocks { page_id: String, page_title: String, changes: Vec<BlockPreview> },
    /// A new page: its title, icon, where (titles of the parent's path; empty = the root) and its blocks.
    NewPage { title: String, icon: Option<String>, parent_path: Vec<String>, blocks: Vec<BlockPreview> },
    Rename { page_id: String, before: String, after: String },
    /// Paths of the parent before and after (empty = the root).
    Move { page_id: String, page_title: String, from: Vec<String>, to: Vec<String> },
    Icon { page_id: String, page_title: String, before: Option<String>, after: Option<String> },
    /// The exact pages a trash or delete touches. `forever`: they cannot come back.
    Pages { pages: Vec<PageLine>, forever: bool },
    Settings(Vec<SettingPreview>),
}

/// A change ready to be shown and applied.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub tool: String,
    pub action: Action,
    /// One line in the interface language («Añadir 3 bloques a «Lanzamiento»»).
    pub summary: String,
    pub preview: Preview,
    /// The main page touched (none for emptying the trash, appearance).
    pub page_id: Option<String>,
    /// False for deleting for ever: the card says it cannot be undone.
    pub undoable: bool,
    pub op: Op,
}

/// How to undo (and redo) one change. Stored as JSON in `quill_changes.undo`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Undo {
    /// Cannot be undone (deleted for ever).
    None,
    AddedBlocks { page_id: String, blocks: Vec<PlacedBlock> },
    EditedBlock { page_id: String, before: Block, after: Block },
    DeletedBlocks { page_id: String, blocks: Vec<PlacedBlock> },
    CreatedPage { page_id: String, title: String, blocks: Vec<Block> },
    Renamed { page_id: String, before: String, after: String },
    Moved { page_id: String, from_parent: Option<String>, from_after: Option<String>, to_parent: Option<String>, to_after: Option<String> },
    Icon { page_id: String, before: Option<String>, after: Option<String> },
    Trashed { page_id: String },
    Appearance { before: AppearanceChange, after: AppearanceChange },
    MovedBlocks { page_id: String, ids: Vec<String>, from: Vec<(Option<String>, Option<String>)>, to_after: Option<String> },
    /// Brought back from the trash, with the pages that came back with it.
    Restored { page_id: String, ids: Vec<String> },
    PageFields { page_id: String, before: Vec<(String, Option<Value>)>, after: Vec<(String, Option<Value>)> },
    /// Restored to snapshot `version`; `before` is the snapshot the store took of what there was.
    RestoredVersion { page_id: String, version: i64, before: i64 },
    Events { ids: Vec<String>, before: Vec<Option<OwnEvent>>, after: Vec<Option<OwnEvent>> },
}

impl Undo {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{\"kind\":\"none\"}".into())
    }
    pub fn from_json(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
    pub fn is_none(&self) -> bool {
        matches!(self, Undo::None)
    }
    /// The page to reload after undoing or redoing.
    pub fn page_id(&self) -> Option<&str> {
        match self {
            Undo::None | Undo::Appearance { .. } | Undo::Events { .. } => None,
            Undo::AddedBlocks { page_id, .. }
            | Undo::EditedBlock { page_id, .. }
            | Undo::DeletedBlocks { page_id, .. }
            | Undo::CreatedPage { page_id, .. }
            | Undo::Renamed { page_id, .. }
            | Undo::Moved { page_id, .. }
            | Undo::Icon { page_id, .. }
            | Undo::Trashed { page_id }
            | Undo::MovedBlocks { page_id, .. }
            | Undo::Restored { page_id, .. }
            | Undo::PageFields { page_id, .. }
            | Undo::RestoredVersion { page_id, .. } => Some(page_id),
        }
    }
    /// Undoing or redoing it changes the page tree (titles, icons, places, pages).
    pub fn tree_changed(&self) -> bool {
        // Header fields (full width) and a restored version (its title, icon) show in the tree too.
        matches!(
            self,
            Undo::CreatedPage { .. }
                | Undo::Renamed { .. }
                | Undo::Moved { .. }
                | Undo::Icon { .. }
                | Undo::Trashed { .. }
                | Undo::Restored { .. }
                | Undo::PageFields { .. }
                | Undo::RestoredVersion { .. }
        )
    }
}

/// What [`apply`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub undo: Undo,
    /// The page history snapshot taken just before.
    pub snapshot_id: Option<i64>,
    pub page_id: Option<String>,
    pub summary: String,
    /// The tree must be reloaded (a title, icon, place or page changed).
    pub tree_changed: bool,
    /// `cambiar_apariencia`: what the app must apply now.
    pub appearance: Option<AppearanceChange>,
    /// What the model reads (ids, no notebook text).
    pub for_model: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UndoOutcome {
    Done { page_id: Option<String>, tree_changed: bool },
    /// It changed after Quill touched it: nothing was done. Offer «Ver historial» on this snapshot.
    Conflict { snapshot_id: Option<i64>, page_id: Option<String> },
    /// The app applies this appearance.
    Appearance(AppearanceChange),
    /// Deleted for ever.
    NotUndoable,
}

// ------------------------------------------------------------------ Markdown

/// Markdown from the model (or an MCP client) → Folio blocks, with the Markdown importer's reader
/// ([`folio_interop::markdown_to_blocks`]): headings, lists, to-dos, quotes and callouts, tables, fenced code
/// (Mermaid and equations as their blocks), dividers and paragraphs. Folio's block text is inline Markdown.
pub fn markdown_blocks(md: &str) -> Vec<Block> {
    folio_interop::markdown_to_blocks(md)
}

fn blk(kind: &str, text: impl Into<String>, depth: u32) -> Block {
    Block { id: String::new(), kind: kind.into(), text: text.into(), depth, checked: None, extra: Map::new() }
}

// ------------------------------------------------------------------ helpers

fn arg<'a>(m: &'a Map<String, Value>, k: &str) -> &'a str {
    m.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("")
}

fn has(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).is_some_and(|v| !v.is_null())
}

fn short(s: &str) -> String {
    let s = s.trim();
    let mut out: String = s.chars().take(48).collect();
    if s.chars().count() > 48 {
        out.push('…');
    }
    folio_i18n::pick(format!("«{out}»"), format!("“{out}”"))
}

fn db_err<T: std::fmt::Debug>(e: T) -> String {
    folio_log::warn("quill: actions: notebook error", &[("op", "read_write".into()), ("error", folio_log::text(format!("{e:?}")))]);
    String::from("Could not read or write the notebook.").into()
}
/// The error mapper that keeps the cause: the model (or the user) reads `what` (in the interface language), the log gets
/// the real error (a database error: technical, never notebook text) under the English word `op`.
fn failed<E: std::fmt::Debug>(op: &'static str, what: impl FnOnce() -> String) -> impl FnOnce(E) -> String {
    move |e| {
        folio_log::warn("quill: actions: notebook error", &[("op", op.into()), ("error", folio_log::text(format!("{e:?}")))]);
        what()
    }
}


/// A block and its page.
struct Found {
    page_id: String,
    block: Block,
}

fn find_block(store: &Store, id: &str) -> Result<Found, String> {
    let (page_id, _) = store.find_block(id.trim()).map_err(db_err)?.ok_or_else(|| format!("Block {} does not exist. Read the page to see the ids.", id))?;
    let blocks = store.load_blocks(&page_id).map_err(db_err)?;
    let i = blocks.iter().position(|b| b.id == id.trim()).ok_or_else(|| String::from("That block does not exist."))?;
    Ok(Found { page_id, block: blocks[i].clone() })
}

fn current_block(store: &Store, id: &str) -> Result<Option<Block>, String> {
    let Some((page, _)) = store.find_block(id).map_err(db_err)? else { return Ok(None) };
    Ok(store.load_blocks(&page).map_err(db_err)?.into_iter().find(|b| b.id == id))
}

/// Same content (id aside).
fn same(a: &Block, b: &Block) -> bool {
    a.kind == b.kind && a.text == b.text && a.depth == b.depth && a.checked == b.checked && a.extra == b.extra
}

fn live_page_title(store: &Store, page_id: &str) -> Result<String, String> {
    match store.quill_page_info(page_id).map_err(db_err)? {
        Some(p) if !p.trashed => Ok(p.title),
        Some(_) => Err(String::from("That page is in the Trash.").into()),
        None => Err(String::from("That page no longer exists.").into()),
    }
}

fn parent_path(store: &Store, parent: Option<&str>) -> Result<Vec<String>, String> {
    match parent {
        Some(p) => store.quill_page_path(p).map_err(db_err),
        None => Ok(Vec::new()),
    }
}

fn page_line(store: &Store, id: &str) -> Result<PageLine, String> {
    let mut path = store.quill_page_path(id).map_err(db_err)?;
    let title = path.pop().unwrap_or_default();
    Ok(PageLine { id: id.to_string(), title, path })
}

fn added(b: &Block) -> BlockPreview {
    BlockPreview { change: BlockChangeKind::Added, block_kind: b.kind.clone(), before: None, after: Some(block_readable(b)) }
}

fn removed(b: &Block) -> BlockPreview {
    BlockPreview { change: BlockChangeKind::Removed, block_kind: b.kind.clone(), before: Some(block_readable(b)), after: None }
}

const TEXT_KINDS: [&str; 15] =
    ["paragraph", "text", "h1", "h2", "h3", "heading1", "heading2", "heading3", "bullet", "bulleted", "numbered", "todo", "quote", "callout", "toggle"];

fn priority_name(s: &str) -> Result<Option<&'static str>, String> {
    Ok(Some(match s {
        "urgent" | "urgente" => "highest",
        "high" | "alta" => "high",
        "medium" | "media" => "medium",
        "low" | "baja" => "low",
        "lowest" | "muy_baja" | "muy baja" => "lowest",
        "none" | "ninguna" | "" => return Ok(None),
        _ => return Err(format!("Unknown priority. Use one of: {}.", tools::PRIORITIES.join(", "))),
    }))
}

fn due_arg(m: &Map<String, Value>) -> Result<Option<String>, String> {
    let v = arg(m, "due");
    if v.is_empty() {
        return Ok(None);
    }
    let d = parse_day(v).ok_or_else(|| String::from("\"due\" must be a date in YYYY-MM-DD format."))?;
    Ok(Some(folio_store::queries::iso_date(d)))
}

/// Default Kanban columns follow the status (as the app's `task_block`): (status, plain id, prefixed id).
const DEFAULT_COLUMNS: [(&str, &str, &str); 3] = [("todo", "todo", "col_todo"), ("in_progress", "in_progress", "col_doing"), ("done", "done", "col_done")];

fn set_status(m: &mut Map<String, Value>, status: &str) {
    m.insert("status".into(), Value::from(status));
    let col = m.get("columnId").and_then(Value::as_str).map(str::to_string);
    if let Some(col) = col {
        if let Some(prefixed) = DEFAULT_COLUMNS.iter().find(|(_, a, b)| *a == col || *b == col).map(|(_, _, b)| *b == col) {
            if let Some((_, a, b)) = DEFAULT_COLUMNS.iter().find(|(s, _, _)| *s == status) {
                m.insert("columnId".into(), Value::from(if prefixed { *b } else { *a }));
            }
        }
    }
}

// ------------------------------------------------------------------ plan

/// Check a change call and build what the card shows. `Err` is an English message for the model.
pub fn plan(store: &Store, call: &ToolCall, ctx: &PlanCtx) -> Result<Plan, String> {
    // Old (Spanish) tool and argument names still work: a stored or scripted call may use them.
    let call = &tools::normalized(call);
    let p = plan_inner(store, call, ctx)?;
    refuse_if_locked(store, &p)?;
    Ok(p)
}

/// A locked page (`locked` in its meta) is read-only for Quill and MCP too: every change that names a page is refused here
/// (and again in `apply`, in case it was locked while the card waited for an answer).
fn refuse_if_locked(store: &Store, plan: &Plan) -> Result<(), String> {
    let Some(id) = &plan.page_id else { return Ok(()) };
    if store.page_locked(id).map_err(db_err)? {
        let title = live_page_title(store, id).unwrap_or_default();
        return Err(format!("The page {} is locked: the user has to unlock it before it can be changed.", short(&title)));
    }
    Ok(())
}

fn plan_inner(store: &Store, call: &ToolCall, ctx: &PlanCtx) -> Result<Plan, String> {
    let def = tools::find(&call.name).ok_or_else(|| format!("There is no tool called \"{}\".", call.name.as_str()))?;
    let action = def.action.ok_or_else(|| format!("\"{}\" only reads: no permission is needed.", call.name.as_str()))?;
    let m = object_args(call)?;
    let mk = |summary: String, preview: Preview, page_id: Option<String>, op: Op| Plan {
        tool: call.name.clone(),
        action,
        summary,
        preview,
        page_id,
        undoable: action != Action::DeleteForever,
        op,
    };
    match call.name.as_str() {
        tools::T_ADD_BLOCKS => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let blocks = markdown_blocks(m.get("markdown").and_then(Value::as_str).unwrap_or(""));
            if blocks.is_empty() {
                return Err(String::from("\"markdown\" is empty: there is nothing to add.").into());
            }
            if blocks.len() > 200 {
                return Err(String::from("Too many blocks at once (200 at most).").into());
            }
            let after = match arg(m, "after") {
                "" => None,
                a => {
                    let f = find_block(store, a)?;
                    if f.page_id != page.id {
                        return Err(String::from("\"after\" is a block of another page.").into());
                    }
                    Some(f.block.id)
                }
            };
            let n = blocks.len();
            let summary = folio_i18n::tr!("quillcore-actions-add-blocks", count = n, page = short(&page.title).as_str());
            let preview = Preview::Blocks { page_id: page.id.clone(), page_title: page.title.clone(), changes: blocks.iter().map(added).collect() };
            Ok(mk(summary, preview, Some(page.id.clone()), Op::AddBlocks { page_id: page.id, after, blocks }))
        }
        tools::T_EDIT_BLOCK => {
            let f = find_block(store, arg(m, "block"))?;
            let title = live_page_title(store, &f.page_id)?;
            if f.block.kind == "task" {
                return Err(String::from("That block is a task: use update_task.").into());
            }
            if !TEXT_KINDS.contains(&f.block.kind.as_str()) && f.block.kind != "code" {
                return Err(format!("A block of type \"{}\" cannot be edited as text.", f.block.kind.as_str()));
            }
            let Some(text) = m.get("text").and_then(Value::as_str) else { return Err(crate::read_tools::missing_arg("text")) };
            let mut text = text.trim_end().to_string();
            if f.block.kind != "code" {
                text = text.trim().to_string();
                // Models often repeat the Markdown marker of the block type.
                let markers: &[&str] = match f.block.kind.as_str() {
                    "h1" | "heading1" => &["# "],
                    "h2" | "heading2" => &["## "],
                    "h3" | "heading3" => &["### "],
                    "bullet" | "bulleted" => &["- ", "* "],
                    "todo" => &["- [ ] ", "- [x] ", "[ ] ", "[x] "],
                    "quote" => &["> "],
                    _ => &[],
                };
                if let Some(t) = markers.iter().find_map(|mk| text.strip_prefix(mk)) {
                    text = t.trim().to_string();
                }
            }
            if text == f.block.text {
                return Err(String::from("The block already has that text.").into());
            }
            let mut after = f.block.clone();
            after.text = text;
            let preview = Preview::Blocks {
                page_id: f.page_id.clone(),
                page_title: title.clone(),
                changes: vec![BlockPreview {
                    change: BlockChangeKind::Changed,
                    block_kind: f.block.kind.clone(),
                    before: Some(block_readable(&f.block)),
                    after: Some(block_readable(&after)),
                }],
            };
            Ok(mk(folio_i18n::tr!("quillcore-actions-edit-block", page = short(&title).as_str()), preview, Some(f.page_id.clone()), Op::EditBlock { page_id: f.page_id, before: f.block, after }))
        }
        tools::T_DELETE_BLOCKS => {
            let ids: Vec<String> = match m.get("blocks") {
                Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                Some(Value::String(s)) => s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                _ => Vec::new(),
            };
            if ids.is_empty() {
                return Err(String::from("Missing \"blocks\" (a list of ids).").into());
            }
            let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
            let first = find_block(store, &ids[0])?;
            let title = live_page_title(store, &first.page_id)?;
            let all = store.load_blocks(&first.page_id).map_err(db_err)?;
            for id in &ids {
                if !all.iter().any(|b| &b.id == id) {
                    let f = find_block(store, id)?;
                    if f.page_id != first.page_id {
                        return Err(String::from("All the blocks must be on the same page.").into());
                    }
                }
            }
            if wanted.len() >= all.len() {
                return Err(String::from("You cannot remove every block of a page: move the page to the Trash if it is not needed.").into());
            }
            let placed: Vec<PlacedBlock> = all
                .iter()
                .enumerate()
                .filter(|(_, b)| wanted.contains(b.id.as_str()))
                .map(|(i, b)| PlacedBlock { prev: i.checked_sub(1).map(|j| all[j].id.clone()), next: all.get(i + 1).map(|x| x.id.clone()), block: b.clone() })
                .collect();
            let n = placed.len();
            let preview = Preview::Blocks { page_id: first.page_id.clone(), page_title: title.clone(), changes: placed.iter().map(|p| removed(&p.block)).collect() };
            let summary = folio_i18n::tr!("quillcore-actions-remove-blocks", count = n, page = short(&title).as_str());
            Ok(mk(summary, preview, Some(first.page_id.clone()), Op::DeleteBlocks { page_id: first.page_id, blocks: placed }))
        }
        tools::T_CREATE_PAGE => {
            let title = arg(m, "title");
            if title.is_empty() {
                return Err(crate::read_tools::missing_arg("title"));
            }
            let parent = match arg(m, "parent") {
                "" => None,
                p => Some(resolve_page(store, p, false)?.id),
            };
            let icon = Some(arg(m, "icon").to_string()).filter(|i| !i.is_empty());
            let folder = m.get("folder").and_then(Value::as_bool).unwrap_or(false);
            let blocks = if folder { Vec::new() } else { markdown_blocks(m.get("markdown").and_then(Value::as_str).unwrap_or("")) };
            let path = parent_path(store, parent.as_deref())?;
            let preview = Preview::NewPage { title: title.to_string(), icon: icon.clone(), parent_path: path, blocks: blocks.iter().map(added).collect() };
            let summary = if folder { folio_i18n::tr!("quillcore-actions-create-folder", page = short(title).as_str()) } else { folio_i18n::tr!("quillcore-actions-create-page", page = short(title).as_str()) };
            Ok(mk(summary, preview, None, Op::CreatePage { parent, title: title.to_string(), icon, blocks, folder }))
        }
        tools::T_DUPLICATE_PAGE => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let title = match arg(m, "title") {
                "" => folio_i18n::tr!("common-copy-of", name = page.title.as_str()),
                t => t.to_string(),
            };
            let blocks = store.load_blocks(&page.id).map_err(db_err)?;
            let preview = Preview::NewPage { title: title.clone(), icon: None, parent_path: parent_path(store, page.parent_id.as_deref())?, blocks: blocks.iter().map(added).collect() };
            let summary = folio_i18n::tr!("quillcore-actions-duplicate-page", page = short(&page.title).as_str());
            Ok(mk(summary, preview, None, Op::Duplicate { page_id: page.id, title }))
        }
        tools::T_RENAME_PAGE => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let after = arg(m, "title");
            if after.is_empty() {
                return Err(crate::read_tools::missing_arg("title"));
            }
            if after == page.title {
                return Err(String::from("The page already has that title.").into());
            }
            let summary = folio_i18n::tr!("quillcore-errors-rename-summary", from = short(&page.title), to = short(after));
            let preview = Preview::Rename { page_id: page.id.clone(), before: page.title.clone(), after: after.to_string() };
            Ok(mk(summary, preview, Some(page.id.clone()), Op::Rename { page_id: page.id, before: page.title, after: after.to_string() }))
        }
        tools::T_MOVE_PAGE => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let to_parent = match arg(m, "target") {
                "" | "root" | "raiz" | "raíz" => None,
                d => Some(resolve_page(store, d, false)?.id),
            };
            if to_parent.as_deref() == Some(page.id.as_str()) {
                return Err(String::from("A page cannot go inside itself.").into());
            }
            if let Some(tp) = &to_parent {
                let sub = store.quill_live_subtree(&page.id).map_err(db_err)?;
                if sub.iter().any(|x| x == tp) {
                    return Err(String::from("You cannot move a page inside one of its subpages.").into());
                }
            }
            let tree = store.page_tree().map_err(db_err)?;
            let siblings = |parent: Option<&str>| -> Vec<String> {
                // Same rule as the tree: a page whose parent is not a live page is at the root.
                let live: HashSet<&str> = tree.iter().map(|e| e.meta.id.as_str()).collect();
                tree.iter()
                    .filter(|e| {
                        let p = e.meta.parent_id.as_deref().filter(|p| !p.is_empty() && *p != e.meta.id && live.contains(p));
                        p == parent
                    })
                    .map(|e| e.meta.id.clone())
                    .collect()
            };
            let from_sibs = siblings(page.parent_id.as_deref());
            let from_after = from_sibs.iter().position(|x| *x == page.id).and_then(|i| i.checked_sub(1)).map(|i| from_sibs[i].clone());
            let to_sibs: Vec<String> = siblings(to_parent.as_deref()).into_iter().filter(|x| *x != page.id).collect();
            let to_after = match arg(m, "after") {
                "" => to_sibs.last().cloned(),
                a => {
                    let p = resolve_page(store, a, false)?;
                    if !to_sibs.contains(&p.id) {
                        return Err(String::from("\"after\" is not a page inside the target.").into());
                    }
                    Some(p.id)
                }
            };
            if to_parent == page.parent_id && to_after == from_after {
                return Err(String::from("The page is already there.").into());
            }
            let from = parent_path(store, page.parent_id.as_deref())?;
            let to = parent_path(store, to_parent.as_deref())?;
            let where_to = if to.is_empty() { folio_i18n::tr!("quillcore-actions-root") } else { short(to.last().map(String::as_str).unwrap_or("")) };
            let summary = folio_i18n::tr!("quillcore-errors-move-summary", page = short(&page.title), to = where_to);
            let preview = Preview::Move { page_id: page.id.clone(), page_title: page.title.clone(), from, to };
            Ok(mk(summary, preview, Some(page.id.clone()), Op::Move { page_id: page.id, from_parent: page.parent_id, from_after, to_parent, to_after }))
        }
        tools::T_SET_ICON => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let after = Some(arg(m, "icon").to_string()).filter(|i| !i.is_empty());
            if let Some(i) = &after {
                if i.chars().count() > 8 || i.chars().any(|c| c.is_ascii_alphanumeric()) {
                    return Err(String::from("\"icon\" must be a single emoji.").into());
                }
            }
            let before = page.emoji.clone().filter(|e| !e.trim().is_empty());
            if before == after {
                return Err(String::from("The page already has that icon.").into());
            }
            let summary = match &after {
                Some(i) => folio_i18n::tr!("quillcore-actions-set-icon", icon = i.as_str(), page = short(&page.title).as_str()),
                None => folio_i18n::tr!("quillcore-actions-remove-icon", page = short(&page.title).as_str()),
            };
            let preview = Preview::Icon { page_id: page.id.clone(), page_title: page.title.clone(), before: before.clone(), after: after.clone() };
            Ok(mk(summary, preview, Some(page.id.clone()), Op::Icon { page_id: page.id, before, after }))
        }
        tools::T_CREATE_TASK => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let title = arg(m, "title");
            if title.is_empty() {
                return Err(crate::read_tools::missing_arg("title"));
            }
            let mut t = Map::new();
            t.insert("v".into(), json!(4));
            t.insert("title".into(), json!(title));
            t.insert("status".into(), json!("todo"));
            if let Some(p) = priority_name(arg(m, "priority"))? {
                t.insert("priority".into(), json!(p));
            }
            if let Some(d) = due_arg(m)? {
                t.insert("dueDate".into(), json!(d));
            }
            let desc = arg(m, "description");
            if !desc.is_empty() {
                t.insert("description".into(), json!(desc));
            }
            let b = blk("task", Value::Object(t).to_string(), 0);
            let after = match arg(m, "after") {
                "" => None,
                a => {
                    let f = find_block(store, a)?;
                    if f.page_id != page.id {
                        return Err(String::from("\"after\" is a block of another page.").into());
                    }
                    Some(f.block.id)
                }
            };
            let preview = Preview::Blocks { page_id: page.id.clone(), page_title: page.title.clone(), changes: vec![added(&b)] };
            Ok(mk(folio_i18n::tr!("quillcore-actions-create-task", title = short(title).as_str(), page = short(&page.title).as_str()), preview, Some(page.id.clone()), Op::AddBlocks { page_id: page.id, after, blocks: vec![b] }))
        }
        tools::T_UPDATE_TASK => {
            let f = find_block(store, arg(m, "block"))?;
            let title = live_page_title(store, &f.page_id)?;
            let mut after = f.block.clone();
            let estado = arg(m, "status");
            let hecha = m.get("done").and_then(Value::as_bool);
            let new_title = arg(m, "title");
            match f.block.kind.as_str() {
                "task" => {
                    let mut t = match serde_json::from_str::<Value>(&f.block.text) {
                        Ok(Value::Object(t)) => t,
                        _ => return Err(String::from("That task cannot be read.").into()),
                    };
                    let status = match (estado, hecha) {
                        ("done", _) | ("", Some(true)) => Some("done"),
                        ("todo", _) | ("", Some(false)) => Some("todo"),
                        ("in_progress", _) => Some("in_progress"),
                        ("", None) => None,
                        _ => return Err(format!("Unknown status. Use one of: {}.", tools::TASK_STATES.join(", "))),
                    };
                    if let Some(s) = status {
                        set_status(&mut t, s);
                    }
                    if !new_title.is_empty() {
                        t.insert("title".into(), json!(new_title));
                    }
                    if has(m, "due") {
                        match due_arg(m)? {
                            Some(d) => {
                                let time = t.get("dueDate").and_then(Value::as_str).and_then(|o| o.get(10..)).filter(|x| x.starts_with('T')).unwrap_or("").to_string();
                                t.insert("dueDate".into(), json!(format!("{d}{time}")));
                            }
                            None => {
                                t.shift_remove("dueDate");
                            }
                        }
                    }
                    if has(m, "priority") {
                        match priority_name(arg(m, "priority"))? {
                            Some(p) => {
                                t.insert("priority".into(), json!(p));
                            }
                            None => {
                                t.shift_remove("priority");
                            }
                        }
                    }
                    // A repeating task that is completed moves on to its next date.
                    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
                    let today = (now + local_offset(now)).div_euclid(86_400_000);
                    after.text = folio_interop::task_block::or_rolled(&f.block.text, Value::Object(t).to_string(), today);
                }
                "todo" | "checkbox" => {
                    match (estado, hecha) {
                        ("done", _) | ("", Some(true)) => after.checked = Some(true),
                        ("todo", _) | ("", Some(false)) => after.checked = Some(false),
                        ("in_progress", _) => return Err(String::from("A checkbox has no \"in_progress\" status: only done or todo.").into()),
                        ("", None) => {}
                        _ => return Err(format!("Unknown status. Use one of: {}.", tools::TASK_STATES.join(", "))),
                    }
                    if !new_title.is_empty() {
                        after.text = new_title.to_string();
                    }
                    if has(m, "due") {
                        match due_arg(m)? {
                            Some(d) => {
                                after.extra.insert("dueDate".into(), json!(d));
                            }
                            None => {
                                after.extra.shift_remove("dueDate");
                            }
                        }
                    }
                    if has(m, "priority") {
                        match priority_name(arg(m, "priority"))? {
                            Some(p) => {
                                after.extra.insert("priority".into(), json!(p));
                            }
                            None => {
                                after.extra.shift_remove("priority");
                            }
                        }
                    }
                }
                other => return Err(format!("That block is neither a task nor a checkbox (it is \"{}\").", other)),
            }
            if same(&after, &f.block) {
                return Err(String::from("The task is already like that.").into());
            }
            let preview = Preview::Blocks {
                page_id: f.page_id.clone(),
                page_title: title.clone(),
                changes: vec![BlockPreview { change: BlockChangeKind::Changed, block_kind: f.block.kind.clone(), before: Some(block_readable(&f.block)), after: Some(block_readable(&after)) }],
            };
            Ok(mk(folio_i18n::tr!("quillcore-actions-update-task", page = short(&title).as_str()), preview, Some(f.page_id.clone()), Op::EditBlock { page_id: f.page_id, before: f.block, after }))
        }
        tools::T_MOVE_TO_TRASH => {
            let page = resolve_page(store, arg(m, "page"), false)?;
            let ids = store.quill_live_subtree(&page.id).map_err(db_err)?;
            let pages = ids.iter().map(|i| page_line(store, i)).collect::<Result<Vec<_>, _>>()?;
            let summary = if ids.len() > 1 {
                folio_i18n::tr!("quillcore-actions-trash-with-subpages", page = short(&page.title).as_str(), count = ids.len() - 1)
            } else {
                folio_i18n::tr!("quillcore-actions-trash", page = short(&page.title).as_str())
            };
            Ok(mk(summary, Preview::Pages { pages, forever: false }, Some(page.id.clone()), Op::Trash { page_id: page.id, ids }))
        }
        tools::T_DELETE_FOREVER => {
            let page = resolve_page(store, arg(m, "page"), true)?;
            let ids = if page.trashed {
                // The trash entry stands for the pages trashed with it.
                let mut v = vec![page.id.clone()];
                let mut i = 0;
                let all = store.quill_trashed_ids().map_err(db_err)?;
                while i < v.len() {
                    let cur = v[i].clone();
                    for t in &all {
                        if !v.contains(t) && store.quill_page_info(t).map_err(db_err)?.and_then(|p| p.parent_id).as_deref() == Some(cur.as_str()) {
                            v.push(t.clone());
                        }
                    }
                    i += 1;
                }
                v
            } else {
                store.quill_live_subtree(&page.id).map_err(db_err)?
            };
            let pages = ids.iter().map(|i| page_line(store, i)).collect::<Result<Vec<_>, _>>()?;
            let summary = if ids.len() > 1 {
                folio_i18n::tr!("quillcore-actions-delete-with-subpages", page = short(&page.title).as_str(), count = ids.len() - 1)
            } else {
                folio_i18n::tr!("quillcore-errors-delete-forever", page = short(&page.title))
            };
            Ok(mk(summary, Preview::Pages { pages, forever: true }, Some(page.id.clone()), Op::DeleteForever { page_id: page.id, ids, trashed: page.trashed }))
        }
        tools::T_EMPTY_TRASH => {
            let ids = store.quill_trashed_ids().map_err(db_err)?;
            if ids.is_empty() {
                return Err(String::from("The Trash is already empty.").into());
            }
            let pages = ids.iter().map(|i| page_line(store, i)).collect::<Result<Vec<_>, _>>()?;
            let summary = folio_i18n::tr!("quillcore-actions-empty-trash", count = ids.len());
            Ok(mk(summary, Preview::Pages { pages, forever: true }, None, Op::EmptyTrash { ids }))
        }
        tools::T_SET_APPEARANCE => {
            let mut ch = AppearanceChange::default();
            if has(m, "theme") {
                ch.theme = Some(ThemeChoice::from_arg(arg(m, "theme")).ok_or_else(|| String::from("Unknown theme: dark, light, oled or system."))?);
            }
            if has(m, "accent") {
                ch.accent = Some(AccentChoice::from_arg(arg(m, "accent")).ok_or_else(|| String::from("Unknown accent."))?);
            }
            if has(m, "title_font") {
                ch.title_font = Some(TitleFontChoice::from_arg(arg(m, "title_font")).ok_or_else(|| String::from("Unknown font: serif or sans."))?);
            }
            for k in m.keys() {
                if !["theme", "accent", "title_font"].contains(&k.as_str()) {
                    return Err(format!("Quill can only change the theme, the accent and the title font, not \"{}\". The rest is changed in Settings.", k.as_str()));
                }
            }
            if ch.is_empty() {
                return Err(String::from("You did not say what to change (theme, accent or title_font).").into());
            }
            let before = ctx.appearance.restricted_to(&ch);
            if ch.holds_in(&ctx.appearance) {
                return Err(String::from("The appearance is already like that.").into());
            }
            let mut rows = Vec::new();
            let opt = |o: Option<&'static str>| o.unwrap_or("—").to_string();
            if let Some(t) = ch.theme {
                rows.push(SettingPreview { label: folio_i18n::tr_static!("quillcore-actions-setting-theme"), before: opt(before.theme.map(|x| x.label())), after: t.label().into() });
            }
            if let Some(a) = ch.accent {
                rows.push(SettingPreview { label: folio_i18n::tr_static!("quillcore-actions-setting-accent"), before: opt(before.accent.map(|x| x.label())), after: a.label().into() });
            }
            if let Some(f) = ch.title_font {
                rows.push(SettingPreview { label: folio_i18n::tr_static!("quillcore-actions-setting-font"), before: opt(before.title_font.map(|x| x.label())), after: f.label().into() });
            }
            let summary = folio_i18n::tr!("quillcore-actions-appearance", changes = rows.iter().map(|r| format!("{} {}", r.label.to_lowercase(), r.after.to_lowercase())).collect::<Vec<_>>().join(", ").as_str());
            Ok(mk(summary, Preview::Settings(rows), None, Op::Appearance { before, after: ch }))
        }
        name if more::handles(name) => {
            let (summary, preview, page_id, op) = more::plan(store, name, m)?;
            Ok(mk(summary, preview, page_id, op))
        }
        other => Err(format!("\"{}\" is not a change tool.", other)),
    }
}

// ------------------------------------------------------------------ apply

fn snapshot(store: &mut Store, page_id: &str, summary: &str) -> Result<Option<i64>, String> {
    let label = format!("Quill: {summary}");
    store.create_snapshot(page_id, SnapshotReason::Quill, Some(&label)).map(|i| Some(i.id)).map_err(db_err)
}

/// Insert `blocks` after `after` (or at the end), in order. On a failure, the ones already in are removed.
fn insert_run(store: &mut Store, page_id: &str, after: Option<&str>, blocks: &[Block]) -> Result<Vec<PlacedBlock>, String> {
    let next0 = match after {
        Some(a) => {
            let all = store.load_blocks(page_id).map_err(db_err)?;
            let i = all.iter().position(|b| b.id == a).ok_or_else(|| String::from("The reference block no longer exists."))?;
            all.get(i + 1).map(|b| b.id.clone())
        }
        None => None,
    };
    let mut done: Vec<PlacedBlock> = Vec::new();
    // At the end: the page's last block is the run's neighbour (so redo puts it back at the end, not at the start).
    let mut prev = match after {
        Some(a) => Some(a.to_string()),
        None => store.load_blocks(page_id).map_err(db_err)?.last().map(|b| b.id.clone()),
    };
    for b in blocks {
        let r = store.insert_block(page_id, prev.as_deref(), None, b);
        match r {
            Ok(ins) => {
                let mut nb = b.clone();
                nb.id = ins.id.clone();
                done.push(PlacedBlock { prev: prev.clone(), next: None, block: nb });
                prev = Some(ins.id);
            }
            Err(e) => {
                folio_log::warn("quill: actions: could not insert a block, undoing what was added", &[("page", folio_log::text(page_id)), ("done", done.len().into()), ("requested", blocks.len().into()), ("error", folio_log::text(format!("{e:?}")))]);
                for p in done.iter().rev() {
                    let _ = store.delete_block(page_id, &p.block.id);
                }
                return Err(String::from("Could not add the blocks.").into());
            }
        }
    }
    // Each block's `next` is the following new block, the last one's the block that followed the run.
    let n = done.len();
    for i in 0..n {
        done[i].next = if i + 1 < n { Some(done[i + 1].block.id.clone()) } else { next0.clone() };
    }
    Ok(done)
}

/// Put blocks back where they were (in order: a block's `prev` may be one put back just before).
fn reinsert(store: &mut Store, page_id: &str, blocks: &[PlacedBlock]) -> Result<(), String> {
    let mut done: Vec<String> = Vec::new();
    for p in blocks {
        let exists = |id: &Option<String>, store: &Store| -> Result<bool, String> {
            Ok(match id {
                Some(i) => store.find_block(i).map_err(db_err)?.is_some_and(|(pg, _)| pg == page_id),
                None => false,
            })
        };
        let (prev, next) = if exists(&p.prev, store)? {
            (p.prev.clone(), None)
        } else if exists(&p.next, store)? {
            (None, p.next.clone())
        } else {
            (None, None)
        };
        // With no neighbour left: at the start when it was first, else at the end.
        let (prev, next) = if prev.is_none() && next.is_none() && p.prev.is_none() {
            let first = store.load_blocks(page_id).map_err(db_err)?.first().map(|b| b.id.clone());
            (None, first)
        } else {
            (prev, next)
        };
        if let Err(e) = store.insert_block(page_id, prev.as_deref(), next.as_deref(), &p.block) {
            folio_log::warn("quill: actions: could not put a block back", &[("page", folio_log::text(page_id)), ("restored", done.len().into()), ("error", folio_log::text(format!("{e:?}")))]);
            for id in done.iter().rev() {
                let _ = store.delete_block(page_id, id);
            }
            return Err(String::from("Could not put the blocks back.").into());
        }
        done.push(p.block.id.clone());
    }
    Ok(())
}

fn set_block(store: &mut Store, page_id: &str, b: &Block) -> Result<(), String> {
    let patch = folio_store::BlockPatch {
        text: Some(b.text.clone()),
        kind: Some(b.kind.clone()),
        depth: Some(b.depth),
        checked: Some(b.checked),
        extra: Some(b.extra.clone()),
    };
    match store.update_block_fields(page_id, &b.id, &patch) {
        Ok(true) => Ok(()),
        Ok(false) => Err(String::from("That block no longer exists.")),
        Err(e) => {
            folio_log::warn("quill: actions: could not change a block", &[("page", folio_log::text(page_id)), ("block", folio_log::text(&b.id)), ("error", folio_log::text(format!("{e:?}")))]);
            Err(String::from("Could not change the block.").into())
        }
    }
}

fn applied(plan: &Plan, undo: Undo, snapshot_id: Option<i64>, page_id: Option<String>, extra: Value) -> Applied {
    let tree_changed = undo.tree_changed() || matches!(plan.op, Op::DeleteForever { .. } | Op::EmptyTrash { .. });
    let mut for_model = json!({"done": true, "tool": plan.tool, "page": page_id});
    if let (Value::Object(a), Value::Object(b)) = (&mut for_model, extra) {
        a.extend(b);
    }
    Applied { undo, snapshot_id, page_id, summary: plan.summary.clone(), tree_changed, appearance: None, for_model: for_model.to_string() }
}

/// Make the change (the user allowed it). Takes the page's history snapshot first.
pub fn apply(store: &mut Store, plan: &Plan) -> Result<Applied, String> {
    refuse_if_locked(store, plan)?;
    match &plan.op {
        Op::AddBlocks { page_id, after, blocks } => {
            live_page_title(store, page_id)?;
            let snap = snapshot(store, page_id, &plan.summary)?;
            let placed = insert_run(store, page_id, after.as_deref(), blocks)?;
            let ids: Vec<String> = placed.iter().map(|p| p.block.id.clone()).collect();
            Ok(applied(plan, Undo::AddedBlocks { page_id: page_id.clone(), blocks: placed }, snap, Some(page_id.clone()), json!({"new_blocks": ids})))
        }
        Op::EditBlock { page_id, before, after } => {
            let cur = current_block(store, &before.id)?.ok_or("Ese bloque ya no existe.")?;
            if !same(&cur, before) {
                return Err(String::from("The block changed in the meantime: read it again.").into());
            }
            let snap = snapshot(store, page_id, &plan.summary)?;
            set_block(store, page_id, after)?;
            Ok(applied(plan, Undo::EditedBlock { page_id: page_id.clone(), before: before.clone(), after: after.clone() }, snap, Some(page_id.clone()), json!({"block": after.id})))
        }
        Op::DeleteBlocks { page_id, blocks } => {
            for p in blocks {
                let cur = current_block(store, &p.block.id)?.ok_or_else(|| String::from("One of the blocks no longer exists."))?;
                if !same(&cur, &p.block) {
                    return Err(String::from("A block changed in the meantime: read it again.").into());
                }
            }
            let snap = snapshot(store, page_id, &plan.summary)?;
            let mut gone: Vec<PlacedBlock> = Vec::new();
            for p in blocks {
                match store.delete_block(page_id, &p.block.id) {
                    Ok(true) => gone.push(p.clone()),
                    _ => {
                        let _ = reinsert(store, page_id, &gone);
                        return Err(String::from("Could not remove the blocks.").into());
                    }
                }
            }
            Ok(applied(plan, Undo::DeletedBlocks { page_id: page_id.clone(), blocks: blocks.clone() }, snap, Some(page_id.clone()), json!({"removed_blocks": blocks.len()})))
        }
        Op::Duplicate { page_id, title } => {
            live_page_title(store, page_id)?;
            let id = store.duplicate_page(page_id, false, title).map_err(db_err)?;
            let blocks = store.load_blocks(&id).map_err(db_err)?;
            Ok(applied(plan, Undo::CreatedPage { page_id: id.clone(), title: title.clone(), blocks }, None, Some(id), json!({})))
        }
        Op::CreatePage { parent, title, icon, blocks, folder } => {
            if let Some(p) = parent {
                live_page_title(store, p)?;
            }
            let page = store.create_page(parent.as_deref(), title).map_err(db_err)?;
            let first = format!("{}_b0", page.id);
            let result = (|| -> Result<Vec<Block>, String> {
                if let Some(i) = icon {
                    store.set_page_icon(&page.id, Some(i)).map_err(db_err)?;
                }
                if *folder {
                    store.set_page_field(&page.id, "isFolder", Some(Value::Bool(true))).map_err(db_err)?;
                }
                let mut written = Vec::new();
                if let Some((b0, rest)) = blocks.split_first() {
                    let mut b = b0.clone();
                    b.id = first.clone();
                    set_block(store, &page.id, &b)?;
                    written.push(b);
                    written.extend(insert_run(store, &page.id, Some(&first), rest)?.into_iter().map(|p| p.block));
                } else {
                    written = store.load_blocks(&page.id).map_err(db_err)?;
                }
                Ok(written)
            })();
            let written = match result {
                Ok(w) => w,
                Err(e) => {
                    // Nothing half made stays behind.
                    let _ = store.trash_page(&page.id).and_then(|_| store.purge_trashed_page(&page.id));
                    return Err(e);
                }
            };
            let ids: Vec<String> = written.iter().map(|b| b.id.clone()).collect();
            Ok(applied(plan, Undo::CreatedPage { page_id: page.id.clone(), title: title.clone(), blocks: written }, None, Some(page.id), json!({"new_blocks": ids})))
        }
        Op::Rename { page_id, before, after } => {
            let now = live_page_title(store, page_id)?;
            if &now != before {
                return Err(String::from("The title changed in the meantime.").into());
            }
            let snap = snapshot(store, page_id, &plan.summary)?;
            store.rename_page(page_id, after).map_err(db_err)?;
            Ok(applied(plan, Undo::Renamed { page_id: page_id.clone(), before: before.clone(), after: after.clone() }, snap, Some(page_id.clone()), json!({})))
        }
        Op::Move { page_id, from_parent, from_after, to_parent, to_after } => {
            live_page_title(store, page_id)?;
            let snap = snapshot(store, page_id, &plan.summary)?;
            store.move_page(page_id, to_parent.as_deref(), to_after.as_deref()).map_err(failed("move_page", || String::from("Could not move the page.")))?;
            let undo = Undo::Moved { page_id: page_id.clone(), from_parent: from_parent.clone(), from_after: from_after.clone(), to_parent: to_parent.clone(), to_after: to_after.clone() };
            Ok(applied(plan, undo, snap, Some(page_id.clone()), json!({"target": to_parent})))
        }
        Op::Icon { page_id, before, after } => {
            live_page_title(store, page_id)?;
            let snap = snapshot(store, page_id, &plan.summary)?;
            store.set_page_icon(page_id, after.as_deref()).map_err(db_err)?;
            Ok(applied(plan, Undo::Icon { page_id: page_id.clone(), before: before.clone(), after: after.clone() }, snap, Some(page_id.clone()), json!({})))
        }
        Op::Trash { page_id, .. } => {
            live_page_title(store, page_id)?;
            let snap = snapshot(store, page_id, &plan.summary)?;
            let ids = store.trash_page(page_id).map_err(failed("trash_page", || String::from("Could not move it to the Trash.")))?;
            Ok(applied(plan, Undo::Trashed { page_id: page_id.clone() }, snap, Some(page_id.clone()), json!({"pages": ids.len()})))
        }
        Op::DeleteForever { page_id, trashed, .. } => {
            if !*trashed {
                store.trash_page(page_id).map_err(failed("delete_page", || String::from("Could not delete the page.")))?;
            }
            let r = store.purge_trashed_page(page_id).map_err(failed("delete_page", || String::from("Could not delete the page.")))?;
            Ok(applied(plan, Undo::None, None, None, json!({"deleted_pages": r.pages})))
        }
        Op::EmptyTrash { .. } => {
            let r = store.empty_trash().map_err(failed("empty_trash", || String::from("Could not empty the Trash.")))?;
            Ok(applied(plan, Undo::None, None, None, json!({"deleted_pages": r.pages})))
        }
        Op::Appearance { before, after } => {
            let mut a = applied(plan, Undo::Appearance { before: *before, after: *after }, None, None, json!({}));
            a.appearance = Some(*after);
            Ok(a)
        }
        Op::MoveBlocks { .. } | Op::RestorePage { .. } | Op::PageFields { .. } | Op::RestoreVersion { .. } | Op::Events { .. } => more::apply(store, plan),
    }
}

// ------------------------------------------------------------------ undo / redo

fn conflict(ctx: &UndoCtx, page_id: Option<&str>) -> Result<UndoOutcome, String> {
    Ok(UndoOutcome::Conflict { snapshot_id: ctx.snapshot_id, page_id: page_id.map(str::to_string) })
}

fn done(u: &Undo) -> Result<UndoOutcome, String> {
    Ok(UndoOutcome::Done { page_id: u.page_id().map(str::to_string), tree_changed: u.tree_changed() })
}

/// Blocks are all there and as given.
fn blocks_unchanged(store: &Store, page_id: &str, blocks: &[Block]) -> Result<bool, String> {
    for b in blocks {
        match store.find_block(&b.id).map_err(db_err)? {
            Some((p, _)) if p == page_id => {}
            _ => return Ok(false),
        }
        match current_block(store, &b.id)? {
            Some(c) if same(&c, b) => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn blocks_absent(store: &Store, blocks: &[PlacedBlock]) -> Result<bool, String> {
    for p in blocks {
        if store.find_block(&p.block.id).map_err(db_err)?.is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

fn page_live(store: &Store, page_id: &str) -> Result<bool, String> {
    Ok(store.quill_page_info(page_id).map_err(db_err)?.is_some_and(|p| !p.trashed))
}

/// Where a page is now: (parent, previous live sibling).
fn place_of(store: &Store, page_id: &str) -> Result<(Option<String>, Option<String>), String> {
    let tree = store.page_tree().map_err(db_err)?;
    let live: HashSet<&str> = tree.iter().map(|e| e.meta.id.as_str()).collect();
    let parent_of = |e: &folio_core::PageTreeEntry| e.meta.parent_id.clone().filter(|p| !p.is_empty() && *p != e.meta.id && live.contains(p.as_str()));
    let me = tree.iter().find(|e| e.meta.id == page_id).ok_or_else(|| String::from("That page no longer exists."))?;
    let parent = parent_of(me);
    let sibs: Vec<&str> = tree.iter().filter(|e| parent_of(e) == parent).map(|e| e.meta.id.as_str()).collect();
    let prev = sibs.iter().position(|x| *x == page_id).and_then(|i| i.checked_sub(1)).map(|i| sibs[i].to_string());
    Ok((parent, prev))
}

/// Undo one change, only if what Quill wrote is still as Quill left it.
pub fn undo(store: &mut Store, u: &Undo, ctx: &UndoCtx) -> Result<UndoOutcome, String> {
    match u {
        Undo::None => Ok(UndoOutcome::NotUndoable),
        Undo::AddedBlocks { page_id, blocks } => {
            let bs: Vec<Block> = blocks.iter().map(|p| p.block.clone()).collect();
            if !page_live(store, page_id)? || !blocks_unchanged(store, page_id, &bs)? {
                return conflict(ctx, Some(page_id));
            }
            let total = store.load_blocks(page_id).map_err(db_err)?.len();
            if total <= bs.len() {
                // Never leave a page without blocks: keep an empty paragraph.
                store.insert_block(page_id, None, None, &blk("paragraph", "", 0)).map_err(db_err)?;
            }
            for b in &bs {
                store.delete_block(page_id, &b.id).map_err(db_err)?;
            }
            done(u)
        }
        Undo::EditedBlock { page_id, before, after } => {
            match current_block(store, &after.id)? {
                Some(c) if same(&c, after) && page_live(store, page_id)? => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            set_block(store, page_id, before)?;
            done(u)
        }
        Undo::DeletedBlocks { page_id, blocks } => {
            if !page_live(store, page_id)? || !blocks_absent(store, blocks)? {
                return conflict(ctx, Some(page_id));
            }
            reinsert(store, page_id, blocks)?;
            done(u)
        }
        Undo::CreatedPage { page_id, title, blocks } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if !p.trashed && &p.title == title => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            let now = store.load_blocks(page_id).map_err(db_err)?;
            let unchanged = now.len() == blocks.len() && now.iter().zip(blocks).all(|(a, b)| a.id == b.id && same(a, b));
            let subpages = store.quill_live_subtree(page_id).map_err(db_err)?.len() > 1;
            if !unchanged || subpages {
                return conflict(ctx, Some(page_id));
            }
            store.trash_page(page_id).map_err(db_err)?;
            done(u)
        }
        Undo::Renamed { page_id, before, after } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if !p.trashed && &p.title == after => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            store.rename_page(page_id, before).map_err(db_err)?;
            done(u)
        }
        Undo::Moved { page_id, from_parent, from_after, to_parent, .. } => {
            if !page_live(store, page_id)? || place_of(store, page_id)?.0 != *to_parent {
                return conflict(ctx, Some(page_id));
            }
            move_back(store, page_id, from_parent.as_deref(), from_after.as_deref()).map_or_else(|_| conflict(ctx, Some(page_id)), |_| done(u))
        }
        Undo::Icon { page_id, before, after } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if !p.trashed && p.emoji.clone().filter(|e| !e.trim().is_empty()) == *after => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            store.set_page_icon(page_id, before.as_deref()).map_err(db_err)?;
            done(u)
        }
        Undo::Trashed { page_id } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if p.trashed => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            store.restore_trashed_page(page_id).map_err(db_err)?;
            done(u)
        }
        Undo::Appearance { before, after } => {
            if !after.holds_in(&ctx.appearance) {
                return conflict(ctx, None);
            }
            Ok(UndoOutcome::Appearance(*before))
        }
        Undo::MovedBlocks { .. } | Undo::Restored { .. } | Undo::PageFields { .. } | Undo::RestoredVersion { .. } | Undo::Events { .. } => more::undo(store, u, ctx),
    }
}

/// Move a page to `parent`, after `after` if that page is still a sibling there (else at the start, when it was
/// first, or at the end).
fn move_back(store: &mut Store, page_id: &str, parent: Option<&str>, after: Option<&str>) -> Result<(), String> {
    if let Some(p) = parent {
        if !page_live(store, p)? {
            return Err("gone".into());
        }
    }
    let first = store.move_page(page_id, parent, after);
    if first.is_ok() {
        return Ok(());
    }
    // `after` moved away: at the end.
    let tree = store.page_tree().map_err(db_err)?;
    let last = tree
        .iter()
        .filter(|e| e.meta.id != page_id && e.meta.parent_id.as_deref().filter(|x| !x.is_empty()) == parent)
        .map(|e| e.meta.id.clone())
        .last();
    store.move_page(page_id, parent, last.as_deref()).map_err(failed("move_page", || String::from("Could not move it.")))
}

/// Redo a change that was undone, only if nothing changed since the undo.
pub fn redo(store: &mut Store, u: &Undo, ctx: &UndoCtx) -> Result<UndoOutcome, String> {
    match u {
        Undo::None => Ok(UndoOutcome::NotUndoable),
        Undo::AddedBlocks { page_id, blocks } => {
            if !page_live(store, page_id)? || !blocks_absent(store, blocks)? {
                return conflict(ctx, Some(page_id));
            }
            reinsert(store, page_id, blocks)?;
            done(u)
        }
        Undo::EditedBlock { page_id, before, after } => {
            match current_block(store, &before.id)? {
                Some(c) if same(&c, before) && page_live(store, page_id)? => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            set_block(store, page_id, after)?;
            done(u)
        }
        Undo::DeletedBlocks { page_id, blocks } => {
            let bs: Vec<Block> = blocks.iter().map(|p| p.block.clone()).collect();
            if !page_live(store, page_id)? || !blocks_unchanged(store, page_id, &bs)? {
                return conflict(ctx, Some(page_id));
            }
            if store.load_blocks(page_id).map_err(db_err)?.len() <= bs.len() {
                return conflict(ctx, Some(page_id));
            }
            for b in &bs {
                store.delete_block(page_id, &b.id).map_err(db_err)?;
            }
            done(u)
        }
        Undo::CreatedPage { page_id, .. } | Undo::Trashed { page_id } => {
            let trashed_now = matches!(store.quill_page_info(page_id).map_err(db_err)?, Some(p) if p.trashed);
            match u {
                Undo::CreatedPage { .. } => {
                    if !trashed_now {
                        return conflict(ctx, Some(page_id));
                    }
                    store.restore_trashed_page(page_id).map_err(db_err)?;
                }
                _ => {
                    if trashed_now || !page_live(store, page_id)? {
                        return conflict(ctx, Some(page_id));
                    }
                    store.trash_page(page_id).map_err(db_err)?;
                }
            }
            done(u)
        }
        Undo::Renamed { page_id, before, after } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if !p.trashed && &p.title == before => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            store.rename_page(page_id, after).map_err(db_err)?;
            done(u)
        }
        Undo::Moved { page_id, from_parent, to_parent, to_after, .. } => {
            if !page_live(store, page_id)? || place_of(store, page_id)?.0 != *from_parent {
                return conflict(ctx, Some(page_id));
            }
            move_back(store, page_id, to_parent.as_deref(), to_after.as_deref()).map_or_else(|_| conflict(ctx, Some(page_id)), |_| done(u))
        }
        Undo::Icon { page_id, before, after } => {
            match store.quill_page_info(page_id).map_err(db_err)? {
                Some(p) if !p.trashed && p.emoji.clone().filter(|e| !e.trim().is_empty()) == *before => {}
                _ => return conflict(ctx, Some(page_id)),
            }
            store.set_page_icon(page_id, after.as_deref()).map_err(db_err)?;
            done(u)
        }
        Undo::Appearance { before, after } => {
            if !before.holds_in(&ctx.appearance) {
                return conflict(ctx, None);
            }
            Ok(UndoOutcome::Appearance(*after))
        }
        Undo::MovedBlocks { .. } | Undo::Restored { .. } | Undo::PageFields { .. } | Undo::RestoredVersion { .. } | Undo::Events { .. } => more::redo(store, u, ctx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_to_blocks() {
        let md = "# Plan\n\nPrimera línea\nsegunda **línea**\n\n- uno\n  - dos\n- [ ] comprar\n- [x] hecho\n1. a\n2) b\n> cita\n---\n```rust\nfn x() {}\n```\n```mermaid\ngraph TD\n```\n| a | b |\n|---|---|\n| 1 | 2 |\n\ntras";
        let b = markdown_blocks(md);
        let k: Vec<(&str, &str, u32)> = b.iter().map(|b| (b.kind.as_str(), b.text.as_str(), b.depth)).collect();
        assert_eq!(
            k,
            vec![
                ("h1", "Plan", 0),
                ("paragraph", "Primera línea\nsegunda **línea**", 0),
                ("bullet", "uno", 0),
                ("bullet", "dos", 1),
                ("todo", "comprar", 0),
                ("todo", "hecho", 0),
                ("numbered", "a", 0),
                ("numbered", "b", 0),
                ("quote", "cita", 0),
                ("divider", "", 0),
                ("code", "fn x() {}", 0),
                ("mermaid", "graph TD", 0),
                ("table", r#"{"v":1,"cols":2,"cells":["a","b","1","2"]}"#, 0),
                ("paragraph", "tras", 0),
            ]
        );
        assert_eq!(b[4].checked, Some(false));
        assert_eq!(b[5].checked, Some(true));
        assert_eq!(b[10].extra.get("codeLanguage"), Some(&json!("rust")));
        assert!(markdown_blocks("  \n\n").is_empty());
    }

    #[test]
    fn undo_round_trips_as_json() {
        let u = Undo::Moved { page_id: "p".into(), from_parent: None, from_after: Some("a".into()), to_parent: Some("q".into()), to_after: None };
        assert_eq!(Undo::from_json(&u.to_json()), Some(u));
        assert!(Undo::from_json("{\"kind\":\"none\"}").unwrap().is_none());
        let b = Block { id: "b".into(), kind: "todo".into(), text: "x".into(), depth: 1, checked: Some(true), extra: Map::from_iter([("dueDate".to_string(), json!("2026-01-01"))]) };
        let u = Undo::EditedBlock { page_id: "p".into(), before: b.clone(), after: b };
        assert_eq!(Undo::from_json(&u.to_json()), Some(u));
    }
}
