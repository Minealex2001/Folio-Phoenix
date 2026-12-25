//! Trash as a user-facing area: list what is in the trash, bring a page back
//! (with its subtree) or delete it for good, empty the trash.
//!
//! `Store::trash_page` stamps a page and its live subtree with one `trashed_at`
//! value. The *roots* of the trash are the trashed pages whose parent is not
//! trashed with the same stamp; a root stands for its whole same-stamp subtree.

use crate::roles::Action;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use rusqlite::{Transaction, TransactionBehavior};
use serde_json::Value;

use crate::history::{purge_page_history, sweep_unreferenced_chunks};
use crate::store::{Store, log_op};
use crate::trash::{PurgeReport, parse_iso8601_ms};

/// One entry of the trash screen: a trashed page that stands for its subtree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedPage {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
    pub parent_id: Option<String>,
    /// When it was trashed (None if the stamp is not an ISO-8601 string; such pages are never purged).
    pub trashed_at_ms: Option<i64>,
    /// Trashed pages below it that went to the trash together with it.
    pub child_count: usize,
    /// The page it would return to: set when that parent exists and is not trashed.
    pub parent_title: Option<String>,
}

/// Where a page went when it was brought back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashRestore {
    /// The page and its subtree, the requested page first.
    pub ids: Vec<String>,
    /// The old parent is gone (deleted or itself trashed): the page is at the root now.
    pub to_root: bool,
    pub parent_id: Option<String>,
    pub parent_title: Option<String>,
}

struct Row {
    id: String,
    parent: Option<String>,
    title: String,
    emoji: Option<String>,
    stamp: Option<String>,
}

fn stamp_ms(stamp: &str) -> Option<i64> {
    match serde_json::from_str::<Value>(stamp) {
        Ok(Value::String(s)) => parse_iso8601_ms(&s),
        _ => None,
    }
}

fn norm_parent(p: Option<String>, id: &str) -> Option<String> {
    p.filter(|p| !p.is_empty() && p != id)
}

/// The same-stamp trashed subtree of `root` (root first).
fn subtree(rows: &HashMap<String, Row>, children: &HashMap<String, Vec<String>>, root: &str) -> Vec<String> {
    let stamp = rows.get(root).and_then(|r| r.stamp.clone());
    let mut out = vec![root.to_string()];
    let mut seen: HashSet<String> = HashSet::from([root.to_string()]);
    let mut i = 0;
    while i < out.len() {
        let cur = out[i].clone();
        i += 1;
        for c in children.get(&cur).into_iter().flatten() {
            if rows.get(c).is_some_and(|r| r.stamp == stamp && r.stamp.is_some()) && seen.insert(c.clone()) {
                out.push(c.clone());
            }
        }
    }
    out
}

fn read_rows(tx: &Transaction) -> Result<(HashMap<String, Row>, HashMap<String, Vec<String>>)> {
    let mut st = tx.prepare("SELECT id, parent_id, title, emoji, trashed_at FROM pages")?;
    let mut rows = HashMap::new();
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    let mut q = st.query([])?;
    while let Some(r) = q.next()? {
        let id: String = r.get(0)?;
        let parent = norm_parent(r.get(1)?, &id);
        if let Some(p) = &parent {
            children.entry(p.clone()).or_default().push(id.clone());
        }
        rows.insert(id.clone(), Row { id, parent, title: r.get(2)?, emoji: r.get(3)?, stamp: r.get(4)? });
    }
    Ok((rows, children))
}

fn is_trash_root(rows: &HashMap<String, Row>, r: &Row) -> bool {
    r.stamp.is_some()
        && !r.parent.as_ref().and_then(|p| rows.get(p)).is_some_and(|p| p.stamp.is_some() && p.stamp == r.stamp)
}

fn purge_rows(tx: &Transaction, actor: &crate::store::OpActor, ids: &[String]) -> Result<PurgeReport> {
    let mut rep = PurgeReport::default();
    for id in ids {
        let n = tx.execute("DELETE FROM blocks WHERE page_id = ?1", [id])?; // FTS triggers fire
        tx.execute("DELETE FROM attachment_refs WHERE page_id = ?1", [id])?;
        rep.snapshots += purge_page_history(tx, id)?;
        tx.execute("DELETE FROM pages WHERE id = ?1", [id])?;
        rep.blocks += n;
        rep.pages += 1;
        log_op(tx, actor, Some(id), None, "page.purge", Some(&serde_json::json!({"blocks": n}).to_string()))?;
    }
    if rep.snapshots > 0 {
        sweep_unreferenced_chunks(tx)?;
    }
    Ok(rep)
}

impl Store {
    /// The pages in the trash that stand for a trashed subtree, newest first.
    pub fn list_trashed_pages(&self) -> Result<Vec<TrashedPage>> {
        let mut st = self.conn.prepare("SELECT id, parent_id, title, emoji, trashed_at FROM pages")?;
        let mut rows: HashMap<String, Row> = HashMap::new();
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        let mut q = st.query([])?;
        while let Some(r) = q.next()? {
            let id: String = r.get(0)?;
            let parent = norm_parent(r.get(1)?, &id);
            if let Some(p) = &parent {
                children.entry(p.clone()).or_default().push(id.clone());
            }
            rows.insert(id.clone(), Row { id, parent, title: r.get(2)?, emoji: r.get(3)?, stamp: r.get(4)? });
        }
        let mut out: Vec<TrashedPage> = rows
            .values()
            .filter(|r| is_trash_root(&rows, r))
            .map(|r| {
                let parent_title = r
                    .parent
                    .as_ref()
                    .and_then(|p| rows.get(p))
                    .filter(|p| p.stamp.is_none())
                    .map(|p| p.title.clone());
                TrashedPage {
                    id: r.id.clone(),
                    title: r.title.clone(),
                    emoji: r.emoji.clone().filter(|e| !e.trim().is_empty()),
                    parent_id: r.parent.clone(),
                    trashed_at_ms: r.stamp.as_deref().and_then(stamp_ms),
                    child_count: subtree(&rows, &children, &r.id).len() - 1,
                    parent_title,
                }
            })
            .collect();
        out.sort_by(|a, b| b.trashed_at_ms.cmp(&a.trashed_at_ms).then_with(|| a.title.cmp(&b.title)).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }

    /// Title of a page (trashed or not); None if it does not exist.
    pub fn page_title(&self, page_id: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self.conn.query_row("SELECT title FROM pages WHERE id = ?1", [page_id], |r| r.get(0)).optional()?)
    }

    /// Whether a page row with this id exists (trashed or not).
    pub fn page_exists(&self, page_id: &str) -> bool {
        self.conn
            .query_row("SELECT 1 FROM pages WHERE id = ?1", [page_id], |_| Ok(()))
            .is_ok()
    }

    /// How many entries [`Store::list_trashed_pages`] has (cheap).
    pub fn count_trashed_roots(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM pages p WHERE p.trashed_at IS NOT NULL AND NOT EXISTS (
               SELECT 1 FROM pages q WHERE q.id = p.parent_id AND q.id <> p.id AND q.trashed_at = p.trashed_at)",
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    /// Bring a trashed page back together with the pages that were trashed with it.
    /// It returns to its old parent if that page is alive, otherwise it goes to the
    /// root (the report says which).
    pub fn restore_trashed_page(&mut self, page_id: &str) -> Result<TrashRestore> {
        self.require(Action::Edit)?;
        let r = self.restore_trashed_page_inner(page_id);
        match &r {
            Ok(t) => folio_log::info("trash: page restored", &[("page", folio_log::text(page_id)), ("pages", t.ids.len().into()), ("to_root", t.to_root.into())]),
            Err(e) => folio_log::warn("trash: could not restore page", &[("page", folio_log::text(page_id)), ("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e))]),
        }
        r
    }

    fn restore_trashed_page_inner(&mut self, page_id: &str) -> Result<TrashRestore> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (rows, children) = read_rows(&tx)?;
        let Some(page) = rows.get(page_id) else { bail!("page does not exist") };
        if page.stamp.is_none() {
            bail!("page is not in the trash");
        }
        let ids = subtree(&rows, &children, page_id);
        let parent = page.parent.as_ref().and_then(|p| rows.get(p)).filter(|p| p.stamp.is_none());
        let (to_root, parent_id, parent_title) = match (&page.parent, parent) {
            (_, Some(p)) => (false, Some(p.id.clone()), Some(p.title.clone())),
            (Some(_), None) => (true, None, None),
            (None, None) => (false, None, None),
        };
        for id in &ids {
            tx.execute("UPDATE pages SET trashed_at = NULL WHERE id = ?1", [id])?;
        }
        if to_root {
            tx.execute("UPDATE pages SET parent_id = NULL WHERE id = ?1", [page_id])?;
        }
        log_op(&tx, &actor, Some(page_id), None, "page.restore", Some(&serde_json::json!({"pages": ids.len(), "toRoot": to_root}).to_string()))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(TrashRestore { ids, to_root, parent_id, parent_title })
    }

    /// Delete a trashed page and the pages trashed with it for good (blocks,
    /// attachment references, snapshots). Refuses pages that are not in the trash.
    pub fn purge_trashed_page(&mut self, page_id: &str) -> Result<PurgeReport> {
        self.require(Action::DeleteForever)?;
        let r = self.purge_trashed_page_inner(page_id);
        match &r {
            Ok(p) => folio_log::info("trash: page deleted permanently", &[("page", folio_log::text(page_id)), ("pages", p.pages.into()), ("blocks", p.blocks.into()), ("versions", p.snapshots.into())]),
            Err(e) => folio_log::warn("trash: could not delete page", &[("page", folio_log::text(page_id)), ("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e))]),
        }
        r
    }

    fn purge_trashed_page_inner(&mut self, page_id: &str) -> Result<PurgeReport> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (rows, children) = read_rows(&tx)?;
        match rows.get(page_id) {
            None => bail!("page does not exist"),
            Some(r) if r.stamp.is_none() => bail!("page is not in the trash"),
            _ => {}
        }
        let ids = subtree(&rows, &children, page_id);
        let rep = purge_rows(&tx, &actor, &ids)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(rep)
    }

    /// Delete everything in the trash for good.
    pub fn empty_trash(&mut self) -> Result<PurgeReport> {
        self.require(Action::DeleteForever)?;
        let r = self.empty_trash_inner();
        match &r {
            Ok(p) => folio_log::info("trash: emptied", &[("pages", p.pages.into()), ("blocks", p.blocks.into()), ("versions", p.snapshots.into())]),
            Err(e) => folio_log::warn("trash: could not empty", &[("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e))]),
        }
        r
    }

    fn empty_trash_inner(&mut self) -> Result<PurgeReport> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ids: Vec<String> = {
            let mut st = tx.prepare("SELECT id FROM pages WHERE trashed_at IS NOT NULL")?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let rep = purge_rows(&tx, &actor, &ids)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(rep)
    }
}
