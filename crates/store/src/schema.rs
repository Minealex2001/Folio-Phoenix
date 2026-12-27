//! Schema and migrations. `schema_version` is an append-only table: one row per
//! applied migration; the current version is `MAX(version)`.

use anyhow::{Result, bail};
use rusqlite::Connection;

#[derive(Clone, Copy)]
pub struct Migration {
    pub name: &'static str,
    pub sql: &'static str,
}

/// Triggers that keep both FTS indexes in sync with `blocks` / `pages`.
/// (Dropped and recreated around bulk import, which rebuilds the index in one pass.)
macro_rules! fts_triggers { () => { "
CREATE TRIGGER blocks_ai AFTER INSERT ON blocks BEGIN
  INSERT INTO blocks_fts(rowid, text) VALUES (new.seq, new.text);
END;
CREATE TRIGGER blocks_ad AFTER DELETE ON blocks BEGIN
  INSERT INTO blocks_fts(blocks_fts, rowid, text) VALUES ('delete', old.seq, old.text);
END;
CREATE TRIGGER blocks_au AFTER UPDATE OF text ON blocks BEGIN
  INSERT INTO blocks_fts(blocks_fts, rowid, text) VALUES ('delete', old.seq, old.text);
  INSERT INTO blocks_fts(rowid, text) VALUES (new.seq, new.text);
END;
CREATE TRIGGER pages_ai AFTER INSERT ON pages BEGIN
  INSERT INTO pages_fts(rowid, title) VALUES (new.seq, new.title);
END;
CREATE TRIGGER pages_ad AFTER DELETE ON pages BEGIN
  INSERT INTO pages_fts(pages_fts, rowid, title) VALUES ('delete', old.seq, old.title);
END;
CREATE TRIGGER pages_au AFTER UPDATE OF title ON pages BEGIN
  INSERT INTO pages_fts(pages_fts, rowid, title) VALUES ('delete', old.seq, old.title);
  INSERT INTO pages_fts(rowid, title) VALUES (new.seq, new.title);
END;
" }; }
pub(crate) const FTS_TRIGGERS: &str = fts_triggers!();

pub(crate) const DROP_FTS_TRIGGERS: &str = "
DROP TRIGGER blocks_ai; DROP TRIGGER blocks_ad; DROP TRIGGER blocks_au;
DROP TRIGGER pages_ai;  DROP TRIGGER pages_ad;  DROP TRIGGER pages_au;
";

macro_rules! v1_tables { () => { "
-- One row per page. `extra` holds every meta.json field that has no column of
-- its own (verbatim JSON object), so nothing is lost on export.
CREATE TABLE pages (
  seq        INTEGER PRIMARY KEY,           -- stable rowid for the FTS index
  id         TEXT NOT NULL UNIQUE,
  parent_id  TEXT,                          -- as in meta.json (NULL / '' = root)
  sort_key   TEXT NOT NULL,                 -- fractional index among siblings
  title      TEXT NOT NULL,
  emoji      TEXT,
  trashed_at TEXT,                          -- JSON text of the value; NULL = live
  extra      TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX pages_parent ON pages(parent_id, sort_key);

-- One row per block. `extra` = remaining block fields (verbatim JSON), NULL if none.
CREATE TABLE blocks (
  seq     INTEGER PRIMARY KEY,
  id      TEXT NOT NULL,                    -- not UNIQUE in v1 (v1 data may repeat ids); see migration 2
  page_id TEXT NOT NULL REFERENCES pages(id),
  ord     TEXT NOT NULL,                    -- fractional index within the page
  kind    TEXT NOT NULL,
  text    TEXT NOT NULL,
  depth   INTEGER NOT NULL DEFAULT 0,
  checked INTEGER,                          -- NULL / 0 / 1
  extra   TEXT
);
CREATE UNIQUE INDEX blocks_page_ord ON blocks(page_id, ord);
CREATE INDEX blocks_page_id ON blocks(page_id, id);

-- Append-only operation log (basis for history and future sync).
CREATE TABLE ops (
  id       INTEGER PRIMARY KEY,
  ts       INTEGER NOT NULL,                -- unix epoch milliseconds
  actor    TEXT NOT NULL,                   -- device / user id
  page_id  TEXT,
  block_id TEXT,
  kind     TEXT NOT NULL,                   -- page.create block.text block.insert ...
  payload  TEXT                             -- JSON
);
CREATE INDEX ops_page ON ops(page_id, id);

-- Small key/value area (display name, raw vault/meta.json, ...).
CREATE TABLE kv (key TEXT PRIMARY KEY, value) WITHOUT ROWID;

-- Full-text search: external-content FTS5 tables (the text lives only in
-- `blocks` / `pages`, the index adds no second copy of it).
CREATE VIRTUAL TABLE blocks_fts USING fts5(
  text, content='blocks', content_rowid='seq',
  tokenize='unicode61 remove_diacritics 2');
CREATE VIRTUAL TABLE pages_fts USING fts5(
  title, content='pages', content_rowid='seq',
  tokenize='unicode61 remove_diacritics 2');
" }; }

/// Version 2: block ids become unique and non-empty.
///
/// Version 1 allowed repeated and empty block ids (v1 vaults contain them), so
/// existing databases are repaired first: of several rows sharing an id the one
/// with the lowest `seq` keeps it, every other row (and every empty id) gets a
/// fresh `<page>_r<random>` id and its original id is kept in `v1_id` (so v1
/// export still writes the original bytes). Then the UNIQUE index is created.
/// `blocks_page_id` is dropped: `blocks_id` serves every id lookup.
const UNIQUE_BLOCK_IDS: &str = "
ALTER TABLE blocks ADD COLUMN v1_id TEXT;       -- original v1 id when `id` was replaced (NULL = id is the v1 id)
CREATE INDEX blocks_id_tmp ON blocks(id);       -- makes the repair below linear, not quadratic
CREATE TEMP TABLE folio_id_fix AS
  SELECT seq FROM blocks
   WHERE id = '' OR seq <> (SELECT MIN(seq) FROM blocks b2 WHERE b2.id = blocks.id);
UPDATE blocks
   SET v1_id = id, id = page_id || '_r' || lower(hex(randomblob(12)))
 WHERE seq IN (SELECT seq FROM folio_id_fix);
INSERT INTO ops(ts, actor, kind, payload)
  SELECT CAST(strftime('%s','now') AS INTEGER) * 1000, 'migration', 'blocks.repair_ids',
         json_object('blocks', COUNT(*))
    FROM folio_id_fix HAVING COUNT(*) > 0;
DROP TABLE folio_id_fix;
DROP INDEX blocks_id_tmp;
DROP INDEX blocks_page_id;
CREATE UNIQUE INDEX blocks_id ON blocks(id);
CREATE TRIGGER blocks_id_nonempty_i BEFORE INSERT ON blocks WHEN new.id = '' BEGIN
  SELECT RAISE(ABORT, 'block id must not be empty');
END;
CREATE TRIGGER blocks_id_nonempty_u BEFORE UPDATE OF id ON blocks WHEN new.id = '' BEGIN
  SELECT RAISE(ABORT, 'block id must not be empty');
END;
CREATE TRIGGER pages_id_nonempty_i BEFORE INSERT ON pages WHEN new.id = '' BEGIN
  SELECT RAISE(ABORT, 'page id must not be empty');
END;
CREATE TRIGGER pages_id_nonempty_u BEFORE UPDATE OF id ON pages WHEN new.id = '' BEGIN
  SELECT RAISE(ABORT, 'page id must not be empty');
END;
";

/// Version 3: content-addressed attachments. The bytes live outside the
/// database (`<notebook>.attachments/ab/cd/<sha256>`, see `attachments.rs`);
/// these tables record what is stored and who uses it.
const ATTACHMENTS: &str = "
CREATE TABLE attachments (
  hash          TEXT PRIMARY KEY,            -- lowercase hex SHA-256 of the content
  size          INTEGER NOT NULL,
  mime          TEXT NOT NULL,
  ext           TEXT NOT NULL DEFAULT '',    -- '.png' (lowercase, sanitised) or ''
  original_name TEXT,                        -- file name of the first add
  created_at    INTEGER NOT NULL,            -- unix ms
  touched_at    INTEGER NOT NULL             -- unix ms, bumped by every add (GC grace period)
) WITHOUT ROWID;
-- Who uses an attachment. page_id = '' is a vault-level pin (v1 files nothing referenced);
-- block_id = '' is a page-level use.
CREATE TABLE attachment_refs (
  hash       TEXT NOT NULL REFERENCES attachments(hash),
  page_id    TEXT NOT NULL,
  block_id   TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (hash, page_id, block_id)
) WITHOUT ROWID;
CREATE INDEX attachment_refs_block ON attachment_refs(page_id, block_id);
-- Names the attachment had in an imported v1 vault ('attachments/<name>'), so
-- export writes the files back under the names the blocks refer to.
CREATE TABLE attachment_v1_names (
  path TEXT PRIMARY KEY,
  hash TEXT NOT NULL REFERENCES attachments(hash)
) WITHOUT ROWID;
CREATE INDEX attachment_v1_names_hash ON attachment_v1_names(hash);
";

/// Version 4: page version history (see `history.rs`). A snapshot is a row with
/// the page meta and a manifest (concatenated 32-byte hashes of content-defined
/// chunks of the page's blocks); chunks are stored once, keyed by hash.
const HISTORY: &str = "
CREATE TABLE history_chunks (
  hash     BLOB PRIMARY KEY,                 -- SHA-256 of `data`
  n_blocks INTEGER NOT NULL,
  data     BLOB NOT NULL                     -- canonical block JSON lines
) WITHOUT ROWID;
CREATE TABLE snapshots (
  id           INTEGER PRIMARY KEY,
  page_id      TEXT NOT NULL,                -- no FK: purge_trash and delete paths remove a page's snapshots explicitly
  created_at   INTEGER NOT NULL,             -- unix ms
  reason       TEXT NOT NULL,                -- manual | auto | before_restore
  label        TEXT,
  pinned       INTEGER NOT NULL DEFAULT 0,   -- retention never deletes pinned snapshots
  n_blocks     INTEGER NOT NULL,
  meta         TEXT NOT NULL,                -- JSON: title, emoji, parentId, extra
  manifest     BLOB NOT NULL,                -- n_chunks * 32 bytes
  content_hash BLOB NOT NULL,                -- SHA-256(manifest || meta)
  op_mark      INTEGER NOT NULL DEFAULT 0    -- highest ops.id of the page when taken
);
CREATE INDEX snapshots_page ON snapshots(page_id, created_at);
";

/// Version 5: a partial, covering index over task-like blocks only (to-dos and tasks are a tiny
/// share of a notebook's blocks), so counting and listing tasks does not scan the whole table.
const TASK_INDEX: &str = "
CREATE INDEX blocks_tasks ON blocks(kind, page_id, checked, text) WHERE kind IN ('todo','task');
";

/// Version 6: calendar. Own calendars and events, subscriptions to external sources (a provider
/// name and a JSON config: nothing here is specific to ICS) and the cached items of each source.
/// Items are JSON (`ItemData`); `first_day`/`last_day` are widened UTC-day buckets for range queries
/// (`last_day` NULL = recurring, no known end). See `calendar.rs`.
const CALENDAR: &str = "
CREATE TABLE cal_calendars (
  id         TEXT PRIMARY KEY,
  name       TEXT NOT NULL,
  color      TEXT NOT NULL,                  -- palette key (accent, info, warning, ...)
  visible    INTEGER NOT NULL DEFAULT 1,
  sort       INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL                -- unix ms
) WITHOUT ROWID;
CREATE TABLE cal_events (
  id          TEXT PRIMARY KEY,
  calendar_id TEXT NOT NULL,
  first_day   INTEGER NOT NULL,
  last_day    INTEGER,
  data        TEXT NOT NULL,                 -- JSON ItemData
  updated_at  INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX cal_events_range ON cal_events(first_day, last_day);
CREATE INDEX cal_events_calendar ON cal_events(calendar_id);
CREATE TABLE cal_sources (
  id              TEXT PRIMARY KEY,
  provider        TEXT NOT NULL,             -- 'ics', later 'outlook', 'jira', ...
  name            TEXT NOT NULL,
  config          TEXT NOT NULL,             -- JSON, provider specific ({\"url\": ...} for ics)
  color           TEXT NOT NULL,
  visible         INTEGER NOT NULL DEFAULT 1,
  interval_min    INTEGER NOT NULL DEFAULT 60,
  last_attempt_ms INTEGER,
  last_ok_ms      INTEGER,                   -- age of the cached copy
  last_error      TEXT,
  sort            INTEGER NOT NULL DEFAULT 0,
  created_at      INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE cal_source_items (
  source_id   TEXT NOT NULL,
  external_id TEXT NOT NULL,                 -- the source's own id (ICS UID, Jira key, ...)
  kind        TEXT NOT NULL,                 -- event | task
  first_day   INTEGER NOT NULL,
  last_day    INTEGER,
  editable    INTEGER NOT NULL DEFAULT 0,
  sync        TEXT NOT NULL,                 -- JSON SyncStatus
  data        TEXT NOT NULL,                 -- JSON ItemData
  PRIMARY KEY (source_id, external_id)
) WITHOUT ROWID;
CREATE INDEX cal_source_items_range ON cal_source_items(first_day, last_day);
";

/// Calendar accounts (iCloud, CalDAV, later Microsoft and Google): one account, many calendars, each
/// calendar a `cal_sources` row with `account_id` and its id on the server. `sync_state` is the
/// provider's opaque incremental-sync token (CalDAV sync-token, Graph deltaLink). The outbox holds
/// changes made here and not yet accepted by the server. `secrets` is where an account's password or
/// token goes when the system keyring is missing: only used in encrypted notebooks (SQLCipher), so it
/// is never stored in the clear.
const ACCOUNTS: &str = "
CREATE TABLE cal_accounts (
  id          TEXT PRIMARY KEY,
  provider    TEXT NOT NULL,                 -- 'caldav', 'icloud', later 'microsoft', 'google'
  display     TEXT NOT NULL,                 -- the address shown to the user (e-mail, user@server)
  config      TEXT NOT NULL,                 -- JSON, provider specific, never secrets
  status      TEXT NOT NULL DEFAULT 'ok',    -- 'ok' | 'reauth' (sign in again) | 'error'
  last_error  TEXT,
  sort        INTEGER NOT NULL DEFAULT 0,
  created_at  INTEGER NOT NULL
) WITHOUT ROWID;
ALTER TABLE cal_sources ADD COLUMN account_id TEXT;
ALTER TABLE cal_sources ADD COLUMN remote_id TEXT;
ALTER TABLE cal_sources ADD COLUMN sync_state TEXT;
ALTER TABLE cal_source_items ADD COLUMN etag TEXT;
CREATE INDEX cal_sources_account ON cal_sources(account_id);
CREATE TABLE cal_outbox (
  seq         INTEGER PRIMARY KEY AUTOINCREMENT,
  source_id   TEXT NOT NULL,
  external_id TEXT NOT NULL,
  op          TEXT NOT NULL,                 -- JSON WriteOp
  attempts    INTEGER NOT NULL DEFAULT 0,
  last_error  TEXT,
  created_at  INTEGER NOT NULL
);
CREATE INDEX cal_outbox_source ON cal_outbox(source_id, external_id);
CREATE TABLE secrets (
  key         TEXT PRIMARY KEY,
  value       BLOB NOT NULL,
  updated_at  INTEGER NOT NULL
) WITHOUT ROWID;
";

/// Version 8: Quill, the assistant (see `quill.rs` and docs/QUILL_ARQUITECTURA.md). Everything lives in
/// the notebook database, so an encrypted notebook keeps it encrypted and nothing crosses notebooks.
///
/// - `quill_dirty`: sources to (re)index. Filled by triggers on `pages`, `blocks`, `cal_events` and
///   `cal_source_items`, so every write path (present or future) is covered. `gen` grows on every new
///   mark, so the indexer only clears a mark it has really processed.
/// - `quill_chunks` (+ external-content FTS5 `quill_chunks_fts`): passages of ~250-400 words that never
///   cross pages. `source_kind`/`source_id` name the dirty source they come from.
/// - `quill_vectors`: local embeddings, f32 little-endian, per embedding model.
/// - `quill_meta`: index version, embedding model, state.
/// - `quill_conversations` / `quill_messages`: saved chats (`kind` and `extra` leave room for automatic
///   memory and actions later). Temporary chats are never written.
const QUILL: &str = "
CREATE TABLE quill_dirty (
  kind TEXT NOT NULL,                       -- 'page' | 'event' (own) | 'item' (cached item of a source)
  id   TEXT NOT NULL,                       -- page id, event id, or source_id || char(31) || external_id
  gen  INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (kind, id)
) WITHOUT ROWID;
CREATE TABLE quill_chunks (
  id          INTEGER PRIMARY KEY,           -- FTS rowid, vector key
  source_kind TEXT NOT NULL,                 -- as in quill_dirty
  source_id   TEXT NOT NULL,
  ord         INTEGER NOT NULL,              -- position within the source
  kind        TEXT NOT NULL,                 -- page | task | event | meeting
  page_id     TEXT,
  event_id    TEXT,
  block_ids   TEXT NOT NULL DEFAULT '[]',    -- JSON array, in order
  title       TEXT NOT NULL,
  text        TEXT NOT NULL,
  hash        TEXT NOT NULL                  -- of kind, ids, title and text (unchanged = not re-embedded)
);
CREATE INDEX quill_chunks_source ON quill_chunks(source_kind, source_id, ord);
CREATE INDEX quill_chunks_page ON quill_chunks(page_id) WHERE page_id IS NOT NULL;
CREATE VIRTUAL TABLE quill_chunks_fts USING fts5(
  title, text, content='quill_chunks', content_rowid='id',
  tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER quill_chunks_ai AFTER INSERT ON quill_chunks BEGIN
  INSERT INTO quill_chunks_fts(rowid, title, text) VALUES (new.id, new.title, new.text);
END;
CREATE TRIGGER quill_chunks_ad AFTER DELETE ON quill_chunks BEGIN
  INSERT INTO quill_chunks_fts(quill_chunks_fts, rowid, title, text) VALUES ('delete', old.id, old.title, old.text);
END;
CREATE TRIGGER quill_chunks_au AFTER UPDATE OF title, text ON quill_chunks BEGIN
  INSERT INTO quill_chunks_fts(quill_chunks_fts, rowid, title, text) VALUES ('delete', old.id, old.title, old.text);
  INSERT INTO quill_chunks_fts(rowid, title, text) VALUES (new.id, new.title, new.text);
END;
CREATE TABLE quill_vectors (
  chunk_id INTEGER NOT NULL REFERENCES quill_chunks(id) ON DELETE CASCADE,
  model    TEXT NOT NULL,
  dim      INTEGER NOT NULL,
  vec      BLOB NOT NULL,                    -- dim * f32, little endian
  PRIMARY KEY (chunk_id, model)
) WITHOUT ROWID;
CREATE INDEX quill_vectors_model ON quill_vectors(model);
CREATE TABLE quill_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE quill_conversations (
  id              TEXT PRIMARY KEY,
  title           TEXT NOT NULL,
  created_at      INTEGER NOT NULL,          -- unix ms
  updated_at      INTEGER NOT NULL,
  kind            TEXT NOT NULL DEFAULT 'chat',
  context_page_id TEXT,
  extra           TEXT NOT NULL DEFAULT '{}'
) WITHOUT ROWID;
CREATE INDEX quill_conversations_recent ON quill_conversations(updated_at);
CREATE TABLE quill_messages (
  id              INTEGER PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES quill_conversations(id) ON DELETE CASCADE,
  seq             INTEGER NOT NULL,
  role            TEXT NOT NULL,             -- user | assistant
  text            TEXT NOT NULL,
  citations       TEXT NOT NULL DEFAULT '[]',
  egress          TEXT,                      -- JSON, assistant messages
  provider        TEXT,
  model           TEXT,
  status          TEXT NOT NULL DEFAULT 'done', -- streaming | done | cancelled | failed
  created_at      INTEGER NOT NULL,
  extra           TEXT NOT NULL DEFAULT '{}',
  UNIQUE (conversation_id, seq)
);
-- Dirty marks. Cheap: one upsert into a tiny table per changed row.
CREATE TRIGGER quill_blocks_ai AFTER INSERT ON blocks BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('page', new.page_id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_blocks_au AFTER UPDATE ON blocks BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('page', new.page_id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
  INSERT INTO quill_dirty(kind, id) SELECT 'page', old.page_id WHERE old.page_id <> new.page_id
    ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_blocks_ad AFTER DELETE ON blocks BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('page', old.page_id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_pages_ai AFTER INSERT ON pages BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('page', new.id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_pages_au AFTER UPDATE OF id, title, trashed_at ON pages BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('page', new.id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
  INSERT INTO quill_dirty(kind, id) SELECT 'page', old.id WHERE old.id <> new.id
    ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_pages_ad AFTER DELETE ON pages BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('page', old.id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_events_ai AFTER INSERT ON cal_events BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('event', new.id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_events_au AFTER UPDATE ON cal_events WHEN old.data IS NOT new.data OR old.calendar_id IS NOT new.calendar_id BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('event', new.id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_events_ad AFTER DELETE ON cal_events BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('event', old.id) ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_items_ai AFTER INSERT ON cal_source_items BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('item', new.source_id || char(31) || new.external_id)
    ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_items_au AFTER UPDATE ON cal_source_items WHEN old.data IS NOT new.data BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('item', new.source_id || char(31) || new.external_id)
    ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
CREATE TRIGGER quill_items_ad AFTER DELETE ON cal_source_items BEGIN
  INSERT INTO quill_dirty(kind, id) VALUES ('item', old.source_id || char(31) || old.external_id)
    ON CONFLICT(kind, id) DO UPDATE SET gen = gen + 1;
END;
";

/// Quill, second delivery (docs/QUILL_ARQUITECTURA.md, «Memoria, acciones y MCP»). Inside the notebook, so
/// encrypted with it; nothing here crosses notebooks.
/// - `quill_memories`: automatic memory. One atomic fact per row, with where it came from. `deleted_at` keeps a
///   deleted memory for the undo and for 30 days (never injected, never shown but in the undo).
/// - `quill_changes`: every change Quill made (one row per tool call that changed something), with what undoes it.
/// - `quill_mcp_readable`: pages an MCP client may read without asking (a page covers its subtree).
const QUILL_MEMORY: &str = "
CREATE TABLE quill_memories (
  id           INTEGER PRIMARY KEY,
  text         TEXT NOT NULL,
  source_kind  TEXT NOT NULL,                -- chat | page | meeting | manual
  source_id    TEXT,                         -- conversation id, page id, meeting block id
  source_label TEXT NOT NULL DEFAULT '',     -- title at the time (shown when the source is gone)
  created_at   INTEGER NOT NULL,             -- unix ms
  updated_at   INTEGER NOT NULL,
  pinned       INTEGER NOT NULL DEFAULT 0,   -- always injected
  edited       INTEGER NOT NULL DEFAULT 0,   -- the user edited it: extraction never rewrites it
  deleted_at   INTEGER,
  provider     TEXT,                         -- who extracted it (egress shown on the memory screen)
  model        TEXT,
  vec_model    TEXT,                         -- embedding of text (NULL until embedded)
  vec          BLOB,
  extra        TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX quill_memories_live ON quill_memories(updated_at) WHERE deleted_at IS NULL;
CREATE INDEX quill_memories_source ON quill_memories(source_kind, source_id);
CREATE VIRTUAL TABLE quill_memories_fts USING fts5(
  text, content='quill_memories', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER quill_memories_ai AFTER INSERT ON quill_memories BEGIN
  INSERT INTO quill_memories_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER quill_memories_ad AFTER DELETE ON quill_memories BEGIN
  INSERT INTO quill_memories_fts(quill_memories_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER quill_memories_au AFTER UPDATE OF text ON quill_memories BEGIN
  INSERT INTO quill_memories_fts(quill_memories_fts, rowid, text) VALUES ('delete', old.id, old.text);
  INSERT INTO quill_memories_fts(rowid, text) VALUES (new.id, new.text);
END;
-- What each source has already taught (so a page or chat is not learnt twice): its content hash when learnt.
CREATE TABLE quill_learnt (
  source_kind TEXT NOT NULL,
  source_id   TEXT NOT NULL,
  hash        TEXT NOT NULL,
  learnt_at   INTEGER NOT NULL,
  PRIMARY KEY (source_kind, source_id)
) WITHOUT ROWID;
CREATE TABLE quill_changes (
  id              INTEGER PRIMARY KEY,
  conversation_id TEXT,                      -- NULL: an MCP client (see client)
  message_id      INTEGER,                   -- the assistant message of the turn
  client          TEXT,                      -- MCP client name, NULL for Quill's own chat
  action          TEXT NOT NULL,             -- folio_quill::tools::Action id
  tool            TEXT NOT NULL,
  page_id         TEXT,                      -- main page touched (for «Ver historial»)
  summary         TEXT NOT NULL,             -- one line, Spanish, shown in the list of changes
  permission      TEXT NOT NULL,             -- once | always
  undo            TEXT NOT NULL,             -- JSON: folio_quill::actions::Undo
  snapshot_id     INTEGER,                   -- page history snapshot taken just before (reason 'quill')
  state           TEXT NOT NULL DEFAULT 'applied', -- applied | undone
  created_at      INTEGER NOT NULL
);
CREATE INDEX quill_changes_turn ON quill_changes(message_id);
CREATE INDEX quill_changes_recent ON quill_changes(created_at);
CREATE TABLE quill_mcp_readable (page_id TEXT PRIMARY KEY, added_at INTEGER NOT NULL) WITHOUT ROWID;
";

/// «Voces conocidas» (`voices.rs`, docs/referencia/reuniones-motor.md §4). Inside the notebook, so encrypted with it
/// and carried by its backups; never exported, never shared between notebooks.
/// - `voices`: one row per remembered voice: its name, the model that made its print, the print (little-endian f32,
///   L2-normalised running mean), counts, and where its last sample is (meeting block, page, span in ms).
/// - `voice_meeting`: one row per separated speaker of a meeting, with its print and what Folio decided.
const VOICES: &str = "
CREATE TABLE voices (
  id           INTEGER PRIMARY KEY,
  name         TEXT NOT NULL,
  model        TEXT NOT NULL,              -- embedding model (campp, wespeaker-resnet34...): prints of others never compare
  vec          BLOB NOT NULL,
  weight_ms    INTEGER NOT NULL,           -- speech behind the mean
  prints       INTEGER NOT NULL DEFAULT 1,
  meetings     INTEGER NOT NULL DEFAULT 1,
  speech_ms    INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL,
  heard_at     INTEGER NOT NULL,
  last_meeting TEXT,                       -- meeting_note block id
  last_page    TEXT,
  sample_from  INTEGER,                    -- ms of that recording
  sample_to    INTEGER
);
CREATE TABLE voice_meeting (
  meeting     TEXT NOT NULL,               -- meeting_note block id
  speaker     TEXT NOT NULL,               -- the label the engine gave («Hablante 2»)
  ord         INTEGER NOT NULL,
  page        TEXT NOT NULL,
  label       TEXT NOT NULL,               -- the label its lines have now
  model       TEXT NOT NULL,
  vec         BLOB NOT NULL,               -- empty once its voice was forgotten
  speech_ms   INTEGER NOT NULL,
  sample_from INTEGER,
  sample_to   INTEGER,
  state       TEXT NOT NULL,               -- known | proposed | new | named | short
  voice_id    INTEGER,
  rejected    TEXT NOT NULL DEFAULT '[]',  -- voice ids the user turned down for it
  touch       TEXT,                        -- JSON: the voice's counts before this meeting counted in it
  undo        TEXT,                        -- JSON: what undoes the row's last change
  created_at  INTEGER NOT NULL,
  PRIMARY KEY (meeting, speaker)
) WITHOUT ROWID;
CREATE INDEX voice_meeting_voice ON voice_meeting(voice_id);
";

/// Version 11: who wrote each operation and when, in logical time (docs/PLAN_FOLIO_CLOUD.md 4.3, 4.4;
/// issue #59). `ops` rows record the member, the device and a hybrid logical clock (`hlc.rs`); rows
/// written before keep NULLs. `members` holds the notebook's members and roles; a notebook that is not
/// shared has one, `local`, its owner. The device id and the clock live in `kv` (`local.device_id`,
/// `local.hlc`), written by the store.
const MEMBERS_AND_CLOCK: &str = "
ALTER TABLE ops ADD COLUMN member TEXT;
ALTER TABLE ops ADD COLUMN device TEXT;
ALTER TABLE ops ADD COLUMN hlc TEXT;
CREATE TABLE members (
  member_id  TEXT PRIMARY KEY,          -- account id, or 'local' for the implicit owner
  role       TEXT NOT NULL,             -- owner | editor | reader
  name       TEXT,                      -- display name
  sign_key   BLOB,                      -- account's Ed25519 public key (NULL for 'local')
  added_by   TEXT,
  added_at   INTEGER NOT NULL,
  removed_at INTEGER                    -- NULL = active
) WITHOUT ROWID;
INSERT INTO members(member_id, role, name, sign_key, added_by, added_at, removed_at)
  VALUES ('local', 'owner', NULL, NULL, NULL, CAST(strftime('%s','now') AS INTEGER) * 1000, NULL);
";

/// Migration 12 (Folio Cloud C1b, `crdt/mod.rs`): CRDT documents beside the tables, the outbox for
/// sync, the authors of changes, conflicts waiting for a person, and the dirty marks that triggers
/// leave on every touched page and block (with the row as it was before, the first time it is
/// touched since the last flush). Documents are built lazily: nothing is converted here.
const CRDT: &str = "
CREATE TABLE crdt_docs (
  doc_id       TEXT PRIMARY KEY,           -- 'nb' or 'page:<id>'
  snapshot     BLOB NOT NULL,              -- Loro snapshot
  version      BLOB NOT NULL,              -- encoded version vector of the snapshot
  updated_at   INTEGER NOT NULL,
  snapshot_seq INTEGER NOT NULL DEFAULT 0  -- outbox entries after this are not in the snapshot
) WITHOUT ROWID;
-- What changes on every write, apart from the snapshot (rewriting a row rewrites its blob).
CREATE TABLE crdt_heads (
  doc_id     TEXT PRIMARY KEY,
  version    BLOB NOT NULL,                -- encoded version vector of snapshot + outbox tail
  gen        INTEGER NOT NULL DEFAULT 0,   -- bumped by every write (in-memory copies check it)
  tail_count INTEGER NOT NULL DEFAULT 0,   -- outbox entries after the snapshot
  tail_bytes INTEGER NOT NULL DEFAULT 0,
  snapshot_bytes INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
) WITHOUT ROWID;
-- Versions of documents dropped here (pages deleted for ever): this device's own changes in them may
-- come back from others without being mistaken for a copied file writing as this device.
CREATE TABLE crdt_dropped (
  doc_id  TEXT PRIMARY KEY,
  version BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE sync_outbox (
  seq        INTEGER PRIMARY KEY AUTOINCREMENT,
  doc_id     TEXT NOT NULL,
  change     BLOB NOT NULL,                -- Loro update
  created_at INTEGER NOT NULL
);
CREATE INDEX sync_outbox_doc ON sync_outbox(doc_id, seq);
CREATE TABLE crdt_peers (
  peer     INTEGER PRIMARY KEY,            -- Loro peer id (as i64)
  member   TEXT NOT NULL,
  device   TEXT NOT NULL,
  added_at INTEGER NOT NULL
);
CREATE TABLE crdt_conflicts (
  id          INTEGER PRIMARY KEY,
  kind        TEXT NOT NULL,               -- 'block' | 'page'
  page_id     TEXT NOT NULL,
  block_id    TEXT NOT NULL DEFAULT '',
  detected_at INTEGER NOT NULL,
  UNIQUE(kind, page_id, block_id)
);
CREATE TABLE crdt_dirty_blocks (
  page_id  TEXT NOT NULL,
  block_id TEXT NOT NULL,
  existed  INTEGER NOT NULL,               -- 0: the row did not exist before
  ord TEXT, kind TEXT, text TEXT, depth INTEGER, checked INTEGER, extra TEXT,
  PRIMARY KEY(page_id, block_id)
) WITHOUT ROWID;
CREATE TABLE crdt_dirty_pages (
  page_id  TEXT PRIMARY KEY,
  existed  INTEGER NOT NULL,
  parent_id TEXT, sort_key TEXT, title TEXT, emoji TEXT, trashed_at TEXT, extra TEXT
) WITHOUT ROWID;
CREATE TRIGGER crdt_blocks_ai AFTER INSERT ON blocks BEGIN
  INSERT OR IGNORE INTO crdt_dirty_blocks(page_id, block_id, existed) VALUES (new.page_id, new.id, 0);
END;
CREATE TRIGGER crdt_blocks_ad AFTER DELETE ON blocks BEGIN
  INSERT OR IGNORE INTO crdt_dirty_blocks(page_id, block_id, existed, ord, kind, text, depth, checked, extra)
    VALUES (old.page_id, old.id, 1, old.ord, old.kind, old.text, old.depth, old.checked, old.extra);
END;
CREATE TRIGGER crdt_blocks_au AFTER UPDATE ON blocks BEGIN
  INSERT OR IGNORE INTO crdt_dirty_blocks(page_id, block_id, existed, ord, kind, text, depth, checked, extra)
    VALUES (old.page_id, old.id, 1, old.ord, old.kind, old.text, old.depth, old.checked, old.extra);
  INSERT OR IGNORE INTO crdt_dirty_blocks(page_id, block_id, existed) VALUES (new.page_id, new.id, 0);
END;
CREATE TRIGGER crdt_pages_ai AFTER INSERT ON pages BEGIN
  INSERT OR IGNORE INTO crdt_dirty_pages(page_id, existed) VALUES (new.id, 0);
END;
CREATE TRIGGER crdt_pages_ad AFTER DELETE ON pages BEGIN
  INSERT OR IGNORE INTO crdt_dirty_pages(page_id, existed, parent_id, sort_key, title, emoji, trashed_at, extra)
    VALUES (old.id, 1, old.parent_id, old.sort_key, old.title, old.emoji, old.trashed_at, old.extra);
END;
CREATE TRIGGER crdt_pages_au AFTER UPDATE ON pages BEGIN
  INSERT OR IGNORE INTO crdt_dirty_pages(page_id, existed, parent_id, sort_key, title, emoji, trashed_at, extra)
    VALUES (old.id, 1, old.parent_id, old.sort_key, old.title, old.emoji, old.trashed_at, old.extra);
  INSERT OR IGNORE INTO crdt_dirty_pages(page_id, existed) VALUES (new.id, 0);
END;
";

/// Migration 13 (Folio Cloud C3c, `crdt/values.rs`): conflicts between values (`kind` = 'value',
/// `block_id` = block, place and field joined by U+001F) and who is on the other side of the others.
const CONFLICT_VALUES: &str = "
ALTER TABLE crdt_conflicts ADD COLUMN peer INTEGER;  -- the device that deleted it (crdt_peers)
ALTER TABLE crdt_conflicts ADD COLUMN data TEXT;     -- 'value': the values and who wrote each (JSON)
";

/// Migration 14 (Folio Cloud C3e, `crdt/rec.rs`): marks for what is not a page nor a block and is synced too: the
/// own calendars and events, and the notebook's settings.
/// It also reads the server's history again: another device may have sent these documents already, and the
/// version before refused them. What was applied before changes nothing.
const DIRTY_RECORDS: &str = "
DELETE FROM kv WHERE key IN ('local.sync.cursor', 'local.sync.counters');
CREATE TABLE crdt_dirty_recs (
  kind TEXT NOT NULL,                      -- calendar | event | flag | pref
  id   TEXT NOT NULL,
  PRIMARY KEY(kind, id)
) WITHOUT ROWID;
-- (`ON CONFLICT`, not `OR IGNORE`: the policy of the statement that fires a trigger replaces the latter.)
CREATE TRIGGER crdt_calendars_ai AFTER INSERT ON cal_calendars BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('calendar', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_calendars_ad AFTER DELETE ON cal_calendars BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('calendar', old.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_calendars_au AFTER UPDATE ON cal_calendars BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('calendar', old.id), ('calendar', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_events_ai AFTER INSERT ON cal_events BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('event', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_events_ad AFTER DELETE ON cal_events BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('event', old.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_events_au AFTER UPDATE ON cal_events BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('event', old.id), ('event', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_kv_ai AFTER INSERT ON kv WHEN new.key IN ('settings.notebook', 'cal.seeded') BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES (CASE new.key WHEN 'cal.seeded' THEN 'flag' ELSE 'pref' END, new.key) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_kv_au AFTER UPDATE ON kv WHEN new.key IN ('settings.notebook', 'cal.seeded') BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES (CASE new.key WHEN 'cal.seeded' THEN 'flag' ELSE 'pref' END, new.key) ON CONFLICT DO NOTHING;
END;
";

/// Migration 15 (Folio Cloud C3e, `crdt/own.rs`): Quill's messages and memories get an id that is the same on every
/// device, messages their place in the conversation (a clock, as text; an answer goes right after its question), and
/// marks for what changed.
const QUILL_SYNC: &str = "
ALTER TABLE quill_messages ADD COLUMN uid TEXT NOT NULL DEFAULT '';
ALTER TABLE quill_messages ADD COLUMN pos TEXT NOT NULL DEFAULT '';
UPDATE quill_messages SET uid = lower(hex(randomblob(16))), pos = printf('%012x%08x',
  (SELECT MAX(max(m.created_at, 0)) FROM quill_messages m WHERE m.conversation_id = quill_messages.conversation_id AND m.seq <= quill_messages.seq), seq);
CREATE UNIQUE INDEX quill_messages_uid ON quill_messages(uid);
ALTER TABLE quill_memories ADD COLUMN uid TEXT NOT NULL DEFAULT '';
UPDATE quill_memories SET uid = lower(hex(randomblob(16)));
CREATE UNIQUE INDEX quill_memories_uid ON quill_memories(uid);
CREATE TABLE crdt_dirty_own (
  conversation TEXT NOT NULL,              -- '' for the memory
  kind         TEXT NOT NULL,              -- conversation | message | memory | learnt
  id           TEXT NOT NULL,              -- conversation id, uid, or source_kind/source_id
  PRIMARY KEY(conversation, kind, id)
) WITHOUT ROWID;
CREATE TRIGGER crdt_conversations_ai AFTER INSERT ON quill_conversations BEGIN
  INSERT INTO crdt_dirty_own VALUES (new.id, 'conversation', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_conversations_au AFTER UPDATE ON quill_conversations BEGIN
  INSERT INTO crdt_dirty_own VALUES (new.id, 'conversation', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_conversations_ad AFTER DELETE ON quill_conversations BEGIN
  INSERT INTO crdt_dirty_own VALUES (old.id, 'conversation', old.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_messages_ai AFTER INSERT ON quill_messages BEGIN
  INSERT INTO crdt_dirty_own VALUES (new.conversation_id, 'message', new.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_messages_au AFTER UPDATE OF role, text, citations, egress, provider, model, status, extra ON quill_messages BEGIN
  INSERT INTO crdt_dirty_own VALUES (new.conversation_id, 'message', new.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_memories_ai AFTER INSERT ON quill_memories BEGIN
  INSERT INTO crdt_dirty_own VALUES ('', 'memory', new.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_memories_au AFTER UPDATE OF text, source_kind, source_id, source_label, updated_at, pinned, edited, deleted_at, provider, model, extra ON quill_memories BEGIN
  INSERT INTO crdt_dirty_own VALUES ('', 'memory', new.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_memories_ad AFTER DELETE ON quill_memories BEGIN
  INSERT INTO crdt_dirty_own VALUES ('', 'memory', old.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_learnt_ai AFTER INSERT ON quill_learnt BEGIN
  INSERT INTO crdt_dirty_own VALUES ('', 'learnt', new.source_kind || '/' || new.source_id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_learnt_au AFTER UPDATE ON quill_learnt BEGIN
  INSERT INTO crdt_dirty_own VALUES ('', 'learnt', new.source_kind || '/' || new.source_id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_learnt_ad AFTER DELETE ON quill_learnt BEGIN
  INSERT INTO crdt_dirty_own VALUES ('', 'learnt', old.source_kind || '/' || old.source_id) ON CONFLICT DO NOTHING;
END;
";

/// Migration 16 (Folio Cloud C3e, `crdt/own.rs`): marks for the calendar accounts, the subscriptions and the known
/// voices, which travel as Quill's memory does. Voices get an id that is the same on every device. How a fetch went
/// and the events it brought are of each device: they leave no marks. This person's documents are read again: another
/// device may have sent these already.
const OWN_RECORDS: &str = "
DELETE FROM kv WHERE key = 'local.sync.own';
ALTER TABLE voices ADD COLUMN uid TEXT NOT NULL DEFAULT '';
UPDATE voices SET uid = lower(hex(randomblob(16)));
CREATE UNIQUE INDEX voices_uid ON voices(uid);
INSERT INTO crdt_dirty_own SELECT 'c', 'account', id FROM cal_accounts;
INSERT INTO crdt_dirty_own SELECT 'c', 'source', id FROM cal_sources;
INSERT INTO crdt_dirty_own SELECT 'v', 'voice', uid FROM voices;
INSERT INTO crdt_dirty_own SELECT 'v', 'speaker', meeting || '/' || speaker FROM voice_meeting;
CREATE TRIGGER crdt_accounts_ai AFTER INSERT ON cal_accounts BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'account', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_accounts_au AFTER UPDATE OF provider, display, config, sort ON cal_accounts BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'account', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_accounts_ad AFTER DELETE ON cal_accounts BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'account', old.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_sources_ai AFTER INSERT ON cal_sources BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'source', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_sources_au AFTER UPDATE OF provider, name, config, color, visible, interval_min, sort, account_id, remote_id ON cal_sources BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'source', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_sources_ad AFTER DELETE ON cal_sources BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'source', old.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_voices_ai AFTER INSERT ON voices BEGIN
  INSERT INTO crdt_dirty_own VALUES ('v', 'voice', new.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_voices_au AFTER UPDATE OF name, model, vec, weight_ms, prints, meetings, speech_ms, heard_at, last_meeting, last_page, sample_from, sample_to ON voices BEGIN
  INSERT INTO crdt_dirty_own VALUES ('v', 'voice', new.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_voices_ad AFTER DELETE ON voices BEGIN
  INSERT INTO crdt_dirty_own VALUES ('v', 'voice', old.uid) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_speakers_ai AFTER INSERT ON voice_meeting BEGIN
  INSERT INTO crdt_dirty_own VALUES ('v', 'speaker', new.meeting || '/' || new.speaker) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_speakers_au AFTER UPDATE OF ord, page, label, model, vec, speech_ms, sample_from, sample_to, state, voice_id, rejected, touch ON voice_meeting BEGIN
  INSERT INTO crdt_dirty_own VALUES ('v', 'speaker', new.meeting || '/' || new.speaker) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER crdt_speakers_ad AFTER DELETE ON voice_meeting BEGIN
  INSERT INTO crdt_dirty_own VALUES ('v', 'speaker', old.meeting || '/' || old.speaker) ON CONFLICT DO NOTHING;
END;
";

/// Version 17: Quill's vectors between the devices of a notebook (`quill_share.rs`). `asked`: the embedding model the
/// server was asked about; `sent`: the file there is on the server; `seen`, `seen_at`: the page's last state and since
/// when. The index by source carries the hash, so going over every page does not read its text.
const QUILL_SHARED: &str = "
CREATE TABLE quill_shared (
  page_id TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
  asked TEXT, sent BLOB, seen BLOB, seen_at INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
DROP INDEX quill_chunks_source;
CREATE INDEX quill_chunks_source ON quill_chunks(source_kind, source_id, ord, hash);
";

/// Version 18: versions between devices (`history_share.rs`).
const CLOUD_VERSIONS: &str = "
ALTER TABLE snapshots ADD COLUMN uid TEXT;                       -- its id in the cloud
ALTER TABLE snapshots ADD COLUMN origin TEXT;                    -- the device it came from; NULL: taken here
ALTER TABLE snapshots ADD COLUMN sent INTEGER NOT NULL DEFAULT 0; -- the server has it
CREATE UNIQUE INDEX snapshots_uid ON snapshots(uid) WHERE uid IS NOT NULL;
CREATE INDEX snapshots_unsent ON snapshots(created_at) WHERE sent = 0 AND origin IS NULL;
CREATE TABLE cloud_versions (                -- what the server has of the other devices, and of this one
  n       INTEGER PRIMARY KEY AUTOINCREMENT,
  uid     TEXT NOT NULL UNIQUE,
  page_id TEXT NOT NULL,
  at      INTEGER NOT NULL,                  -- unix ms
  reason  TEXT NOT NULL,
  label   TEXT,
  blocks  INTEGER NOT NULL,
  title   TEXT NOT NULL,
  device  TEXT NOT NULL
);
CREATE INDEX cloud_versions_page ON cloud_versions(page_id, at);
CREATE TABLE cloud_drops (uid TEXT PRIMARY KEY) WITHOUT ROWID; -- sent from here and deleted since: still to be deleted there
CREATE TRIGGER snapshots_gone AFTER DELETE ON snapshots WHEN OLD.sent = 1 AND OLD.origin IS NULL AND OLD.uid IS NOT NULL
BEGIN INSERT OR IGNORE INTO cloud_drops(uid) VALUES (OLD.uid); END;
";

/// Version 20: the calendars people show to the others in the notebook (`calendar/joint.rs`). `seen`: the last_ok_ms of the
/// source already looked at, on the device that reads it.
const CAL_JOINT: &str = "
CREATE TABLE cal_joint (id TEXT PRIMARY KEY, member TEXT NOT NULL, name TEXT NOT NULL, color TEXT NOT NULL, digest TEXT NOT NULL, at INTEGER NOT NULL, seen INTEGER) WITHOUT ROWID;
CREATE TRIGGER cal_joint_ai AFTER INSERT ON cal_joint BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('joint', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER cal_joint_au AFTER UPDATE OF member, name, color, digest, at ON cal_joint BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('joint', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER cal_joint_ad AFTER DELETE ON cal_joint BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('joint', old.id) ON CONFLICT DO NOTHING;
END;
";

/// Version 19: what each calendar brought, between devices (`calendar/shared.rs`).
const CAL_SHARED: &str = "
CREATE TABLE cal_shared (
  source_id TEXT PRIMARY KEY,
  digest    TEXT,                            -- the file the person's document names
  at        INTEGER,                         -- when that was read (unix ms)
  sent      TEXT,                            -- the file the server has with what is here; NULL: to be sent; '': none
  took      INTEGER,                         -- the source's last_ok_ms, when it came from another device
  seen      INTEGER                          -- the last_ok_ms already looked at
) WITHOUT ROWID;
CREATE TRIGGER cal_shared_ai AFTER INSERT ON cal_shared WHEN new.digest IS NOT NULL BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'events', new.source_id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER cal_shared_au AFTER UPDATE OF digest, at ON cal_shared WHEN new.digest IS NOT NULL BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'events', new.source_id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER cal_shared_ad AFTER DELETE ON cal_shared WHEN old.digest IS NOT NULL BEGIN
  INSERT INTO crdt_dirty_own VALUES ('c', 'events', old.source_id) ON CONFLICT DO NOTHING;
END;
";

/// Kinds whose `text` is JSON and is searched through `block_extras_fts` (their readable strings only)
/// instead of `blocks_fts`. Canvases and databases have their own reader (`readable.rs`).
/// `$b`: `new`, `old` or the alias of `blocks`.
macro_rules! json_text { ($b:literal) => { concat!(
    "(", $b, ".kind IN ('task','kanban','table','column_list','template_button','drive','toggle')
      AND substr(", $b, ".text, 1, 1) IN ('{','[') AND json_valid(", $b, ".text))"
) }; }

/// The condition of a search in `blocks_fts` (alias `b`): not one of the blocks above.
pub(crate) const PLAIN_TEXT: &str = concat!("NOT ", json_text!("b"));

/// What a block says outside its plain text: the readable strings of its JSON (a task's notes, a cell, a
/// column's name) and of `extra` (address, caption, a meeting's title, notes and summary). NULL when nothing.
macro_rules! block_extras { ($b:literal) => { concat!("
  (SELECT group_concat(v, char(10)) FROM (
    SELECT value AS v FROM json_tree(CASE WHEN ", json_text!($b), " THEN ", $b, ".text ELSE '0' END)
     WHERE type = 'text' AND value <> '' AND (
       key IN ('title','text','label','name','description','assignee','blockedReason','caption','body')
       OR path LIKE '%.tags' OR path LIKE '%.cells' OR path LIKE '$.rows[%' OR path LIKE '%.customProperties')
    UNION ALL
    SELECT CASE WHEN key = 'url' THEN replace(replace(value, 'https://', ''), 'http://', '') ELSE value END
      FROM json_tree(CASE WHEN json_valid(", $b, ".extra) THEN ", $b, ".extra ELSE '0' END)
     WHERE type = 'text' AND value <> '' AND value NOT LIKE 'attachments/%' AND (
       key IN ('url','caption','title','description','heading','meetingNoteTitle','meetingNotePrepNotes','narrative','assignee')
       OR (key IN ('text','label') AND (path LIKE '%.decisions[%' OR path LIKE '$.meetingNoteBookmarks[%'))
       OR path LIKE '%.keyPoints' OR path LIKE '%.decisions' OR path LIKE '%.meetingNoteTags' OR path LIKE '%.tags')))"
) }; }

/// What a page says besides its title: description, tags and the values of its properties.
macro_rules! page_extras { ($p:literal) => { concat!("
  (SELECT group_concat(value, char(10)) FROM json_tree(CASE WHEN json_valid(", $p, ".extra) THEN ", $p, ".extra ELSE '0' END)
    WHERE type IN ('text','integer','real') AND value <> '' AND value NOT LIKE 'attachments/%' AND (
      fullkey = '$.description' OR path = '$.tags'
      OR (path LIKE '$.properties[%' AND (key = 'value' OR path LIKE '%].value')
          AND (type = 'text' OR abs(value) < 100000000000))))"
) }; }

macro_rules! extras_triggers { () => { concat!("
CREATE TRIGGER block_extras_ai AFTER INSERT ON blocks BEGIN
  INSERT INTO block_extras_fts(rowid, text) SELECT new.seq, v FROM (SELECT ", block_extras!("new"), " AS v) WHERE v IS NOT NULL;
END;
CREATE TRIGGER block_extras_ad AFTER DELETE ON blocks BEGIN
  DELETE FROM block_extras_fts WHERE rowid = old.seq;
END;
CREATE TRIGGER block_extras_au AFTER UPDATE OF text, kind, extra ON blocks
WHEN new.extra IS NOT old.extra OR new.kind <> old.kind OR ", json_text!("new"), " OR ", json_text!("old"), " BEGIN
  DELETE FROM block_extras_fts WHERE rowid = old.seq;
  INSERT INTO block_extras_fts(rowid, text) SELECT new.seq, v FROM (SELECT ", block_extras!("new"), " AS v) WHERE v IS NOT NULL;
END;
CREATE TRIGGER page_extras_ai AFTER INSERT ON pages BEGIN
  INSERT INTO page_extras_fts(rowid, text) SELECT new.seq, v FROM (SELECT ", page_extras!("new"), " AS v) WHERE v IS NOT NULL;
END;
CREATE TRIGGER page_extras_ad AFTER DELETE ON pages BEGIN
  DELETE FROM page_extras_fts WHERE rowid = old.seq;
END;
CREATE TRIGGER page_extras_au AFTER UPDATE OF extra ON pages WHEN new.extra IS NOT old.extra BEGIN
  DELETE FROM page_extras_fts WHERE rowid = old.seq;
  INSERT INTO page_extras_fts(rowid, text) SELECT new.seq, v FROM (SELECT ", page_extras!("new"), " AS v) WHERE v IS NOT NULL;
END;
") }; }
macro_rules! extras_fill { () => { concat!("
DELETE FROM block_extras_fts;
DELETE FROM page_extras_fts;
INSERT INTO block_extras_fts(rowid, text) SELECT seq, v FROM (SELECT b.seq AS seq, ", block_extras!("b"), " AS v FROM blocks b) WHERE v IS NOT NULL;
INSERT INTO page_extras_fts(rowid, text) SELECT seq, v FROM (SELECT p.seq AS seq, ", page_extras!("p"), " AS v FROM pages p) WHERE v IS NOT NULL;
") }; }
pub(crate) const EXTRAS_TRIGGERS: &str = extras_triggers!();
/// Builds both extras indexes again from the rows.
pub(crate) const EXTRAS_FILL: &str = extras_fill!();
pub(crate) const DROP_EXTRAS_TRIGGERS: &str = "
DROP TRIGGER block_extras_ai; DROP TRIGGER block_extras_ad; DROP TRIGGER block_extras_au;
DROP TRIGGER page_extras_ai;  DROP TRIGGER page_extras_ad;  DROP TRIGGER page_extras_au;
";

/// Version 21: the search reaches what `blocks_fts` (the block's text as stored) does not. Plain SQL, so
/// every way of writing a row keeps it up to date.
const SEARCH_EXTRAS: &str = concat!("
CREATE INDEX blocks_json_text ON blocks(seq) WHERE kind IN ('canvas', 'database');
CREATE VIRTUAL TABLE block_extras_fts USING fts5(text, tokenize='unicode61 remove_diacritics 2');
CREATE VIRTUAL TABLE page_extras_fts USING fts5(text, tokenize='unicode61 remove_diacritics 2');
", extras_fill!(), extras_triggers!());

/// Version 22: the index that finds the copies of a synced block (`synced.rs`), page templates (`templates.rs`), and the marks that take them to the other devices (`crdt/rec.rs`). As in
/// version 14, the server's history is read again: the version before refused their document.
const TEMPLATES: &str = "
DELETE FROM kv WHERE key IN ('local.sync.cursor', 'local.sync.counters');
CREATE INDEX blocks_synced ON blocks(json_extract(extra, '$.syncGroupId')) WHERE json_extract(extra, '$.syncGroupId') IS NOT NULL;
CREATE TABLE templates (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  emoji       TEXT NOT NULL,               -- '' = none
  category    TEXT NOT NULL,               -- '' = none
  description TEXT NOT NULL,
  created_at  INTEGER NOT NULL,            -- unix ms
  body        TEXT NOT NULL                -- JSON of TemplateBody
);
CREATE TRIGGER templates_ai AFTER INSERT ON templates BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('template', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER templates_au AFTER UPDATE ON templates BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('template', new.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER templates_ad AFTER DELETE ON templates BEGIN
  INSERT INTO crdt_dirty_recs(kind, id) VALUES ('template', old.id) ON CONFLICT DO NOTHING;
END;
";

/// Version 23: what the people of a shared notebook say (`talk.rs`). As in version 14, the history is read again.
const TALK: &str = "
DELETE FROM kv WHERE key IN ('local.sync.cursor', 'local.sync.counters');
CREATE TABLE talk (
  member TEXT NOT NULL,                    -- who said it
  id     TEXT NOT NULL,
  page   TEXT NOT NULL,                    -- '' = the chat, or an answer
  block  TEXT NOT NULL,                    -- '' = the whole page
  quote  TEXT NOT NULL,                    -- the text it is about
  root   TEXT NOT NULL,                    -- the comment it answers, or ''
  text   TEXT NOT NULL,
  at     INTEGER NOT NULL,                 -- unix ms
  edited INTEGER NOT NULL,
  PRIMARY KEY (member, id)
) WITHOUT ROWID;
CREATE INDEX talk_page ON talk(page, root, at);
CREATE INDEX talk_root ON talk(root) WHERE root <> '';
CREATE INDEX talk_id ON talk(id);
CREATE TABLE talk_done (
  root   TEXT NOT NULL,
  member TEXT NOT NULL,
  done   INTEGER NOT NULL,
  at     INTEGER NOT NULL,
  PRIMARY KEY (root, member)
) WITHOUT ROWID;
";

pub const MIGRATIONS: &[Migration] = &[
    Migration { name: "initial", sql: concat!(v1_tables!(), fts_triggers!()) },
    Migration { name: "unique_block_ids", sql: UNIQUE_BLOCK_IDS },
    Migration { name: "attachments", sql: ATTACHMENTS },
    Migration { name: "page_history", sql: HISTORY },
    Migration { name: "task_block_index", sql: TASK_INDEX },
    Migration { name: "calendar", sql: CALENDAR },
    Migration { name: "accounts", sql: ACCOUNTS },
    Migration { name: "quill", sql: QUILL },
    Migration { name: "quill_memory", sql: QUILL_MEMORY },
    Migration { name: "voices", sql: VOICES },
    Migration { name: "members_and_clock", sql: MEMBERS_AND_CLOCK },
    Migration { name: "crdt", sql: CRDT },
    Migration { name: "conflict_values", sql: CONFLICT_VALUES },
    Migration { name: "dirty_records", sql: DIRTY_RECORDS },
    Migration { name: "quill_sync", sql: QUILL_SYNC },
    Migration { name: "own_records", sql: OWN_RECORDS },
    Migration { name: "quill_shared", sql: QUILL_SHARED },
    Migration { name: "cloud_versions", sql: CLOUD_VERSIONS },
    Migration { name: "cal_shared", sql: CAL_SHARED },
    Migration { name: "cal_joint", sql: CAL_JOINT },
    Migration { name: "search_extras", sql: SEARCH_EXTRAS },
    Migration { name: "templates", sql: TEMPLATES },
    Migration { name: "talk", sql: TALK },
];

pub fn latest_version() -> i64 {
    MIGRATIONS.len() as i64
}

/// The schema version stored in the file (0 = new, empty database).
pub fn stored_version(conn: &Connection) -> Result<i64> {
    let has: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_version')",
        [],
        |r| r.get(0),
    )?;
    if !has {
        return Ok(0);
    }
    Ok(conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_version", [], |r| r.get(0))?)
}

/// Bring the database to the latest schema. Refuses files from the future.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    migrate_with(conn, MIGRATIONS)
}

#[doc(hidden)]
pub fn migrate_with_for_tests(conn: &mut Connection, migrations: &[Migration]) -> Result<()> {
    migrate_with(conn, migrations)
}

pub(crate) fn migrate_with(conn: &mut Connection, migrations: &[Migration]) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (
           version INTEGER PRIMARY KEY,
           name TEXT NOT NULL,
           applied_at INTEGER NOT NULL)",
    )?;
    let cur: i64 =
        conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_version", [], |r| r.get(0))?;
    if cur > migrations.len() as i64 {
        folio_log::error("store: notebook is from a newer version", &[("notebook_format", cur.into()), ("supported_format", migrations.len().into())]);
        bail!("database schema version {cur} is newer than this build supports ({})", migrations.len());
    }
    for (i, m) in migrations.iter().enumerate().skip(cur as usize) {
        let t0 = web_time::Instant::now();
        let step = (|| -> Result<()> {
            let tx = conn.transaction()?;
            tx.execute_batch(m.sql)?;
            tx.execute(
                "INSERT INTO schema_version(version, name, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![i as i64 + 1, m.name, crate::store::now_ms()],
            )?;
            tx.commit()?;
            Ok(())
        })();
        match step {
            Ok(()) => folio_log::info("store: migration applied", &[("from", (i as i64).into()), ("to", (i as i64 + 1).into()), ("name", folio_log::text(m.name)), ("ms", folio_log::since(t0))]),
            Err(e) => {
                folio_log::error("store: migration failed (rolled back)", &[("from", (i as i64).into()), ("to", (i as i64 + 1).into()), ("name", folio_log::text(m.name)), ("error", folio_log::err(&e)), ("ms", folio_log::since(t0))]);
                return Err(e);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_once_and_in_order() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap(); // idempotent
        let v: i64 = conn.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, latest_version());

        let mut extra = MIGRATIONS.to_vec();
        extra.push(Migration { name: "add_flag", sql: "ALTER TABLE pages ADD COLUMN flag INTEGER DEFAULT 0;" });
        migrate_with(&mut conn, &extra).unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0)).unwrap();
        assert_eq!(n, extra.len() as i64);
        conn.execute("UPDATE pages SET flag = 1", []).unwrap(); // column exists
        // a build that does not know the extra migration must refuse this file
        assert!(migrate(&mut conn).is_err());
    }

    #[test]
    fn failed_migration_rolls_back() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let mut bad = MIGRATIONS.to_vec();
        bad.push(Migration { name: "bad", sql: "CREATE TABLE t(x); SELECT nonsense_fn();" });
        assert!(migrate_with(&mut conn, &bad).is_err());
        let has_t: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE name='t'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(has_t, 0);
        let v: i64 = conn.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, latest_version());
    }
}
