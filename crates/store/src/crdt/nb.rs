//! The notebook document (`nb`): the tree of pages.
//!
//! - `pages`: LoroTree, one node per page, in sibling order. Node meta: `id` (the Folio page id),
//!   `title`, `emoji`, `trashed` (the `trashed_at` column's JSON text, or null), one `x.<key>` entry
//!   per top-level key of the page's `extra` (sections' `isSection`, folders, properties…), and,
//!   once deleted for ever, `purged` (HLC), `seen` (fingerprint of the meta the purger saw) and
//!   `seen_doc` (the version of the page document the purger had).
//!   The page's `properties` are apart, so that two people filling in two of them do not undo each other
//!   (C3c): `p.<id>` the property without its value (name, type, options…), `v.<id>` its value, or
//!   `t.<id>` for a property of type text (Loro text), and `po` the order of the ids. Values and `tags` keep who
//!   set them (`values.rs`). A list that is not of properties with ids stays whole in `x.properties`.
//! - `page_nodes`: map page id → tree node (`peer:counter`). Folio ids and tree ids are mapped
//!   explicitly; if a page ever has two nodes (two independent builds merged), the one in this map
//!   is the page and the other is ignored.
//!
//! A page is in the trash when its node, or the nearest ancestor that says so, has `trashed`: a page
//! moved into a trashed page goes to the trash with it.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use loro::{LoroDoc, LoroMap, LoroTree, LoroValue, TreeID, TreeParentId, ValueOrContainer};
use serde_json::{Map, Value};

use super::io::{self, PRow};
use super::page::{self, json_to_loro, loro_to_json};
use super::values::{self, Dispute};

pub(crate) const DOC: &str = "nb";
/// Root map: what each device (its peer id, 16 hexadecimal digits) calls itself.
pub(crate) const DEVICES: &str = "devices";

const PROPS: &str = "properties";
const PROPS_ORDER: &str = "po";

fn props_ok(v: &Value) -> bool {
    let mut seen = HashSet::new();
    v.as_array().is_some_and(|a| {
        a.iter().all(|p| {
            p.as_object().is_some_and(|o| o.get("type").is_some_and(Value::is_string)) && p.get("id").and_then(Value::as_str).is_some_and(|id| !id.is_empty() && seen.insert(id))
        })
    })
}

/// The `extra` a page's meta holds.
pub(crate) fn extra_of(m: &LoroMap) -> Map<String, Value> {
    let mut extra = page::extra_of(m);
    let LoroValue::List(order) = mval(m, PROPS_ORDER) else { return extra };
    let mut ids: Vec<String> = Vec::new();
    for x in order.iter() {
        if let LoroValue::String(s) = x {
            if !ids.iter().any(|i| i == s.as_str()) && m.get(&format!("p.{}", s.as_str())).is_some() {
                ids.push(s.to_string());
            }
        }
    }
    // Added elsewhere at the same time as this order was written: at the end, the same everywhere.
    let mut rest: Vec<String> = m.keys().filter_map(|k| k.strip_prefix("p.").map(String::from)).filter(|k| !ids.contains(k)).collect();
    rest.sort();
    ids.extend(rest);
    let mut list = Vec::new();
    for id in ids {
        let Value::Object(mut o) = loro_to_json(&mval(m, &format!("p.{id}"))) else { continue };
        let text = m.get(&format!("t.{id}")).and_then(|v| v.into_container().ok()).and_then(|c| c.into_text().ok());
        match (text.filter(|_| o.get("type").and_then(Value::as_str) == Some("text")), m.get(&format!("v.{id}"))) {
            (Some(t), _) => {
                o.insert("value".into(), Value::String(t.to_string()));
            }
            (None, Some(ValueOrContainer::Value(v))) => {
                o.insert("value".into(), loro_to_json(&v));
            }
            _ => {}
        }
        o.sort_keys();
        list.push(Value::Object(o));
    }
    if !list.is_empty() {
        extra.insert(PROPS.into(), Value::Array(list));
        extra.sort_keys();
    }
    extra
}

/// Make the page's meta say `extra`, touching only what differs. `fresh`: the node has just been made.
fn write_extra(m: &LoroMap, extra: &Map<String, Value>, fresh: bool, peer: u64) -> Result<()> {
    let had = extra_of(m);
    let mut rest = extra.clone();
    let props = rest.get(PROPS).filter(|v| props_ok(v)).cloned();
    if props.is_some() || !rest.contains_key(PROPS) {
        rest.shift_remove(PROPS);
    }
    let tags = !fresh && had.get("tags") != extra.get("tags");
    page::write_extra(m, &rest)?;
    if tags {
        values::written(m, "x.tags", peer)?;
    }
    let list: Vec<Value> = match props {
        Some(Value::Array(a)) => a,
        _ => Vec::new(),
    };
    let had = had.get(PROPS).filter(|_| m.get(PROPS_ORDER).is_some());
    if had.map_or(list.is_empty(), |h| h.as_array() == Some(&list)) {
        return Ok(());
    }
    let ids: HashSet<&str> = list.iter().filter_map(|p| p.get("id").and_then(Value::as_str)).collect();
    let gone: Vec<String> = m
        .keys()
        .filter(|k| ["p.", "v.", "t."].iter().any(|x| k.strip_prefix(x).is_some_and(|id| !ids.contains(id))))
        .map(|k| k.to_string())
        .collect();
    for k in gone {
        m.delete(&k)?;
    }
    if list.is_empty() {
        m.delete(PROPS_ORDER)?;
        return Ok(());
    }
    for p in &list {
        let mut o = p.as_object().cloned().unwrap_or_default();
        let id = o.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let kind = o.get("type").and_then(Value::as_str).unwrap_or("").to_string();
        let v = o.shift_remove("value");
        let cfg = format!("p.{id}");
        let new = m.get(&cfg).is_none();
        set_if(m, &cfg, json_to_loro(&Value::Object(o)))?;
        let (vk, tk) = (format!("v.{id}"), format!("t.{id}"));
        match v {
            Some(Value::String(s)) if kind == "text" => {
                if m.get(&vk).is_some() {
                    m.delete(&vk)?;
                }
                // The same text on every device that starts it.
                let t = m.ensure_mergeable_text(&tk)?;
                super::text::update(&t, &s)?;
            }
            v => {
                if m.get(&tk).is_some() {
                    m.delete(&tk)?;
                }
                let want = v.as_ref().map(json_to_loro);
                let have = match m.get(&vk) {
                    Some(ValueOrContainer::Value(x)) => Some(x),
                    _ => None,
                };
                if want != have {
                    match want {
                        Some(x) => m.insert(&vk, x)?,
                        None => m.delete(&vk)?,
                    }
                    if !new && !fresh && values::page_property_type(&kind) {
                        values::written(m, &vk, peer)?;
                    }
                }
            }
        }
    }
    let order = Value::Array(list.iter().map(|p| p["id"].clone()).collect());
    set_if(m, PROPS_ORDER, json_to_loro(&order))
}

/// The page's fields with several values (`values.rs`): of properties it has, of a type that counts.
pub(crate) fn disputes(m: &LoroMap) -> Vec<Dispute> {
    let mut v = values::disputes(m, "");
    v.retain(|d| match d.reg.strip_prefix("v.") {
        Some(id) => {
            loro_to_json(&mval(m, &format!("p.{id}"))).get("type").and_then(Value::as_str).is_some_and(values::page_property_type)
                && m.get(PROPS_ORDER).is_some()
        }
        None => true,
    });
    v
}

pub(crate) fn tree(doc: &LoroDoc) -> LoroTree {
    doc.get_tree("pages")
}

fn index(doc: &LoroDoc) -> LoroMap {
    doc.get_map("page_nodes")
}

pub(crate) fn tid_str(t: TreeID) -> String {
    format!("{}:{}", t.peer, t.counter)
}

fn parse_tid(s: &str) -> Option<TreeID> {
    let (p, c) = s.split_once(':')?;
    Some(TreeID { peer: p.parse().ok()?, counter: c.parse().ok()? })
}

fn mval(m: &LoroMap, key: &str) -> LoroValue {
    match m.get(key) {
        Some(ValueOrContainer::Value(v)) => v,
        _ => LoroValue::Null,
    }
}

fn mstr(m: &LoroMap, key: &str) -> Option<String> {
    match mval(m, key) {
        LoroValue::String(s) => Some(s.to_string()),
        _ => None,
    }
}

fn set_if(m: &LoroMap, key: &str, v: LoroValue) -> Result<()> {
    if mval(m, key) != v || m.get(key).is_none() {
        m.insert(key, v)?;
    }
    Ok(())
}

fn opt(s: &Option<String>) -> LoroValue {
    s.as_ref().map_or(LoroValue::Null, |s| LoroValue::String(s.clone().into()))
}

/// The node of a page (as the `page_nodes` map says).
pub(crate) fn node_of(doc: &LoroDoc, page: &str) -> Option<TreeID> {
    let t = parse_tid(&mstr(&index(doc), page)?)?;
    tree(doc).contains(t).then_some(t)
}

pub(crate) fn alive(doc: &LoroDoc, t: TreeID) -> bool {
    !tree(doc).is_node_deleted(&t).unwrap_or(true)
}

pub(crate) fn meta(doc: &LoroDoc, t: TreeID) -> Option<LoroMap> {
    tree(doc).get_meta(t).ok()
}

fn page_id_of(doc: &LoroDoc, t: TreeID) -> Option<String> {
    mstr(&meta(doc, t)?, "id")
}

/// What a person sees of a page's meta (not its place, not the purge fields).
pub(crate) fn meta_fingerprint(m: &LoroMap) -> String {
    let s = serde_json::json!([mstr(m, "title"), mstr(m, "emoji"), mstr(m, "trashed"), extra_of(m)]).to_string();
    io::hash_hex(&s)
}

/// A live page as the document holds it.
#[derive(Clone, Debug)]
pub(crate) struct NbPage {
    pub id: String,
    pub parent: Option<String>,
    pub title: String,
    pub emoji: Option<String>,
    /// Own `trashed`, or the nearest ancestor's.
    pub trashed: Option<String>,
    pub extra: Map<String, Value>,
    pub disputes: Vec<Dispute>,
}

pub(crate) struct NbView {
    /// Live pages, depth first, in sibling order.
    pub pages: Vec<NbPage>,
    /// Sibling order: parent page (None: top) → children page ids.
    pub children: HashMap<Option<String>, Vec<String>>,
}

impl NbView {
    /// A page may have two nodes (two devices kept it after the same conflict). Only the one in
    /// `page_nodes` counts, and what hangs from the other belongs to the page all the same: parents
    /// and the trash go by page, not by node.
    pub fn read(doc: &LoroDoc) -> NbView {
        let tr = tree(doc);
        let mut pages: Vec<NbPage> = Vec::new();
        let mut stack: Vec<(TreeID, Option<String>)> =
            tr.children(TreeParentId::Root).unwrap_or_default().into_iter().rev().map(|n| (n, None)).collect();
        let mut at: HashMap<String, usize> = HashMap::new();
        while let Some((n, parent)) = stack.pop() {
            let Some((id, m)) = meta(doc, n).and_then(|m| Some((mstr(&m, "id")?, m))) else {
                // No Folio writes a node that says no page: what hangs from it is still there, one level up.
                stack.extend(tr.children(TreeParentId::Node(n)).unwrap_or_default().into_iter().rev().map(|c| (c, parent.clone())));
                continue;
            };
            if node_of(doc, &id) == Some(n) && !at.contains_key(&id) {
                at.insert(id.clone(), pages.len());
                pages.push(NbPage {
                    id: id.clone(),
                    parent: parent.clone(),
                    title: mstr(&m, "title").unwrap_or_default(),
                    emoji: mstr(&m, "emoji"),
                    trashed: mstr(&m, "trashed"),
                    extra: extra_of(&m),
                    disputes: disputes(&m),
                });
            }
            for c in tr.children(TreeParentId::Node(n)).unwrap_or_default().into_iter().rev() {
                stack.push((c, Some(id.clone())));
            }
        }
        // By page: no parent that is not shown, no cycles (possible between nodes of two copies; cut at
        // the member with the smallest id, the same everywhere).
        for i in 0..pages.len() {
            if pages[i].parent.as_ref().is_some_and(|p| *p == pages[i].id || !at.contains_key(p)) {
                pages[i].parent = None;
            }
        }
        let up = |pages: &[NbPage], i: usize| pages[i].parent.as_ref().map(|p| at[p]);
        let mut done = vec![false; pages.len()];
        for i in 0..pages.len() {
            let mut path: Vec<usize> = Vec::new();
            let mut cur = Some(i);
            while let Some(c) = cur {
                if done[c] {
                    break;
                }
                if let Some(k) = path.iter().position(|x| *x == c) {
                    let cut = *path[k..].iter().min_by(|a, b| pages[**a].id.cmp(&pages[**b].id)).expect("a cycle has members");
                    pages[cut].parent = None;
                    break;
                }
                path.push(c);
                cur = up(&pages, c);
            }
            for c in path {
                done[c] = true;
            }
        }
        let own: Vec<Option<String>> = pages.iter().map(|p| p.trashed.clone()).collect();
        for i in 0..pages.len() {
            let mut cur = Some(i);
            while let Some(c) = cur {
                if own[c].is_some() {
                    pages[i].trashed = own[c].clone();
                    break;
                }
                cur = up(&pages, c);
            }
        }
        let mut children: HashMap<Option<String>, Vec<String>> = HashMap::new();
        for p in &pages {
            children.entry(p.parent.clone()).or_default().push(p.id.clone());
        }
        NbView { pages, children }
    }

    pub fn ids(&self) -> HashSet<String> {
        self.pages.iter().map(|p| p.id.clone()).collect()
    }
}

/// `trashed` of the nearest page above node `t` that has one (by page, as [`NbView::read`] shows it).
fn inherited_trash(doc: &LoroDoc, t: TreeID) -> Option<String> {
    let tr = tree(doc);
    let mut cur = tr.parent(t);
    let mut seen: HashSet<TreeID> = HashSet::from([t]);
    while let Some(TreeParentId::Node(p)) = cur {
        let p = page_id_of(doc, p).and_then(|id| node_of(doc, &id)).unwrap_or(p);
        if !seen.insert(p) {
            break;
        }
        if let Some(v) = meta(doc, p).and_then(|m| mstr(&m, "trashed")) {
            return Some(v);
        }
        cur = tr.parent(p);
    }
    None
}

/// Write a row's fields into a node's meta, changing only what differs. `trashed` is only written
/// when the row differs from what the node shows (its own value or an ancestor's).
fn write_meta(doc: &LoroDoc, t: TreeID, row: &PRow, fresh: bool) -> Result<()> {
    let Some(m) = meta(doc, t) else { return Ok(()) };
    set_if(&m, "id", LoroValue::String(row.id.clone().into()))?;
    set_if(&m, "title", LoroValue::String(row.title.clone().into()))?;
    set_if(&m, "emoji", opt(&row.emoji))?;
    let own = mstr(&m, "trashed");
    let shows = own.clone().or_else(|| inherited_trash(doc, t));
    if shows != row.trashed {
        m.insert("trashed", opt(&row.trashed))?;
    }
    write_extra(&m, &row.extra, fresh, doc.peer_id())
}

fn create_node(doc: &LoroDoc, row: &PRow, parent: Option<TreeID>) -> Result<TreeID> {
    let t = tree(doc).create(parent)?;
    index(doc).insert(&row.id, tid_str(t))?;
    write_meta(doc, t, row, true)?;
    Ok(t)
}

/// The parent a row really has: an existing page other than itself, else the top.
fn norm_parent(row: &PRow, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    row.parent.clone().filter(|p| !p.is_empty() && *p != row.id && exists(p))
}

/// Parents of every row, with cycles broken the way `Store::page_tree` shows them (members of a
/// cycle go to the top).
fn parents(rows: &[PRow]) -> HashMap<String, Option<String>> {
    let ids: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut p: HashMap<String, Option<String>> = rows.iter().map(|r| (r.id.clone(), norm_parent(r, &|x| ids.contains(x)))).collect();
    let keys: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    for k in keys {
        let mut seen = HashSet::new();
        let mut cur = Some(k.clone());
        while let Some(c) = cur {
            if !seen.insert(c.clone()) {
                // A cycle through `c`: cut it there.
                p.insert(c, None);
                break;
            }
            cur = p.get(&c).cloned().flatten();
        }
    }
    p
}

/// Build the notebook document from the page rows, deterministically (see `page::genesis`).
pub(crate) fn genesis(rows: &[PRow]) -> Result<LoroDoc> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
    let canon = serde_json::to_string(
        &rows.iter().map(|r| serde_json::json!([r.id, r.parent, r.sort_key, r.title, r.emoji, r.trashed, r.extra])).collect::<Vec<_>>(),
    )?;
    let doc = io::new_doc();
    doc.set_peer_id(io::h64(&[b"folio-genesis-2", DOC.as_bytes(), canon.as_bytes()]))?;
    let par = parents(&rows);
    let mut kids: HashMap<Option<String>, Vec<&PRow>> = HashMap::new();
    for r in &rows {
        kids.entry(par.get(&r.id).cloned().flatten()).or_default().push(r);
    }
    let mut stack: Vec<(&PRow, Option<TreeID>)> = kids.get(&None).map(|v| v.iter().rev().map(|r| (*r, None)).collect()).unwrap_or_default();
    while let Some((r, parent)) = stack.pop() {
        let t = create_node(&doc, r, parent)?;
        if let Some(v) = kids.get(&Some(r.id.clone())) {
            for c in v.iter().rev() {
                stack.push((c, Some(t)));
            }
        }
    }
    doc.commit();
    Ok(doc)
}

/// The page rows before this transaction's unflushed changes.
pub(crate) fn rows_before(conn: &rusqlite::Connection, dirty: &[io::DirtyPage]) -> Result<Vec<PRow>> {
    let touched: HashSet<&str> = dirty.iter().map(|d| d.id.as_str()).collect();
    let mut rows: Vec<PRow> = io::page_rows(conn)?.into_iter().filter(|r| !touched.contains(r.id.as_str())).collect();
    rows.extend(dirty.iter().filter_map(|d| d.before.clone()));
    Ok(rows)
}

/// Bring the tree in line with the rows of the touched pages (local changes). `hlc` gives a fresh
/// clock value; `seen_doc` the version of a page's document (recorded when it is deleted for ever).
pub(crate) fn reconcile(
    doc: &LoroDoc,
    conn: &rusqlite::Connection,
    dirty: &[io::DirtyPage],
    hlc: &mut dyn FnMut() -> Result<String>,
    seen_doc: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<()> {
    // Fast path: only meta changed (rename, icon, fields) on pages that have a node.
    let mut structural = false;
    let mut current: HashMap<String, Option<PRow>> = HashMap::new();
    for d in dirty {
        let row = io::page_row(conn, &d.id)?;
        let node = node_of(doc, &d.id).filter(|t| alive(doc, *t));
        match (&row, &d.before, node) {
            (Some(r), Some(b), Some(_)) if r.parent == b.parent && r.sort_key == b.sort_key => {}
            (None, _, None) => {}
            _ => structural = true,
        }
        current.insert(d.id.clone(), row);
    }
    if !structural {
        for d in dirty {
            if let (Some(Some(r)), Some(t)) = (current.get(&d.id), node_of(doc, &d.id)) {
                write_meta(doc, t, r, false)?;
            }
        }
        return Ok(());
    }
    let mut rows = io::page_rows(conn)?;
    if out_of_the_trash(doc, conn, &rows, dirty)? {
        rows = io::page_rows(conn)?;
    }
    let by_id: HashMap<&str, &PRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
    let par = parents(&rows);
    // Siblings in row order (rows come sorted by sort_key, id).
    let mut sibs: HashMap<Option<String>, Vec<&str>> = HashMap::new();
    for r in &rows {
        sibs.entry(par.get(&r.id).cloned().flatten()).or_default().push(r.id.as_str());
    }
    let depth = |id: &str| -> usize {
        let mut n = 0;
        let mut cur = par.get(id).cloned().flatten();
        while let Some(c) = cur {
            n += 1;
            if n > rows.len() {
                break;
            }
            cur = par.get(&c).cloned().flatten();
        }
        n
    };
    let tr = tree(doc);
    gather(doc, &rows, &par, &sibs)?;
    // Pages deleted for ever: deepest first, each with its own record.
    let mut gone: Vec<(usize, String, TreeID)> = Vec::new();
    for d in dirty {
        if by_id.contains_key(d.id.as_str()) {
            continue;
        }
        if let Some(t) = node_of(doc, &d.id).filter(|t| alive(doc, *t)) {
            let mut n = 0;
            let mut cur = tr.parent(t);
            while let Some(TreeParentId::Node(p)) = cur {
                n += 1;
                cur = tr.parent(p);
            }
            gone.push((n, d.id.clone(), t));
        }
    }
    gone.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let gone_ids: HashSet<String> = gone.iter().map(|g| g.1.clone()).collect();
    for (_, id, t) in gone {
        // Children that still have rows keep living: to the top (their rows point at a page that no
        // longer exists, which reads as the top).
        for c in tr.children(TreeParentId::Node(t)).unwrap_or_default() {
            if let Some(cid) = page_id_of(doc, c).filter(|cid| !gone_ids.contains(cid) && by_id.contains_key(cid.as_str())) {
                let list = sibs.get(&par.get(&cid).cloned().flatten()).cloned().unwrap_or_default();
                let to = par.get(&cid).cloned().flatten().and_then(|p| node_of(doc, &p)).filter(|n| alive(doc, *n) && *n != t);
                place(doc, c, &cid, to, &list)?;
            }
        }
        if let Some(m) = meta(doc, t) {
            m.insert("purged", hlc()?)?;
            m.insert("seen", meta_fingerprint(&m))?;
            m.insert("seen_doc", seen_doc(&id)?)?;
        }
        tr.delete(t)?;
    }
    // Live rows touched: parents first, so a new parent exists before its children.
    let mut live: Vec<&PRow> = dirty.iter().filter_map(|d| by_id.get(d.id.as_str()).copied()).collect();
    live.sort_by_key(|r| depth(&r.id));
    for r in &live {
        let want_parent = match par.get(&r.id).cloned().flatten() {
            Some(p) => live_node(doc, conn, &p, &by_id, &par, &sibs)?,
            None => None,
        };
        let t = match node_of(doc, &r.id).filter(|t| alive(doc, *t)) {
            Some(t) => t,
            None => {
                // New, or deleted elsewhere and changed here (a conflict): changing it keeps it.
                conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'page' AND page_id = ?1")?.execute([&r.id])?;
                create_node(doc, r, want_parent)?
            }
        };
        let list = sibs.get(&par.get(&r.id).cloned().flatten()).cloned().unwrap_or_default();
        place(doc, t, &r.id, want_parent, &list)?;
        // After the move: whether it shows as trashed depends on its new ancestors.
        write_meta(doc, t, r, false)?;
    }
    Ok(())
}

/// Move what hangs from a page's other node (see [`NbView::read`]) to where its row is, so that the
/// order of siblings can be written.
fn gather(doc: &LoroDoc, rows: &[PRow], par: &HashMap<String, Option<String>>, sibs: &HashMap<Option<String>, Vec<&str>>) -> Result<()> {
    let tr = tree(doc);
    for r in rows {
        let Some(t) = node_of(doc, &r.id).filter(|t| alive(doc, *t)) else { continue };
        let Some(TreeParentId::Node(p)) = tr.parent(t) else { continue };
        if page_id_of(doc, p).and_then(|id| node_of(doc, &id)) == Some(p) {
            continue;
        }
        let above = par.get(&r.id).cloned().flatten();
        let to = above.as_deref().and_then(|a| node_of(doc, a)).filter(|n| alive(doc, *n));
        place(doc, t, &r.id, to, &sibs.get(&above).cloned().unwrap_or_default())?;
    }
    Ok(())
}

/// Put node `t` (page `id`) under `parent`, right after the nearest earlier sibling in row order
/// (`list`: the sibling ids in row order) that is already there, or first.
fn place(doc: &LoroDoc, t: TreeID, id: &str, parent: Option<TreeID>, list: &[&str]) -> Result<()> {
    let tr = tree(doc);
    let me = list.iter().position(|x| *x == id).unwrap_or(0);
    let want: TreeParentId = parent.into();
    let prev = list[..me].iter().rev().find_map(|x| node_of(doc, x).filter(|n| *n != t && alive(doc, *n) && tr.parent(*n) == Some(want)));
    let kids = tr.children(want).unwrap_or_default();
    let pos = kids.iter().position(|k| *k == t);
    let ok = tr.parent(t) == Some(want)
        && match prev {
            Some(p) => pos.is_some_and(|i| i > 0 && kids[i - 1] == p),
            None => pos == Some(0),
        };
    if ok {
        return Ok(());
    }
    let res = match prev {
        Some(p) => tr.mov_after(t, p),
        None => tr.mov_to(t, parent, 0),
    };
    if let Err(e) = res {
        // A move the tree refuses (it would make a cycle): to the top.
        folio_log::warn("crdt: page move refused by the tree; moved to the top", &[("page", folio_log::text(id)), ("error", folio_log::text(format!("{e}")))]);
        tr.mov_to(t, None::<TreeID>, 0)?;
    }
    Ok(())
}

/// A page about to get a node (it, or a page above it, was a conflict) that is not in the trash but
/// hangs from one that is (trashed elsewhere meanwhile) would go to the trash with it: keeping it
/// takes it to the top, as restoring it does. Returns whether any row changed.
fn out_of_the_trash(doc: &LoroDoc, conn: &rusqlite::Connection, rows: &[PRow], dirty: &[io::DirtyPage]) -> Result<bool> {
    let by_id: HashMap<&str, &PRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
    let par = parents(rows);
    let mut changed = false;
    for d in dirty {
        let mut cur = Some(d.id.clone());
        while let Some(r) = cur.as_deref().and_then(|c| by_id.get(c)) {
            if node_of(doc, &r.id).is_some_and(|t| alive(doc, t)) {
                break;
            }
            let above = par.get(&r.id).cloned().flatten();
            if r.trashed.is_none() && above.as_deref().and_then(|p| by_id.get(p)).is_some_and(|p| p.trashed.is_some()) {
                conn.prepare_cached("UPDATE pages SET parent_id = NULL WHERE id = ?1")?.execute([&r.id])?;
                changed = true;
                break;
            }
            cur = above;
        }
    }
    Ok(changed)
}

/// The live node of page `id`. A page without one was deleted elsewhere and is here as a conflict: giving
/// it a subpage keeps it, so it gets a new node where its row is, and so do the pages above it
/// (`par` has no cycles).
fn live_node(
    doc: &LoroDoc,
    conn: &rusqlite::Connection,
    id: &str,
    by_id: &HashMap<&str, &PRow>,
    par: &HashMap<String, Option<String>>,
    sibs: &HashMap<Option<String>, Vec<&str>>,
) -> Result<Option<TreeID>> {
    if let Some(t) = node_of(doc, id).filter(|t| alive(doc, *t)) {
        return Ok(Some(t));
    }
    let Some(r) = by_id.get(id) else { return Ok(None) };
    let above = par.get(id).cloned().flatten();
    let parent = match &above {
        Some(p) => live_node(doc, conn, p, by_id, par, sibs)?,
        None => None,
    };
    let t = create_node(doc, r, parent)?;
    place(doc, t, id, parent, &sibs.get(&above).cloned().unwrap_or_default())?;
    conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'page' AND page_id = ?1")?.execute([id])?;
    Ok(Some(t))
}

/// Give a page that was kept after a conflict a new node, where its row is. If the page above it has no
/// live node (deleted, or still a conflict) or is in the trash and this one is not, it goes to the top,
/// and its row too.
pub(crate) fn recreate(doc: &LoroDoc, conn: &rusqlite::Connection, id: &str) -> Result<()> {
    let rows = io::page_rows(conn)?;
    let above = parents(&rows).get(id).cloned().flatten();
    let trashed = |p: &str| rows.iter().find(|r| r.id == p).is_some_and(|r| r.trashed.is_some());
    let parent = above
        .as_deref()
        .filter(|p| trashed(id) || !trashed(p))
        .and_then(|p| node_of(doc, p))
        .filter(|t| alive(doc, *t));
    if parent.is_none() {
        conn.prepare_cached("UPDATE pages SET parent_id = NULL WHERE id = ?1")?.execute([id])?;
    }
    let rows = io::page_rows(conn)?;
    let Some(r) = rows.iter().find(|r| r.id == id) else { return Ok(()) };
    let par = parents(&rows);
    let here = par.get(id).cloned().flatten();
    let mut sibs: HashMap<Option<String>, Vec<&str>> = HashMap::new();
    for x in &rows {
        sibs.entry(par.get(&x.id).cloned().flatten()).or_default().push(x.id.as_str());
    }
    gather(doc, &rows, &par, &sibs)?;
    let t = create_node(doc, r, parent)?;
    place(doc, t, id, parent, &sibs.get(&here).cloned().unwrap_or_default())
}
