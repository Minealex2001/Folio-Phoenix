//! Databases that point at each other, wherever they are in the notebook. A relation names the other one by its
//! `syncGroupId` (all the places a database is shown in are that database) or by the id of its block.
//!
//! The two sides of a relation say the same: whoever writes in one through this store writes in the other, in the same
//! transaction. As with synced blocks, what arrives from another device is not passed on.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use anyhow::Result;
use folio_core::Block;
use folio_core::database::{self, Around, Database, Echo, LOCAL};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::Store;
use crate::store::{BlockPatch, OpActor, log_op};
use crate::synced::SYNC_GROUP;

/// In the `extra` of a page: the row it is of, `{"db": …, "row": …}`.
pub const ROW_OF: &str = "rowOf";
/// In the person's settings of the notebook: the names they have in its databases.
pub const ME: &str = "people.me";
const NOTEBOOK: &str = "settings.notebook";
/// How far a formula can go from one database to the next.
const STEPS: usize = 4;

/// A database that can be pointed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseRef {
    pub page: String,
    pub block: String,
    /// The name of the block, or that of its page.
    pub name: String,
    pub page_title: String,
    /// What a relation calls it, once [`Store::name_database`] has given it one.
    pub key: Option<String>,
}

/// The database a page is a row of.
#[derive(Clone, Debug)]
pub struct RowOf {
    pub page: String,
    pub block: Block,
    pub name: String,
    pub row: String,
    pub db: Database,
}

fn hash(s: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// The block of a database: its row, page, id, text and `extra`.
fn find(conn: &Connection, key: &str) -> Result<Option<(i64, String, String, String, Value)>> {
    let of = |r: &rusqlite::Row| {
        let extra: Option<String> = r.get(4)?;
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, extra.and_then(|e| serde_json::from_str(&e).ok()).unwrap_or(Value::Null)))
    };
    // (in a page that is not in the trash, if there is one; the place it was made in before those that show it)
    let by_group = conn
        .prepare_cached(
            "SELECT b.seq, b.page_id, b.id, b.text, b.extra FROM blocks b JOIN pages p ON p.id = b.page_id
             WHERE json_extract(b.extra, '$.syncGroupId') = ?1 AND b.kind = 'database'
             ORDER BY p.trashed_at IS NOT NULL, json_extract(b.extra, '$.dbPlace') IS NOT NULL, b.seq LIMIT 1",
        )?
        .query_row([key], of)
        .optional()?;
    match by_group {
        Some(b) => Ok(Some(b)),
        None => Ok(conn.prepare_cached("SELECT seq, page_id, id, text, extra FROM blocks WHERE id = ?1 AND kind = 'database'")?.query_row([key], of).optional()?),
    }
}

/// Every database `db` can reach. What `before` had and has not changed is not read again.
fn around(conn: &Connection, block: &str, group: Option<&str>, db: &Database, before: &Around) -> Result<Around> {
    let mut own = vec![block.to_string()];
    own.extend(group.map(str::to_string));
    let mut tables: BTreeMap<String, Arc<Database>> = BTreeMap::new();
    let mut marks: BTreeMap<String, u64> = BTreeMap::new();
    let mut next = db.targets();
    for _ in 0..STEPS {
        let mut found = Vec::new();
        for key in std::mem::take(&mut next) {
            if own.contains(&key) || tables.contains_key(&key) {
                continue;
            }
            let Some((_, _, _, text, _)) = find(conn, &key)? else { continue };
            let mark = hash(&text);
            let table = match before.tables.get(&key).filter(|_| before.marks.get(&key) == Some(&mark)) {
                Some(t) => t.clone(),
                None => match Database::parse(&text) {
                    Some(t) => Arc::new(t),
                    None => continue,
                },
            };
            found.extend(table.targets());
            marks.insert(key.clone(), mark);
            tables.insert(key, table);
        }
        next = found;
        if next.is_empty() {
            break;
        }
    }
    Ok(Around { tables: Arc::new(tables), marks: Arc::new(marks), own, me: me(conn)? })
}

fn me(conn: &Connection) -> Result<Vec<String>> {
    let v: Option<Vec<u8>> = conn.prepare_cached("SELECT value FROM kv WHERE key = 'settings.notebook'")?.query_row([], |r| r.get(0)).optional()?;
    let names = v.and_then(|v| serde_json::from_slice::<Value>(&v).ok()).and_then(|v| v.get(ME)?.as_array().cloned()).unwrap_or_default();
    Ok(names.iter().filter_map(Value::as_str).map(str::to_string).collect())
}

/// The text of a database with relations that have another side, or with rows that are pages: what they said before a change.
pub(crate) fn before(tx: &Connection, seq: i64) -> Result<Option<String>> {
    Ok(tx.prepare_cached("SELECT text FROM blocks WHERE seq = ?1 AND kind = 'database' AND (instr(text, '\"backRelationPropertyId\"') > 0 OR instr(text, 'folio://open/') > 0)")?.query_row([seq], |r| r.get(0)).optional()?)
}

/// Write in the other databases what changed in the relations of this one. The pages changed.
pub(crate) fn mirror(tx: &Connection, actor: &OpActor, seq: i64, before: &str) -> Result<Vec<String>> {
    let now: String = tx.prepare_cached("SELECT text FROM blocks WHERE seq = ?1")?.query_row([seq], |r| r.get(0))?;
    if now == before {
        return Ok(Vec::new());
    }
    let (Some(old), Some(new)) = (Database::parse(before), Database::parse(&now)) else { return Ok(Vec::new()) };
    let mut pages: BTreeSet<String> = name_pages(tx, actor, &old, &new)?.into_iter().collect();
    let mut by: BTreeMap<String, Vec<Echo>> = BTreeMap::new();
    for e in new.echoes(&old) {
        by.entry(e.target.clone()).or_default().push(e);
    }
    let mine = crate::synced::group_of(tx, seq)?;
    for (key, echoes) in by {
        let Some((to, page, id, text, _)) = find(tx, &key)? else { continue };
        if to == seq || mine.is_some() && crate::synced::group_of(tx, to)? == mine {
            continue;
        }
        let Some(mut db) = Database::parse(&text) else { continue };
        if !echoes.iter().fold(false, |c, e| db.link(&e.row, &e.prop, &e.other, e.on) || c) {
            continue;
        }
        let text = db.encode();
        tx.prepare_cached("UPDATE blocks SET text = ?1 WHERE seq = ?2")?.execute(params![text, to])?;
        log_op(tx, actor, Some(&page), Some(&id), "block.text", Some(&json!({ "text": text }).to_string()))?;
        if let Some(g) = crate::synced::group_of(tx, to)? {
            pages.extend(crate::synced::spread(tx, actor, to, &g, &BlockPatch { text: Some(String::new()), ..Default::default() })?);
        }
        pages.insert(page);
    }
    if !pages.is_empty() {
        crate::links::process_dirty(tx)?;
    }
    Ok(pages.into_iter().collect())
}

/// The page of a row is called as the row, for as long as it was before. Those renamed.
fn name_pages(tx: &Connection, actor: &OpActor, old: &Database, new: &Database) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for r in &new.rows {
        let (Some(was), Some(page)) = (old.row(&r.id), new.row_page(r)) else { continue };
        let (before, title) = (old.row_title(was), new.row_title(r));
        if before == title || old.row_page(was).as_ref() != Some(&page) {
            continue;
        }
        let own: Option<String> = tx.prepare_cached("SELECT title FROM pages WHERE id = ?1 AND json_extract(extra, '$.rowOf.row') = ?2")?.query_row(params![page, r.id], |r| r.get(0)).optional()?;
        if own.is_none_or(|t| database::clean_label(&t) != before) {
            continue;
        }
        tx.prepare_cached("UPDATE pages SET title = ?1 WHERE id = ?2")?.execute(params![title, page])?;
        log_op(tx, actor, Some(&page), None, "page.rename", Some(&json!({ "title": title }).to_string()))?;
        out.push(page);
    }
    Ok(out)
}

/// A page has a new title: that of its row, which is called the same.
pub(crate) fn name_row(tx: &Connection, actor: &OpActor, page: &str, was: &str, title: &str) -> Result<Vec<String>> {
    let of: Option<(Option<String>, Option<String>)> =
        tx.prepare_cached("SELECT json_extract(extra, '$.rowOf.db'), json_extract(extra, '$.rowOf.row') FROM pages WHERE id = ?1")?.query_row([page], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((Some(key), Some(row))) = of else { return Ok(Vec::new()) };
    let Some((seq, at, id, text, _)) = find(tx, &key)? else { return Ok(Vec::new()) };
    let Some(mut db) = Database::parse(&text) else { return Ok(Vec::new()) };
    let same = db.row(&row).is_some_and(|r| db.row_page(r).as_deref() == Some(page) && db.row_title(r) == database::clean_label(was));
    if !same || !db.name_row(&row, title, None) {
        return Ok(Vec::new());
    }
    let mut pages = crate::store::update_text(tx, actor, seq, &at, &id, &db.encode())?;
    pages.push(at);
    Ok(pages)
}

impl Store {
    /// The page of a row, which is made (inside `page`, the one with the database) if it has none. Its title leads there.
    pub fn open_row(&mut self, page: &str, block: &str, row: &str, now_ms: i64) -> Result<String> {
        self.require(crate::roles::Action::Edit)?;
        let Some((_, _, _, text, _)) = find(&self.conn, block)? else { anyhow::bail!("the database is gone") };
        let db = Database::parse(&text).ok_or_else(|| anyhow::anyhow!("the database cannot be read"))?;
        let r = db.row(row).ok_or_else(|| anyhow::anyhow!("the row is gone"))?;
        if let Some(p) = db.row_page(r) {
            return Ok(p);
        }
        let title = db.row_title(r);
        let key = self.name_database(page, block)?;
        let new = self.create_page(Some(page), &title)?.id;
        self.set_page_field(&new, ROW_OF, Some(row_of(&key, row)))?;
        let who = self.me()?.into_iter().next();
        self.change_database(&key, now_ms, who.as_deref(), |db| db.name_row(row, &title, Some(&new)))?;
        Ok(new)
    }

    /// What is around the database of a block (`before`: what was around it the last time).
    pub fn around(&self, block: &str, group: Option<&str>, db: &Database, before: &Around) -> Result<Around> {
        around(&self.conn, block, group, db, before)
    }

    /// The database of a block as it is shown there, with what is around it. `None`: it is not one, or cannot be read.
    pub fn database(&self, b: &Block) -> Result<Option<Database>> {
        if b.kind != "database" {
            return Ok(None);
        }
        let Some(mut db) = Database::parse_in(&b.text, database::place_in(&b.extra)) else { return Ok(None) };
        db.around = around(&self.conn, &b.id, b.extra.get(SYNC_GROUP).and_then(Value::as_str), &db, &Around::default())?;
        Ok(Some(db))
    }

    /// This name, in the databases of the notebook, is the person's own.
    pub fn add_me(&mut self, name: &str) -> Result<()> {
        let mut names = me(&self.conn)?;
        if names.iter().any(|n| n == name) {
            return Ok(());
        }
        names.insert(0, name.to_string());
        let mut v = self.kv_get(NOTEBOOK)?.and_then(|v| serde_json::from_slice::<Value>(&v).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
        v[ME] = json!(names);
        self.kv_set(NOTEBOOK, v.to_string().as_bytes())
    }

    /// The names the person has in the databases of the notebook.
    pub fn me(&self) -> Result<Vec<String>> {
        me(&self.conn)
    }

    /// Every database of the notebook, once each, by name.
    pub fn databases(&self) -> Result<Vec<DatabaseRef>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.page_id, b.id, json_extract(b.extra, '$.title'), p.title, json_extract(b.extra, '$.syncGroupId')
             FROM blocks b JOIN pages p ON p.id = b.page_id WHERE b.kind = 'database' AND p.trashed_at IS NULL
             ORDER BY json_extract(b.extra, '$.dbPlace') IS NOT NULL, b.seq",
        )?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?)))?;
        let mut out: Vec<DatabaseRef> = Vec::new();
        for r in rows {
            let (page, block, name, page_title, key) = r?;
            if key.is_some() && out.iter().any(|o| o.key == key) {
                continue;
            }
            let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| page_title.clone());
            out.push(DatabaseRef { page, block, name, page_title, key });
        }
        out.sort_by_key(|d| d.name.to_lowercase());
        Ok(out)
    }

    /// What a relation calls the database of a block. It gets a name if it had none.
    pub fn name_database(&mut self, page: &str, block: &str) -> Result<String> {
        self.require(crate::roles::Action::Edit)?;
        let Some((_, _, _, _, extra)) = find(&self.conn, block)? else { anyhow::bail!("the database is gone") };
        if let Some(g) = extra.get(SYNC_GROUP).and_then(Value::as_str).filter(|g| !g.is_empty()) {
            return Ok(g.to_string());
        }
        let group = crate::synced::new_sync_group();
        let mut extra = extra.as_object().cloned().unwrap_or_default();
        extra.insert(SYNC_GROUP.into(), group.clone().into());
        self.update_block_fields(page, block, &BlockPatch { extra: Some(extra), ..Default::default() })?;
        self.synced.insert(page.to_string());
        Ok(group)
    }

    /// Make the other side of the relation `prop` of the database `own` with `key`: a column there, called `name`, that says
    /// the same. Its id, for the relation to say it too. `from`: the database `own`, as it is now.
    pub fn reflect(&mut self, key: &str, own: &str, from: &Database, prop: &str, name: &str, now_ms: i64, who: Option<&str>) -> Result<String> {
        let mut id = String::new();
        self.change_database(key, now_ms, who, |db| {
            id = db.reflect(from, own, prop, name);
            true
        })?;
        anyhow::ensure!(!id.is_empty(), "the database is gone");
        Ok(id)
    }

    /// The row a page is of.
    pub fn row_of(&self, extra: &serde_json::Map<String, Value>) -> Result<Option<RowOf>> {
        let said = |k: &str| extra.get(ROW_OF).and_then(|r| r.get(k)).and_then(Value::as_str);
        let (Some(key), Some(row)) = (said("db"), said("row")) else { return Ok(None) };
        let Some((_, page, id, text, extra)) = find(&self.conn, key)? else { return Ok(None) };
        let extra = extra.as_object().cloned().unwrap_or_default();
        let block = Block { id, kind: "database".into(), text, depth: 0, checked: None, extra };
        let Some(mut db) = Database::parse(&block.text).filter(|d| d.row(row).is_some()) else { return Ok(None) };
        db.around = around(&self.conn, &block.id, block.extra.get(SYNC_GROUP).and_then(Value::as_str), &db, &Around::default())?;
        let title: Option<String> = self.conn.prepare_cached("SELECT title FROM pages WHERE id = ?1")?.query_row([&page], |r| r.get(0)).optional()?;
        let name = block.extra.get(database::TITLE).and_then(Value::as_str).filter(|n| !n.trim().is_empty()).map(str::to_string).or(title).unwrap_or_default();
        Ok(Some(RowOf { page, block, name, row: row.to_string(), db }))
    }

    /// Change the database a page is a row of: `f` says whether it did something. `who`, to stamp the rows.
    pub fn change_database(&mut self, key: &str, now_ms: i64, who: Option<&str>, f: impl FnOnce(&mut Database) -> bool) -> Result<bool> {
        let Some((_, page, id, text, _)) = find(&self.conn, key)? else { return Ok(false) };
        let Some(before) = Database::parse(&text) else { return Ok(false) };
        let mut db = before.clone();
        if !f(&mut db) {
            return Ok(false);
        }
        db.stamp(&before, now_ms, who);
        let done = self.update_block_text(&page, &id, &db.encode())?;
        self.synced.insert(page);
        Ok(done)
    }
}

/// What a page says to be of a row.
pub fn row_of(db: &str, row: &str) -> Value {
    json!({ "db": db, "row": row })
}

/// The relation of a database with itself, said as the others say it.
pub fn is_itself(target: &str) -> bool {
    target.is_empty() || target == LOCAL
}

#[cfg(test)]
mod tests {
    use folio_core::database::{PropType, Property, Row};

    use super::*;

    fn table(rel: &str, target: &str, back: &str, rows: &[(&str, &[&str])]) -> Database {
        let mut db = Database::empty();
        let mut p = Property::new(rel, rel, PropType::Relation);
        (p.relation_target, p.back_relation) = (Some(target.into()), Some(back.into()));
        db.properties = vec![Property::new("n", "Nombre", PropType::Text), p];
        db.rows = rows.iter().map(|(id, l)| Row { id: (*id).into(), values: json!({ "n": id, rel: l }).as_object().unwrap().clone(), extra: Default::default() }).collect();
        db
    }

    fn block(id: &str, group: Option<&str>, db: &Database) -> Block {
        let mut extra = serde_json::Map::new();
        if let Some(g) = group {
            extra.insert(SYNC_GROUP.into(), g.into());
        }
        Block { id: id.into(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra }
    }

    #[test]
    fn both_sides_say_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n"), crate::StoreOptions::default()).unwrap();
        let [a, b, c] = ["A", "B", "C"].map(|t| s.create_page(None, t).unwrap().id);
        let projects = table("tasks", "gt", "project", &[("p1", &["t1"]), ("p2", &[])]);
        let tasks = table("project", "gp", "tasks", &[("t1", &["p1"]), ("t2", &[])]);
        s.insert_block_between(&a, None, None, &block("ba", Some("gp"), &projects)).unwrap();
        s.insert_block_between(&b, None, None, &block("bb", Some("gt"), &tasks)).unwrap();
        // (the tasks, shown in another page too)
        s.insert_block_between(&c, None, None, &block("bc", Some("gt"), &tasks)).unwrap();
        let read = |s: &Store, p: &str| s.load_blocks(p).unwrap().into_iter().find(|b| b.kind == "database").and_then(|b| s.database(&b).unwrap()).unwrap();

        let db = read(&s, &a);
        assert_eq!(db.around.own, ["ba", "gp"]);
        assert_eq!(db.linked(&db.rows[0], db.property("tasks").unwrap())[0].title, "t1");
        let mut db = db;
        db.set_value("p2", "tasks", json!(["t1", "t2"]));
        db.set_value("p1", "tasks", json!([]));
        s.update_block_text(&a, "ba", &db.encode()).unwrap();
        for p in [&b, &c] {
            let t = read(&s, p);
            assert_eq!((&t.rows[0].values["project"], &t.rows[1].values["project"]), (&json!(["p2"]), &json!(["p2"])));
        }
        assert_eq!(s.take_synced(), BTreeSet::from([b.clone(), c.clone()]));
        // The other way.
        assert!(s.change_database("gt", 1000, Some("Ana"), |d| d.set_value("t2", "project", json!([]))).unwrap());
        assert_eq!(read(&s, &a).rows[1].values["tasks"], json!(["t1"]));
        assert_eq!(s.take_synced(), BTreeSet::from([a.clone(), b.clone(), c.clone()]));
        assert_eq!(s.databases().unwrap().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(s.name_database(&b, "bb").unwrap(), "gt");
    }

    #[test]
    fn a_page_is_a_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n"), crate::StoreOptions::default()).unwrap();
        let a = s.create_page(None, "A").unwrap().id;
        s.insert_block_between(&a, None, None, &block("ba", None, &table("up", LOCAL, "up", &[("r1", &[])]))).unwrap();
        let key = s.name_database(&a, "ba").unwrap();
        let extra = json!({ ROW_OF: row_of(&key, "r1") });
        let r = s.row_of(extra.as_object().unwrap()).unwrap().unwrap();
        assert_eq!((r.page, r.row.as_str(), r.name.as_str()), (a, "r1", "A"));
        assert!(s.row_of(json!({ ROW_OF: row_of(&key, "gone") }).as_object().unwrap()).unwrap().is_none());
        assert!(s.row_of(&Default::default()).unwrap().is_none());
    }

    #[test]
    fn a_row_is_opened_as_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n"), crate::StoreOptions::default()).unwrap();
        let a = s.create_page(None, "A").unwrap().id;
        s.insert_block_between(&a, None, None, &block("ba", None, &table("up", LOCAL, "up", &[("r1", &[]), ("r2", &["r1"])]))).unwrap();
        let p = s.open_row(&a, "ba", "r1", 1000).unwrap();
        assert_eq!(s.open_row(&a, "ba", "r1", 2000).unwrap(), p);
        let meta = s.page_meta(&p).unwrap().unwrap();
        assert_eq!((meta.title.as_str(), meta.parent_id.as_deref()), ("r1", Some(a.as_str())));
        let of = s.row_of(&meta.extra).unwrap().unwrap();
        assert_eq!((of.row.as_str(), of.db.row_page(&of.db.rows[0]).as_deref()), ("r1", Some(p.as_str())));
        // They are called the same, whoever says it.
        let read = |s: &Store| s.load_blocks(&a).unwrap().into_iter().find(|b| b.kind == "database").and_then(|b| s.database(&b).unwrap()).unwrap();
        assert!(s.rename_page(&p, "Uno [1]").unwrap());
        let mut db = read(&s);
        assert_eq!((db.row_title(&db.rows[0]).as_str(), db.row_page(&db.rows[0]).as_deref()), ("Uno  1", Some(p.as_str())));
        db.name_row("r1", "Otro", None);
        s.update_block_text(&a, "ba", &db.encode()).unwrap();
        assert_eq!(s.page_title(&p).unwrap().as_deref(), Some("Otro"));
        // A page with a name of its own keeps it.
        s.set_page_field(&p, ROW_OF, None).unwrap();
        s.rename_page(&p, "Suyo").unwrap();
        assert_eq!(read(&s).row_title(&read(&s).rows[0]), "Otro");
    }
}
