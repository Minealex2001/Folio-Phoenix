//! Quill's tables (migration `quill`, see `schema.rs` and docs/QUILL_ARQUITECTURA.md).
//!
//! - The **index**: `quill_dirty` (what changed, filled by triggers), `quill_chunks` + `quill_chunks_fts`
//!   (passages and their full-text index), `quill_vectors` (local embeddings) and `quill_meta`. The chunking
//!   itself lives in `folio-quill`; this module only stores what it is given, atomically per source.
//! - **Conversations**: `quill_conversations` / `quill_messages`.
//!
//! All of it is inside the notebook database: an encrypted notebook keeps it encrypted, and nothing is
//! shared between notebooks.

use crate::roles::Action;
use anyhow::{Result, bail};
use folio_core::Block;
use folio_core::calendar::ItemData;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::store::{BLOCK_COLS, Store, now_ms, row_to_block};

/// `quill_dirty.kind` / `quill_chunks.source_kind` of a page (its blocks included).
pub const QUILL_SRC_PAGE: &str = "page";
/// ... of an own calendar event (`cal_events`).
pub const QUILL_SRC_EVENT: &str = "event";
/// ... of a cached item of a calendar source (`cal_source_items`); the id is `source_id` + [`QUILL_ITEM_SEP`] + `external_id`.
pub const QUILL_SRC_ITEM: &str = "item";
/// Separates the source id and the external id of an item (U+001F, never in ids).
pub const QUILL_ITEM_SEP: char = '\u{1f}';

/// A source waiting to be (re)indexed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuillDirty {
    pub kind: String,
    pub id: String,
    /// Grows with every new mark: [`Store::quill_replace_source`] only clears the mark if it did not move.
    pub generation: i64,
}

/// One passage to store (made by `folio-quill::chunk`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuillChunk {
    /// `page` | `task` | `event` | `meeting`.
    pub kind: String,
    pub page_id: Option<String>,
    pub event_id: Option<String>,
    pub block_ids: Vec<String>,
    pub title: String,
    pub text: String,
    /// Stable hash of the content: an unchanged chunk keeps its row (and its vectors).
    pub hash: String,
}

/// A stored passage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuillChunkRow {
    pub id: i64,
    pub source_kind: String,
    pub source_id: String,
    pub ord: i64,
    pub chunk: QuillChunk,
}

/// A full-text hit: lower `bm25` is better (SQLite's convention).
#[derive(Clone, Debug, PartialEq)]
pub struct QuillHit {
    pub row: QuillChunkRow,
    pub bm25: f64,
}

/// What [`Store::quill_replace_source`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuillReplaced {
    pub kept: usize,
    pub inserted: usize,
    pub deleted: usize,
    /// The source was marked again meanwhile: its mark stays for the next pass.
    pub still_dirty: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuillStats {
    pub chunks: i64,
    /// Chunks with a vector of the model asked about.
    pub vectorised: i64,
    /// Chunks that model refused (see [`Store::quill_mark_unembeddable`]): word search only.
    pub unembeddable: i64,
    pub dirty: i64,
}

/// What a page is, for the indexer.
#[derive(Clone, Debug)]
pub struct QuillPageSource {
    pub id: String,
    pub title: String,
    pub trashed: bool,
    pub blocks: Vec<Block>,
}

/// An own event or a source item, for the indexer.
#[derive(Clone, Debug)]
pub struct QuillEventSource {
    /// Own event id, or `source_id` + [`QUILL_ITEM_SEP`] + `external_id`.
    pub id: String,
    /// Name of its calendar or source («Trabajo», «Festivos»).
    pub calendar: String,
    /// A dated task of an external source (Jira, Outlook) rather than an event.
    pub is_task: bool,
    pub data: ItemData,
}

// ------------------------------------------------------------------ conversations

#[derive(Clone, Debug, PartialEq)]
pub struct QuillConversation {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// `chat` today; other kinds later (memory, actions).
    pub kind: String,
    pub context_page_id: Option<String>,
    pub extra: Map<String, Value>,
}

/// `quill_messages.status`.
pub const QUILL_MSG_STREAMING: &str = "streaming";
pub const QUILL_MSG_DONE: &str = "done";
pub const QUILL_MSG_CANCELLED: &str = "cancelled";
pub const QUILL_MSG_FAILED: &str = "failed";

#[derive(Clone, Debug, PartialEq)]
pub struct QuillMessage {
    pub id: i64,
    pub conversation_id: String,
    /// 0, 1, 2… within the conversation.
    pub seq: i64,
    /// `user` | `assistant`.
    pub role: String,
    pub text: String,
    /// JSON array (see `folio_quill::ask::citations_to_json`).
    pub citations: Value,
    /// JSON (see `folio_quill::ask::egress_to_json`); `None` for user messages.
    pub egress: Option<Value>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub extra: Map<String, Value>,
}

/// A message to append (`id`, `seq` and `created_at` are given by the store).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct QuillNewMessage {
    pub role: String,
    pub text: String,
    pub citations: Value,
    pub egress: Option<Value>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub status: String,
    pub extra: Map<String, Value>,
}

/// Changes to a message (`None` = leave as is): a streamed answer that finished, was cancelled or failed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct QuillMessagePatch {
    pub text: Option<String>,
    pub citations: Option<Value>,
    pub egress: Option<Option<Value>>,
    pub provider: Option<Option<String>>,
    pub model: Option<Option<String>>,
    pub status: Option<String>,
    pub extra: Option<Map<String, Value>>,
}

/// The `attachment_refs.page_id` a conversation's pictures are referenced by.
pub fn quill_ref_page(conversation_id: &str) -> String {
    format!("quill:{conversation_id}")
}

// ------------------------------------------------------------------ full-text query

/// Spanish (and a few English) words that carry no meaning for retrieval.
const STOPWORDS: &[&str] = &[
    "a", "al", "algo", "algun", "alguna", "algunas", "alguno", "algunos", "ante", "antes", "asi", "aun", "cada", "como", "con",
    "contra", "cual", "cuales", "cuando", "cuanto", "cuanta", "cuantos", "cuantas", "de", "del", "desde", "donde", "dos", "e",
    "el", "ella", "ellas", "ello", "ellos", "en", "entre", "era", "eran", "es", "esa", "esas", "ese", "eso", "esos", "esta",
    "estaba", "estan", "estas", "este", "esto", "estos", "fue", "fueron", "ha", "habia", "han", "hay", "he", "hemos", "la",
    "las", "le", "les", "lo", "los", "mas", "me", "mi", "mis", "mucho", "muy", "nada", "ni", "no", "nos", "nosotros", "o", "os",
    "otra", "otras", "otro", "otros", "para", "pero", "poco", "por", "porque", "que", "quien", "quienes", "se", "sea", "ser",
    "si", "sido", "sin", "sobre", "son", "su", "sus", "tambien", "te", "tengo", "tiene", "tienen", "tu", "tus", "un", "una",
    "unas", "uno", "unos", "usted", "y", "ya", "yo", "dime", "dice", "decir", "dijo", "puedes", "puede", "sabes", "hice",
    "hacer", "hago", "libreta", "notas", "nota", "the", "and", "of", "to", "in", "is", "what", "who", "when", "where", "how",
    "an", "are", "was", "were", "do", "does", "did", "my", "i", "you", "your", "for", "on", "at", "by", "with", "from", "that",
    "this", "these", "those", "it", "its", "be", "been", "have", "has", "had", "about", "which", "why", "can", "could", "tell",
    "me", "show", "any", "some", "there", "not", "notebook", "note",
];

fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    }
}

/// Without capitals nor accents, as [`quill_fts_query`] writes its words.
pub fn quill_fold(s: &str) -> String {
    s.chars().map(fold).collect()
}

/// A question in natural language → an FTS5 MATCH expression: its meaningful words (stopwords dropped,
/// accents and case folded) ORed, so bm25 ranks passages that share more of them first. Plurals are cut
/// back to a prefix («reuniones» → `"reunion"*`, which also finds «reunión»). Every term is quoted: user
/// text is never read as FTS5 syntax. `None` if nothing is left.
pub fn quill_fts_query(question: &str) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    for w in question.split(|c: char| !c.is_alphanumeric()) {
        let w: String = w.chars().map(fold).collect();
        if w.is_empty() || STOPWORDS.contains(&w.as_str()) {
            continue;
        }
        if w.chars().count() < 2 && !w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let n = w.chars().count();
        let (stem, prefix) = if w.chars().all(|c| c.is_ascii_digit()) {
            (w.clone(), false)
        } else if n >= 6 && w.ends_with("es") {
            (w[..w.len() - 2].to_string(), true)
        } else if n >= 5 && w.ends_with('s') {
            (w[..w.len() - 1].to_string(), true)
        } else {
            (w.clone(), n >= 5)
        };
        let t = format!("\"{}\"{}", stem.replace('"', ""), if prefix { "*" } else { "" });
        if !terms.contains(&t) {
            terms.push(t);
        }
        if terms.len() >= 16 {
            break;
        }
    }
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

// ------------------------------------------------------------------ helpers

const CHUNK_COLS: &str = "c.id, c.source_kind, c.source_id, c.ord, c.kind, c.page_id, c.event_id, c.block_ids, c.title, c.text, c.hash";

fn chunk_from_row(r: &rusqlite::Row) -> rusqlite::Result<QuillChunkRow> {
    let ids: String = r.get(7)?;
    Ok(QuillChunkRow {
        id: r.get(0)?,
        source_kind: r.get(1)?,
        source_id: r.get(2)?,
        ord: r.get(3)?,
        chunk: QuillChunk {
            kind: r.get(4)?,
            page_id: r.get(5)?,
            event_id: r.get(6)?,
            block_ids: serde_json::from_str(&ids).unwrap_or_default(),
            title: r.get(8)?,
            text: r.get(9)?,
            hash: r.get(10)?,
        },
    })
}

/// Live chunks only: chunks of a trashed (or vanished) page are never returned, even before the indexer ran.
const LIVE: &str = "(c.page_id IS NULL OR EXISTS (SELECT 1 FROM pages p WHERE p.id = c.page_id AND p.trashed_at IS NULL))";

fn vec_to_blob(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}

/// Little-endian f32 blob → floats (a truncated tail is ignored).
pub fn quill_blob_to_vec(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn json_or(s: Option<String>, default: Value) -> Value {
    s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(default)
}

fn message_from_row(r: &rusqlite::Row) -> rusqlite::Result<QuillMessage> {
    Ok(QuillMessage {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        seq: r.get(2)?,
        role: r.get(3)?,
        text: r.get(4)?,
        citations: json_or(r.get(5)?, Value::Array(Vec::new())),
        egress: r.get::<_, Option<String>>(6)?.and_then(|s| serde_json::from_str(&s).ok()),
        provider: r.get(7)?,
        model: r.get(8)?,
        status: r.get(9)?,
        created_at: r.get(10)?,
        extra: match json_or(r.get(11)?, Value::Null) {
            Value::Object(m) => m,
            _ => Map::new(),
        },
    })
}

const MSG_COLS: &str = "id, conversation_id, seq, role, text, citations, egress, provider, model, status, created_at, extra";

fn conversation_from_row(r: &rusqlite::Row) -> rusqlite::Result<QuillConversation> {
    Ok(QuillConversation {
        id: r.get(0)?,
        title: r.get(1)?,
        created_at: r.get(2)?,
        updated_at: r.get(3)?,
        kind: r.get(4)?,
        context_page_id: r.get(5)?,
        extra: match json_or(r.get(6)?, Value::Null) {
            Value::Object(m) => m,
            _ => Map::new(),
        },
    })
}

const CONV_COLS: &str = "id, title, created_at, updated_at, kind, context_page_id, extra";

impl Store {
    // ------------------------------------------------------------------ meta

    pub fn quill_meta_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM quill_meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn quill_meta_set(&mut self, key: &str, value: &str) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        self.conn.execute(
            "INSERT INTO quill_meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------ dirty sources

    /// Up to `limit` sources waiting to be indexed (pages first, then events and items).
    pub fn quill_dirty_batch(&self, limit: usize) -> Result<Vec<QuillDirty>> {
        let mut st = self.conn.prepare_cached("SELECT kind, id, gen FROM quill_dirty ORDER BY kind DESC, id LIMIT ?1")?;
        let rows = st.query_map([limit as i64], |r| Ok(QuillDirty { kind: r.get(0)?, id: r.get(1)?, generation: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Different after any change to the notebook, by this connection or by another one; only to be compared with an
    /// earlier one of the same connection.
    pub fn change_stamp(&self) -> Result<(u64, i64)> {
        Ok((self.conn.total_changes(), self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?))
    }

    pub fn quill_dirty_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM quill_dirty", [], |r| r.get(0))?)
    }

    /// Mark one source to be (re)indexed.
    pub fn quill_mark_dirty(&mut self, kind: &str, id: &str) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        self.conn.execute(
            "INSERT INTO quill_dirty(kind, id) VALUES (?1, ?2) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1",
            params![kind, id],
        )?;
        Ok(())
    }

    /// Mark everything for a rebuild: every page, own event, cached source item, and every source that
    /// still has chunks (so chunks of sources that vanished behind the triggers' back are removed).
    /// Unchanged chunks keep their rows and vectors when reindexed.
    pub fn quill_mark_all_dirty(&mut self) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        mark_all_dirty(&tx)?;
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------ sources for the indexer

    /// A page with its blocks in order (`None` if it does not exist).
    pub fn quill_page_source(&self, page_id: &str) -> Result<Option<QuillPageSource>> {
        let head: Option<(String, Option<String>)> = self
            .conn
            .query_row("SELECT title, trashed_at FROM pages WHERE id = ?1", [page_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((title, trashed)) = head else { return Ok(None) };
        let blocks = if trashed.is_some() {
            Vec::new()
        } else {
            let mut st = self.conn.prepare_cached(&format!("SELECT {BLOCK_COLS} FROM blocks WHERE page_id = ?1 ORDER BY ord"))?;
            let mut q = st.query([page_id])?;
            let mut out = Vec::new();
            while let Some(r) = q.next()? {
                out.push(row_to_block(r)?);
            }
            out
        };
        Ok(Some(QuillPageSource { id: page_id.to_string(), title, trashed: trashed.is_some(), blocks }))
    }

    /// An own event (`kind` = [`QUILL_SRC_EVENT`]) or a cached item ([`QUILL_SRC_ITEM`]); `None` if gone or unreadable.
    pub fn quill_event_source(&self, kind: &str, id: &str) -> Result<Option<QuillEventSource>> {
        let row: Option<(String, String, bool)> = if kind == QUILL_SRC_EVENT {
            self.conn
                .query_row(
                    "SELECT e.data, COALESCE(c.name, ''), 0 FROM cal_events e LEFT JOIN cal_calendars c ON c.id = e.calendar_id WHERE e.id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, false)),
                )
                .optional()?
        } else if kind == QUILL_SRC_ITEM {
            let Some((src, ext)) = id.split_once(QUILL_ITEM_SEP) else { return Ok(None) };
            self.conn
                .query_row(
                    "SELECT i.data, COALESCE(s.name, ''), i.kind = 'task' FROM cal_source_items i LEFT JOIN cal_sources s ON s.id = i.source_id
                      WHERE i.source_id = ?1 AND i.external_id = ?2",
                    params![src, ext],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
        } else {
            bail!("unknown quill source kind {kind:?}")
        };
        Ok(row.and_then(|(data, calendar, is_task)| {
            serde_json::from_str::<ItemData>(&data).ok().map(|data| QuillEventSource { id: id.to_string(), calendar, is_task, data })
        }))
    }

    // ------------------------------------------------------------------ chunks

    /// Replace the chunks of one source in one transaction: rows whose hash is still there are kept
    /// (with their vectors; only `ord`/`block_ids` follow), the rest deleted (vectors go with them), new
    /// ones inserted. Empty `chunks` deletes the source. Clears the dirty mark unless it moved since
    /// `dirty` was read (another edit came in: the source is indexed again on the next pass).
    pub fn quill_replace_source(&mut self, dirty: &QuillDirty, chunks: &[QuillChunk]) -> Result<QuillReplaced> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut rep = QuillReplaced::default();
        let existing: Vec<(i64, String)> = {
            let mut st = tx.prepare_cached("SELECT id, hash FROM quill_chunks WHERE source_kind = ?1 AND source_id = ?2")?;
            st.query_map(params![dirty.kind, dirty.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut free: Vec<(i64, String)> = existing;
        let mut keep: Vec<Option<i64>> = Vec::with_capacity(chunks.len());
        for c in chunks {
            match free.iter().position(|(_, h)| *h == c.hash) {
                Some(i) => keep.push(Some(free.swap_remove(i).0)),
                None => keep.push(None),
            }
        }
        {
            let mut del = tx.prepare_cached("DELETE FROM quill_chunks WHERE id = ?1")?;
            for (id, _) in &free {
                del.execute([id])?;
                rep.deleted += 1;
            }
            let mut upd = tx.prepare_cached("UPDATE quill_chunks SET ord = ?2, block_ids = ?3 WHERE id = ?1 AND (ord <> ?2 OR block_ids <> ?3)")?;
            let mut ins = tx.prepare_cached(
                "INSERT INTO quill_chunks(source_kind, source_id, ord, kind, page_id, event_id, block_ids, title, text, hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for (ord, (c, k)) in chunks.iter().zip(&keep).enumerate() {
                let ids = serde_json::to_string(&c.block_ids)?;
                match k {
                    Some(id) => {
                        upd.execute(params![id, ord as i64, ids])?;
                        rep.kept += 1;
                    }
                    None => {
                        ins.execute(params![dirty.kind, dirty.id, ord as i64, c.kind, c.page_id, c.event_id, ids, c.title, c.text, c.hash])?;
                        rep.inserted += 1;
                    }
                }
            }
        }
        let cleared = tx.execute("DELETE FROM quill_dirty WHERE kind = ?1 AND id = ?2 AND gen = ?3", params![dirty.kind, dirty.id, dirty.generation])?;
        rep.still_dirty = cleared == 0
            && tx.query_row("SELECT COUNT(*) FROM quill_dirty WHERE kind = ?1 AND id = ?2", params![dirty.kind, dirty.id], |r| r.get::<_, i64>(0))? > 0;
        tx.commit()?;
        Ok(rep)
    }

    /// Remove a source's chunks (and vectors) and its dirty mark.
    pub fn quill_delete_source(&mut self, kind: &str, id: &str) -> Result<usize> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx.execute("DELETE FROM quill_chunks WHERE source_kind = ?1 AND source_id = ?2", params![kind, id])?;
        tx.execute("DELETE FROM quill_dirty WHERE kind = ?1 AND id = ?2", params![kind, id])?;
        tx.commit()?;
        Ok(n)
    }

    /// Drop the whole index (chunks, vectors, dirty marks, meta). The next indexer pass rebuilds it.
    pub fn quill_clear_index(&mut self) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("DELETE FROM quill_vectors; DELETE FROM quill_chunks; DELETE FROM quill_dirty; DELETE FROM quill_meta; UPDATE quill_shared SET asked = NULL;")?;
        tx.commit()?;
        Ok(())
    }

    /// Full-text search over live chunks, best first. `question` is natural language (see [`quill_fts_query`]).
    pub fn quill_search(&self, question: &str, limit: usize) -> Result<Vec<QuillHit>> {
        let Some(m) = quill_fts_query(question) else { return Ok(Vec::new()) };
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {CHUNK_COLS}, bm25(quill_chunks_fts, 2.0, 1.0) AS score
               FROM quill_chunks_fts JOIN quill_chunks c ON c.id = quill_chunks_fts.rowid
              WHERE quill_chunks_fts MATCH ?1 AND {LIVE}
              ORDER BY score LIMIT ?2"
        ))?;
        let rows = st.query_map(params![m, limit as i64], |r| Ok(QuillHit { row: chunk_from_row(r)?, bm25: r.get(11)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Live chunks by id (missing or trashed ones are left out), in the order asked.
    pub fn quill_chunks_by_ids(&self, ids: &[i64]) -> Result<Vec<QuillChunkRow>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {CHUNK_COLS} FROM quill_chunks c WHERE c.id = ?1 AND {LIVE}"))?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(r) = st.query_row([id], chunk_from_row).optional()? {
                out.push(r);
            }
        }
        Ok(out)
    }

    /// The chunks of a live page (its own text, tasks and meetings), in page order.
    /// When a page was created and last edited (unix ms; `None` when unknown): `createdAt` of its meta, and its
    /// newest op, else the meta's `updatedAt`. Quill dates the passages it gives the model with them.
    pub fn quill_page_dates(&self, page_id: &str) -> Result<(Option<i64>, Option<i64>)> {
        let mut st = self.conn.prepare_cached(
            "SELECT CAST(strftime('%s', json_extract(p.extra, '$.createdAt')) AS INTEGER) * 1000,
                    COALESCE((SELECT MAX(o.ts) FROM ops o WHERE o.page_id = p.id),
                             CAST(strftime('%s', json_extract(p.extra, '$.updatedAt')) AS INTEGER) * 1000)
               FROM pages p WHERE p.id = ?1",
        )?;
        Ok(st.query_row([page_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or((None, None)))
    }

    pub fn quill_chunks_of_page(&self, page_id: &str) -> Result<Vec<QuillChunkRow>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {CHUNK_COLS} FROM quill_chunks c WHERE c.source_kind = 'page' AND c.source_id = ?1 AND {LIVE} ORDER BY c.ord"
        ))?;
        let rows = st.query_map([page_id], chunk_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The chunks of any source, in order (tests, diagnostics).
    pub fn quill_chunks_of_source(&self, kind: &str, id: &str) -> Result<Vec<QuillChunkRow>> {
        let mut st = self
            .conn
            .prepare_cached(&format!("SELECT {CHUNK_COLS} FROM quill_chunks c WHERE c.source_kind = ?1 AND c.source_id = ?2 ORDER BY c.ord"))?;
        let rows = st.query_map(params![kind, id], chunk_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------------ vectors

    /// Up to `limit` chunks without a vector of `model` (nor a mark that it refused them). While the server is being
    /// asked for them (`quill_share.rs`), not those of the pages still to ask about.
    pub fn quill_chunks_missing_vectors(&self, model: &str, limit: usize) -> Result<Vec<QuillChunkRow>> {
        let hold = self.quill_meta_get(crate::quill_share::META_HOLD)?.and_then(|v| v.parse::<i64>().ok()).is_some_and(|t| t > now_ms());
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {CHUNK_COLS} FROM quill_chunks c
              WHERE NOT EXISTS (SELECT 1 FROM quill_vectors v WHERE v.chunk_id = c.id AND v.model = ?1)
                AND (NOT ?3 OR c.source_kind <> 'page'
                     OR EXISTS (SELECT 1 FROM quill_shared s WHERE s.page_id = c.source_id AND s.asked = ?1)
                     OR EXISTS (SELECT 1 FROM quill_chunks o JOIN quill_vectors v ON v.chunk_id = o.id
                                 WHERE o.source_kind = 'page' AND o.source_id = c.source_id AND v.model = ?1))
              ORDER BY c.id LIMIT ?2"
        ))?;
        let rows = st.query_map(params![model, limit as i64, hold], chunk_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Store vectors of `model` (one transaction). Vectors of chunks deleted meanwhile are dropped; a
    /// vector whose length is not `dim` is refused. Returns how many were stored.
    pub fn quill_put_vectors(&mut self, model: &str, dim: usize, vectors: &[(i64, Vec<f32>)]) -> Result<usize> {
        self.require(Action::DerivedIndex)?;
        if let Some((_, v)) = vectors.iter().find(|(_, v)| v.len() != dim) {
            bail!("vector of length {} for a model of dimension {dim}", v.len());
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut n = 0;
        {
            let mut ins = tx.prepare_cached(
                "INSERT INTO quill_vectors(chunk_id, model, dim, vec) SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM quill_chunks WHERE id = ?1)
                 ON CONFLICT(chunk_id, model) DO UPDATE SET dim = excluded.dim, vec = excluded.vec",
            )?;
            for (id, v) in vectors {
                n += ins.execute(params![id, model, dim as i64, vec_to_blob(v)])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Record that `model` cannot embed these chunks (it refused them even cut down): a row of
    /// `quill_vectors` with `dim = 0` and no vector, so [`Self::quill_chunks_missing_vectors`] stops offering
    /// them and the indexer moves on. They are asked for again only when their text changes (a changed chunk
    /// is a new row: the mark goes with the old one) or the model does ([`Self::quill_drop_other_vectors`]).
    /// Never read as a vector. Chunks deleted meanwhile are skipped. Returns how many were marked.
    pub fn quill_mark_unembeddable(&mut self, model: &str, ids: &[i64]) -> Result<usize> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut n = 0;
        {
            let mut ins = tx.prepare_cached(
                "INSERT INTO quill_vectors(chunk_id, model, dim, vec) SELECT ?1, ?2, 0, x'' WHERE EXISTS (SELECT 1 FROM quill_chunks WHERE id = ?1)
                 ON CONFLICT(chunk_id, model) DO NOTHING",
            )?;
            for id in ids {
                n += ins.execute(params![id, model])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Call `f(chunk_id, vector)` for every vector of `model` of a live chunk. Stops early if `f` returns false.
    pub fn quill_for_each_vector(&self, model: &str, f: &mut dyn FnMut(i64, &[f32]) -> bool) -> Result<()> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT v.chunk_id, v.vec FROM quill_vectors v JOIN quill_chunks c ON c.id = v.chunk_id WHERE v.model = ?1 AND v.dim > 0 AND {LIVE}"
        ))?;
        let mut q = st.query([model])?;
        let mut buf: Vec<f32> = Vec::new();
        while let Some(r) = q.next()? {
            let id: i64 = r.get(0)?;
            let blob = r.get_ref(1)?.as_blob()?;
            buf.clear();
            buf.extend(blob.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
            if !f(id, &buf) {
                break;
            }
        }
        Ok(())
    }

    /// A cheap fingerprint of the vectors of `model` (count, max and sum of chunk ids): it changes whenever a
    /// vector is added or removed, so an in-memory copy knows it is stale. Reads only the covering index.
    /// (Refusal marks count too: a copy reloaded for one of them is only a wasted read.)
    pub fn quill_vector_stamp(&self, model: &str) -> Result<(i64, i64, i64)> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(MAX(chunk_id), 0), COALESCE(SUM(chunk_id), 0) FROM quill_vectors WHERE model = ?1",
            [model],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    }

    /// Delete the vectors of every model but `keep` (a new embedding model was chosen). Returns rows deleted.
    pub fn quill_drop_other_vectors(&mut self, keep: &str) -> Result<usize> {
        self.require(Action::DerivedIndex)?;
        Ok(self.conn.execute("DELETE FROM quill_vectors WHERE model <> ?1", [keep])?)
    }

    /// Chunks, chunks with a vector of `model` and chunks it refused (0 if `None`), sources waiting.
    pub fn quill_stats(&self, model: Option<&str>) -> Result<QuillStats> {
        let chunks = self.conn.query_row("SELECT COUNT(*) FROM quill_chunks", [], |r| r.get(0))?;
        let (vectorised, unembeddable) = match model {
            Some(m) => self.conn.query_row(
                "SELECT COALESCE(SUM(dim > 0), 0), COALESCE(SUM(dim = 0), 0) FROM quill_vectors WHERE model = ?1",
                [m],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?,
            None => (0, 0),
        };
        Ok(QuillStats { chunks, vectorised, unembeddable, dirty: self.quill_dirty_count()? })
    }

    // ------------------------------------------------------------------ conversations

    /// Create a conversation; returns it (`id` generated).
    pub fn quill_create_conversation(&mut self, title: &str, kind: &str, context_page_id: Option<&str>, extra: &Map<String, Value>) -> Result<QuillConversation> {
        self.require(Action::QuillData)?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO quill_conversations(id, title, created_at, updated_at, kind, context_page_id, extra) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6)",
            params![id, title, now, kind, context_page_id, serde_json::to_string(extra)?],
        )?;
        Ok(QuillConversation {
            id,
            title: title.to_string(),
            created_at: now,
            updated_at: now,
            kind: kind.to_string(),
            context_page_id: context_page_id.map(str::to_string),
            extra: extra.clone(),
        })
    }

    pub fn quill_conversation(&self, id: &str) -> Result<Option<QuillConversation>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {CONV_COLS} FROM quill_conversations WHERE id = ?1"), [id], conversation_from_row)
            .optional()?)
    }

    /// Conversations of `kind` (all kinds if `None`), most recently updated first.
    pub fn quill_list_conversations(&self, kind: Option<&str>, limit: usize) -> Result<Vec<QuillConversation>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {CONV_COLS} FROM quill_conversations WHERE ?1 IS NULL OR kind = ?1 ORDER BY updated_at DESC, created_at DESC, id LIMIT ?2"
        ))?;
        let rows = st.query_map(params![kind, limit as i64], conversation_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn quill_rename_conversation(&mut self, id: &str, title: &str) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_conversations SET title = ?2, updated_at = ?3 WHERE id = ?1", params![id, title, now_ms()])? > 0)
    }

    /// Change the open page a conversation is about, and its `extra`.
    pub fn quill_update_conversation(&mut self, id: &str, context_page_id: Option<&str>, extra: &Map<String, Value>) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute(
            "UPDATE quill_conversations SET context_page_id = ?2, extra = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, context_page_id, serde_json::to_string(extra)?, now_ms()],
        )? > 0)
    }

    /// Keep a picture attached to a question of a conversation: stored like any attachment (encrypted with an
    /// encrypted notebook) and referenced by the conversation (`attachment_refs` with page `quill:<id>`), so it
    /// lives as long as the conversation and goes with it.
    pub fn quill_add_chat_image(&mut self, conversation_id: &str, bytes: &[u8], mime: &str) -> Result<crate::AttachmentInfo> {
        self.require(Action::QuillData)?;
        let ext = match mime {
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "jpg",
        };
        let info = self.add_attachment_bytes_unchecked(bytes, Some(&format!("imagen.{ext}")), Some(mime))?;
        self.add_attachment_ref_unchecked(&info.hash, &quill_ref_page(conversation_id), "images")?;
        Ok(info)
    }

    /// Delete a conversation and its messages (its pictures lose their reference; the attachments' clean-up
    /// removes them later).
    pub fn quill_delete_conversation(&mut self, id: &str) -> Result<bool> {
        self.require(Action::QuillData)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let there = crate::crdt::own::delete_conversation(&tx, id)?;
        tx.commit()?;
        Ok(there)
    }

    /// Append a message at the end of a conversation (bumps its `updated_at`).
    pub fn quill_append_message(&mut self, conversation_id: &str, m: &QuillNewMessage) -> Result<QuillMessage> {
        self.require(Action::QuillData)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();
        if tx.execute("UPDATE quill_conversations SET updated_at = ?2 WHERE id = ?1", params![conversation_id, now])? == 0 {
            bail!("the conversation does not exist");
        }
        let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq) + 1, 0) FROM quill_messages WHERE conversation_id = ?1", [conversation_id], |r| r.get(0))?;
        // An answer goes right after its question, whatever another device adds meanwhile.
        let last: Option<(String, String)> =
            tx.query_row("SELECT role, pos FROM quill_messages WHERE conversation_id = ?1 ORDER BY seq DESC LIMIT 1", [conversation_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let pos = match last {
            Some((role, pos)) if role == "user" && m.role == "assistant" => format!("{pos}.1"),
            _ => crate::hlc::tick(&tx)?.encode(),
        };
        let citations = if m.citations.is_null() { Value::Array(Vec::new()) } else { m.citations.clone() };
        let status = if m.status.is_empty() { QUILL_MSG_DONE.to_string() } else { m.status.clone() };
        tx.execute(
            "INSERT INTO quill_messages(conversation_id, seq, role, text, citations, egress, provider, model, status, created_at, extra, uid, pos)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                conversation_id,
                seq,
                m.role,
                m.text,
                citations.to_string(),
                m.egress.as_ref().map(Value::to_string),
                m.provider,
                m.model,
                status,
                now,
                serde_json::to_string(&m.extra)?,
                uuid::Uuid::new_v4().simple().to_string(),
                pos
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(QuillMessage {
            id,
            conversation_id: conversation_id.to_string(),
            seq,
            role: m.role.clone(),
            text: m.text.clone(),
            citations,
            egress: m.egress.clone(),
            provider: m.provider.clone(),
            model: m.model.clone(),
            status,
            created_at: now,
            extra: m.extra.clone(),
        })
    }

    /// Change a message (a streamed answer finished, was cancelled or failed).
    pub fn quill_update_message(&mut self, id: i64, p: &QuillMessagePatch) -> Result<bool> {
        self.require(Action::QuillData)?;
        let Some(mut m) = self.quill_message(id)? else { return Ok(false) };
        if let Some(t) = &p.text {
            m.text = t.clone();
        }
        if let Some(c) = &p.citations {
            m.citations = c.clone();
        }
        if let Some(e) = &p.egress {
            m.egress = e.clone();
        }
        if let Some(v) = &p.provider {
            m.provider = v.clone();
        }
        if let Some(v) = &p.model {
            m.model = v.clone();
        }
        if let Some(s) = &p.status {
            m.status = s.clone();
        }
        if let Some(x) = &p.extra {
            m.extra = x.clone();
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE quill_messages SET text = ?2, citations = ?3, egress = ?4, provider = ?5, model = ?6, status = ?7, extra = ?8 WHERE id = ?1",
            params![
                id,
                m.text,
                m.citations.to_string(),
                m.egress.as_ref().map(Value::to_string),
                m.provider,
                m.model,
                m.status,
                serde_json::to_string(&m.extra)?
            ],
        )?;
        tx.execute("UPDATE quill_conversations SET updated_at = ?2 WHERE id = ?1", params![m.conversation_id, now_ms()])?;
        tx.commit()?;
        Ok(true)
    }

    pub fn quill_message(&self, id: i64) -> Result<Option<QuillMessage>> {
        Ok(self.conn.query_row(&format!("SELECT {MSG_COLS} FROM quill_messages WHERE id = ?1"), [id], message_from_row).optional()?)
    }

    /// The messages of a conversation, in order.
    pub fn quill_messages(&self, conversation_id: &str) -> Result<Vec<QuillMessage>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {MSG_COLS} FROM quill_messages WHERE conversation_id = ?1 ORDER BY seq"))?;
        let rows = st.query_map([conversation_id], message_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Answers left `streaming` by a crash or a closed app become `failed` (call when opening a notebook).
    pub fn quill_fail_streaming(&mut self) -> Result<usize> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_messages SET status = 'failed' WHERE status = 'streaming'", [])?)
    }
}

/// [`Store::quill_mark_all_dirty`] inside an existing transaction (bulk writes use it before committing).
pub(crate) fn mark_all_dirty(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute_batch(
        "INSERT INTO quill_dirty(kind, id) SELECT 'page', id FROM pages WHERE true ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
         INSERT INTO quill_dirty(kind, id) SELECT 'event', id FROM cal_events WHERE true ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
         INSERT INTO quill_dirty(kind, id) SELECT 'item', source_id || char(31) || external_id FROM cal_source_items WHERE true
           ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
         INSERT INTO quill_dirty(kind, id) SELECT DISTINCT source_kind, source_id FROM quill_chunks WHERE true
           ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreOptions;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(dir.path().join("n.folio"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    fn chunk(page: &str, text: &str) -> QuillChunk {
        QuillChunk {
            kind: "page".into(),
            page_id: Some(page.into()),
            event_id: None,
            block_ids: vec!["b".into()],
            title: "T".into(),
            text: text.into(),
            hash: format!("h:{text}"),
        }
    }

    #[test]
    fn fts_query_from_spanish_questions() {
        assert_eq!(quill_fts_query("¿Cuándo es la reunión con Lucía?").unwrap(), "\"reunion\"* OR \"lucia\"*");
        assert_eq!(quill_fts_query("presupuestos del proyecto").unwrap(), "\"presupuesto\"* OR \"proyecto\"*");
        assert_eq!(quill_fts_query("reuniones 2026").unwrap(), "\"reunion\"* OR \"2026\"");
        assert!(quill_fts_query("¿y de qué?").is_none());
        assert_eq!(quill_fts_query("a\"b NEAR(x) OR*").unwrap(), "\"near\" OR \"or\""); // quotes and syntax never reach FTS
    }

    #[test]
    fn triggers_mark_pages_blocks_trash_and_events() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "Hola").unwrap();
        let d = s.quill_dirty_batch(10).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].kind.as_str(), d[0].id.as_str()), ("page", p.id.as_str()));
        let rep = s.quill_replace_source(&d[0], &[chunk(&p.id, "uno")]).unwrap();
        assert_eq!((rep.inserted, rep.still_dirty), (1, false));
        assert_eq!(s.quill_dirty_count().unwrap(), 0);

        s.update_block_text(&p.id, &format!("{}_b0", p.id), "texto").unwrap();
        assert_eq!(s.quill_dirty_count().unwrap(), 1);
        let d = s.quill_dirty_batch(10).unwrap();
        // marked again before the replace: the mark stays
        s.rename_page(&p.id, "Otro").unwrap();
        let rep = s.quill_replace_source(&d[0], &[chunk(&p.id, "uno")]).unwrap();
        assert!(rep.still_dirty);
        assert_eq!(rep.kept, 1);
        let d = s.quill_dirty_batch(10).unwrap();
        s.quill_replace_source(&d[0], &[chunk(&p.id, "uno")]).unwrap();

        s.trash_page(&p.id).unwrap();
        assert_eq!(s.quill_dirty_count().unwrap(), 1);
        // trashed but not yet reindexed: never returned
        assert!(s.quill_search("uno", 10).unwrap().is_empty());
        let d = s.quill_dirty_batch(10).unwrap();
        s.quill_replace_source(&d[0], &[]).unwrap();
        s.restore_trashed_page(&p.id).unwrap();
        assert_eq!(s.quill_dirty_count().unwrap(), 1);

        let ev = folio_core::calendar::OwnEvent {
            id: "e1".into(),
            calendar_id: "cal_personal".into(),
            data: ItemData::new("Dentista", folio_core::calendar::When::Date(20_000), None),
        };
        s.cal_put_event(&ev).unwrap();
        assert!(s.quill_dirty_batch(10).unwrap().iter().any(|d| d.kind == "event" && d.id == "e1"));
        assert!(s.quill_event_source("event", "e1").unwrap().is_some());
    }

    #[test]
    fn replace_keeps_unchanged_rows_and_their_vectors() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "P").unwrap();
        let d = s.quill_dirty_batch(1).unwrap().remove(0);
        s.quill_replace_source(&d, &[chunk(&p.id, "alfa"), chunk(&p.id, "beta")]).unwrap();
        let rows = s.quill_chunks_of_page(&p.id).unwrap();
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        assert_eq!(s.quill_chunks_missing_vectors("m", 10).unwrap().len(), 2);
        s.quill_put_vectors("m", 2, &[(ids[0], vec![1.0, 0.0]), (ids[1], vec![0.0, 1.0]), (999, vec![1.0, 1.0])]).unwrap();
        assert!(s.quill_put_vectors("m", 3, &[(ids[0], vec![1.0])]).is_err());
        assert_eq!(s.quill_stats(Some("m")).unwrap().vectorised, 2);
        s.quill_mark_dirty("page", &p.id).unwrap();
        let d = s.quill_dirty_batch(1).unwrap().remove(0);
        let rep = s.quill_replace_source(&d, &[chunk(&p.id, "beta"), chunk(&p.id, "gamma")]).unwrap();
        assert_eq!((rep.kept, rep.inserted, rep.deleted), (1, 1, 1));
        let rows = s.quill_chunks_of_page(&p.id).unwrap();
        assert_eq!(rows[0].id, ids[1]);
        assert_eq!(rows[0].ord, 0);
        let mut seen = Vec::new();
        s.quill_for_each_vector("m", &mut |id, v| {
            seen.push((id, v.to_vec()));
            true
        })
        .unwrap();
        assert_eq!(seen, vec![(ids[1], vec![0.0, 1.0])]);
        assert_eq!(s.quill_search("gamma", 5).unwrap().len(), 1);
        assert_eq!(s.quill_search("alfa", 5).unwrap().len(), 0);
    }

    #[test]
    fn refused_chunks_are_left_alone_until_their_text_or_the_model_changes() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "P").unwrap();
        let d = s.quill_dirty_batch(1).unwrap().remove(0);
        s.quill_replace_source(&d, &[chunk(&p.id, "alfa"), chunk(&p.id, "beta")]).unwrap();
        let ids: Vec<i64> = s.quill_chunks_of_page(&p.id).unwrap().iter().map(|r| r.id).collect();
        s.quill_put_vectors("m", 2, &[(ids[0], vec![1.0, 0.0])]).unwrap();
        assert_eq!(s.quill_mark_unembeddable("m", &[ids[1], 999]).unwrap(), 1, "deleted chunks are skipped");
        assert_eq!(s.quill_mark_unembeddable("m", &[ids[0]]).unwrap(), 0, "a real vector is never replaced by a mark");
        assert!(s.quill_chunks_missing_vectors("m", 10).unwrap().is_empty(), "not offered again");
        let st = s.quill_stats(Some("m")).unwrap();
        assert_eq!((st.vectorised, st.unembeddable), (1, 1));
        let mut seen = Vec::new();
        s.quill_for_each_vector("m", &mut |id, _| {
            seen.push(id);
            true
        })
        .unwrap();
        assert_eq!(seen, vec![ids[0]], "a mark is never read as a vector");
        // another model: asked again
        assert_eq!(s.quill_chunks_missing_vectors("other", 10).unwrap().len(), 2);
        // its text changed: a new row, asked again
        s.quill_mark_dirty("page", &p.id).unwrap();
        let d = s.quill_dirty_batch(1).unwrap().remove(0);
        s.quill_replace_source(&d, &[chunk(&p.id, "alfa"), chunk(&p.id, "beta corregida")]).unwrap();
        assert_eq!(s.quill_chunks_missing_vectors("m", 10).unwrap().len(), 1);
        assert_eq!(s.quill_stats(Some("m")).unwrap().unembeddable, 0);
        // the model changed: the marks go with its vectors
        s.quill_mark_unembeddable("m", &s.quill_chunks_missing_vectors("m", 10).unwrap().iter().map(|r| r.id).collect::<Vec<_>>()).unwrap();
        s.quill_drop_other_vectors("other").unwrap();
        assert_eq!(s.quill_chunks_missing_vectors("m", 10).unwrap().len(), 2);
    }

    #[test]
    fn mark_all_dirty_covers_orphans() {
        let (_d, mut s) = store();
        let orphan = QuillDirty { kind: "page".into(), id: "gone".into(), generation: 0 };
        s.quill_replace_source(&orphan, &[chunk("gone", "x")]).unwrap();
        s.create_page(None, "P").unwrap();
        s.quill_clear_index().unwrap();
        s.quill_replace_source(&orphan, &[chunk("gone", "x")]).unwrap();
        s.quill_mark_all_dirty().unwrap();
        let d = s.quill_dirty_batch(10).unwrap();
        assert_eq!(d.len(), 2);
        assert!(d.iter().any(|d| d.id == "gone"));
    }

    #[test]
    fn bulk_import_marks_its_pages() {
        let (_d, mut s) = store();
        let page = |id: &str| crate::NewPage {
            id: id.into(),
            parent: None,
            title: id.into(),
            emoji: None,
            extra: Map::new(),
            blocks: vec![Block { id: String::new(), kind: "paragraph".into(), text: "x".into(), depth: 0, checked: None, extra: Map::new() }],
            attachment_refs: Vec::new(),
        };
        s.insert_pages(&[page("a"), page("b")], &|| false).unwrap();
        let ids: Vec<String> = s.quill_dirty_batch(10).unwrap().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn encrypted_notebook_keeps_quill_data_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("cifrada.folio");
        const CHAT: &str = "ConversacionSecretaZeta";
        const PASSAGE: &str = "FragmentoSecretoOmega";
        {
            let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), "clave de prueba", crate::KdfParams::insecure_fast_for_tests()).unwrap();
            let p = s.create_page(None, "Página").unwrap();
            let d = s.quill_dirty_batch(1).unwrap().remove(0);
            s.quill_replace_source(&d, &[chunk(&p.id, PASSAGE)]).unwrap();
            let c = s.quill_create_conversation(CHAT, "chat", Some(&p.id), &Map::new()).unwrap();
            s.quill_append_message(&c.id, &QuillNewMessage { role: "user".into(), text: format!("{CHAT} pregunta"), ..Default::default() }).unwrap();
            assert_eq!(s.quill_search(PASSAGE, 5).unwrap().len(), 1);
            s.checkpoint().unwrap();
        }
        let mut found = Vec::new();
        for e in std::fs::read_dir(dir.path()).unwrap() {
            let path = e.unwrap().path();
            if path.is_file() {
                let b = std::fs::read(&path).unwrap();
                for needle in [CHAT, PASSAGE, &PASSAGE.to_lowercase()] {
                    if b.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                        found.push(format!("{needle} in {}", path.display()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "plaintext on disk: {found:?}");
        let s = Store::open_with_password(&db, StoreOptions::default(), "clave de prueba").unwrap();
        assert_eq!(s.quill_list_conversations(None, 5).unwrap()[0].title, CHAT);
        assert_eq!(s.quill_search(PASSAGE, 5).unwrap().len(), 1);
    }

    #[test]
    fn conversations_crud() {
        let (_d, mut s) = store();
        let a = s.quill_create_conversation("Primera", "chat", None, &Map::new()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = s.quill_create_conversation("Segunda", "chat", Some("p1"), &Map::new()).unwrap();
        assert_eq!(s.quill_list_conversations(Some("chat"), 10).unwrap()[0].id, b.id);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let q = s.quill_append_message(&a.id, &QuillNewMessage { role: "user".into(), text: "¿Hola?".into(), ..Default::default() }).unwrap();
        let r = s
            .quill_append_message(&a.id, &QuillNewMessage { role: "assistant".into(), status: QUILL_MSG_STREAMING.into(), ..Default::default() })
            .unwrap();
        assert_eq!((q.seq, r.seq), (0, 1));
        assert_eq!(s.quill_list_conversations(None, 10).unwrap()[0].id, a.id, "most recent first");
        s.quill_update_message(
            r.id,
            &QuillMessagePatch {
                text: Some("Hola [1]".into()),
                citations: Some(serde_json::json!([{"n": 1}])),
                egress: Some(Some(serde_json::json!({"kind": "local"}))),
                status: Some(QUILL_MSG_DONE.into()),
                ..Default::default()
            },
        )
        .unwrap();
        let ms = s.quill_messages(&a.id).unwrap();
        assert_eq!(ms[1].text, "Hola [1]");
        assert_eq!(ms[1].status, "done");
        assert_eq!(ms[1].citations, serde_json::json!([{"n": 1}]));
        assert!(s.quill_rename_conversation(&a.id, "Renombrada").unwrap());
        assert_eq!(s.quill_conversation(&a.id).unwrap().unwrap().title, "Renombrada");
        let streaming = s.quill_append_message(&b.id, &QuillNewMessage { role: "assistant".into(), status: QUILL_MSG_STREAMING.into(), ..Default::default() }).unwrap();
        assert_eq!(s.quill_fail_streaming().unwrap(), 1);
        assert_eq!(s.quill_message(streaming.id).unwrap().unwrap().status, QUILL_MSG_FAILED);
        assert!(s.quill_delete_conversation(&a.id).unwrap());
        assert!(s.quill_messages(&a.id).unwrap().is_empty());
        assert!(s.quill_append_message(&a.id, &QuillNewMessage::default()).is_err());
    }

    #[test]
    fn chat_images_live_with_their_conversation() {
        let (_d, mut s) = store();
        let c = s.quill_create_conversation("Con imagen", "chat", None, &Map::new()).unwrap();
        let info = s.quill_add_chat_image(&c.id, b"\xff\xd8\xffjpeg", "image/jpeg").unwrap();
        assert_eq!(s.read_attachment(&info.hash).unwrap(), b"\xff\xd8\xffjpeg");
        assert_eq!(s.attachment_refs(&info.hash).unwrap().len(), 1);
        // kept while the conversation exists, unreferenced (and collectable) once it is deleted
        assert_eq!(s.gc_attachments(std::time::Duration::ZERO).unwrap().removed, 0);
        assert!(s.quill_delete_conversation(&c.id).unwrap());
        assert!(s.attachment_refs(&info.hash).unwrap().is_empty());
        assert_eq!(s.gc_attachments(std::time::Duration::ZERO).unwrap().removed, 1);
    }
}
