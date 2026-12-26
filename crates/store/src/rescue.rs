//! Getting everything readable out of a damaged notebook into a new one. The damaged one is never written:
//! it is read from a copy of its files. Every ordinary table is copied row by row; where the file cannot be
//! read, the rows it hides are skipped and the reading goes on after them. What can be made again (the search
//! indexes, links, Quill's index) is made again. What ties a notebook to other devices stays behind: like a
//! restored backup, the result is a new notebook.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params_from_iter};

use crate::crypto::{self, Dek, NotebookKind};
use crate::store::{Store, StoreOptions};
use crate::{attachments_dir_for, fs};

/// What came out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rescued {
    pub pages: usize,
    pub blocks: usize,
    /// Pages that had lost their title but not their text: they are under the first thing they say.
    pub untitled: usize,
    /// Some part of the file could not be read.
    pub damaged: bool,
}

/// Rows read past a hole before giving up on what lies behind it.
const FAR: i64 = 1 << 40;

fn sfx(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    PathBuf::from(o)
}

/// Whether `e` says that the file itself is damaged (and not, say, that it is of a newer Folio or in use).
pub fn is_damage(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        matches!(c.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(f, _)) if matches!(f.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase))
            || matches!(c.downcast_ref::<crypto::CryptoError>(), Some(crypto::CryptoError::DatabaseCorrupt(_)))
    })
}

/// Copy what can be read of the notebook `src` into the new one `dest` (its folder exists, nothing of the
/// notebook does). `dek`: the key of an encrypted one; the result keeps its password. `lost_title`: the title
/// of the pages that lost theirs. On error nothing is left at `dest`.
pub fn rescue(src: &Path, dek: Option<&Dek>, dest: &Path, lost_title: &str) -> Result<Rescued> {
    let t0 = web_time::Instant::now();
    if fs::exists(dest) || fs::exists(&crypto::header_path_for(dest)) {
        bail!("{} already exists", dest.display());
    }
    let copy = sfx(dest, ".damaged");
    let r = (|| {
        fs::copy(src, &copy)?;
        // What was written last and never reached the file itself.
        if fs::exists(&sfx(src, "-wal")) {
            fs::copy(sfx(src, "-wal"), sfx(&copy, "-wal"))?;
        }
        if crypto::detect(src) != NotebookKind::Plain {
            let Some(dek) = dek else { return Err(crypto::CryptoError::PasswordRequired.into()) };
            fs::write(crypto::header_path_for(dest), &crate::backup::header_for_backup(src, Some(dek))?)?;
        }
        let out = copy_rows(&copy, dek, dest, lost_title)?;
        copy_blobs(src, dest);
        Ok(out)
    })();
    for s in ["", "-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(sfx(&copy, s));
    }
    match &r {
        Ok(o) => folio_log::info("store: damaged notebook rescued", &[("pages", o.pages.into()), ("blocks", o.blocks.into()), ("untitled", o.untitled.into()), ("holes", o.damaged.into()), ("ms", folio_log::since(t0))]),
        Err(e) => {
            folio_log::error("store: could not rescue the notebook", &[("error", folio_log::err(e)), ("ms", folio_log::since(t0))]);
            for s in ["", "-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(sfx(dest, s));
            }
            let _ = fs::remove_file(crypto::header_path_for(dest));
            let _ = fs::remove_file(crate::store::new_device_marker(dest));
        }
    }
    r
}

/// The damaged file, open for reading. Of an encrypted one, SQLCipher gives nothing more on a connection that
/// met a page it could not decrypt: it is opened again after every failure.
struct Damaged<'a> {
    path: &'a Path,
    dek: Option<&'a Dek>,
    conn: Connection,
}

impl<'a> Damaged<'a> {
    fn open(path: &'a Path, dek: Option<&'a Dek>) -> Result<Self> {
        Ok(Self { path, dek, conn: Self::connect(path, dek)? })
    }

    fn connect(path: &Path, dek: Option<&Dek>) -> Result<Connection> {
        let conn = Connection::open(path)?;
        if let Some(d) = dek {
            crate::encrypted::apply_key(&conn, d)?;
        }
        Ok(conn)
    }

    fn again(&mut self) -> Result<()> {
        if self.dek.is_some() {
            self.conn = Self::connect(self.path, self.dek)?;
        }
        Ok(())
    }

    /// Whether the first row after `after` (or the end) can be read.
    fn readable(&mut self, table: &str, after: i64) -> Result<bool> {
        let r = self
            .conn
            .query_row(&format!("SELECT * FROM \"{table}\" WHERE rowid > ?1 ORDER BY rowid LIMIT 1"), [after], |r| (0..r.as_ref().column_count()).try_for_each(|i| r.get_ref(i).map(|_| ())))
            .optional();
        if r.is_err() {
            self.again()?;
        }
        Ok(r.is_ok())
    }
}

fn copy_rows(src: &Path, dek: Option<&Dek>, dest: &Path, lost_title: &str) -> Result<Rescued> {
    let mut from = Damaged::open(src, dek)?;
    // The list of tables is on the first page: without it there is nothing to read.
    let _: i64 = from.conn.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |r| r.get(0))?;

    let mut store = Store::open_inner(dest, StoreOptions { actor: "folio-rescue".into(), ..Default::default() }, true, dek)?;
    let to = &mut store.conn;
    to.pragma_update(None, "foreign_keys", "OFF")?;
    let tx = to.transaction()?;
    // Copied rows are not changes: nothing listens while they arrive.
    let triggers: Vec<(String, String)> = tx
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'trigger'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (name, _) in &triggers {
        tx.execute_batch(&format!("DROP TRIGGER \"{name}\""))?;
    }
    let tables: Vec<(String, bool)> = tx
        .prepare("SELECT name, wr FROM pragma_table_list WHERE schema = 'main' AND type = 'table' AND name NOT LIKE 'sqlite_%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Rescued::default();
    for (table, without_rowid) in &tables {
        // Made again below or by the app, or about the other devices.
        let skip = ["crdt_", "sync_", "link", "cloud_", "quill_shared", "quill_dirty", "quill_chunks", "quill_vectors", "cal_shared", "schema_version"];
        if skip.iter().any(|s| table.starts_with(s)) {
            continue;
        }
        if !copy_table(&mut from, &tx, table, *without_rowid)? {
            folio_log::warn("store: rescue skipped unreadable rows", &[("table", folio_log::text(table))]);
            out.damaged = true;
        }
    }
    // Text whose page was in a hole: the page comes back under the first line it says (or `lost_title`).
    out.untitled = tx.execute(
        "INSERT INTO pages(id, sort_key, title) SELECT DISTINCT o.page_id, 'zz' || o.page_id, coalesce(
           (SELECT substr(trim(b.text), 1, 60) FROM blocks b WHERE b.page_id = o.page_id AND trim(b.text) <> ''
             AND (b.kind IN ('paragraph','quote','bullet','numbered','todo','toggle') OR b.kind GLOB 'h[1-6]') ORDER BY b.ord LIMIT 1), ?1)
         FROM blocks o WHERE o.page_id NOT IN (SELECT id FROM pages)",
        [lost_title],
    )?;
    // A page whose parent was lost goes to the top level instead of out of sight.
    tx.execute("UPDATE pages SET parent_id = NULL WHERE parent_id <> '' AND parent_id NOT IN (SELECT id FROM pages)", [])?;
    let orphans: Vec<(String, i64)> = tx
        .prepare("SELECT DISTINCT \"table\", rowid FROM pragma_foreign_key_check WHERE rowid IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (table, row) in orphans {
        tx.execute(&format!("DELETE FROM \"{table}\" WHERE rowid = ?1"), [row])?;
    }
    tx.execute_batch("INSERT INTO pages_fts(pages_fts) VALUES('rebuild'); INSERT INTO blocks_fts(blocks_fts) VALUES('rebuild'); INSERT INTO quill_memories_fts(quill_memories_fts) VALUES('rebuild');")?;
    tx.execute_batch(crate::schema::EXTRAS_FILL)?;
    for (_, sql) in &triggers {
        tx.execute_batch(sql)?;
    }
    crate::quill::mark_all_dirty(&tx)?;
    out.pages = tx.query_row("SELECT COUNT(*) FROM pages", [], |r| r.get::<_, i64>(0))? as usize;
    out.blocks = tx.query_row("SELECT COUNT(*) FROM blocks", [], |r| r.get::<_, i64>(0))? as usize;
    tx.commit()?;
    if out.pages == 0 {
        bail!("no page of the notebook can be read");
    }
    drop(store);
    // A new replica: its own device id, no link to the cloud (`store::device_id`, at the next open).
    fs::write(crate::store::new_device_marker(dest), b"")?;
    let store = Store::open_inner(dest, StoreOptions::default(), false, dek)?;
    let bad = store.check_consistency()?;
    if !bad.is_empty() {
        bail!("the rescued notebook is not sound: {}", bad.join("; "));
    }
    store.checkpoint()?;
    Ok(out)
}

/// Copies the rows of `table` that can be read; `false` if some could not.
fn copy_table(from: &mut Damaged, to: &Connection, table: &str, without_rowid: bool) -> Result<bool> {
    let cols = |c: &Connection| -> rusqlite::Result<Vec<String>> {
        c.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?.query_map([table], |r| r.get(0))?.collect()
    };
    let theirs = match cols(&from.conn) {
        Ok(c) if !c.is_empty() => c,
        // An older notebook: it had no such table.
        Ok(_) => return Ok(true),
        Err(_) => return Ok(false),
    };
    let ours: Vec<String> = cols(to)?.into_iter().filter(|c| theirs.contains(c)).collect();
    let list = ours.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
    let marks = vec!["?"; ours.len()].join(", ");
    let mut put = to.prepare(&format!("INSERT OR REPLACE INTO \"{table}\"({list}) VALUES ({marks})"))?;
    // Of two rows that claim the same place (a damaged index let them in), the last one stays.
    let mut keep = |r: &rusqlite::Row, first: usize| -> Result<()> {
        let row: Vec<Value> = (0..ours.len()).map(|i| r.get(i + first)).collect::<rusqlite::Result<_>>()?;
        put.execute(params_from_iter(row))?;
        Ok(())
    };
    if without_rowid {
        // No numbers to skip a hole with: what lies before it and what lies after it.
        let key: String = to.query_row("SELECT group_concat('\"' || name || '\"', ', ') FROM pragma_table_info(?1) WHERE pk > 0 ORDER BY pk", [table], |r| r.get(0))?;
        let whole = (|| -> rusqlite::Result<()> { each(&from.conn, &format!("SELECT {list} FROM \"{table}\" ORDER BY {key}"), &[], &mut |r| { let _ = keep(r, 0); }) })();
        if whole.is_ok() {
            return Ok(true);
        }
        from.again()?;
        let desc = key.split(", ").map(|k| format!("{k} DESC")).collect::<Vec<_>>().join(", ");
        let _ = each(&from.conn, &format!("SELECT {list} FROM \"{table}\" ORDER BY {desc}"), &[], &mut |r| { let _ = keep(r, 0); });
        from.again()?;
        return Ok(false);
    }
    let sql = format!("SELECT rowid, {list} FROM \"{table}\" WHERE rowid > ?1 ORDER BY rowid");
    let mut last = i64::MIN;
    let mut whole = true;
    loop {
        let mut failed = None;
        let done = each(&from.conn, &sql, &[last], &mut |r| {
            if let Ok(id) = r.get::<_, i64>(0) {
                last = id;
            }
            if let Err(e) = keep(r, 1) {
                failed = Some(e);
            }
        });
        if let Some(e) = failed.filter(|e| !matches!(e.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(f, _)) if f.code == rusqlite::ErrorCode::ConstraintViolation)) {
            return Err(e);
        }
        if done.is_ok() {
            return Ok(whole);
        }
        whole = false;
        // The first row that can be read behind the hole: jump further and further, then come back half by half.
        from.again()?;
        let base = last.max(0);
        let (mut low, mut step) = (base, 1i64);
        while step < FAR && !from.readable(table, base + step)? {
            low = base + step;
            step *= 2;
        }
        if step >= FAR {
            return Ok(false);
        }
        let mut high = base + step;
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if from.readable(table, mid)? { high = mid } else { low = mid }
        }
        last = high;
    }
}

/// Every row until the end or the first error.
fn each(c: &Connection, sql: &str, args: &[i64], f: &mut dyn FnMut(&rusqlite::Row)) -> rusqlite::Result<()> {
    let mut st = c.prepare(sql)?;
    let mut rows = st.query(params_from_iter(args))?;
    while let Some(r) = rows.next()? {
        f(r);
    }
    Ok(())
}

/// The attachments that can be read (they are files of their own, named by what they hold).
fn copy_blobs(src: &Path, dest: &Path) {
    let (from, to) = (attachments_dir_for(src), attachments_dir_for(dest));
    let mut files = Vec::new();
    crate::attachments::walk_files(&from, &mut files);
    let mut lost = 0usize;
    for f in files {
        let Ok(rel) = f.strip_prefix(&from) else { continue };
        let target = to.join(rel);
        let made = target.parent().map(fs::create_dir_all).transpose().is_ok() && fs::copy(&f, &target).is_ok();
        lost += usize::from(!made);
    }
    if lost > 0 {
        folio_log::warn("store: rescue could not copy every attachment", &[("lost", lost.into())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KdfParams;

    /// A notebook with `n` pages of 40 blocks, closed.
    fn notebook(db: &Path, n: usize, password: Option<&str>) -> Option<Dek> {
        let opts = StoreOptions::default();
        let mut s = match password {
            Some(p) => Store::create_encrypted_with(db, opts, p, KdfParams::insecure_fast_for_tests()).unwrap(),
            None => Store::create(db, opts).unwrap(),
        };
        for i in 0..n {
            let page = s.create_page(None, &format!("Página {i}")).unwrap().id;
            let mut last: Option<String> = None;
            for j in 0..40 {
                let b = folio_core::Block { id: format!("p{i}b{j}"), kind: "paragraph".into(), text: format!("texto número {i}-{j} ").repeat(12), extra: Default::default(), depth: 0, checked: None };
                s.insert_block(&page, last.as_deref(), None, &b).unwrap();
                last = Some(b.id);
            }
        }
        s.add_attachment_bytes(b"un adjunto", Some("a.txt"), None).unwrap();
        s.checkpoint().unwrap();
        password.map(|_| s.data_key().unwrap())
    }

    fn trash_bytes(db: &Path, from: usize, len: usize) {
        let mut b = fs::read(db).unwrap();
        let end = (from + len).min(b.len());
        for (i, x) in b[from..end].iter_mut().enumerate() {
            *x = (i * 7 + 13) as u8;
        }
        fs::write(db, &b).unwrap();
    }

    #[test]
    fn a_page_without_its_row_is_named_after_what_it_says() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.db"), d.path().join("b.db"));
        notebook(&a, 2, None);
        let c = Connection::open(&a).unwrap();
        c.execute_batch("PRAGMA foreign_keys = OFF; DROP TRIGGER IF EXISTS pages_ad; DELETE FROM pages WHERE title = 'Página 1'").unwrap();
        drop(c);
        assert_eq!(rescue(&a, None, &b, "Sin título").unwrap().untitled, 1);
        let s = Store::open(&b, StoreOptions::default()).unwrap();
        assert!(s.page_tree().unwrap().iter().any(|p| p.meta.title.starts_with("texto número 1-0")));
    }

    #[test]
    fn a_sound_notebook_comes_out_whole() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.db"), d.path().join("b.db"));
        notebook(&a, 3, None);
        let before = fs::read(&a).unwrap();
        let r = rescue(&a, None, &b, "Sin título").unwrap();
        assert_eq!(r, Rescued { pages: 3, blocks: 123, untitled: 0, damaged: false });
        assert_eq!(fs::read(&a).unwrap(), before, "the damaged one is not touched");
        let s = Store::open(&b, StoreOptions::default()).unwrap();
        assert!(s.search("\"número 2-5\"", 5).unwrap().iter().any(|h| h.block_id.as_deref() == Some("p2b5")));
        assert_eq!(s.list_attachments().unwrap().len(), 1);
        assert_ne!(s.actor().device, Store::open(&a, StoreOptions::default()).unwrap().actor().device);
        assert!(rescue(&a, None, &b, "x").is_err(), "never over another notebook");
    }

    #[test]
    fn what_lies_around_the_damage_comes_out() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.db");
        notebook(&a, 40, None);
        // Everywhere the blocks of one page are written, wherever this file has them (ids are random, and so is
        // where things end up: holes at fixed places may only touch indexes, and then nothing is lost).
        let bytes = fs::read(&a).unwrap();
        let mark = "número 20-".as_bytes();
        let holes: Vec<usize> = (0..bytes.len() / 4096).filter(|n| bytes[n * 4096..(n + 1) * 4096].windows(mark.len()).any(|w| w == mark)).collect();
        assert!(!holes.is_empty() && !holes.contains(&0));
        for n in holes {
            trash_bytes(&a, n * 4096, 4096);
        }
        let b = d.path().join("b.db");
        // Folio notices, whether it opens or not.
        assert!(!Store::open(&a, StoreOptions::default()).and_then(|s| s.is_sound()).inspect_err(|e| assert!(is_damage(e), "{e:#}")).unwrap_or(false));
        let r = rescue(&a, None, &b, "Sin título").unwrap();
        assert!(r.damaged && r.blocks > 1000 && r.blocks < 1640, "{r:?}");
        let mut s = Store::open(&b, StoreOptions::default()).unwrap();
        assert!(s.check_consistency().unwrap().is_empty());
        // And it is a notebook like any other: it can be written.
        let p = s.create_page(None, "Después").unwrap().id;
        assert!(s.rename_page(&p, "Después de todo").unwrap());
    }

    #[test]
    fn an_encrypted_one_keeps_its_password() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.db");
        let pass = uuid::Uuid::new_v4().to_string();
        let key = notebook(&a, 20, Some(&pass)).unwrap();
        let size = fs::read(&a).unwrap().len();
        trash_bytes(&a, size / 2 / 4096 * 4096, 4096);
        let b = d.path().join("b.db");
        assert!(rescue(&a, None, &b, "x").is_err() && !fs::exists(&b), "not without the key");
        let r = rescue(&a, Some(&key), &b, "Sin título").unwrap();
        assert!(r.blocks > 400 && r.pages >= 18, "{r:?}");
        assert!(Store::open_with_password(&b, StoreOptions::default(), &pass).unwrap().is_encrypted());
    }

    #[test]
    fn nothing_readable_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.db"), d.path().join("b.db"));
        fs::write(&a, &vec![7u8; 100_000]).unwrap();
        assert!(rescue(&a, None, &b, "x").is_err());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
