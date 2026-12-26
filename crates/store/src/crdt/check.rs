//! Does the SQLite view say what the CRDT documents hold?

use std::collections::{HashMap, HashSet};

use anyhow::Result;

use super::io;
use super::nb::{self, NbView};
use super::page::{self, PageView};
use crate::Store;

/// Are the conflicts between values listed for a page (its own fields, or those of its blocks) `want`?
fn same_values(conn: &rusqlite::Connection, page: &str, own: bool, mut want: Vec<(String, String)>) -> Result<bool> {
    let mut listed: Vec<(String, String)> = conn
        .prepare_cached("SELECT block_id, COALESCE(data, '') FROM crdt_conflicts WHERE kind = 'value' AND page_id = ?1")?
        .query_map([page], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    listed.retain(|(k, _)| k.starts_with('\u{1f}') == own);
    listed.sort();
    want.sort();
    Ok(listed == want)
}

impl Store {
    /// Compare the rows with the documents built so far: every live page and block, its fields, its
    /// text (the same runs, see `page::text_matches`), the block order and the sibling order of
    /// pages. Rows not yet in a document (dirty marks left) count as problems. Pages without a
    /// document are not checked (they are built when first written). Returns the problems found
    /// (ids only).
    pub fn check_crdt_consistency(&self) -> Result<Vec<String>> {
        let conn = &self.conn;
        let mut bad = Vec::new();
        let pending: i64 = conn.query_row("SELECT (SELECT COUNT(*) FROM crdt_dirty_blocks) + (SELECT COUNT(*) FROM crdt_dirty_pages) + (SELECT COUNT(*) FROM crdt_dirty_recs)", [], |r| r.get(0))?;
        if pending > 0 {
            bad.push(format!("{pending} rows not yet in their CRDT document"));
        }
        let conflict_pages: HashSet<String> =
            conn.prepare("SELECT page_id FROM crdt_conflicts WHERE kind = 'page'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let rows = io::page_rows(conn)?;
        let by_id: HashMap<&str, &io::PRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut live_in_nb: Option<HashSet<String>> = None;
        if let Some(doc) = io::load_plain(conn, nb::DOC)? {
            let view = NbView::read(&doc);
            let alive = view.ids();
            for r in &rows {
                if !alive.contains(&r.id) && !conflict_pages.contains(&r.id) {
                    bad.push(format!("page {}: row without a live node", r.id));
                }
            }
            for p in &view.pages {
                let Some(r) = by_id.get(p.id.as_str()) else {
                    bad.push(format!("page {}: node without a row", p.id));
                    continue;
                };
                let parent = r.parent.clone().filter(|x| !x.is_empty() && *x != r.id && by_id.contains_key(x.as_str()));
                if parent != p.parent {
                    bad.push(format!("page {}: parent differs", p.id));
                }
                if r.title != p.title || r.emoji != p.emoji {
                    bad.push(format!("page {}: title or icon differs", p.id));
                }
                if r.trashed != p.trashed {
                    bad.push(format!("page {}: trash state differs", p.id));
                }
                let want = p.disputes.iter().map(|d| (super::dispute_key("", d), serde_json::to_string(d).unwrap_or_default())).collect();
                if !same_values(conn, &p.id, true, want)? {
                    bad.push(format!("page {}: list of values in conflict differs from the document", p.id));
                }
                if r.extra != p.extra {
                    bad.push(format!("page {}: extra differs", p.id));
                }
            }
            for (parent, kids) in &view.children {
                let mut by_rows: Vec<&io::PRow> = kids.iter().filter_map(|k| by_id.get(k.as_str()).copied()).collect();
                by_rows.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
                let a: Vec<&str> = by_rows.iter().map(|r| r.id.as_str()).collect();
                let b: Vec<&str> = kids.iter().map(String::as_str).filter(|k| by_id.contains_key(k)).collect();
                if a != b {
                    bad.push(format!("pages under {}: sibling order differs (rows {a:?}, document {b:?})", parent.as_deref().unwrap_or("top")));
                }
            }
            live_in_nb = Some(alive);
        }
        for id in super::rec::DOCS {
            if let Some(doc) = io::load_plain(conn, id)? {
                bad.extend(super::rec::plan(conn, &doc, id, &self.actor.member)?.iter().map(|c| format!("{id}: {} differs", c.name())));
            }
        }
        bad.extend(crate::talk::differs(conn)?);
        let docs: Vec<String> = conn.prepare("SELECT doc_id FROM crdt_docs WHERE doc_id LIKE 'page:%'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for id in docs {
            let pid = &id["page:".len()..];
            let Some(doc) = io::load_plain(conn, &id)? else { continue };
            if !by_id.contains_key(pid) {
                // A page document that arrived before its page: fine if the page is not live.
                if live_in_nb.as_ref().is_some_and(|a| a.contains(pid)) {
                    bad.push(format!("page {pid}: document of a live page without a row"));
                }
                continue;
            }
            let mut view = PageView::read(&doc);
            for b in view.in_order.iter_mut().chain(view.conflicts_out.iter_mut()) {
                if let Some(eid) = b.ext.clone() {
                    match io::load_plain(conn, &eid)? {
                        Some(d) => b.fill_ext(&d),
                        None => bad.push(format!("page {pid}: block {} has no document {eid}", b.id)),
                    }
                }
            }
            let rows = io::block_rows(conn, pid)?;
            let rmap: HashMap<&str, &io::BRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
            let shown: Vec<&page::DocBlock> = view.in_order.iter().chain(&view.conflicts_out).collect();
            let shown_ids: HashSet<&str> = shown.iter().map(|b| b.id.as_str()).collect();
            for r in &rows {
                if !shown_ids.contains(r.id.as_str()) {
                    bad.push(format!("page {pid}: block {} has a row but is not in the document", r.id));
                }
            }
            for b in &shown {
                let Some(r) = rmap.get(b.id.as_str()) else {
                    bad.push(format!("page {pid}: block {} is in the document but has no row", b.id));
                    continue;
                };
                if r.kind != b.kind || r.depth != b.depth || r.checked != b.checked {
                    bad.push(format!("page {pid}: block {} fields differ", b.id));
                }
                if r.extra != b.extra {
                    bad.push(format!("page {pid}: block {} extra differs", b.id));
                }
                if !page::text_matches(&r.text, b) {
                    bad.push(format!("page {pid}: block {} text differs", b.id));
                }
            }
            // Order of the blocks in the document's order (conflicts outside it may sit anywhere).
            let in_order: HashSet<&str> = view.in_order.iter().map(|b| b.id.as_str()).collect();
            let a: Vec<&str> = rows.iter().map(|r| r.id.as_str()).filter(|i| in_order.contains(i)).collect();
            let b: Vec<&str> = view.in_order.iter().map(|b| b.id.as_str()).filter(|i| rmap.contains_key(i)).collect();
            if a != b {
                bad.push(format!("page {pid}: block order differs"));
            }
            // Listed conflicts follow the document.
            let listed: HashSet<String> = conn
                .prepare("SELECT block_id FROM crdt_conflicts WHERE kind = 'block' AND page_id = ?1")?
                .query_map([pid], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let want: HashSet<String> = view.conflict_ids().into_iter().collect();
            if listed != want {
                bad.push(format!("page {pid}: conflict list differs from the document"));
            }
            let listed: HashSet<String> = conn
                .prepare("SELECT block_id FROM crdt_conflicts WHERE kind = 'item' AND page_id = ?1")?
                .query_map([pid], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let want: HashSet<String> = shown.iter().flat_map(|b| b.items.iter().map(|(p, _)| super::item_key(&b.id, p))).collect();
            if listed != want {
                bad.push(format!("page {pid}: item conflict list differs from the documents"));
            }
            let want: Vec<(String, String)> =
                shown.iter().flat_map(|b| b.disputes.iter().map(|d| (super::dispute_key(&b.id, d), serde_json::to_string(d).unwrap_or_default()))).collect();
            if !same_values(conn, pid, false, want)? {
                bad.push(format!("page {pid}: list of values in conflict differs from the documents"));
            }
        }
        Ok(bad)
    }
}
