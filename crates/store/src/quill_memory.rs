//! Quill's second delivery (migration `quill_memory`, see `schema.rs` and docs/QUILL_ARQUITECTURA.md,
//! «Memoria, acciones y MCP»):
//!
//! - `quill_memories` (+ `quill_memories_fts`): automatic memory, one atomic fact per row. A deleted memory is
//!   kept (`deleted_at`) for the undo and for 30 days, never listed nor injected.
//! - `quill_learnt`: the content hash each source had when Quill last learnt from it.
//! - `quill_changes`: every change Quill (or an MCP client) made, with the JSON that undoes it.
//! - `quill_mcp_readable`: pages an MCP client may read without asking; a page covers its subtree.
//!
//! Plus a few page lookups Quill's tools need (a page's row even when trashed, its live children, its path).
//! Nothing here logs notebook text.

use crate::roles::Action;
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde_json::{Map, Value};

use crate::quill::{quill_blob_to_vec, quill_fts_query};
use crate::store::{Store, now_ms};

/// `quill_memories.source_kind` values.
pub const MEMORY_SRC_CHAT: &str = "chat";
pub const MEMORY_SRC_PAGE: &str = "page";
pub const MEMORY_SRC_MEETING: &str = "meeting";
pub const MEMORY_SRC_MANUAL: &str = "manual";
/// Brought from another assistant.
pub const MEMORY_SRC_IMPORT: &str = "import";

/// How long a deleted memory is kept (for the undo) before [`Store::quill_memory_purge_deleted`] drops it.
pub const MEMORY_DELETED_KEEP_MS: i64 = 30 * 86_400_000;

/// `quill_changes.state` values.
pub const CHANGE_APPLIED: &str = "applied";
pub const CHANGE_UNDONE: &str = "undone";
/// Undoing found it changed since: nothing was undone; the snapshot to look at is `snapshot_id`.
pub const CHANGE_CONFLICT: &str = "conflict";

/// One memory.
#[derive(Clone, Debug, PartialEq)]
pub struct QuillMemory {
    pub id: i64,
    pub text: String,
    /// `chat` | `page` | `meeting` | `manual`.
    pub source_kind: String,
    pub source_id: Option<String>,
    /// Title of the source when it was learnt (shown when the source is gone).
    pub source_label: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub pinned: bool,
    /// The user edited it: extraction never rewrites it.
    pub edited: bool,
    pub deleted_at: Option<i64>,
    /// Who extracted it (provider id and model).
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Embedding model of the stored vector, if any.
    pub vec_model: Option<String>,
    pub extra: Map<String, Value>,
}

/// A memory to add.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuillNewMemory {
    pub text: String,
    pub source_kind: String,
    pub source_id: Option<String>,
    pub source_label: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub pinned: bool,
    /// Kept as `extra` (Quill writes its class and topic there: `clase`, `tema`).
    pub extra: Map<String, Value>,
}

/// What [`Store::quill_memory_list`] returns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuillMemoryFilter {
    /// Words typed in the memory screen's search box (each one a prefix; all must match). Empty: everything.
    pub query: String,
    /// Only this `source_kind`.
    pub source_kind: Option<String>,
    /// Only pinned ones.
    pub pinned_only: bool,
    /// 0 = no limit.
    pub limit: usize,
}

/// One row of `quill_changes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuillChange {
    pub id: i64,
    pub conversation_id: Option<String>,
    pub message_id: Option<i64>,
    /// MCP client name; `None` for Quill's own chat.
    pub client: Option<String>,
    /// `folio_quill::tools::Action` id.
    pub action: String,
    pub tool: String,
    pub page_id: Option<String>,
    pub summary: String,
    /// `once` | `always`.
    pub permission: String,
    /// JSON of `folio_quill::actions::Undo`.
    pub undo: String,
    pub snapshot_id: Option<i64>,
    /// [`CHANGE_APPLIED`] | [`CHANGE_UNDONE`] | [`CHANGE_CONFLICT`].
    pub state: String,
    pub created_at: i64,
}

/// A change to record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuillNewChange {
    pub conversation_id: Option<String>,
    pub message_id: Option<i64>,
    pub client: Option<String>,
    pub action: String,
    pub tool: String,
    pub page_id: Option<String>,
    pub summary: String,
    pub permission: String,
    pub undo: String,
    pub snapshot_id: Option<i64>,
}

/// A page row as Quill's tools see it (trashed pages included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuillPageInfo {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
    /// Normalised: `None` for the root (also when the stored parent is empty or the page itself).
    pub parent_id: Option<String>,
    pub trashed: bool,
}

const MEM_COLS: &str =
    "m.id, m.text, m.source_kind, m.source_id, m.source_label, m.created_at, m.updated_at, m.pinned, m.edited, m.deleted_at, m.provider, m.model, m.vec_model, m.extra";

fn memory_from_row(r: &rusqlite::Row) -> rusqlite::Result<QuillMemory> {
    let extra: String = r.get(13)?;
    Ok(QuillMemory {
        id: r.get(0)?,
        text: r.get(1)?,
        source_kind: r.get(2)?,
        source_id: r.get(3)?,
        source_label: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        pinned: r.get::<_, i64>(7)? != 0,
        edited: r.get::<_, i64>(8)? != 0,
        deleted_at: r.get(9)?,
        provider: r.get(10)?,
        model: r.get(11)?,
        vec_model: r.get(12)?,
        extra: match serde_json::from_str::<Value>(&extra) {
            Ok(Value::Object(m)) => m,
            _ => Map::new(),
        },
    })
}

const CHANGE_COLS: &str =
    "id, conversation_id, message_id, client, action, tool, page_id, summary, permission, undo, snapshot_id, state, created_at";

fn change_from_row(r: &rusqlite::Row) -> rusqlite::Result<QuillChange> {
    Ok(QuillChange {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        message_id: r.get(2)?,
        client: r.get(3)?,
        action: r.get(4)?,
        tool: r.get(5)?,
        page_id: r.get(6)?,
        summary: r.get(7)?,
        permission: r.get(8)?,
        undo: r.get(9)?,
        snapshot_id: r.get(10)?,
        state: r.get(11)?,
        created_at: r.get(12)?,
    })
}

fn norm_parent(p: Option<String>, id: &str) -> Option<String> {
    p.filter(|p| !p.is_empty() && p != id)
}

/// The memory screen's search box → FTS5: every word quoted, as a prefix, all required.
fn screen_query(q: &str) -> Option<String> {
    let terms: Vec<String> =
        q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(|w| format!("\"{}\"*", w.to_lowercase())).collect();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}

fn vec_to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

impl Store {
    // ------------------------------------------------------------------ memories

    /// Add a memory (empty text is refused).
    pub fn quill_memory_add(&mut self, m: &QuillNewMemory) -> Result<QuillMemory> {
        self.require(Action::QuillData)?;
        let text = m.text.trim();
        anyhow::ensure!(!text.is_empty(), "empty memory");
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO quill_memories(text, source_kind, source_id, source_label, created_at, updated_at, pinned, provider, model, extra, uid)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![text, m.source_kind, m.source_id, m.source_label, now, m.pinned as i64, m.provider, m.model, Value::Object(m.extra.clone()).to_string(), uuid::Uuid::new_v4().simple().to_string()],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(self.quill_memory(id)?.expect("just inserted"))
    }

    /// A memory by id (deleted ones too).
    pub fn quill_memory(&self, id: i64) -> Result<Option<QuillMemory>> {
        Ok(self.conn.query_row(&format!("SELECT {MEM_COLS} FROM quill_memories m WHERE m.id = ?1"), [id], memory_from_row).optional()?)
    }

    /// Live memories by id, in the order asked (deleted or missing ones are left out).
    pub fn quill_memories_by_ids(&self, ids: &[i64]) -> Result<Vec<QuillMemory>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {MEM_COLS} FROM quill_memories m WHERE m.id = ?1 AND m.deleted_at IS NULL"))?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(m) = st.query_row([id], memory_from_row).optional()? {
                out.push(m);
            }
        }
        Ok(out)
    }

    /// Change a memory's text. `by_user`: the memory screen (sets `edited`, so extraction never rewrites it).
    /// Not by the user (extraction): refused (false) if the memory was edited or deleted. The stored vector is
    /// dropped either way (it no longer matches the text). Returns whether the row changed.
    pub fn quill_memory_set_text(&mut self, id: i64, text: &str, by_user: bool) -> Result<bool> {
        self.require(Action::QuillData)?;
        let text = text.trim();
        anyhow::ensure!(!text.is_empty(), "empty memory");
        let sql = if by_user {
            "UPDATE quill_memories SET text = ?1, edited = 1, updated_at = ?2, vec = NULL, vec_model = NULL WHERE id = ?3"
        } else {
            "UPDATE quill_memories SET text = ?1, updated_at = ?2, vec = NULL, vec_model = NULL WHERE id = ?3 AND edited = 0 AND deleted_at IS NULL"
        };
        Ok(self.conn.execute(sql, params![text, now_ms(), id])? > 0)
    }

    /// Record who extracted the latest text of a memory (after an update by extraction).
    pub fn quill_memory_set_origin(&mut self, id: i64, provider: Option<&str>, model: Option<&str>) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_memories SET provider = ?1, model = ?2 WHERE id = ?3", params![provider, model, id])? > 0)
    }

    /// Replace a memory's `extra` (its class and topic); `updated_at` does not change.
    pub fn quill_memory_set_extra(&mut self, id: i64, extra: &Map<String, Value>) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_memories SET extra = ?1 WHERE id = ?2", params![Value::Object(extra.clone()).to_string(), id])? > 0)
    }

    pub fn quill_memory_set_pinned(&mut self, id: i64, pinned: bool) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_memories SET pinned = ?1 WHERE id = ?2", params![pinned as i64, id])? > 0)
    }

    /// Soft delete (kept 30 days for the undo, never listed nor injected).
    pub fn quill_memory_delete(&mut self, id: i64) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_memories SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL", params![now_ms(), id])? > 0)
    }

    /// Undo a delete.
    pub fn quill_memory_undelete(&mut self, id: i64) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_memories SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL", [id])? > 0)
    }

    /// Drop memories deleted more than [`MEMORY_DELETED_KEEP_MS`] before `now_ms`. Returns how many.
    pub fn quill_memory_purge_deleted(&mut self, now_ms: i64) -> Result<usize> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("DELETE FROM quill_memories WHERE deleted_at IS NOT NULL AND deleted_at < ?1", [now_ms - MEMORY_DELETED_KEEP_MS])?)
    }

    /// Live memories for the memory screen, newest first (pinned first), filtered by the search box and the
    /// source.
    pub fn quill_memory_list(&self, f: &QuillMemoryFilter) -> Result<Vec<QuillMemory>> {
        let limit = if f.limit == 0 { -1 } else { f.limit as i64 };
        let fts = screen_query(&f.query);
        if !f.query.trim().is_empty() && fts.is_none() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {MEM_COLS} FROM quill_memories m
              WHERE m.deleted_at IS NULL
                AND (?1 IS NULL OR m.source_kind = ?1)
                AND (?2 = 0 OR m.pinned = 1)
                AND (?3 IS NULL OR m.id IN (SELECT rowid FROM quill_memories_fts WHERE quill_memories_fts MATCH ?3))
              ORDER BY m.pinned DESC, m.updated_at DESC, m.id DESC LIMIT ?4"
        );
        let mut st = self.conn.prepare_cached(&sql)?;
        let rows = st.query_map(params![f.source_kind, f.pinned_only as i64, fts, limit], memory_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Live memories that share words with `text` (natural language, as Quill's search), best first.
    pub fn quill_memory_search(&self, text: &str, limit: usize) -> Result<Vec<QuillMemory>> {
        let Some(m) = quill_fts_query(text) else { return Ok(Vec::new()) };
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {MEM_COLS} FROM quill_memories_fts JOIN quill_memories m ON m.id = quill_memories_fts.rowid
              WHERE quill_memories_fts MATCH ?1 AND m.deleted_at IS NULL
              ORDER BY bm25(quill_memories_fts) LIMIT ?2"
        ))?;
        let rows = st.query_map(params![m, limit as i64], memory_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Live pinned memories, oldest first.
    pub fn quill_memories_pinned(&self) -> Result<Vec<QuillMemory>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {MEM_COLS} FROM quill_memories m WHERE m.deleted_at IS NULL AND m.pinned = 1 ORDER BY m.created_at, m.id"
        ))?;
        let rows = st.query_map([], memory_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Store the embedding of a memory's current text.
    pub fn quill_memory_set_vector(&mut self, id: i64, model: &str, v: &[f32]) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("UPDATE quill_memories SET vec_model = ?1, vec = ?2 WHERE id = ?3", params![model, vec_to_blob(v), id])? > 0)
    }

    /// (id, vector) of every live memory with a vector of `model`.
    pub fn quill_memory_vectors(&self, model: &str) -> Result<Vec<(i64, Vec<f32>)>> {
        let mut st =
            self.conn.prepare_cached("SELECT id, vec FROM quill_memories WHERE deleted_at IS NULL AND vec_model = ?1 AND vec IS NOT NULL")?;
        let rows = st.query_map([model], |r| Ok((r.get::<_, i64>(0)?, quill_blob_to_vec(&r.get::<_, Vec<u8>>(1)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Up to `limit` live memories without a vector of `model`.
    pub fn quill_memories_missing_vectors(&self, model: &str, limit: usize) -> Result<Vec<QuillMemory>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {MEM_COLS} FROM quill_memories m WHERE m.deleted_at IS NULL AND (m.vec_model IS NULL OR m.vec_model <> ?1) ORDER BY m.id LIMIT ?2"
        ))?;
        let rows = st.query_map(params![model, limit as i64], memory_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Live memories per `source_kind` (for the filter chips), and the total.
    pub fn quill_memory_counts(&self) -> Result<(Vec<(String, i64)>, i64)> {
        let mut st = self.conn.prepare_cached(
            "SELECT source_kind, COUNT(*) FROM quill_memories WHERE deleted_at IS NULL GROUP BY source_kind ORDER BY source_kind",
        )?;
        let v: Vec<(String, i64)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let total = v.iter().map(|x| x.1).sum();
        Ok((v, total))
    }

    // ------------------------------------------------------------------ learnt

    /// The hash a source had when Quill last learnt from it.
    pub fn quill_learnt_get(&self, source_kind: &str, source_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT hash FROM quill_learnt WHERE source_kind = ?1 AND source_id = ?2", params![source_kind, source_id], |r| r.get(0))
            .optional()?)
    }

    /// How many sources were learnt since `ms`, on any of the user's devices.
    pub fn quill_learnt_since(&self, ms: i64) -> Result<usize> {
        Ok(self.conn.query_row("SELECT count(*) FROM quill_learnt WHERE learnt_at >= ?1", params![ms], |r| r.get::<_, i64>(0))? as usize)
    }

    /// When Quill last learnt from each source of a kind.
    pub fn quill_learnt_at(&self, source_kind: &str) -> Result<std::collections::HashMap<String, i64>> {
        let mut st = self.conn.prepare_cached("SELECT source_id, learnt_at FROM quill_learnt WHERE source_kind = ?1")?;
        let rows = st.query_map([source_kind], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The pages never learnt, or edited later than `slack_ms` before they were, that have at least `min_chars` characters:
    /// id, title and last edit (0 if nothing says), newest first.
    pub fn quill_pages_to_learn(&self, slack_ms: i64, min_chars: usize) -> Result<Vec<(String, String, i64)>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT p.id, p.title, p.last FROM (
               SELECT id, title,
                      COALESCE(
                        (SELECT o.ts FROM ops o WHERE o.page_id = pages.id AND o.kind IN ({}) ORDER BY o.id DESC LIMIT 1),
                        CAST(strftime('%s', COALESCE(json_extract(extra, '$.updatedAt'), json_extract(extra, '$.createdAt'))) AS INTEGER) * 1000,
                        0) AS last
                 FROM pages WHERE trashed_at IS NULL) p
               LEFT JOIN quill_learnt l ON l.source_kind = 'page' AND l.source_id = p.id
              WHERE (l.learnt_at IS NULL OR p.last > l.learnt_at - ?1)
                AND length(p.title) + (SELECT COALESCE(SUM(length(b.text)), 0) FROM blocks b WHERE b.page_id = p.id AND b.kind <> 'meeting_note') >= ?2
              ORDER BY p.last DESC",
            crate::queries::EDIT_KINDS
        ))?;
        let rows = st.query_map(params![slack_ms, min_chars as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn quill_learnt_set(&mut self, source_kind: &str, source_id: &str, hash: &str) -> Result<()> {
        self.require(Action::QuillData)?;
        self.quill_learnt_set_at(source_kind, source_id, hash, now_ms())
    }

    /// `at`: when the source was read, not when the model finished (it may have been edited meanwhile).
    pub fn quill_learnt_set_at(&mut self, source_kind: &str, source_id: &str, hash: &str, at: i64) -> Result<()> {
        self.require(Action::QuillData)?;
        self.conn.execute(
            "INSERT INTO quill_learnt(source_kind, source_id, hash, learnt_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(source_kind, source_id) DO UPDATE SET hash = excluded.hash, learnt_at = excluded.learnt_at",
            params![source_kind, source_id, hash, at],
        )?;
        Ok(())
    }

    pub fn quill_learnt_forget(&mut self, source_kind: &str, source_id: &str) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("DELETE FROM quill_learnt WHERE source_kind = ?1 AND source_id = ?2", params![source_kind, source_id])? > 0)
    }

    // ------------------------------------------------------------------ changes

    /// Record a change (state `applied`). Returns its id.
    pub fn quill_change_insert(&mut self, c: &QuillNewChange) -> Result<i64> {
        self.require(Action::QuillData)?;
        self.conn.execute(
            "INSERT INTO quill_changes(conversation_id, message_id, client, action, tool, page_id, summary, permission, undo, snapshot_id, state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                c.conversation_id,
                c.message_id,
                c.client,
                c.action,
                c.tool,
                c.page_id,
                c.summary,
                c.permission,
                c.undo,
                c.snapshot_id,
                CHANGE_APPLIED,
                now_ms()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn quill_change(&self, id: i64) -> Result<Option<QuillChange>> {
        Ok(self.conn.query_row(&format!("SELECT {CHANGE_COLS} FROM quill_changes WHERE id = ?1"), [id], change_from_row).optional()?)
    }

    /// The changes of one turn (its assistant message), in the order they were made.
    pub fn quill_changes_of_message(&self, message_id: i64) -> Result<Vec<QuillChange>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {CHANGE_COLS} FROM quill_changes WHERE message_id = ?1 ORDER BY id"))?;
        let rows = st.query_map([message_id], change_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The latest changes, newest first.
    pub fn quill_changes_recent(&self, limit: usize) -> Result<Vec<QuillChange>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {CHANGE_COLS} FROM quill_changes ORDER BY id DESC LIMIT ?1"))?;
        let rows = st.query_map([limit as i64], change_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `applied` or `undone` (after an undo or a redo).
    pub fn quill_change_set_state(&mut self, id: i64, state: &str) -> Result<bool> {
        self.require(Action::QuillData)?;
        anyhow::ensure!(state == CHANGE_APPLIED || state == CHANGE_UNDONE, "unknown change state");
        Ok(self.conn.execute("UPDATE quill_changes SET state = ?1 WHERE id = ?2", params![state, id])? > 0)
    }

    /// Undoing found a conflict: keep it (and the snapshot to look at, when there is one) so it shows again.
    pub fn quill_change_set_conflict(&mut self, id: i64, snapshot_id: Option<i64>) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute(
            "UPDATE quill_changes SET state = ?1, snapshot_id = COALESCE(?2, snapshot_id) WHERE id = ?3",
            params![CHANGE_CONFLICT, snapshot_id, id],
        )? > 0)
    }

    /// Attach changes made before the turn's assistant message was stored to that message.
    pub fn quill_changes_set_message(&mut self, ids: &[i64], message_id: i64) -> Result<usize> {
        self.require(Action::QuillData)?;
        let mut n = 0;
        for id in ids {
            n += self.conn.execute("UPDATE quill_changes SET message_id = ?1 WHERE id = ?2", params![message_id, id])?;
        }
        Ok(n)
    }

    // ------------------------------------------------------------------ MCP readable list

    pub fn quill_mcp_readable_add(&mut self, page_id: &str) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("INSERT OR IGNORE INTO quill_mcp_readable(page_id, added_at) VALUES (?1, ?2)", params![page_id, now_ms()])? > 0)
    }

    pub fn quill_mcp_readable_remove(&mut self, page_id: &str) -> Result<bool> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("DELETE FROM quill_mcp_readable WHERE page_id = ?1", [page_id])? > 0)
    }

    /// (page id, added at), oldest first.
    pub fn quill_mcp_readable_list(&self) -> Result<Vec<(String, i64)>> {
        let mut st = self.conn.prepare_cached("SELECT page_id, added_at FROM quill_mcp_readable ORDER BY added_at, page_id")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn quill_mcp_readable_clear(&mut self) -> Result<usize> {
        self.require(Action::QuillData)?;
        Ok(self.conn.execute("DELETE FROM quill_mcp_readable", [])?)
    }

    /// Whether an MCP client may read this page without asking: the page or one of its ancestors is on the list
    /// (a listed page covers its subtree). Trashed pages are never readable.
    pub fn quill_mcp_can_read(&self, page_id: &str) -> Result<bool> {
        let Some(p) = self.quill_page_info(page_id)? else { return Ok(false) };
        if p.trashed {
            return Ok(false);
        }
        let listed: HashSet<String> = self.quill_mcp_readable_list()?.into_iter().map(|x| x.0).collect();
        if listed.is_empty() {
            return Ok(false);
        }
        let mut seen = HashSet::new();
        let mut cur = Some(p.id);
        while let Some(id) = cur {
            if listed.contains(&id) {
                return Ok(true);
            }
            if !seen.insert(id.clone()) {
                break;
            }
            cur = self.quill_page_info(&id)?.and_then(|p| p.parent_id);
        }
        Ok(false)
    }

    // ------------------------------------------------------------------ page lookups

    /// A page's row (trashed or not); `None` if it does not exist.
    pub fn quill_page_info(&self, page_id: &str) -> Result<Option<QuillPageInfo>> {
        Ok(self
            .conn
            .prepare_cached("SELECT id, title, emoji, parent_id, trashed_at IS NOT NULL FROM pages WHERE id = ?1")?
            .query_row([page_id], |r| {
                let id: String = r.get(0)?;
                let parent = norm_parent(r.get(3)?, &id);
                Ok(QuillPageInfo { title: r.get(1)?, emoji: r.get(2)?, parent_id: parent, trashed: r.get(4)?, id })
            })
            .optional()?)
    }

    /// Live pages whose title is exactly `title` (case and surrounding spaces ignored), in tree order.
    pub fn quill_pages_titled(&self, title: &str) -> Result<Vec<QuillPageInfo>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, title, emoji, parent_id FROM pages WHERE trashed_at IS NULL AND lower(trim(title)) = lower(trim(?1)) ORDER BY sort_key, id",
        )?;
        let rows = st.query_map([title], |r| {
            let id: String = r.get(0)?;
            Ok(QuillPageInfo { title: r.get(1)?, emoji: r.get(2)?, parent_id: norm_parent(r.get(3)?, &id), trashed: false, id })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Titles from the root down to the page (the page last). Stops at a cycle.
    pub fn quill_page_path(&self, page_id: &str) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = Some(page_id.to_string());
        while let Some(id) = cur {
            if !seen.insert(id.clone()) {
                break;
            }
            let Some(p) = self.quill_page_info(&id)? else { break };
            out.push(p.title);
            cur = p.parent_id;
        }
        out.reverse();
        Ok(out)
    }

    /// Live page ids of the subtree of `page_id` (the page first); trashed descendants are skipped.
    pub fn quill_live_subtree(&self, page_id: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "WITH RECURSIVE sub(id) AS (
               SELECT id FROM pages WHERE id = ?1
               UNION
               SELECT p.id FROM pages p JOIN sub ON p.parent_id = sub.id WHERE p.trashed_at IS NULL AND p.id <> sub.id)
             SELECT id FROM sub",
        )?;
        let mut v: Vec<String> = st.query_map([page_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        if let Some(i) = v.iter().position(|x| x == page_id) {
            v.swap(0, i);
        }
        Ok(v)
    }

    /// Every page in the trash (ids), for the exact list shown before emptying it.
    pub fn quill_trashed_ids(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT id FROM pages WHERE trashed_at IS NOT NULL ORDER BY id")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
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

    fn mem(text: &str, kind: &str) -> QuillNewMemory {
        QuillNewMemory { text: text.into(), source_kind: kind.into(), source_id: Some("x".into()), source_label: "Fuente".into(), ..Default::default() }
    }

    #[test]
    fn memories_crud_search_pin_delete_undo_purge() {
        let (_d, mut s) = store();
        let a = s.quill_memory_add(&mem("Lucía lleva el proyecto Faro", MEMORY_SRC_CHAT)).unwrap();
        let b = s.quill_memory_add(&mem("El usuario prefiere reuniones por la mañana", MEMORY_SRC_PAGE)).unwrap();
        assert!(s.quill_memory_add(&mem("  ", MEMORY_SRC_PAGE)).is_err());
        assert!(!a.edited && !a.pinned && a.deleted_at.is_none());

        // screen search: prefixes, accents ignored, all words
        let f = |q: &str| QuillMemoryFilter { query: q.into(), ..Default::default() };
        assert_eq!(s.quill_memory_list(&f("luc")).unwrap().len(), 1);
        assert_eq!(s.quill_memory_list(&f("lucia faro")).unwrap()[0].id, a.id);
        assert!(s.quill_memory_list(&f("lucia mañana")).unwrap().is_empty());
        assert_eq!(s.quill_memory_list(&f("")).unwrap().len(), 2);
        let by_src = QuillMemoryFilter { source_kind: Some(MEMORY_SRC_PAGE.into()), ..Default::default() };
        assert_eq!(s.quill_memory_list(&by_src).unwrap()[0].id, b.id);
        // natural-language search
        assert_eq!(s.quill_memory_search("¿quién lleva el proyecto?", 5).unwrap()[0].id, a.id);

        // pin: first in the list
        assert!(s.quill_memory_set_pinned(a.id, true).unwrap());
        assert_eq!(s.quill_memory_list(&f("")).unwrap()[0].id, a.id);
        assert_eq!(s.quill_memories_pinned().unwrap().len(), 1);

        // extraction may rewrite; the user's edit is protected afterwards
        assert!(s.quill_memory_set_text(b.id, "El usuario prefiere reuniones antes de las 11", false).unwrap());
        assert!(s.quill_memory_set_text(b.id, "Prefiere reuniones a primera hora", true).unwrap());
        let b2 = s.quill_memory(b.id).unwrap().unwrap();
        assert!(b2.edited);
        assert!(!s.quill_memory_set_text(b.id, "otra cosa", false).unwrap());
        assert_eq!(s.quill_memory(b.id).unwrap().unwrap().text, "Prefiere reuniones a primera hora");

        // vectors: dropped when the text changes
        s.quill_memory_set_vector(a.id, "m1", &[1.0, 0.0]).unwrap();
        assert_eq!(s.quill_memory_vectors("m1").unwrap(), vec![(a.id, vec![1.0, 0.0])]);
        assert_eq!(s.quill_memories_missing_vectors("m1", 10).unwrap().len(), 1);
        s.quill_memory_set_text(a.id, "Lucía dirige el proyecto Faro", true).unwrap();
        assert!(s.quill_memory_vectors("m1").unwrap().is_empty());

        // counts
        let (counts, total) = s.quill_memory_counts().unwrap();
        assert_eq!(total, 2);
        assert_eq!(counts, vec![("chat".into(), 1), ("page".into(), 1)]);

        // soft delete, undo, purge after 30 days
        assert!(s.quill_memory_delete(a.id).unwrap());
        assert!(s.quill_memory_list(&f("")).unwrap().iter().all(|m| m.id != a.id));
        assert!(s.quill_memory_search("Faro", 5).unwrap().is_empty());
        assert!(s.quill_memories_by_ids(&[a.id, b.id]).unwrap().iter().all(|m| m.id == b.id));
        assert!(s.quill_memory_undelete(a.id).unwrap());
        assert_eq!(s.quill_memory_list(&f("faro")).unwrap().len(), 1);
        s.quill_memory_delete(a.id).unwrap();
        assert_eq!(s.quill_memory_purge_deleted(now_ms()).unwrap(), 0);
        assert_eq!(s.quill_memory_purge_deleted(now_ms() + MEMORY_DELETED_KEEP_MS + 1).unwrap(), 1);
        assert!(s.quill_memory(a.id).unwrap().is_none());
    }

    #[test]
    fn learnt_and_changes() {
        let (_d, mut s) = store();
        assert_eq!(s.quill_learnt_get("page", "p1").unwrap(), None);
        s.quill_learnt_set("page", "p1", "h1").unwrap();
        s.quill_learnt_set("page", "p1", "h2").unwrap();
        assert_eq!(s.quill_learnt_get("page", "p1").unwrap().as_deref(), Some("h2"));
        assert_eq!((s.quill_learnt_since(0).unwrap(), s.quill_learnt_since(i64::MAX).unwrap()), (1, 0));
        assert!(s.quill_learnt_forget("page", "p1").unwrap());

        let c = QuillNewChange {
            conversation_id: Some("c1".into()),
            message_id: Some(7),
            action: "edit_page".into(),
            tool: "editar_bloque".into(),
            page_id: Some("p".into()),
            summary: "Cambió un bloque".into(),
            permission: "once".into(),
            undo: "{\"kind\":\"none\"}".into(),
            snapshot_id: Some(3),
            ..Default::default()
        };
        let a = s.quill_change_insert(&c).unwrap();
        let b = s.quill_change_insert(&QuillNewChange { message_id: None, ..c.clone() }).unwrap();
        assert_eq!(s.quill_changes_set_message(&[b], 7).unwrap(), 1);
        let turn = s.quill_changes_of_message(7).unwrap();
        assert_eq!(turn.iter().map(|c| c.id).collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(turn[0].state, CHANGE_APPLIED);
        assert!(s.quill_change_set_state(a, CHANGE_UNDONE).unwrap());
        assert!(s.quill_change_set_state(a, "otro").is_err());
        assert_eq!(s.quill_change(a).unwrap().unwrap().state, CHANGE_UNDONE);
        // a conflict is kept with its snapshot; without a new one the old snapshot stays
        assert!(s.quill_change_set_conflict(a, Some(9)).unwrap());
        let c = s.quill_change(a).unwrap().unwrap();
        assert_eq!((c.state.as_str(), c.snapshot_id), (CHANGE_CONFLICT, Some(9)));
        assert!(s.quill_change_set_conflict(b, None).unwrap());
        assert_eq!(s.quill_change(b).unwrap().unwrap().snapshot_id, Some(3));
        assert_eq!(s.quill_changes_recent(1).unwrap()[0].id, b);
    }

    #[test]
    fn mcp_list_covers_subtrees() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "A").unwrap();
        let a1 = s.create_page(Some(&a.id), "A1").unwrap();
        let a11 = s.create_page(Some(&a1.id), "A11").unwrap();
        let b = s.create_page(None, "B").unwrap();
        assert!(!s.quill_mcp_can_read(&a11.id).unwrap());
        s.quill_mcp_readable_add(&a1.id).unwrap();
        assert!(!s.quill_mcp_readable_add(&a1.id).unwrap());
        assert!(s.quill_mcp_can_read(&a1.id).unwrap());
        assert!(s.quill_mcp_can_read(&a11.id).unwrap());
        assert!(!s.quill_mcp_can_read(&a.id).unwrap());
        assert!(!s.quill_mcp_can_read(&b.id).unwrap());
        assert!(!s.quill_mcp_can_read("nope").unwrap());
        s.trash_page(&a11.id).unwrap();
        assert!(!s.quill_mcp_can_read(&a11.id).unwrap());
        assert_eq!(s.quill_mcp_readable_list().unwrap().len(), 1);
        s.quill_mcp_readable_add(&b.id).unwrap();
        assert!(s.quill_mcp_readable_remove(&a1.id).unwrap());
        assert!(!s.quill_mcp_can_read(&a1.id).unwrap());
        assert_eq!(s.quill_mcp_readable_clear().unwrap(), 1);
        assert!(!s.quill_mcp_can_read(&b.id).unwrap());
    }

    #[test]
    fn page_lookups_move_and_icon() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "Proyectos").unwrap();
        let b = s.create_page(None, "Ideas").unwrap();
        let c = s.create_page(Some(&a.id), "Faro").unwrap();
        assert_eq!(s.quill_page_path(&c.id).unwrap(), vec!["Proyectos", "Faro"]);
        assert_eq!(s.quill_pages_titled(" ideas ").unwrap()[0].id, b.id);

        // move b under a, after c
        s.move_page(&b.id, Some(&a.id), Some(&c.id)).unwrap();
        let tree = s.page_tree().unwrap();
        let names: Vec<(&str, u32)> = tree.iter().map(|e| (e.meta.title.as_str(), e.depth)).collect();
        assert_eq!(names, vec![("Proyectos", 0), ("Faro", 1), ("Ideas", 1)]);
        // first under a
        s.move_page(&b.id, Some(&a.id), None).unwrap();
        let names: Vec<String> = s.page_tree().unwrap().iter().map(|e| e.meta.title.clone()).collect();
        assert_eq!(names, vec!["Proyectos", "Ideas", "Faro"]);
        // cycles and bad targets
        assert!(s.move_page(&a.id, Some(&c.id), None).is_err());
        assert!(s.move_page(&a.id, Some(&a.id), None).is_err());
        assert!(s.move_page(&b.id, None, Some(&c.id)).is_err());
        // back to the root, last
        s.move_page(&b.id, None, Some(&a.id)).unwrap();
        assert_eq!(s.quill_page_info(&b.id).unwrap().unwrap().parent_id, None);
        let names: Vec<String> = s.page_tree().unwrap().iter().map(|e| e.meta.title.clone()).collect();
        assert_eq!(names, vec!["Proyectos", "Faro", "Ideas"]);
        // equal keys among siblings: spread again
        s.conn.execute("UPDATE pages SET sort_key = 'a0' WHERE parent_id IS NULL", []).unwrap();
        s.move_page(&c.id, None, Some(&a.id)).unwrap();
        let roots: Vec<String> = s.page_tree().unwrap().iter().filter(|e| e.depth == 0).map(|e| e.meta.title.clone()).collect();
        let at = roots.iter().position(|r| r == "Proyectos").unwrap();
        assert_eq!(roots[at + 1], "Faro", "{roots:?}");

        assert!(s.set_page_icon(&a.id, Some("🚀")).unwrap());
        assert_eq!(s.quill_page_info(&a.id).unwrap().unwrap().emoji.as_deref(), Some("🚀"));
        s.set_page_icon(&a.id, Some("")).unwrap();
        assert_eq!(s.quill_page_info(&a.id).unwrap().unwrap().emoji, None);
        assert!(!s.set_page_icon("nope", None).unwrap());

    }
}
