//! Page documents (`page:<id>`): the blocks of one page.
//!
//! - `order`: movable list of block ids (the page's block order).
//! - `blocks`: map block id → block map with `kind`, `depth`, `checked` (bool or null), `rich`
//!   (text kind or not, see `text.rs`), `text` (LoroText with marks), one `x.<key>` entry per
//!   top-level key of the block's `extra` (its JSON value), and, once deleted, `deleted` (HLC),
//!   `seen` (fingerprint of the block as the deleter last saw it) and `prev` (the block before it).
//!
//! Deleting is soft: the id leaves `order`, the map stays. A deleted block whose content no longer
//! matches `seen` was edited somewhere the deleter had not seen: it is a conflict, and the view
//! keeps it until someone resolves it.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use loro::{LoroDoc, LoroMap, LoroMovableList, LoroText, LoroValue, ValueOrContainer};
use serde_json::{Map, Value};

use super::io::{self, BRow};
use super::text::{self, Content};

pub(crate) fn doc_id(page: &str) -> String {
    format!("page:{page}")
}

pub(crate) fn order(doc: &LoroDoc) -> LoroMovableList {
    doc.get_movable_list("order")
}

fn blocks(doc: &LoroDoc) -> LoroMap {
    doc.get_map("blocks")
}

pub(crate) fn block_map(doc: &LoroDoc, id: &str) -> Option<LoroMap> {
    blocks(doc).get(id).and_then(|v| v.into_container().ok()).and_then(|c| c.into_map().ok())
}

fn value(m: &LoroMap, key: &str) -> LoroValue {
    match m.get(key) {
        Some(ValueOrContainer::Value(v)) => v,
        _ => LoroValue::Null,
    }
}

fn string(m: &LoroMap, key: &str) -> Option<String> {
    match value(m, key) {
        LoroValue::String(s) => Some(s.to_string()),
        _ => None,
    }
}

pub(crate) fn text_of(m: &LoroMap) -> Option<LoroText> {
    m.get("text").and_then(|v| v.into_container().ok()).and_then(|c| c.into_text().ok())
}

/// The ids in `order`, as stored (duplicates possible after a merge of two independent builds).
pub(crate) fn order_ids(doc: &LoroDoc) -> Vec<String> {
    order(doc)
        .to_vec()
        .into_iter()
        .map(|v| match v {
            LoroValue::String(s) => s.to_string(),
            other => format!("{other:?}"),
        })
        .collect()
}

// ------------------------------------------------------------------ JSON values

pub(crate) fn json_to_loro(v: &Value) -> LoroValue {
    match v {
        Value::Null => LoroValue::Null,
        Value::Bool(b) => LoroValue::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => LoroValue::I64(i),
            None => LoroValue::Double(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => LoroValue::String(s.clone().into()),
        Value::Array(a) => LoroValue::from(a.iter().map(json_to_loro).collect::<Vec<_>>()),
        Value::Object(o) => {
            let m: HashMap<String, LoroValue> = o.iter().map(|(k, v)| (k.clone(), json_to_loro(v))).collect();
            LoroValue::from(m)
        }
    }
}

pub(crate) fn loro_to_json(v: &LoroValue) -> Value {
    match v {
        LoroValue::Null | LoroValue::Container(_) => Value::Null,
        LoroValue::Bool(b) => Value::Bool(*b),
        LoroValue::Double(d) => serde_json::Number::from_f64(*d).map_or(Value::Null, Value::Number),
        LoroValue::I64(i) => Value::Number((*i).into()),
        LoroValue::String(s) => Value::String(s.to_string()),
        LoroValue::Binary(b) => Value::Array(b.iter().map(|x| Value::from(*x)).collect()),
        LoroValue::List(l) => Value::Array(l.iter().map(loro_to_json).collect()),
        LoroValue::Map(m) => {
            // Sorted, so the same value always reads the same.
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), loro_to_json(&m[k]))).collect())
        }
    }
}

/// `x.<key>` entries of a map, as a JSON object (keys sorted).
pub(crate) fn extra_of(m: &LoroMap) -> Map<String, Value> {
    let mut keys: Vec<String> = m.keys().filter_map(|k| k.strip_prefix("x.").map(String::from)).collect();
    keys.sort();
    keys.into_iter().map(|k| { let v = loro_to_json(&value(m, &format!("x.{k}"))); (k, v) }).collect()
}

/// Make the `x.<key>` entries of `m` equal `extra`, touching only the keys that differ.
pub(crate) fn write_extra(m: &LoroMap, extra: &Map<String, Value>) -> Result<()> {
    let have: Vec<String> = m.keys().filter(|k| k.starts_with("x.")).map(|k| k.to_string()).collect();
    for k in have {
        if !extra.contains_key(&k[2..]) {
            m.delete(&k)?;
        }
    }
    for (k, v) in extra {
        let key = format!("x.{k}");
        if loro_to_json(&value(m, &key)) != *v || m.get(&key).is_none() {
            m.insert(&key, json_to_loro(v))?;
        }
    }
    Ok(())
}

fn set_if(m: &LoroMap, key: &str, v: LoroValue) -> Result<()> {
    if value(m, key) != v || m.get(key).is_none() {
        m.insert(key, v)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ one block

/// A block as its document holds it.
#[derive(Clone, Debug)]
pub(crate) struct DocBlock {
    pub id: String,
    pub kind: String,
    pub depth: u32,
    pub checked: Option<bool>,
    pub rich: bool,
    pub extra: Map<String, Value>,
    pub content: Content,
    pub deleted: Option<String>,
    pub seen: Option<String>,
    pub prev: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// In the page.
    Live,
    /// Deleted somewhere, edited somewhere else: shown until resolved.
    Conflict,
    /// Deleted.
    Gone,
}

impl DocBlock {
    pub fn read(id: &str, m: &LoroMap) -> DocBlock {
        let rich = matches!(value(m, "rich"), LoroValue::Bool(true));
        let content = text_of(m).map(|t| Content::read(&t)).unwrap_or_else(|| Content::raw(""));
        DocBlock {
            id: id.to_string(),
            kind: string(m, "kind").unwrap_or_default(),
            depth: match value(m, "depth") {
                LoroValue::I64(d) => d.max(0) as u32,
                _ => 0,
            },
            checked: match value(m, "checked") {
                LoroValue::Bool(b) => Some(b),
                _ => None,
            },
            rich,
            extra: extra_of(m),
            content,
            deleted: string(m, "deleted"),
            seen: string(m, "seen"),
            prev: string(m, "prev"),
        }
    }

    /// Fingerprint of what a person sees of the block (not its place, not the deletion fields).
    pub fn fingerprint(&self) -> String {
        let marks: Vec<String> = self
            .content
            .marks
            .iter()
            .map(|ks| ks.iter().map(|v| match v {
                None => String::new(),
                Some(text::V::On) => "1".into(),
                Some(text::V::S(s)) => s.clone(),
            }).collect::<Vec<_>>().join("\u{1}"))
            .collect();
        let s = serde_json::json!([self.kind, self.depth, self.checked, self.rich, self.extra, self.content.plain, marks]).to_string();
        io::hash_hex(&s)
    }

    pub fn state(&self, in_order: bool) -> State {
        match &self.deleted {
            None if in_order => State::Live,
            None => State::Gone,
            Some(_) if self.seen.as_deref() == Some(self.fingerprint().as_str()) => State::Gone,
            Some(_) => State::Conflict,
        }
    }

    /// The block string of this block.
    pub fn text(&self) -> String {
        self.content.to_block_text(self.rich)
    }
}

/// Does the block string `view` show what `b` holds? Exactly its string, or, for a text kind, the
/// same runs (the editor may spell markup differently from `spans_to_inline`: the store keeps the
/// editor's string for local writes).
pub(crate) fn text_matches(view: &str, b: &DocBlock) -> bool {
    if b.rich {
        folio_core::merge_spans(&folio_core::parse_inline(view)) == folio_core::merge_spans(&b.content.spans()) || view == b.text()
    } else {
        view == b.content.plain
    }
}

/// Write `row`'s fields into the block map (creating it if needed), changing only what differs.
/// Returns true if the map was created.
pub(crate) fn write_block(doc: &LoroDoc, row: &BRow) -> Result<bool> {
    let (m, created) = match block_map(doc, &row.id) {
        Some(m) => (m, false),
        None => (blocks(doc).insert_container(&row.id, LoroMap::new())?, true),
    };
    set_if(&m, "kind", LoroValue::String(row.kind.clone().into()))?;
    set_if(&m, "depth", LoroValue::I64(row.depth as i64))?;
    set_if(&m, "checked", row.checked.map_or(LoroValue::Null, LoroValue::Bool))?;
    let rich = text::is_rich_kind(&row.kind);
    set_if(&m, "rich", LoroValue::Bool(rich))?;
    write_extra(&m, &row.extra)?;
    let t = match text_of(&m) {
        Some(t) => t,
        None => m.insert_container("text", LoroText::new())?,
    };
    let want = Content::of_block_text(&row.text, rich);
    // Same runs already (a different spelling of the same text): nothing to change.
    if Content::read(&t) != want {
        text::apply(&t, &want)?;
    }
    Ok(created)
}

/// Remove every occurrence of `id` from `order`.
fn remove_from_order(doc: &LoroDoc, id: &str) -> Result<Option<String>> {
    let list = order(doc);
    let ids = order_ids(doc);
    let mut prev = None;
    for (i, x) in ids.iter().enumerate().rev() {
        if x == id {
            if prev.is_none() {
                prev = Some(ids[..i].iter().rev().find(|p| *p != id).cloned());
            }
            list.delete(i, 1)?;
        }
    }
    Ok(prev.flatten())
}

/// Soft-delete a block: out of `order`, its map kept with `deleted`, `seen` and `prev`. A block in
/// conflict that is deleted again is simply re-stamped (the person decided).
pub(crate) fn soft_delete(doc: &LoroDoc, id: &str, hlc: &str) -> Result<()> {
    let Some(m) = block_map(doc, id) else { return Ok(()) };
    let prev = remove_from_order(doc, id)?;
    let b = DocBlock::read(id, &m);
    m.insert("deleted", hlc)?;
    m.insert("seen", b.fingerprint())?;
    match prev.or(b.prev) {
        Some(p) => m.insert("prev", p)?,
        None => m.insert("prev", LoroValue::Null)?,
    }
    Ok(())
}

/// Bring a deleted block back (its row exists again).
pub(crate) fn undelete(m: &LoroMap) -> Result<()> {
    m.insert("deleted", LoroValue::Null)?;
    m.insert("seen", LoroValue::Null)?;
    Ok(())
}

/// Make `order` list `target` (ids not in `target` stay where they are), with the fewest moves:
/// the longest run already in the right relative order stays, everything else moves or is inserted
/// right after its predecessor in `target`. Duplicated ids keep their first occurrence.
pub(crate) fn reconcile_order(doc: &LoroDoc, target: &[String]) -> Result<()> {
    let list = order(doc);
    let mut cur = order_ids(doc);
    // Drop duplicates (from the end, so indices stay valid).
    let mut seen = HashSet::new();
    let dups: Vec<usize> = cur.iter().enumerate().filter(|(_, id)| !seen.insert((*id).clone())).map(|(i, _)| i).collect();
    for &i in dups.iter().rev() {
        list.delete(i, 1)?;
        cur.remove(i);
    }
    if cur.len() == target.len() && cur == target {
        return Ok(());
    }
    let pos: HashMap<&str, usize> = target.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let keep: HashSet<String> = {
        let seq: Vec<(usize, &String)> = cur.iter().filter_map(|id| pos.get(id.as_str()).map(|&p| (p, id))).collect();
        lis(&seq.iter().map(|(p, _)| *p).collect::<Vec<_>>()).into_iter().map(|i| seq[i].1.clone()).collect()
    };
    for (ti, id) in target.iter().enumerate() {
        if keep.contains(id) {
            continue;
        }
        let dest = if ti == 0 {
            0
        } else {
            cur.iter().position(|x| *x == target[ti - 1]).map_or(0, |i| i + 1)
        };
        match cur.iter().position(|x| x == id) {
            Some(j) => {
                let to = if j < dest { dest - 1 } else { dest };
                if j != to {
                    list.mov(j, to)?;
                    let v = cur.remove(j);
                    cur.insert(to, v);
                }
            }
            None => {
                list.insert(dest, id.as_str())?;
                cur.insert(dest, id.clone());
            }
        }
    }
    Ok(())
}

/// Indices of one longest strictly increasing subsequence of `a`.
pub(crate) fn lis(a: &[usize]) -> Vec<usize> {
    let mut tails: Vec<usize> = Vec::new(); // index into a
    let mut prev: Vec<Option<usize>> = vec![None; a.len()];
    for i in 0..a.len() {
        let p = tails.partition_point(|&t| a[t] < a[i]);
        if p > 0 {
            prev[i] = Some(tails[p - 1]);
        }
        if p == tails.len() {
            tails.push(i);
        } else {
            tails[p] = i;
        }
    }
    let mut out = Vec::new();
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        out.push(i);
        cur = prev[i];
    }
    out.reverse();
    out
}

/// Build a page document from its rows. Deterministic: the operations are made by a peer derived
/// from the rows themselves, so two devices that build the same page from the same rows make the
/// very same operations and Loro treats them as one (a copy of a notebook does not duplicate its
/// pages when both copies sync). Different rows give a different peer: both builds are kept and
/// merged (a block in both keeps the first place in the order).
pub(crate) fn genesis(page: &str, rows: &[BRow]) -> Result<LoroDoc> {
    let id = doc_id(page);
    let canon = serde_json::to_string(
        &rows
            .iter()
            .map(|r| serde_json::json!([r.id, r.kind, r.text, r.depth, r.checked, r.extra]))
            .collect::<Vec<_>>(),
    )?;
    let doc = io::new_doc();
    doc.set_peer_id(io::h64(&[b"folio-genesis-1", id.as_bytes(), canon.as_bytes()]))?;
    let list = order(&doc);
    for (i, r) in rows.iter().enumerate() {
        write_block(&doc, r)?;
        list.insert(i, r.id.as_str())?;
    }
    doc.commit();
    Ok(doc)
}

/// The rows a page had before this transaction's unflushed changes: the current rows with the
/// touched ones replaced by their earlier state (the dirty marks keep it).
pub(crate) fn rows_before(conn: &rusqlite::Connection, page: &str, dirty: &[io::DirtyBlock]) -> Result<Vec<BRow>> {
    let touched: HashMap<&str, &io::DirtyBlock> = dirty.iter().map(|d| (d.id.as_str(), d)).collect();
    let mut rows: Vec<BRow> = io::block_rows(conn, page)?.into_iter().filter(|r| !touched.contains_key(r.id.as_str())).collect();
    rows.extend(dirty.iter().filter_map(|d| d.before.clone()));
    rows.sort_by(|a, b| a.ord.cmp(&b.ord).then(a.id.cmp(&b.id)));
    Ok(rows)
}

/// Everything the document says about the page, for the view.
pub(crate) struct PageView {
    /// Blocks in page order: live and conflicting ones in `order`.
    pub in_order: Vec<DocBlock>,
    /// Blocks in conflict that are no longer in `order`.
    pub conflicts_out: Vec<DocBlock>,
}

impl PageView {
    pub fn read(doc: &LoroDoc) -> PageView {
        let ids = order_ids(doc);
        let mut seen = HashSet::new();
        let mut in_order = Vec::new();
        for id in &ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(m) = block_map(doc, id) {
                let b = DocBlock::read(id, &m);
                if b.state(true) != State::Gone {
                    in_order.push(b);
                }
            }
        }
        let mut conflicts_out = Vec::new();
        let bm = blocks(doc);
        let mut keys: Vec<String> = bm.keys().map(|k| k.to_string()).filter(|k| !seen.contains(k)).collect();
        keys.sort();
        for k in keys {
            let Some(m) = block_map(doc, &k) else { continue };
            // Cheap test first: only deleted blocks can be in conflict.
            if !matches!(value(&m, "deleted"), LoroValue::String(_)) {
                continue;
            }
            let b = DocBlock::read(&k, &m);
            if b.state(false) == State::Conflict {
                conflicts_out.push(b);
            }
        }
        PageView { in_order, conflicts_out }
    }

    /// Ids of the blocks in conflict.
    pub fn conflict_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.in_order.iter().chain(&self.conflicts_out).filter(|b| b.deleted.is_some()).map(|b| b.id.clone()).collect();
        v.sort();
        v
    }
}
