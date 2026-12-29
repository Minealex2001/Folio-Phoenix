//! Pages and calendar items → passages ("chunks") for the index.
//!
//! Decisions (docs/QUILL_ARQUITECTURA.md):
//! - A chunk never crosses pages. Page text is grouped in reading order into chunks of ~250-400 words,
//!   cut between blocks; a heading starts a new chunk once the current one has some body
//!   ([`MIN_SECTION_WORDS`]), and a chunk that starts inside a section repeats its heading as first line.
//!   A single block longer than [`MAX_WORDS`] is cut into windows of [`TARGET_WORDS`] words.
//! - Sizes are in **weighted words** ([`weight`]): the words, or the bytes / [`BYTES_PER_WORD`] when that is
//!   more. Prose is unchanged (a Spanish word is ~6 bytes with its space); text with few spaces (links, code,
//!   tables, JSON, base64, CJK) is cut by its bytes, so a chunk never holds thousands of tokens in a handful
//!   of «words» (the embedding model takes 2048 tokens; the embedder cuts whatever is still longer).
//! - Every **task** block is its own chunk (kind `task`): its title, status, dates, priority, assignee,
//!   tags, description and subtasks written out in Spanish, so «¿qué vence el viernes?» finds it and a
//!   citation opens that exact block. Simple to-dos (`todo`) stay in the page text as `[ ]` / `[x]` lines.
//! - Every **meeting** (`meeting_note` block) gives chunks of kind `meeting`: one with its title, date,
//!   summary, decisions, action items and preparation notes, then the transcript cut at turn boundaries
//!   (`Hablante: palabras` lines kept as written), each chunk headed by the meeting title and date.
//! - Blocks whose text is JSON give their readable text (tables, databases, canvas, columns); attachments,
//!   media, dividers, navigation blocks, Kanban (its cards are the task blocks), template buttons and
//!   integration cards give nothing.
//! - A page with no text still gets one chunk (its title), so «¿tengo una página sobre X?» finds it.
//! - A calendar event (own or of a subscription) is one chunk: title, when (Spanish, local time),
//!   repetition, place, calendar and notes.
//! - Deterministic: the same input gives the same chunks and hashes ([`CHUNKER_VERSION`] is in the hash),
//!   so unchanged chunks keep their vectors.

use folio_core::Block;
use folio_core::calendar::date::{MONTHS_ES, WEEKDAYS_ES, civil_from_days, parse_iso, weekday};
use folio_core::calendar::repeat::Repeat;
use folio_core::calendar::{ItemData, When};
use folio_store::{QuillChunk, QuillEventSource};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::SourceKind;

/// Bump when the chunk text changes for the same input: every source is chunked again; chunks whose text
/// did not change keep their rows and vectors (the hash does not include this version, see [`HASH_VERSION`]).
/// 2: sizes in weighted words ([`weight`]), so long text with few spaces is cut by its bytes.
pub const CHUNKER_VERSION: u32 = 2;
/// Part of each chunk's hash. Bump only when the same text must get a new vector (never so far): bumping it
/// re-embeds the whole notebook.
const HASH_VERSION: u32 = 1;
/// One weighted word per this many bytes (UTF-8): MAX_WORDS × 8 = 3200 bytes at most per chunk. Measured
/// with EmbeddingGemma 2 on llama-server b12977 (`/tokenize`): links and base64 take ~1.7 bytes per token,
/// CJK ~3.7, Spanish prose ~4.4; so even the densest chunk stays under ~1900 tokens of the 2048 the model
/// takes, and the embedder cuts whatever is still longer. Prose (~6 bytes per word) is measured by its words.
pub const BYTES_PER_WORD: usize = 8;
pub const TARGET_WORDS: usize = 300;
pub const MAX_WORDS: usize = 400;
/// A heading closes the current chunk only if it already has this many words (tiny sections merge).
pub const MIN_SECTION_WORDS: usize = 80;

/// In a database read whole: what it says ([`folio_core::database::Database::in_words`]).
pub const IN_WORDS: &str = "inWords";

/// The page or event a chunk was made from is identified by the caller; a chunk only needs this context.
pub struct ChunkCtx<'a> {
    /// Local zone's UTC offset (ms) at a UTC instant (ms), for meeting and event times.
    pub offset_at: &'a dyn Fn(i64) -> i64,
}

fn utc(_: i64) -> i64 {
    0
}

impl Default for ChunkCtx<'static> {
    /// Times in UTC (tests).
    fn default() -> Self {
        Self { offset_at: &utc }
    }
}

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// The size of a text for chunking: its words, or its bytes / [`BYTES_PER_WORD`] when that is more.
pub fn weight(s: &str) -> usize {
    words(s).max(s.len().div_ceil(BYTES_PER_WORD))
}

/// A text heavier than [`MAX_WORDS`] → pieces of about [`TARGET_WORDS`] weighted words, cut between words;
/// a single «word» longer than that (a long link, base64) is cut inside, on a character boundary.
fn windows(text: &str) -> Vec<String> {
    let max_bytes = TARGET_WORDS * BYTES_PER_WORD;
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_words = 0usize;
    let push = |cur: &mut String, cur_words: &mut usize, out: &mut Vec<String>| {
        if !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
        *cur_words = 0;
    };
    for w in text.split_whitespace() {
        let mut w = w;
        while w.len() > max_bytes {
            push(&mut cur, &mut cur_words, &mut out);
            let cut = w.floor_char_boundary(max_bytes);
            out.push(w[..cut].to_string());
            w = &w[cut..];
        }
        if w.is_empty() {
            continue;
        }
        if cur_words + 1 > TARGET_WORDS || cur.len() + 1 + w.len() > max_bytes {
            push(&mut cur, &mut cur_words, &mut out);
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
        cur_words += 1;
    }
    push(&mut cur, &mut cur_words, &mut out);
    out
}

fn hash_of(kind: SourceKind, owner: &str, title: &str, text: &str) -> String {
    let mut h = Sha256::new();
    h.update(HASH_VERSION.to_le_bytes());
    for part in [kind.id(), owner, title, text] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    let d = h.finalize();
    d.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn make(kind: SourceKind, page_id: Option<&str>, event_id: Option<&str>, block_ids: Vec<String>, title: &str, text: String) -> QuillChunk {
    let owner = page_id.or(event_id).unwrap_or("");
    QuillChunk {
        kind: kind.id().to_string(),
        page_id: page_id.map(str::to_string),
        event_id: event_id.map(str::to_string),
        block_ids,
        title: title.to_string(),
        hash: hash_of(kind, owner, title, &text),
        text,
    }
}

// ------------------------------------------------------------------ dates in Spanish

/// «lunes, 14 de diciembre de 2026».
pub fn day_es(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{}, {d} de {} de {y}", WEEKDAYS_ES[weekday(day) as usize % 7], MONTHS_ES[(m as usize).clamp(1, 12) - 1])
}

/// [`day_es`] in the interface language («Monday, December 14, 2026» in English). What Quill's texts for the user and
/// its instructions use; the index keeps [`day_es`] (it is data, and its hashes must not change with the language).
pub fn day_loc(day: i64) -> String {
    match folio_i18n::lang() {
        folio_i18n::Lang::Es => day_es(day),
        folio_i18n::Lang::En => day_en(day),
        _ => format!("{}, {}", folio_i18n::tr(&format!("common-weekday-{}", weekday(day) + 1)), folio_i18n::date(day)),
    }
}

const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// «Monday, December 14, 2026»: what the model reads (its instructions and the tools' results are English).
pub fn day_en(day: i64) -> String {
    const WD: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let (y, m, d) = civil_from_days(day);
    format!("{}, {} {d}, {y}", WD[weekday(day) as usize % 7], MONTHS_EN[(m as usize).clamp(1, 12) - 1])
}

/// «March 3, 2025»: a day without its weekday, for the model.
pub fn date_en(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{} {d}, {y}", MONTHS_EN[(m as usize).clamp(1, 12) - 1])
}

/// [`date_es`] in the interface language («March 3, 2025» in English).
pub fn date_loc(day: i64) -> String {
    folio_i18n::date(day)
}

/// A time of day as «a las 10:30» / «at 10:30» after a day.
pub fn day_at_loc(day: i64, min: u32) -> String {
    folio_i18n::tr!("quillcore-day-at", day = day_loc(day), time = hhmm(min))
}

/// Today (UTC) as days since 1970-01-01.
pub fn today_utc() -> i64 {
    let ms = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    ms.div_euclid(86_400_000)
}

/// A day without its weekday: «3 de marzo de 2025».
pub fn date_es(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{d} de {} de {y}", MONTHS_ES[(m as usize).clamp(1, 12) - 1])
}

fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// A stored task date (`YYYY-MM-DD`, optionally `THH:MM…`) in Spanish; the raw text if unreadable.
fn task_date_es(s: &str) -> String {
    match parse_iso(s) {
        Some(day) => {
            let time = s.get(10..).and_then(|t| t.strip_prefix('T')).and_then(|t| t.get(..5)).filter(|t| t.as_bytes().get(2) == Some(&b':'));
            match time {
                Some(t) if t != "00:00" => format!("{} a las {t}", day_es(day)),
                _ => day_es(day),
            }
        }
        None => s.to_string(),
    }
}

// ------------------------------------------------------------------ block text

fn str_of<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// `[label](folio://…)` → `label`: internal link targets are noise for the model.
fn clean_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("](folio://") {
        let Some(close) = rest[i..].find(')') else { break };
        out.push_str(&rest[..i + 1]);
        rest = &rest[i + close + 1..];
    }
    out.push_str(rest);
    out
}

fn table_text(text: &str) -> Option<String> {
    let v: Value = serde_json::from_str(text).ok()?;
    let rows = v.get("rows")?.as_array()?;
    let lines: Vec<String> = rows
        .iter()
        .filter_map(Value::as_array)
        .map(|r| r.iter().map(|c| c.as_str().map(str::to_string).unwrap_or_else(|| if c.is_null() { String::new() } else { c.to_string() })).collect::<Vec<_>>().join(" | "))
        .filter(|l| l.chars().any(|c| c.is_alphanumeric()))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn columns_text(text: &str) -> Option<String> {
    let v: Value = serde_json::from_str(text).ok()?;
    let mut lines = Vec::new();
    for col in v.get("columns")?.as_array()? {
        for b in col.get("blocks").and_then(Value::as_array).into_iter().flatten() {
            if let Ok(b) = serde_json::from_value::<Block>(b.clone()) {
                if let Some(t) = block_text(&b) {
                    lines.push(t);
                }
            }
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn heading_level(kind: &str) -> Option<u8> {
    match kind {
        "h1" | "heading1" => Some(1),
        "h2" | "heading2" => Some(2),
        "h3" | "heading3" => Some(3),
        _ => None,
    }
}

/// The readable text of a plain block (not task, meeting or heading), or `None` if it has none.
fn block_text(b: &Block) -> Option<String> {
    let t = b.text.trim();
    let indent = "  ".repeat(b.depth.min(8) as usize);
    let body = match b.kind.as_str() {
        "paragraph" | "text" | "toggle" | "callout" => clean_inline(t),
        "quote" => format!("> {}", clean_inline(t)),
        "bullet" | "bulleted" | "numbered" => format!("- {}", clean_inline(t)),
        "todo" | "checkbox" => {
            if t.is_empty() {
                return None;
            }
            let mark = if b.checked == Some(true) { "[x]" } else { "[ ]" };
            let due = str_of(&b.extra, "dueDate").map(|d| format!(" (vence: {})", task_date_es(d))).unwrap_or_default();
            format!("- {mark} {}{due}", clean_inline(t))
        }
        "h1" | "heading1" | "h2" | "heading2" | "h3" | "heading3" => format!("{} {}", "#".repeat(heading_level(&b.kind).unwrap_or(1) as usize + 1), clean_inline(t)),
        "code" => format!("```\n{t}\n```"),
        "equation" => format!("Ecuación: {t}"),
        "mermaid" => format!("Diagrama:\n{t}"),
        "table" => table_text(t)?,
        "database" if str_of(&b.extra, IN_WORDS).is_some() => str_of(&b.extra, IN_WORDS)?.to_string(),
        "database" | "canvas" => folio_store::readable::readable_text(&b.kind, t)?,
        "column_list" => columns_text(t)?,
        "bookmark" | "embed" => {
            let url = str_of(&b.extra, "url").unwrap_or("");
            match (t.is_empty(), url.is_empty()) {
                (true, true) => return None,
                (false, true) => format!("Enlace: {t}"),
                (true, false) => format!("Enlace: {url}"),
                (false, false) => format!("Enlace: {t} ({url})"),
            }
        }
        // Media, attachments, navigation, Kanban (its cards are task blocks), template buttons, integrations.
        "divider" | "image" | "file" | "audio" | "video" | "drive" | "template_button" | "child_page" | "toc" | "breadcrumb" | "kanban"
        // A «Página incrustada»: its text lives (and is indexed) in the page it shows.
        | "pageEmbed"
        | "spotify" | "systemMedia" => return None,
        // Unknown kinds: their text if it reads like text.
        _ => {
            if t.starts_with('{') || t.starts_with('[') {
                return None;
            }
            clean_inline(t)
        }
    };
    if !body.chars().any(|c| c.is_alphanumeric()) {
        return None;
    }
    Some(format!("{indent}{body}"))
}

// ------------------------------------------------------------------ tasks

fn status_es(s: &str) -> &'static str {
    match s {
        "done" => "hecha",
        "in_progress" => "en curso",
        _ => "pendiente",
    }
}

fn priority_es(s: &str) -> Option<&'static str> {
    Some(match s.trim().to_ascii_lowercase().as_str() {
        "highest" | "urgent" | "critical" => "urgente",
        "high" => "alta",
        "medium" | "normal" => "media",
        "low" => "baja",
        "lowest" => "muy baja",
        _ => return None,
    })
}

/// A task block's JSON → its text (None if unreadable or empty).
fn task_text(b: &Block) -> Option<String> {
    let v: Value = serde_json::from_str(&b.text).ok()?;
    let m = v.as_object()?;
    let title = str_of(m, "title").unwrap_or("");
    let description = str_of(m, "description").unwrap_or("");
    if title.is_empty() && description.is_empty() {
        return None;
    }
    let mut lines = vec![format!("Tarea: {}", if title.is_empty() { "(sin título)" } else { title })];
    lines.push(format!("Estado: {}", status_es(str_of(m, "status").unwrap_or("todo"))));
    if let Some(d) = str_of(m, "startDate") {
        lines.push(format!("Empieza: {}", task_date_es(d)));
    }
    if let Some(d) = str_of(m, "dueDate") {
        lines.push(format!("Vence: {}", task_date_es(d)));
    }
    if let Some(p) = str_of(m, "priority").and_then(priority_es) {
        lines.push(format!("Prioridad: {p}"));
    }
    if let Some(a) = str_of(m, "assignee") {
        lines.push(format!("Asignada a: {a}"));
    }
    let tags: Vec<&str> = m.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).collect()).unwrap_or_default();
    if !tags.is_empty() {
        lines.push(format!("Etiquetas: {}", tags.join(", ")));
    }
    if m.get("blocked").and_then(Value::as_bool) == Some(true) {
        match str_of(m, "blockedReason") {
            Some(r) => lines.push(format!("Bloqueada: {r}")),
            None => lines.push("Bloqueada".into()),
        }
    }
    if let Some(r) = str_of(m, "recurrence") {
        let r = match r {
            "daily" => "cada día",
            "weekly" => "cada semana",
            "monthly" => "cada mes",
            "yearly" => "cada año",
            other => other,
        };
        lines.push(format!("Se repite: {r}"));
    }
    if !description.is_empty() {
        lines.push(description.to_string());
    }
    let subs: Vec<String> = m
        .get("subtasks")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_object)
                .filter_map(|s| {
                    let t = str_of(s, "title")?;
                    let done = match str_of(s, "status") {
                        Some(st) => st == "done",
                        None => s.get("done").and_then(Value::as_bool) == Some(true),
                    };
                    let due = str_of(s, "dueDate").map(|d| format!(" (vence: {})", task_date_es(d))).unwrap_or_default();
                    Some(format!("- [{}] {t}{due}", if done { "x" } else { " " }))
                })
                .collect()
        })
        .unwrap_or_default();
    if !subs.is_empty() {
        lines.push("Subtareas:".into());
        lines.extend(subs);
    }
    Some(lines.join("\n"))
}

// ------------------------------------------------------------------ meetings

/// Chunks of one `meeting_note` block.
fn meeting_chunks(page_id: &str, page_title: &str, b: &Block, ctx: &ChunkCtx) -> Vec<QuillChunk> {
    let x = &b.extra;
    let name = str_of(x, "meetingNoteTitle").unwrap_or(page_title);
    let date = x.get("meetingNoteStartedAtMs").and_then(Value::as_i64).map(|ms| {
        let w = When::Instant(ms).to_wall(ctx.offset_at);
        format!("{}, {}", day_es(w.day), hhmm(w.min))
    });
    let head = match &date {
        Some(d) => format!("Reunión: {name} ({d})"),
        None => format!("Reunión: {name}"),
    };
    let ids = vec![b.id.clone()];
    let mut out = Vec::new();

    // Summary, decisions, action items, preparation notes.
    let mut lines = vec![head.clone()];
    if let Some(s) = x.get("meetingNoteSummary").and_then(Value::as_object) {
        if let Some(n) = str_of(s, "narrative") {
            lines.push(format!("Resumen: {n}"));
        }
        let list = |k: &str, field: &str| -> Vec<String> {
            s.get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string).or_else(|| v.get(field).and_then(Value::as_str).map(str::to_string))).filter(|t| !t.trim().is_empty()).collect())
                .unwrap_or_default()
        };
        for (label, k, field) in [("Puntos clave", "keyPoints", "text"), ("Decisiones", "decisions", "text"), ("Acciones", "actionItems", "title")] {
            let items = list(k, field);
            if !items.is_empty() {
                lines.push(format!("{label}:"));
                lines.extend(items.into_iter().map(|t| format!("- {t}")));
            }
        }
    }
    if let Some(p) = str_of(x, "meetingNotePrepNotes") {
        lines.push(format!("Notas de preparación: {p}"));
    }
    if lines.len() > 1 || b.text.trim().is_empty() {
        out.push(make(SourceKind::Meeting, Some(page_id), None, ids.clone(), page_title, lines.join("\n")));
    }

    // Transcript, cut at turns.
    let turns: Vec<&str> = b.text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut cur: Vec<String> = Vec::new();
    let mut cur_words = 0usize;
    let mut part = 0usize;
    let mut flush = |cur: &mut Vec<String>, cur_words: &mut usize, out: &mut Vec<QuillChunk>| {
        if cur.is_empty() {
            return;
        }
        part += 1;
        let text = format!("{head}\nTranscripción (parte {part}):\n{}", cur.join("\n"));
        out.push(make(SourceKind::Meeting, Some(page_id), None, ids.clone(), page_title, text));
        cur.clear();
        *cur_words = 0;
    };
    for t in turns {
        let w = weight(t);
        if w > MAX_WORDS {
            flush(&mut cur, &mut cur_words, &mut out);
            // A very long turn: keep the speaker label on each piece.
            let (label, body) = match t.split_once(": ") {
                Some((l, rest)) if l.len() <= 40 && !l.contains('.') => (Some(l), rest),
                _ => (None, t),
            };
            for piece in windows(body) {
                let line = match label {
                    Some(l) => format!("{l}: {piece}"),
                    None => piece,
                };
                cur_words = weight(&line);
                cur.push(line);
                flush(&mut cur, &mut cur_words, &mut out);
            }
            continue;
        }
        if cur_words + w > MAX_WORDS || (cur_words >= TARGET_WORDS) {
            flush(&mut cur, &mut cur_words, &mut out);
        }
        cur.push(t.to_string());
        cur_words += w;
    }
    flush(&mut cur, &mut cur_words, &mut out);
    out
}

// ------------------------------------------------------------------ pages

struct Acc {
    ids: Vec<String>,
    lines: Vec<String>,
    words: usize,
    /// Words of body (not the repeated heading).
    body: usize,
}

impl Acc {
    fn new() -> Self {
        Self { ids: Vec::new(), lines: Vec::new(), words: 0, body: 0 }
    }
}

/// A page and its blocks → chunks, in reading order: the page text, tasks and meetings each where they
/// appear (a task or meeting closes the text chunk before it, so `ord` follows the page).
pub fn chunk_page(page_id: &str, title: &str, blocks: &[Block], ctx: &ChunkCtx) -> Vec<QuillChunk> {
    let mut out: Vec<QuillChunk> = Vec::new();
    let mut acc = Acc::new();
    let mut heading: Option<String> = None;
    let title = title.trim();

    let flush = |acc: &mut Acc, out: &mut Vec<QuillChunk>| {
        if acc.body > 0 {
            out.push(make(SourceKind::Page, Some(page_id), None, std::mem::take(&mut acc.ids), title, acc.lines.join("\n")));
        }
        *acc = Acc::new();
    };
    let start_with_heading = |acc: &mut Acc, heading: &Option<String>| {
        if acc.lines.is_empty() {
            if let Some(h) = heading {
                acc.words += weight(h);
                acc.lines.push(h.clone());
            }
        }
    };

    for b in blocks {
        if b.kind == "task" {
            if let Some(t) = task_text(b) {
                flush(&mut acc, &mut out);
                out.push(make(SourceKind::Task, Some(page_id), None, vec![b.id.clone()], title, t));
            }
            continue;
        }
        if b.kind == "meeting_note" {
            flush(&mut acc, &mut out);
            out.extend(meeting_chunks(page_id, title, b, ctx));
            continue;
        }
        if heading_level(&b.kind).is_some() {
            let Some(text) = block_text(b) else { continue };
            // Close the chunk at a heading once it has some body; tiny sections merge with the next one.
            if acc.body >= MIN_SECTION_WORDS || (acc.body > 0 && acc.words + weight(&text) > MAX_WORDS) {
                flush(&mut acc, &mut out);
            }
            heading = Some(text.clone());
            acc.words += weight(&text);
            acc.lines.push(text);
            acc.ids.push(b.id.clone());
            continue;
        }
        let Some(text) = block_text(b) else { continue };
        let w = weight(&text);
        if w > MAX_WORDS {
            flush(&mut acc, &mut out);
            for piece in windows(&text) {
                start_with_heading(&mut acc, &heading);
                acc.body += weight(&piece).max(1);
                acc.lines.push(piece);
                acc.ids.push(b.id.clone());
                flush(&mut acc, &mut out);
            }
            continue;
        }
        if acc.body > 0 && acc.words + w > MAX_WORDS {
            flush(&mut acc, &mut out);
        }
        start_with_heading(&mut acc, &heading);
        acc.lines.push(text);
        acc.ids.push(b.id.clone());
        acc.words += w;
        acc.body += w;
    }
    // A trailing heading with no body still says something.
    if acc.body == 0 && !acc.ids.is_empty() {
        acc.body = 1;
    }
    flush(&mut acc, &mut out);
    if out.is_empty() && !title.is_empty() {
        out.push(make(SourceKind::Page, Some(page_id), None, Vec::new(), title, title.to_string()));
    }
    out
}

// ------------------------------------------------------------------ events

/// When an item happens, in Spanish and local time.
pub fn when_es(d: &ItemData, offset_at: &dyn Fn(i64) -> i64) -> String {
    match (d.start, d.end) {
        (When::Date(s), end) => {
            let last = match end {
                Some(When::Date(e)) if e > s + 1 => Some(e - 1), // exclusive end
                _ => None,
            };
            match last {
                Some(l) => format!("del {} al {} (todo el día)", day_es(s), day_es(l)),
                None => format!("{} (todo el día)", day_es(s)),
            }
        }
        (start, end) => {
            let a = start.to_wall(offset_at);
            match end.map(|e| e.to_wall(offset_at)) {
                Some(b) if b.day == a.day => format!("{}, de {} a {}", day_es(a.day), hhmm(a.min), hhmm(b.min)),
                Some(b) if b > a => format!("desde el {} a las {} hasta el {} a las {}", day_es(a.day), hhmm(a.min), day_es(b.day), hhmm(b.min)),
                _ => format!("{}, a las {}", day_es(a.day), hhmm(a.min)),
            }
        }
    }
}

/// One calendar item → one chunk (`event_id` = the item's id as the store names it).
pub fn chunk_event(src: &QuillEventSource, ctx: &ChunkCtx) -> QuillChunk {
    let d = &src.data;
    let title = d.title.trim();
    let shown = if title.is_empty() { "(sin título)" } else { title };
    let mut lines = vec![if src.is_task { format!("Tarea del calendario: {shown}") } else { format!("Evento: {shown}") }];
    lines.push(format!("Cuándo: {}", when_es(d, ctx.offset_at)));
    if let Some(rule) = d.rrule.as_deref() {
        let start_day = d.start.to_wall(ctx.offset_at).day;
        let summary = Repeat::from_rrule(rule, start_day).map(|r| r.summary(start_day)).unwrap_or_else(|| "sí (regla personalizada)".into());
        lines.push(format!("Se repite: {summary}"));
    }
    if !d.location.trim().is_empty() {
        lines.push(format!("Dónde: {}", d.location.trim()));
    }
    if !src.calendar.trim().is_empty() {
        lines.push(format!("Calendario: {}", src.calendar.trim()));
    }
    if !d.notes.trim().is_empty() {
        lines.push(format!("Notas: {}", d.notes.trim()));
    }
    make(SourceKind::Event, None, Some(&src.id), Vec::new(), shown, lines.join("\n"))
}

/// The text given to an embedding model for a chunk (title, then text).
pub fn embed_text(title: &str, text: &str) -> String {
    if text.starts_with(title) { text.to_string() } else { format!("{title}\n\n{text}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PROSE_HASH_V1: &str = "51ca942dcf695ba26829e7bae6530830";

    fn blk(id: &str, kind: &str, text: &str) -> Block {
        Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Map::new() }
    }

    fn lorem(n: usize, word: &str) -> String {
        vec![word; n].join(" ")
    }

    #[test]
    fn short_page_is_one_chunk_with_all_its_blocks() {
        let blocks = vec![blk("a", "h1", "Plan"), blk("b", "paragraph", "Comprar **pan** y [leche](folio://open/x)"), blk("c", "divider", ""), blk("d", "bullet", "uno")];
        let c = chunk_page("p", "Compras", &blocks, &ChunkCtx::default());
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].block_ids, vec!["a", "b", "d"]);
        assert_eq!(c[0].text, "## Plan\nComprar **pan** y [leche]\n- uno");
        assert_eq!(c[0].kind, "page");
        assert_eq!(c[0].title, "Compras");
    }

    #[test]
    fn long_pages_split_at_blocks_and_headings_and_repeat_the_heading() {
        let mut blocks = vec![blk("h", "h2", "Sección A")];
        for i in 0..6 {
            blocks.push(blk(&format!("b{i}"), "paragraph", &lorem(120, "palabra")));
        }
        blocks.push(blk("h2", "h2", "Sección B"));
        blocks.push(blk("z", "paragraph", &lorem(30, "otra")));
        let c = chunk_page("p", "T", &blocks, &ChunkCtx::default());
        for ch in &c {
            assert!(words(&ch.text) <= MAX_WORDS + 5, "{}", words(&ch.text));
        }
        assert!(c.len() >= 3);
        assert!(c[1].text.starts_with("### Sección A\n"), "continuation repeats its heading");
        assert!(c.last().unwrap().text.starts_with("### Sección B"));
        // deterministic
        assert_eq!(c, chunk_page("p", "T", &blocks, &ChunkCtx::default()));
        // a giant block is cut into windows
        let c = chunk_page("p", "T", &[blk("g", "paragraph", &lorem(1000, "x"))], &ChunkCtx::default());
        assert_eq!(c.len(), 4);
        assert!(c.iter().all(|ch| ch.block_ids == vec!["g"]));
    }

    #[test]
    fn text_with_few_spaces_is_cut_by_its_bytes() {
        let max = MAX_WORDS * BYTES_PER_WORD + 64; // + a repeated heading
        // one «word» of 20 KB (base64, a pasted log line), a link-dense list, CJK without spaces
        let base64 = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo0NTY3".repeat(500);
        let links = (0..300).map(|i| format!("https://example.org/ruta/muy/larga/{i}?q=abcdefghij&r=klmnopqrst")).collect::<Vec<_>>().join(" ");
        let cjk = "索引の断片を作る".repeat(400);
        for text in [&base64, &links, &cjk] {
            let c = chunk_page("p", "T", &[blk("h", "h2", "Datos"), blk("g", "paragraph", text)], &ChunkCtx::default());
            assert!(c.len() > 1, "cut");
            for ch in &c {
                assert!(ch.text.len() <= max, "{} bytes", ch.text.len());
            }
            // nothing lost: every character of the block is in some chunk
            let kept: usize = c.iter().map(|ch| ch.text.trim_start_matches("### Datos").chars().filter(|c| !c.is_whitespace()).count()).sum();
            assert_eq!(kept, text.chars().filter(|c| !c.is_whitespace()).count());
        }
        // a long meeting turn without spaces too
        let mut b = blk("m", "meeting_note", &format!("Ana: {base64}"));
        b.extra.insert("meetingNoteTitle".into(), json!("Revisión"));
        let c = chunk_page("p", "T", &[b], &ChunkCtx::default());
        assert!(c.iter().all(|ch| ch.text.len() <= max + 100), "{:?}", c.iter().map(|ch| ch.text.len()).collect::<Vec<_>>());
        assert!(c.iter().skip(1).all(|ch| ch.text.contains("\nAna: ")), "the speaker on every piece");
    }

    #[test]
    fn prose_chunks_keep_their_hash_across_chunker_versions() {
        // Version 2 changed only text with few spaces: prose keeps its chunks and, since the hash does not
        // include CHUNKER_VERSION, its vectors. The value is the hash version 1 gave for this chunk.
        let c = chunk_page("p", "T", &[blk("a", "paragraph", "Reunión con el equipo de ventas el martes.")], &ChunkCtx::default());
        assert_eq!(c[0].hash, PROSE_HASH_V1);
        assert_eq!(weight("hola qué tal"), 3);
        assert_eq!(weight(&"x".repeat(79)), 10);
    }

    #[test]
    fn tasks_are_their_own_chunks_in_spanish() {
        let task = json!({"title": "Enviar informe", "status": "in_progress", "dueDate": "2026-12-18T09:30:00", "priority": "high",
            "assignee": "Lucía", "tags": ["q4"], "description": "Con las cifras", "subtasks": [{"title": "Cifras", "status": "done"}]});
        let blocks = vec![blk("a", "paragraph", "Antes"), blk("t", "task", &task.to_string()), blk("b", "paragraph", "Después")];
        let c = chunk_page("p", "Trabajo", &blocks, &ChunkCtx::default());
        assert_eq!(c.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(), vec!["page", "task", "page"]);
        let t = &c[1].text;
        assert!(t.contains("Tarea: Enviar informe"));
        assert!(t.contains("Estado: en curso"));
        assert!(t.contains("Vence: viernes, 18 de diciembre de 2026 a las 09:30"), "{t}");
        assert!(t.contains("Prioridad: alta") && t.contains("Asignada a: Lucía") && t.contains("- [x] Cifras"));
        assert_eq!(c[1].block_ids, vec!["t"]);
    }

    #[test]
    fn meetings_split_by_turns_with_speakers() {
        let mut lines = Vec::new();
        for i in 0..40 {
            lines.push(format!("Hablante {}: {}", i % 3 + 1, lorem(30, "dato")));
        }
        let mut b = blk("m", "meeting_note", &lines.join("\n"));
        b.extra.insert("meetingNoteTitle".into(), json!("Revisión semanal"));
        b.extra.insert("meetingNoteStartedAtMs".into(), json!(1_781_000_000_000i64));
        b.extra.insert("meetingNoteSummary".into(), json!({"narrative": "Se habló del presupuesto", "decisions": [{"text": "Subir precios"}], "actionItems": [{"title": "Llamar a Ana"}]}));
        let c = chunk_page("p", "Reuniones", &[b], &ChunkCtx::default());
        assert!(c.iter().all(|c| c.kind == "meeting" && c.block_ids == vec!["m"]));
        assert!(c[0].text.contains("Resumen: Se habló del presupuesto") && c[0].text.contains("- Subir precios") && c[0].text.contains("- Llamar a Ana"));
        assert!(c.len() >= 4);
        for ch in &c[1..] {
            assert!(ch.text.starts_with("Reunión: Revisión semanal ("), "{}", &ch.text[..60]);
            let body = ch.text.lines().skip(2);
            assert!(body.into_iter().all(|l| l.starts_with("Hablante ")));
        }
    }

    #[test]
    fn json_blocks_read_as_text_and_media_is_skipped() {
        let blocks = vec![
            blk("t", "table", r#"{"rows":[["Nombre","Cantidad"],["Papel","12"]]}"#),
            blk("i", "image", "attachments/a.png"),
            blk("c", "column_list", r#"{"v":2,"columns":[{"blocks":[{"id":"x","type":"paragraph","text":"Izquierda"}]},{"blocks":[{"id":"y","type":"paragraph","text":"Derecha"}]}]}"#),
            blk("k", "bookmark", "Folio"),
        ];
        let mut blocks = blocks;
        blocks[3].extra.insert("url".into(), json!("https://example.com"));
        let c = chunk_page("p", "T", &blocks, &ChunkCtx::default());
        assert_eq!(c.len(), 1);
        assert!(c[0].text.contains("Nombre | Cantidad\nPapel | 12"));
        assert!(!c[0].text.contains("attachments"));
        assert!(c[0].text.contains("Enlace: Folio (https://example.com)"));
        assert!(c[0].block_ids.contains(&"c".to_string()), "{:?}", c[0]);
    }

    #[test]
    fn empty_page_is_found_by_its_title() {
        let c = chunk_page("p", "Ideas de regalo", &[blk("a", "paragraph", "")], &ChunkCtx::default());
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].text, "Ideas de regalo");
        assert!(chunk_page("p", "", &[], &ChunkCtx::default()).is_empty());
    }

    #[test]
    fn events_in_spanish() {
        let day = folio_core::calendar::date::days_from_civil(2026, 12, 14);
        let mut d = ItemData::new("Dentista", When::Floating(folio_core::calendar::Wall::new(day, 10 * 60)), Some(When::Floating(folio_core::calendar::Wall::new(day, 11 * 60))));
        d.location = "Calle Mayor 3".into();
        d.rrule = Some("FREQ=WEEKLY".into());
        let src = QuillEventSource { id: "e1".into(), calendar: "Personal".into(), is_task: false, data: d };
        let c = chunk_event(&src, &ChunkCtx::default());
        assert_eq!(c.kind, "event");
        assert_eq!(c.event_id.as_deref(), Some("e1"));
        assert_eq!(
            c.text,
            "Evento: Dentista\nCuándo: lunes, 14 de diciembre de 2026, de 10:00 a 11:00\nSe repite: Cada semana el lunes\nDónde: Calle Mayor 3\nCalendario: Personal"
        );
        let all = ItemData::new("Vacaciones", When::Date(day), Some(When::Date(day + 3)));
        assert_eq!(when_es(&all, &|_| 0), "del lunes, 14 de diciembre de 2026 al miércoles, 16 de diciembre de 2026 (todo el día)");
    }
}
