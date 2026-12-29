//! A page as the phone shows and edits it.

use anyhow::{Context as _, Result, ensure};
use folio_core::{columns, Block, Highlight, Ink, PaintOp};
use folio_quill::writer;
use folio_store::attachments::attachment_hash_from_path;
use folio_store::merge::{map_offset, merge_block_text, text_edits};
use folio_store::{BlockPatch, Store};
use serde_json::{Map, Value};

/// What can be written on the phone; the rest is only shown.
pub(crate) const TEXTS: &[&str] = &["paragraph", "h1", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout", "toggle", "code"];

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BlockRow {
    pub id: String,
    pub kind: String,
    /// The text to write in: Folio's inline Markdown, or the title of a task.
    pub text: String,
    pub depth: u32,
    pub done: bool,
    /// Whether [`BlockRow::text`] is written here.
    pub writable: bool,
    /// The number of a numbered item.
    pub number: u32,
    pub icon: Option<String>,
    pub task: Option<TaskLook>,
    /// The attachment of a picture.
    pub picture: Option<String>,
    /// The attachment of the icon of a web, and what it says of itself.
    pub badge: Option<String>,
    pub detail: Option<String>,
    /// That of a file, a sound or a film.
    pub file: Option<String>,
    /// Where it goes when it is touched: a page of Folio's or an address.
    pub way: Option<String>,
    /// Of what is only shown: its kind and what can be read in it.
    pub label: String,
    /// It is a synced block: in how many pages it is. 0: it is not one.
    pub twins: u32,
    /// How its text is painted (`folio_interop::look`): the colour of the words, what is behind them, and how big.
    pub tint: Option<String>,
    pub ground: Option<String>,
    pub scale: f32,
    /// The language of a block of code.
    pub language: Option<String>,
    /// How much of the width a picture takes, of 1.
    pub wide: f32,
    /// A film, a sound or a PDF: whether it is seen in the page. `None`: it cannot be.
    pub seen: Option<bool>,
    /// It is seen in a column and not among the lines of the page: the block of the page that the column points at, which
    /// is itself or the one it follows.
    pub lead: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TaskLook {
    pub due: Option<String>,
    /// `todo`, `in_progress` or `done`.
    pub status: String,
    pub priority: Option<String>,
}

/// When to tell the person about a task or an event.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Reminder {
    /// Empty: it is of an event.
    pub page: String,
    pub block: String,
    /// Empty in a notebook with a password: the phone shows it to whoever has it in their hand.
    pub text: String,
    /// What is said below, for an event.
    pub note: Option<String>,
    /// The day of the event.
    pub on: Option<String>,
    /// `YYYY-MM-DD` and minutes since midnight, wherever the phone is.
    pub day: String,
    pub minute: u32,
}

/// A task due on a day, with «Recordarme», is told at nine, as on the desktop.
const ALL_DAY_AT: u32 = 9 * 60;

fn raw(t: &folio_store::queries::TaskItem) -> Option<Value> {
    serde_json::from_str(t.raw.as_deref()?).ok()
}

/// The time in a stored `dueDate` (`2026-12-10T09:30`), as minutes.
fn minute(raw: Option<&Value>) -> Option<u32> {
    let t = raw?.get("dueDate")?.as_str()?.trim().get(10..)?.strip_prefix('T')?;
    let (h, m) = (t.get(0..2)?.parse::<u32>().ok()?, t.get(3..5)?.parse::<u32>().ok()?);
    (t.as_bytes()[2] == b':' && h < 24 && m < 60).then_some(h * 60 + m)
}

impl Reminder {
    pub fn of(t: &folio_store::queries::TaskItem, secret: bool) -> Option<Reminder> {
        let day = t.due.clone()?;
        let raw = raw(t);
        let asked = raw.as_ref().and_then(|v| v.get("reminderEnabled")).and_then(Value::as_bool) == Some(true);
        let minute = minute(raw.as_ref()).or(asked.then_some(ALL_DAY_AT))?;
        Some(Reminder { page: t.page_id.clone(), block: t.block_id.clone(), text: if secret { String::new() } else { plain(&t.text) }, note: None, on: None, day: day.get(..10)?.into(), minute })
    }
}

/// A run of text with one look.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Piece {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// An equation: its source.
    pub math: bool,
    pub strike: bool,
    pub underline: bool,
    /// `yellow`, `green`…
    pub highlight: Option<String>,
    /// The colour of the letters: `red`, `blue`…
    pub ink: Option<String>,
    pub link: Option<String>,
}

pub fn pieces(text: &str) -> Vec<Piece> {
    folio_core::parse_inline(text)
        .into_iter()
        .map(|s| Piece {
            text: s.text,
            bold: s.marks.bold,
            italic: s.marks.italic,
            code: s.marks.code,
            math: s.marks.math,
            strike: s.marks.strike,
            underline: s.marks.underline,
            highlight: s.marks.highlight.map(|h: Highlight| h.id().to_string()),
            ink: s.marks.ink.map(|i: Ink| i.id().to_string()),
            link: s.link,
        })
        .collect()
}

/// A text painted, and what is selected in it now (in UTF-16 units, as Kotlin counts).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Painted {
    pub text: String,
    pub from: u32,
    pub to: u32,
}

/// What is selected of a text in a colour: of its letters (`letters`) or of what is behind. The colour it had
/// already, or none, takes it away.
#[uniffi::export]
pub fn paint_part(text: String, from: u32, to: u32, letters: bool, color: Option<String>) -> Painted {
    fn go<C: folio_core::Paint>(text: &str, sel: std::ops::Range<usize>, c: Option<C>) -> (String, std::ops::Range<usize>) {
        let op = c.map_or(PaintOp::Remove, |c| if folio_core::paint_at(text, sel.clone()) == Some(c) { PaintOp::Remove } else { PaintOp::Set(c) });
        folio_core::paint(text, sel, op)
    }
    let bytes = |n: u32| {
        let mut left = n as usize;
        text.char_indices().find(|(_, c)| if left == 0 { true } else { left = left.saturating_sub(c.len_utf16()); false }).map_or(text.len(), |(i, _)| i)
    };
    let sel = bytes(from)..bytes(to);
    let (text, sel) = if letters { go(&text, sel, color.and_then(|c| Ink::from_name(&c))) } else { go(&text, sel, color.map(|c| Highlight::from_name(&c))) };
    let units = |b: usize| text[..b].encode_utf16().count() as u32;
    Painted { from: units(sel.start), to: units(sel.end), text }
}

/// The whole text highlighted in a colour, or without it if it was that one.
#[uniffi::export]
pub fn paint_all(text: String, color: Option<String>) -> String {
    folio_core::paint_whole(&text, color.map(|c| Highlight::from_name(&c)))
}

pub fn plain(text: &str) -> String {
    folio_core::parse_inline(text).into_iter().map(|s| s.text).collect()
}

fn json(text: &str) -> Option<Map<String, Value>> {
    serde_json::from_str(text).ok()
}

fn str_of(m: &Map<String, Value>, k: &str) -> Option<String> {
    m.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

fn status_of(m: &Map<String, Value>) -> String {
    str_of(m, "status").filter(|s| matches!(s.as_str(), "in_progress" | "done")).unwrap_or_else(|| "todo".into())
}

/// The words of a block that is only shown.
fn label(b: &Block) -> String {
    let id = format!("mobile-kind-{}", b.kind.to_lowercase());
    let kind = if folio_i18n::has(&id) { folio_i18n::tr(&id) } else { folio_i18n::tr!("editor-blocks-kind-other") };
    let words = match b.kind.as_str() {
        "database" | "canvas" => folio_store::readable::readable_text(&b.kind, &b.text).and_then(|t| t.lines().next().map(str::to_string)),
        "systemMedia" => Some(folio_core::heard::read(&b.text)).map(|(t, by)| [t, by].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")).filter(|t| !t.is_empty()),
        "drive" => folio_interop::drive_data::DriveData::parse(&b.text).map(|d| d.summary()),
        "bookmark" | "embed" | "spotify" | "file" | "audio" | "video" => Some(b.text.clone()).filter(|t| !t.trim().is_empty() && !t.starts_with("attachments/")).or_else(|| ["title", "name", "url"].iter().find_map(|k| str_of(&b.extra, k))),
        _ => json(&b.text).and_then(|m| str_of(&m, "title")),
    };
    match words.filter(|w| !w.trim().is_empty()) {
        Some(w) => format!("{kind} · {}", w.trim()),
        None => kind,
    }
}

pub fn rows(blocks: &[Block], writes: bool) -> Vec<BlockRow> {
    // The number of the next numbered item at each depth.
    let mut next: Vec<u32> = Vec::new();
    let board = crate::kanban::has_board(blocks);
    let slots = folio_core::columns::slots_of(blocks);
    blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| !(board && b.kind == "task"))
        .map(|(i, b)| {
            next.truncate(b.depth as usize + 1);
            next.resize(b.depth as usize + 1, 0);
            let n = &mut next[b.depth as usize];
            *n = if b.kind == "numbered" { *n + 1 } else { 0 };
            let number = *n;
            let task = (b.kind == "task").then(|| json(&b.text)).flatten();
            let text = match &task {
                Some(m) => str_of(m, "title").unwrap_or_default(),
                None if TEXTS.contains(&b.kind.as_str()) || matches!(b.kind.as_str(), "equation" | "mermaid") => b.text.clone(),
                None => String::new(),
            };
            let done = b.checked == Some(true) || task.as_ref().is_some_and(|m| m.get("status").and_then(Value::as_str) == Some("done"));
            let known = task.is_some() || TEXTS.contains(&b.kind.as_str());
            let look = if known && task.is_none() { folio_interop::look::read(&b.extra) } else { Default::default() };
            BlockRow {
                twins: 0,
                id: b.id.clone(),
                kind: b.kind.clone(),
                text,
                depth: b.depth,
                done,
                writable: writes && known,
                number,
                icon: (b.kind == "callout").then(|| crate::more::icon(str_of(&b.extra, "icon"))).flatten(),
                task: task.as_ref().map(|m| TaskLook { due: str_of(m, "dueDate"), status: status_of(m), priority: str_of(m, "priority") }),
                picture: match b.kind.as_str() {
                    "image" => str_of(&b.extra, "src").or_else(|| Some(b.text.clone())),
                    "bookmark" => str_of(&b.extra, "image"),
                    _ => None,
                }
                .and_then(|s| attachment_hash_from_path(&s)),
                badge: (b.kind == "bookmark").then(|| str_of(&b.extra, "icon")).flatten().and_then(|s| attachment_hash_from_path(&s)),
                detail: (b.kind == "bookmark").then(|| str_of(&b.extra, "description")).flatten(),
                file: crate::rich::file_of(b),
                way: crate::rich::way_of(b),
                tint: look.text.as_deref().and_then(folio_interop::look::canon).map(Into::into),
                ground: look.bg.as_deref().and_then(folio_interop::look::canon).map(Into::into),
                scale: look.scale,
                language: (b.kind == "code").then(|| folio_interop::code::effective_language(b.extra.get("codeLanguage").and_then(Value::as_str)).to_string()),
                wide: b.extra.get("imageWidth").and_then(Value::as_f64).map_or(1., |w| w as f32).clamp(crate::put::NARROW, 1.),
                seen: crate::pdf::seen(b),
                lead: slots[i].map(|s| blocks[s.lead].id.clone()),
                label: if known || b.kind == "divider" { String::new() } else { label(b) },
            }
        })
        .collect()
}

/// [`rows`], and in how many pages is each of the synced blocks.
pub fn rows_of(s: &Store, blocks: &[Block], writes: bool) -> Result<Vec<BlockRow>> {
    let mut rows = rows(blocks, writes);
    for b in blocks {
        let Some(g) = str_of(&b.extra, folio_store::SYNC_GROUP).filter(|g| !g.is_empty()) else { continue };
        if let Some(r) = rows.iter_mut().find(|r| r.id == b.id) {
            r.twins = s.synced_pages(&g)? as u32;
        }
    }
    Ok(rows)
}

fn find(s: &Store, page: &str, block: &str) -> Result<Block> {
    s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the block is gone")
}

/// A task's JSON with `f` done to it, saved so that what others changed in it stays.
fn edit_task(s: &mut Store, page: &str, b: &Block, f: impl FnOnce(&mut Map<String, Value>)) -> Result<()> {
    let mut m = json(&b.text).context("the task cannot be read")?;
    f(&mut m);
    // A repeating task that is completed moves on to its next date.
    let text = folio_interop::task_block::or_rolled(&b.text, serde_json::to_string(&m)?, crate::calendar::today());
    s.edit_block_text(page, &b.id, &b.text, &text)?;
    Ok(())
}

/// Save a text edited from `base`. Nothing happens if the block went away meanwhile.
pub fn write(s: &mut Store, page: &str, block: &str, base: &str, text: &str) -> Result<()> {
    let Ok(b) = find(s, page, block) else { return Ok(()) };
    if b.kind == "task" {
        return edit_task(s, page, &b, |m| {
            let now = m.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
            m.insert("title".into(), merge_block_text("paragraph", base, &now, text).into());
        });
    }
    s.edit_block_text(page, block, base, text)?;
    // Once somebody writes in it, it is not only Quill's.
    if base != text && b.extra.contains_key(writer::MARK) {
        let mut extra = b.extra;
        for k in [writer::MARK, writer::MARK_MODEL, writer::MARK_AT] {
            extra.remove(k);
        }
        s.update_block_fields(page, block, &BlockPatch { extra: Some(extra), ..Default::default() })?;
    }
    Ok(())
}

/// What is shown of a text once somebody else changed it, and where the cursor is then (UTF-16, as Kotlin counts).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Merged {
    pub text: String,
    pub cursor: u32,
}

/// `shown` was written from `base`, and the block now says `now`.
pub fn merged(base: &str, shown: &str, now: &str, cursor: u32) -> Merged {
    let text = merge_block_text("paragraph", base, now, shown);
    let mut left = cursor as usize;
    let at = shown.char_indices().find_map(|(i, c)| if left == 0 { Some(i) } else { left = left.saturating_sub(c.len_utf16()); None }).unwrap_or(shown.len());
    let at = map_offset(&text_edits(shown, &text), at, false).min(text.len());
    let cursor = text.get(..at).unwrap_or(&text).encode_utf16().count() as u32;
    Merged { text, cursor }
}

pub fn set_done(s: &mut Store, page: &str, block: &str, done: bool) -> Result<()> {
    let b = find(s, page, block)?;
    if b.kind == "task" {
        return set_status(s, page, block, if done { "done" } else { "todo" });
    }
    s.update_block_fields(page, block, &BlockPatch { checked: Some(Some(done)), ..Default::default() })?;
    Ok(())
}

pub fn set_status(s: &mut Store, page: &str, block: &str, status: &str) -> Result<()> {
    ensure!(matches!(status, "todo" | "in_progress" | "done"), "not a status");
    let b = find(s, page, block)?;
    edit_task(s, page, &b, |m| {
        m.insert("status".into(), status.into());
        // The columns of a board follow, when they are the usual ones.
        if m.get("columnId").and_then(Value::as_str).is_some_and(|c| matches!(c, "col_todo" | "col_doing" | "col_done")) {
            m.insert("columnId".into(), match status { "done" => "col_done", "in_progress" => "col_doing", _ => "col_todo" }.into());
        }
    })
}

/// One field of a task; `None` takes it away. A to-do that is given one becomes a task.
pub fn task_field(s: &mut Store, page: &str, block: &str, key: &str, value: Option<&str>) -> Result<()> {
    let b = find(s, page, block)?;
    ensure!(b.kind == "task", "not a task");
    edit_task(s, page, &b, |m| {
        match value {
            Some(v) => m.insert(key.into(), v.into()),
            None => m.remove(key),
        };
    })
}

/// A block at the end. In a page with nothing written yet, instead of its empty paragraph.
pub fn append(s: &mut Store, page: &str, kind: &str, text: &str) -> Result<String> {
    let all = s.load_blocks(page)?;
    let empty = match all.as_slice() {
        [b] if b.kind == "paragraph" && b.text.is_empty() => Some(b.id.clone()),
        _ => None,
    };
    let id = folio_cloud_proto::Uuid::new_v4().to_string();
    put(s, page, all.last().map(|b| b.id.as_str()), kind, text, &id)?;
    if let Some(b) = empty {
        s.delete_block(page, &b)?;
    }
    Ok(id)
}

/// A block as it is stored, after `after` or at the end.
pub fn put(s: &mut Store, page: &str, after: Option<&str>, kind: &str, text: &str, id: &str) -> Result<()> {
    put_with(s, page, after, kind, text, id, Map::new())
}

pub fn put_with(s: &mut Store, page: &str, after: Option<&str>, kind: &str, text: &str, id: &str, extra: Map<String, Value>) -> Result<()> {
    let b = Block { extra, ..new_block(id, kind, text, 0) };
    insert(s, page, after, b.clone())?;
    refer(s, page, &b)
}

/// `b` after `after`, or at the end. After columns, it goes after all they have; after something in a column, in it.
pub fn insert(s: &mut Store, page: &str, after: Option<&str>, mut b: Block) -> Result<()> {
    let all = s.load_blocks(page)?;
    let at = after.and_then(|a| all.iter().position(|x| x.id == a));
    let prev = match at {
        Some(i) => {
            if let Some(l) = columns::slots_of(&all)[i] {
                b.depth = b.depth.max(all[l.list].depth + 1);
            }
            Some(all[columns::end(&all, i) - 1].id.clone())
        }
        None => after.map(str::to_string).or_else(|| all.last().map(|b| b.id.clone())),
    };
    s.insert_block_between(page, prev.as_deref(), None, &b)?;
    Ok(())
}

/// The file a block shows is used by it.
pub fn refer(s: &mut Store, page: &str, b: &Block) -> Result<()> {
    let shown = if b.kind == "image" { attachment_hash_from_path(&b.text) } else { crate::rich::file_of(b) };
    if let Some(h) = shown {
        s.add_attachment_ref(&h, page, &b.id)?;
    }
    Ok(())
}

/// What turns into something else and back besides the text: what is written in it stays.
const TURNS: &[&str] = &["table", "equation", "mermaid"];

pub fn set_kind(s: &mut Store, page: &str, block: &str, kind: &str) -> Result<()> {
    let turns = |k: &str| TEXTS.contains(&k) || TURNS.contains(&k);
    ensure!(turns(kind), "it does not turn into that");
    let b = find(s, page, block)?;
    ensure!(turns(&b.kind), "it does not turn into anything");
    let text = folio_core::table::Table::converted(&b.text, b.kind == "table", kind == "table");
    s.update_block_fields(page, block, &BlockPatch { kind: Some(kind.into()), text: (text != b.text).then_some(text), checked: Some((kind == "todo").then_some(b.checked == Some(true))), ..Default::default() })?;
    Ok(())
}

fn new_block(id: &str, kind: &str, text: &str, depth: u32) -> Block {
    Block { id: id.into(), kind: kind.into(), text: text.into(), depth, checked: (kind == "todo").then_some(false), extra: Map::new() }
}

/// What a new block after one of `kind` is.
fn after(kind: &str) -> &str {
    if matches!(kind, "bullet" | "numbered" | "todo") { kind } else { "paragraph" }
}

/// Enter: `base` becomes `before`, and `rest` a block after it, called `id`.
pub fn split(s: &mut Store, page: &str, block: &str, base: &str, before: &str, rest: &str, id: &str) -> Result<()> {
    let b = find(s, page, block)?;
    write(s, page, block, base, before)?;
    // What is written after a callout's own words is inside of it.
    let n = new_block(id, after(&b.kind), rest, b.depth + u32::from(b.kind == "callout"));
    s.insert_block_between(page, Some(block), None, &n)?;
    Ok(())
}

/// Backspace at the start: a list item becomes a paragraph, one further in comes out, and a paragraph joins the text
/// before it. Where the cursor goes: the block, and how far in it (UTF-16).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Spot {
    pub block: String,
    pub cursor: u32,
}

pub fn back(s: &mut Store, page: &str, block: &str, text: &str) -> Result<Spot> {
    let blocks = s.load_blocks(page)?;
    let i = blocks.iter().position(|b| b.id == block).context("the block is gone")?;
    let b = &blocks[i];
    let here = Spot { block: block.into(), cursor: 0 };
    if b.kind != "paragraph" && TEXTS.contains(&b.kind.as_str()) {
        set_kind(s, page, block, "paragraph")?;
        return Ok(here);
    }
    // The block before it as it is read: what is in columns is not the one before what comes after them.
    let slots = columns::slots_of(&blocks);
    let prev = i.checked_sub(1).map(|p| if slots[i].is_none() { columns::host(&blocks, &slots, p).unwrap_or(p) } else { p });
    let least = slots[i].map_or(0, |s| blocks[s.list].depth + 1);
    if slots[i].is_some_and(|s| s.lead == i) {
        return Ok(here);
    }
    if b.depth > least {
        s.update_block_fields(page, block, &BlockPatch { depth: Some(b.depth - 1), ..Default::default() })?;
        return Ok(here);
    }
    let Some(p) = prev.map(|i| &blocks[i]) else { return Ok(here) };
    if TEXTS.contains(&p.kind.as_str()) {
        let cursor = p.text.encode_utf16().count() as u32;
        s.edit_block_text(page, &p.id, &p.text, &format!("{}{text}", p.text))?;
        s.delete_block(page, block)?;
        return Ok(Spot { block: p.id.clone(), cursor });
    }
    // Something that is not text: an empty paragraph after it goes, one with text stays.
    if text.is_empty() {
        s.delete_block(page, block)?;
        return Ok(Spot { block: p.id.clone(), cursor: 0 });
    }
    Ok(here)
}

/// One more level in (`by` 1) or out (-1); never deeper than one below the block before.
pub fn indent(s: &mut Store, page: &str, block: &str, by: i32) -> Result<()> {
    let blocks = s.load_blocks(page)?;
    let i = blocks.iter().position(|b| b.id == block).context("the block is gone")?;
    let slots = columns::slots_of(&blocks);
    if slots[i].is_some_and(|s| s.lead == i) {
        return Ok(());
    }
    let least = slots[i].map_or(0, |s| blocks[s.list].depth + 1);
    let depth = blocks[i].depth.saturating_add_signed(by).min(most(&blocks, &slots, i, i.checked_sub(1))).max(least);
    if depth != blocks[i].depth {
        s.update_block_fields(page, block, &BlockPatch { depth: Some(depth), ..Default::default() })?;
    }
    Ok(())
}

/// How far in `i` can be after `prev`: one more than it; after columns, no more than them, or it would go in them.
pub fn most(blocks: &[Block], slots: &[Option<columns::Slot>], i: usize, prev: Option<usize>) -> u32 {
    let Some(p) = prev else { return 0 };
    match columns::host(blocks, slots, p) {
        Some(l) if slots[i].is_none() => blocks[l].depth,
        _ if blocks[p].kind == columns::LIST => blocks[p].depth,
        _ => blocks[p].depth + 1,
    }
}

/// One place up (`by` -1) or down (1).
pub fn shift(s: &mut Store, page: &str, block: &str, by: i32) -> Result<()> {
    let blocks = s.load_blocks(page)?;
    let i = blocks.iter().position(|b| b.id == block).context("the block is gone")?;
    let id = |i: Option<usize>| i.and_then(|i| blocks.get(i)).map(|b| b.id.as_str());
    let slots = columns::slots_of(&blocks);
    if let Some(sl) = slots[i].filter(|s| s.lead == i) {
        // In its column.
        if let Some(text) = columns::shift(&blocks[sl.list].text, block, by < 0) {
            s.edit_block_text(page, &blocks[sl.list].id, &blocks[sl.list].text, &text)?;
        }
        return Ok(());
    }
    let end = columns::end(&blocks, i);
    let near = if by < 0 { i.checked_sub(1) } else { Some(end).filter(|e| *e < blocks.len()) };
    if slots[i].is_none() && near.is_some_and(|n| end > i + 1 || slots[n].is_some() || blocks[n].kind == columns::LIST) {
        // Columns go with all they have, and what goes past them goes past all of it.
        let near = near.unwrap_or(0);
        let mut last = if by < 0 { columns::host(&blocks, &slots, near).unwrap_or(near).checked_sub(1) } else { Some(columns::end(&blocks, near) - 1) }.map(|p| blocks[p].id.clone());
        for b in &blocks[i..end] {
            let now = s.load_blocks(page)?;
            let at = last.as_ref().and_then(|l| now.iter().position(|x| x.id == *l)).map_or(0, |p| p + 1);
            let next = now[at..].iter().find(|x| x.id != b.id).map(|x| x.id.clone());
            s.move_block(page, &b.id, last.as_deref(), next.as_deref())?;
            last = Some(b.id.clone());
        }
        return Ok(());
    }
    if by < 0 && i > 0 {
        s.move_block(page, block, id(i.checked_sub(2)), id(Some(i - 1)))?;
    } else if by > 0 && i + 1 < blocks.len() {
        s.move_block(page, block, id(Some(i + 1)), id(Some(i + 2)))?;
    }
    Ok(())
}

/// A block called `id` after `after` (`None`: at the end). `task`: a real task, with its title.
pub fn add(s: &mut Store, page: &str, after: Option<&str>, kind: &str, text: &str, due: Option<&str>, id: &str) -> Result<()> {
    // A chart is a database seen as one.
    let mut b = new_block(id, if kind == "chart" { "database" } else { kind }, text, 0);
    match kind {
        "task" => {
            let mut m = Map::new();
            m.insert("v".into(), 4.into());
            m.insert("title".into(), text.into());
            m.insert("status".into(), "todo".into());
            if let Some(d) = due {
                m.insert("dueDate".into(), d.into());
            }
            b.text = serde_json::to_string(&m)?;
        }
        "divider" | "toc" | "breadcrumb" => {}
        "canvas" => b.text = folio_core::canvas::CanvasData::default().encode(),
        "table" => b.text = folio_core::table::Table::empty(3, 2).encode(),
        // Its columns are the usual ones.
        "kanban" => {}
        "database" => b.text = folio_core::database::Database::empty().encode(),
        "chart" => b.text = folio_core::database::Database::with_chart().encode(),
        "drive" => b.text = folio_interop::drive_data::DriveData::default().encode(),
        "equation" | "mermaid" => {}
        "column_list" => b.text = folio_interop::composite::Columns::empty(&mut || folio_interop::composite::new_inner_id("m")).encode(),
        "template_button" => b.text = folio_interop::composite::Template::default_new().encode(),
        k => ensure!(TEXTS.contains(&k), "not a kind of text"),
    }
    insert(s, page, after, b)?;
    if !TEXTS.contains(&kind) && kind != "task" {
        crate::put::drop_empty(s, page, after)?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Task {
    pub page: String,
    pub page_title: String,
    pub block: String,
    pub text: String,
    pub done: bool,
    /// `todo`, `in_progress` or `done`. A to-do of a page has no other.
    pub status: String,
    /// A `task`, which can be given a date; not a to-do.
    pub real: bool,
    pub due: Option<String>,
    /// Minutes since midnight, if it is due at a time.
    pub minute: Option<u32>,
    pub priority: Option<String>,
    #[uniffi(default)]
    pub tags: Vec<String>,
    #[uniffi(default)]
    pub assignee: Option<String>,
}

impl Task {
    pub fn of(t: folio_store::queries::TaskItem) -> Task {
        Task {
            minute: minute(raw(&t).as_ref()),
            status: raw(&t).as_ref().and_then(|v| v.as_object()).map(status_of).unwrap_or_else(|| if t.done { "done" } else { "todo" }.into()),
            real: t.raw.is_some(),
            page: t.page_id,
            page_title: t.page_title,
            block: t.block_id,
            text: plain(&t.text),
            done: t.done,
            due: t.due,
            priority: t.priority.map(|p| format!("{p:?}").to_lowercase()),
            tags: t.tags,
            assignee: t.assignee,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_grounds_take_their_colour() {
        let p = pieces("a ~={red}b=~ =={purple}c==");
        assert_eq!(p.iter().map(|p| (p.text.as_str(), p.ink.as_deref(), p.highlight.as_deref())).collect::<Vec<_>>(), [
            ("a ", None, None), ("b", Some("red"), None), (" ", None, None), ("c", None, Some("purple")),
        ]);
        // Counted as Kotlin does: the smile is two.
        let red = || Some("red".to_string());
        let on = paint_part("😀 hola".into(), 3, 7, true, red());
        assert_eq!((on.text.as_str(), on.from, on.to), ("😀 ~={red}hola=~", 10, 14));
        let off = paint_part(on.text.clone(), on.from, on.to, true, red());
        assert_eq!((off.text.as_str(), off.from, off.to), ("😀 hola", 3, 7));
        assert_eq!(paint_part(on.text, on.from, on.to, false, Some("gray".into())).text, "😀 ~={red}=={gray}hola===~");
        assert_eq!(paint_all("=={gray}a==".into(), Some("gray".into())), "a");
        assert_eq!(paint_all("a ==b==".into(), Some("gray".into())), "=={gray}a b==");
    }
}
