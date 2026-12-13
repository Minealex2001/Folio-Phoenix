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

pub const MIGRATIONS: &[Migration] = &[
    Migration { name: "initial", sql: concat!(v1_tables!(), fts_triggers!()) },
    Migration { name: "unique_block_ids", sql: UNIQUE_BLOCK_IDS },
    Migration { name: "attachments", sql: ATTACHMENTS },
    Migration { name: "page_history", sql: HISTORY },
    Migration { name: "task_block_index", sql: TASK_INDEX },
    Migration { name: "calendar", sql: CALENDAR },
    Migration { name: "accounts", sql: ACCOUNTS },
];

pub fn latest_version() -> i64 {
    MIGRATIONS.len() as i64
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
        bail!("database schema version {cur} is newer than this build supports ({})", migrations.len());
    }
    for (i, m) in migrations.iter().enumerate().skip(cur as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(m.sql)?;
        tx.execute(
            "INSERT INTO schema_version(version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![i as i64 + 1, m.name, crate::store::now_ms()],
        )?;
        tx.commit()?;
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
