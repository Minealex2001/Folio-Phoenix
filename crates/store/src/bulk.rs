//! Bulk insert of a whole page tree in ONE transaction (Markdown / Notion import), and the page
//! times an export needs. A failed or cancelled insert rolls back completely: no page, block,
//! reference or operation of it is left behind.

use crate::roles::Action;
use std::collections::HashMap;

use anyhow::{Result, bail};
use folio_core::Block;
use rusqlite::{TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::order;
use crate::store::{Store, extra_to_sql, fresh_block_id, log_op, now_ms};

/// A page to create. `id` is chosen by the caller (so links between new pages can be written
/// before the insert); `parent` is another new page or an existing live page (or `None`: root).
#[derive(Debug, Clone)]
pub struct NewPage {
    pub id: String,
    pub parent: Option<String>,
    pub title: String,
    pub emoji: Option<String>,
    pub extra: Map<String, Value>,
    /// Block ids are replaced by fresh unique ones.
    pub blocks: Vec<Block>,
    /// Attachments used by block `n` of `blocks` (hash, block index). The blobs must already be in
    /// the store (`add_attachment_file` / `add_attachment_bytes`).
    pub attachment_refs: Vec<(String, usize)>,
}

impl Store {
    /// Insert `pages` (parents before children; siblings in the given order, after any existing
    /// children of an existing parent). `cancelled` is polled between pages: when it returns true
    /// the transaction is rolled back and an error returned.
    pub fn insert_pages(&mut self, pages: &[NewPage], cancelled: &dyn Fn() -> bool) -> Result<usize> {
        self.require(Action::Edit)?;
        self.insert_pages_gathering(pages, None, cancelled)
    }

    /// [`insert_pages`](Self::insert_pages), and, in the same transaction, the live pages that were at the top
    /// move, in their order, into `gather` (one of `pages`, at the top): an import that brings a notebook's
    /// first sections puts what was there in a section of its own.
    pub fn insert_pages_gathering(&mut self, pages: &[NewPage], gather: Option<&str>, cancelled: &dyn Fn() -> bool) -> Result<usize> {
        self.require(Action::Edit)?;
        let t0 = web_time::Instant::now();
        let r = self.insert_pages_inner(pages, gather, cancelled);
        match &r {
            Ok(n) => folio_log::info("import: pages inserted", &[("pages", (*n).into()), ("requested", pages.len().into()), ("ms", folio_log::since(t0))]),
            Err(e) => folio_log::warn("import: pages not inserted (rolled back)", &[("requested", pages.len().into()), ("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
        }
        r
    }

    fn insert_pages_inner(&mut self, pages: &[NewPage], gather: Option<&str>, cancelled: &dyn Fn() -> bool) -> Result<usize> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(g) = gather {
            if !pages.iter().any(|p| p.id == g && p.parent.is_none()) {
                bail!("the page to gather into is not a new page at the top");
            }
            // The same notion of "at the top" as `move_page`. Sort keys stay: the order is kept.
            let moved: Vec<String> = tx
                .prepare(
                    "SELECT id FROM pages WHERE trashed_at IS NULL AND (parent_id IS NULL OR parent_id = '' OR parent_id = id
                       OR NOT EXISTS (SELECT 1 FROM pages q WHERE q.id = pages.parent_id AND q.trashed_at IS NULL))",
                )?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in &moved {
                tx.execute("UPDATE pages SET parent_id = ?1 WHERE id = ?2", params![g, id])?;
                log_op(&tx, &actor, Some(id), None, "page.move", Some(&serde_json::json!({ "parent": g }).to_string()))?;
            }
        }
        // Sort keys per sibling group.
        let mut groups: Vec<(Option<&str>, Vec<usize>)> = Vec::new();
        let mut gix: HashMap<Option<&str>, usize> = HashMap::new();
        for (i, p) in pages.iter().enumerate() {
            let k = p.parent.as_deref();
            let g = *gix.entry(k).or_insert_with(|| {
                groups.push((k, Vec::new()));
                groups.len() - 1
            });
            groups[g].1.push(i);
        }
        let new_ids: std::collections::HashSet<&str> = pages.iter().map(|p| p.id.as_str()).collect();
        let mut keys = vec![String::new(); pages.len()];
        for (parent, members) in &groups {
            let after: Option<String> = match parent {
                Some(p) if new_ids.contains(p) => None,
                Some(p) => {
                    let live: i64 =
                        tx.query_row("SELECT COUNT(*) FROM pages WHERE id = ?1 AND trashed_at IS NULL", [p], |r| r.get(0))?;
                    if live == 0 {
                        bail!("the parent page does not exist");
                    }
                    tx.query_row("SELECT MAX(sort_key) FROM pages WHERE parent_id = ?1", [p], |r| r.get(0))?
                }
                None => tx.query_row("SELECT MAX(sort_key) FROM pages WHERE parent_id IS NULL OR parent_id = ''", [], |r| r.get(0))?,
            };
            let ks = order::spread_between(after.as_deref(), None, members.len())?;
            for (&i, k) in members.iter().zip(ks) {
                keys[i] = k;
            }
        }
        let mut blocks_total = 0usize;
        {
            let mut ins_page = tx.prepare(
                "INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra) VALUES (?1,?2,?3,?4,?5,NULL,?6)",
            )?;
            let mut ins_block = tx.prepare(
                "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            )?;
            let mut ins_ref = tx.prepare(
                "INSERT OR IGNORE INTO attachment_refs(hash, page_id, block_id, created_at) VALUES (?1,?2,?3,?4)",
            )?;
            let ts = now_ms();
            for (p, key) in pages.iter().zip(&keys) {
                if cancelled() {
                    bail!("cancelled");
                }
                ins_page.execute(params![p.id, p.parent, key, p.title, p.emoji, serde_json::to_string(&p.extra)?])?;
                // A page always has at least one block (like `create_page`).
                let empty = [Block { id: String::new(), kind: "paragraph".into(), text: String::new(), depth: 0, checked: None, extra: Map::new() }];
                let given: &[Block] = if p.blocks.is_empty() { &empty } else { &p.blocks };
                // What is written whole inside columns and is a block of the page, taken out (`folio_core::columns`).
                // `at`: where each given block is now.
                let (mut blocks, mut at) = (Vec::with_capacity(given.len()), Vec::with_capacity(given.len()));
                for b in given {
                    at.push(blocks.len());
                    blocks.extend(folio_core::columns::scatter(vec![b.clone()]));
                }
                let ids: Vec<String> = blocks.iter().map(|_| fresh_block_id(&p.id)).collect();
                let new: HashMap<String, String> = blocks.iter().map(|b| b.id.clone()).zip(ids.iter().cloned()).filter(|(old, _)| !old.is_empty()).collect();
                for b in blocks.iter_mut().filter(|b| b.kind == folio_core::columns::LIST) {
                    if let Some(t) = folio_core::columns::remap(&b.text, &new) {
                        b.text = t;
                    }
                }
                for ((b, k), id) in blocks.iter().zip(order::spread(blocks.len())).zip(&ids) {
                    ins_block.execute(params![
                        id,
                        p.id,
                        k,
                        b.kind,
                        b.text,
                        b.depth as i64,
                        b.checked.map(i64::from),
                        extra_to_sql(&b.extra)
                    ])?;
                }
                for (hash, ix) in &p.attachment_refs {
                    if let Some(bid) = at.get(*ix).and_then(|i| ids.get(*i)) {
                        ins_ref.execute(params![hash, p.id, bid, ts])?;
                    }
                }
                blocks_total += blocks.len();
                log_op(&tx, &actor, Some(&p.id), None, "page.import", Some(&serde_json::json!({"title": p.title, "blocks": blocks.len()}).to_string()))?;
            }
        }
        crate::links::process_dirty(&tx)?;
        crate::crdt::commit_bulk(tx, &mut self.crdt)?;
        Ok(blocks_total)
    }

    /// First and last operation time (ms) of every page with edits (an import is not an edit: an
    /// imported page keeps the times it came with).
    pub fn page_op_times(&self) -> Result<HashMap<String, (i64, i64)>> {
        let mut st = self.conn.prepare("SELECT page_id, MIN(ts), MAX(ts) FROM ops WHERE page_id IS NOT NULL AND kind <> 'page.import' GROUP BY page_id")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreOptions;

    fn page(id: &str, parent: Option<&str>, texts: &[&str]) -> NewPage {
        NewPage {
            id: id.into(),
            parent: parent.map(Into::into),
            title: id.into(),
            emoji: None,
            extra: Map::new(),
            blocks: texts
                .iter()
                .map(|t| Block { id: String::new(), kind: "paragraph".into(), text: (*t).into(), depth: 0, checked: None, extra: Map::new() })
                .collect(),
            attachment_refs: Vec::new(),
        }
    }

    #[test]
    fn inserts_a_tree_after_existing_pages_and_rolls_back_on_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.folio"), StoreOptions::default()).unwrap();
        let first = s.create_page(None, "Existing").unwrap();
        let pages = vec![page("a", None, &["x", "[l](folio://open/b)"]), page("b", Some("a"), &[]), page("c", Some(&first.id), &["y"])];
        assert_eq!(s.insert_pages(&pages, &|| false).unwrap(), 4);
        let tree: Vec<(String, u32)> = s.page_tree().unwrap().into_iter().map(|e| (e.meta.title, e.depth)).collect();
        assert_eq!(tree, vec![("Existing".into(), 0), ("c".into(), 1), ("a".into(), 0), ("b".into(), 1)]);
        assert_eq!(s.backlink_page_count("b").unwrap(), 1);
        let before = s.counts().unwrap();
        let more = vec![page("d", None, &["z"]), page("e", None, &["w"])];
        let n = std::cell::Cell::new(0);
        assert!(s.insert_pages(&more, &|| { n.set(n.get() + 1); n.get() > 1 }).is_err());
        assert_eq!(s.counts().unwrap(), before);
        assert!(!s.page_op_times().unwrap().contains_key("a"), "an import is not an edit");
    }

    #[test]
    fn gathering_the_top_pages_is_part_of_the_insert() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("g.folio"), StoreOptions::default()).unwrap();
        let a = s.create_page(None, "A").unwrap();
        s.create_page(None, "B").unwrap();
        let mut sec = page("sec", None, &[]);
        sec.extra.insert("isSection".into(), Value::Bool(true));
        let pages = vec![sec.clone(), page("t", None, &[])];
        let before = s.page_tree().unwrap().len();
        let n = std::cell::Cell::new(0);
        assert!(s.insert_pages_gathering(&pages, Some("sec"), &|| { n.set(n.get() + 1); n.get() > 1 }).is_err());
        assert_eq!(s.page_tree().unwrap().len(), before);
        assert_eq!(s.page_meta(&a.id).unwrap().unwrap().parent_id, None, "rolled back");
        assert!(s.insert_pages_gathering(&pages, Some("t2"), &|| false).is_err());
        s.insert_pages_gathering(&pages, Some("sec"), &|| false).unwrap();
        let tree: Vec<(String, u32)> = s.page_tree().unwrap().into_iter().map(|e| (e.meta.title, e.depth)).collect();
        assert_eq!(tree, vec![("sec".into(), 0), ("A".into(), 1), ("B".into(), 1), ("t".into(), 0)]);
    }
}
