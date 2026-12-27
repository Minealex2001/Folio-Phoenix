//! Merge an edit made on an old version of a block onto its current row.
//!
//! The editor keeps whole texts and the writer saves them a moment later. If another device changed the
//! row meanwhile, writing the whole text would undo what it wrote. So an edit travels with the version
//! it was made on (`base`), and what is saved is base→edit applied to the row as it is now: the document
//! then gets only what the person did. The open page uses the same functions to bring its own copy up
//! to date (`crates/app/src/live_merge.rs`), so both end with the same text.

use std::ops::Range;

use anyhow::Result;
use folio_core::Block;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::crdt::json::{self, Shape, Sync, id_of, ids_ok};
use crate::store::{BlockPatch, Store, block_seq, patch_is_empty, update_fields, update_text};
use crate::roles::Action;

/// A stretch of a text replaced by another (byte offsets in the old text, on character boundaries).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
}

/// Past this many differences a text counts as rewritten: one edit, whole.
const MAX_DIFF: usize = 400;

/// The edits, in order, that turn `old` into `new`.
pub fn text_edits(old: &str, new: &str) -> Vec<TextEdit> {
    if old == new {
        return Vec::new();
    }
    let mut pre = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(pre) || !new.is_char_boundary(pre) {
        pre -= 1;
    }
    let (o, n) = (&old[pre..], &new[pre..]);
    let mut suf = o.bytes().rev().zip(n.bytes().rev()).take_while(|(a, b)| a == b).count();
    while !o.is_char_boundary(o.len() - suf) || !n.is_char_boundary(n.len() - suf) {
        suf -= 1;
    }
    let (o, n) = (&o[..o.len() - suf], &n[..n.len() - suf]);
    let whole = || vec![TextEdit { range: pre..pre + o.len(), text: n.to_string() }];
    if o.is_empty() || n.is_empty() {
        return whole();
    }
    let a: Vec<(usize, char)> = o.char_indices().collect();
    let b: Vec<(usize, char)> = n.char_indices().collect();
    let Some(kept) = myers(&a, &b) else { return whole() };
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    let at_a = |i: usize| a.get(i).map_or(o.len(), |c| c.0);
    let at_b = |j: usize| b.get(j).map_or(n.len(), |c| c.0);
    for (x, y) in kept.into_iter().chain([(a.len(), b.len())]) {
        if x > i || y > j {
            out.push(TextEdit { range: pre + at_a(i)..pre + at_a(x), text: n[at_b(j)..at_b(y)].to_string() });
        }
        (i, j) = (x + 1, y + 1);
    }
    out
}

/// The characters both have, in order (Myers' shortest edit script); `None` if they differ too much.
fn myers(a: &[(usize, char)], b: &[(usize, char)]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = ((n + m) as usize).min(MAX_DIFF);
    let off = max as isize + 1;
    let mut v = vec![0isize; 2 * max + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=max as isize {
        trace.push(v.clone());
        for k in (-d..=d).step_by(2) {
            let at = (k + off) as usize;
            let mut x = if k == -d || (k != d && v[at - 1] < v[at + 1]) { v[at + 1] } else { v[at - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && y >= 0 && a[x as usize].1 == b[y as usize].1 {
                x += 1;
                y += 1;
            }
            v[at] = x;
            if x >= n && y >= m {
                let mut kept = Vec::new();
                let (mut x, mut y) = (n, m);
                for d in (0..=d).rev() {
                    let v = &trace[d as usize];
                    let k = x - y;
                    let at = (k + off) as usize;
                    let pk = if k == -d || (k != d && v[at - 1] < v[at + 1]) { k + 1 } else { k - 1 };
                    let px = v[(pk + off) as usize];
                    let py = px - pk;
                    while x > px && y > py && x > 0 && y > 0 {
                        x -= 1;
                        y -= 1;
                        kept.push((x as usize, y as usize));
                    }
                    if d > 0 {
                        (x, y) = (px, py);
                    }
                }
                kept.reverse();
                return Some(kept);
            }
        }
    }
    None
}

/// Where offset `at` of the old text is after `edits`. Text put exactly there goes after it, unless `after`.
pub fn map_offset(edits: &[TextEdit], at: usize, after: bool) -> usize {
    let mut shift = 0isize;
    for e in edits {
        if e.range.start > at || (e.range.start == at && e.range.is_empty() && !after) {
            break;
        }
        if e.range.end > at || (e.range.end == at && !e.range.is_empty() && !after && e.range.start < at) {
            // Inside what was replaced (or right at its end): the end of what is there now.
            let inside = if e.range.start == at && !after { 0 } else { e.text.len() };
            return (e.range.start as isize + shift) as usize + inside;
        }
        shift += e.text.len() as isize - e.range.len() as isize;
    }
    (at as isize + shift) as usize
}

/// What `theirs` and `ours` each did to `base`, both. Text put at one place by both: theirs, then ours.
pub fn merge_text(base: &str, theirs: &str, ours: &str) -> String {
    if ours == base || ours == theirs {
        return theirs.to_string();
    }
    if theirs == base {
        return ours.to_string();
    }
    let (t, mut o) = (text_edits(base, theirs), text_edits(base, ours));
    // The same replacement on both sides is one.
    o.retain(|e| e.range.is_empty() || !t.contains(e));
    let mut out = String::with_capacity(theirs.len() + ours.len().saturating_sub(base.len()));
    let mut cuts: Vec<usize> = t.iter().chain(&o).flat_map(|e| [e.range.start, e.range.end]).chain([0, base.len()]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    for (i, &at) in cuts.iter().enumerate() {
        for e in t.iter().chain(&o).filter(|e| e.range.start == at) {
            out.push_str(&e.text);
        }
        if let Some(&next) = cuts.get(i + 1) {
            let gone = t.iter().chain(&o).any(|e| e.range.start <= at && next <= e.range.end);
            if !gone {
                out.push_str(&base[at..next]);
            }
        }
    }
    out
}

/// [`merge_text`] for the text of a block of type `kind`: when it holds a JSON document (tasks, databases,
/// tables…), field by field and item by item; a value both changed is `ours`.
pub fn merge_block_text(kind: &str, base: &str, theirs: &str, ours: &str) -> String {
    if ours == base || ours == theirs {
        return theirs.to_string();
    }
    if theirs == base {
        return ours.to_string();
    }
    let Some(shape) = Shape::of(kind) else { return merge_text(base, theirs, ours) };
    let (Some(b), Some(t), Some(o)) = (json::parse_doc(base), json::parse_doc(theirs), json::parse_doc(ours)) else {
        return ours.to_string();
    };
    let mut clock = || Ok(String::new());
    let cx = Sync::new(shape, &t, 0, &mut clock);
    let mut path = Vec::new();
    match merge_value(&cx, &mut path, Some(&Value::Object(b)), Some(&Value::Object(t)), Some(&Value::Object(o))) {
        Some(v) => v.to_string(),
        None => ours.to_string(),
    }
}

/// The extra fields of a block, key by key; one both changed is `ours`.
pub fn merge_extra(base: &Map<String, Value>, theirs: &Map<String, Value>, ours: &Map<String, Value>) -> Map<String, Value> {
    merge_map(base, theirs, ours, &mut |_, b, t, o| if o == b { t.cloned() } else { o.cloned() })
}

type Pick<'a> = dyn FnMut(&str, Option<&Value>, Option<&Value>, Option<&Value>) -> Option<Value> + 'a;

fn merge_map(base: &Map<String, Value>, theirs: &Map<String, Value>, ours: &Map<String, Value>, pick: &mut Pick) -> Map<String, Value> {
    let mut out = Map::new();
    for k in theirs.keys().chain(ours.keys().filter(|k| !theirs.contains_key(*k))) {
        if let Some(v) = pick(k, base.get(k), theirs.get(k), ours.get(k)) {
            out.insert(k.clone(), v);
        }
    }
    out
}

fn merge_value(cx: &Sync, path: &mut Vec<String>, base: Option<&Value>, theirs: Option<&Value>, ours: Option<&Value>) -> Option<Value> {
    if ours == base || ours == theirs {
        return theirs.cloned();
    }
    if theirs == base {
        return ours.cloned();
    }
    match (base, theirs, ours) {
        (Some(Value::Object(b)), Some(Value::Object(t)), Some(Value::Object(o))) => Some(Value::Object(merge_map(b, t, o, &mut |k, b, t, o| {
            path.push(k.to_string());
            let v = merge_value(cx, path, b, t, o);
            path.pop();
            v
        }))),
        (Some(Value::Array(b)), Some(Value::Array(t)), Some(Value::Array(o))) if !b.is_empty() || !t.is_empty() => {
            if ids_ok(b) && ids_ok(t) && ids_ok(o) {
                path.push("*".into());
                let v = merge_items(cx, path, b, t, o);
                path.pop();
                Some(Value::Array(v))
            } else if b.len() == t.len() && t.len() == o.len() && b.iter().chain(t).chain(o).any(|v| v.is_array() || v.is_object()) || is_row(path, b, t, o) {
                path.push("*".into());
                let v = (0..b.len()).filter_map(|i| merge_value(cx, path, b.get(i), t.get(i), o.get(i))).collect();
                path.pop();
                Some(Value::Array(v))
            } else {
                ours.cloned()
            }
        }
        (Some(Value::String(b)), Some(Value::String(t)), Some(Value::String(o))) if cx.is_text(path) => Some(Value::String(merge_text(b, t, o))),
        // Removed on one side and changed on the other: what was changed stays.
        (_, Some(_), None) => theirs.cloned(),
        _ => ours.cloned(),
    }
}

/// The cells of a row of a table (a list inside a list).
fn is_row(path: &[String], b: &[Value], t: &[Value], o: &[Value]) -> bool {
    path.last().is_some_and(|p| p == "*") && b.len() == t.len() && t.len() == o.len()
}

/// Lists of items with an id: each item by its id, in our order if we changed it, else in theirs.
fn merge_items(cx: &Sync, path: &mut Vec<String>, b: &[Value], t: &[Value], o: &[Value]) -> Vec<Value> {
    let ids = |v: &[Value]| v.iter().map(|x| id_of(x).to_string()).collect::<Vec<_>>();
    let of = |v: &'_ [Value], id: &str| v.iter().position(|x| id_of(x) == id);
    let order = merge_order(&ids(b), &ids(t), &ids(o), |id| {
        // Deleted by one of the two: it goes, unless the other changed it.
        let (x, y) = (of(b, id).map(|i| &b[i]), of(t, id).map(|i| &t[i]).or_else(|| of(o, id).map(|i| &o[i])));
        x.is_some() && x == y
    });
    order
        .iter()
        .filter_map(|id| merge_value(cx, path, of(b, id).map(|i| &b[i]), of(t, id).map(|i| &t[i]), of(o, id).map(|i| &o[i])))
        .collect()
}

/// The order of a list two sides changed: ours if we moved something, else theirs; what only the other has
/// goes after the same neighbour it has there. `gone(id)`: an id that is missing on one side was
/// deleted there (and not just added on the other).
pub fn merge_order(base: &[String], theirs: &[String], ours: &[String], gone: impl Fn(&str) -> bool) -> Vec<String> {
    use std::collections::{HashMap, HashSet};
    let set = |v: &[String]| v.iter().cloned().collect::<HashSet<_>>();
    let (tb, to, bs) = (set(theirs), set(ours), set(base));
    let common: Vec<&String> = ours.iter().filter(|i| bs.contains(*i)).collect();
    let was: Vec<&String> = base.iter().filter(|i| to.contains(*i)).collect();
    let (lead, other, in_lead, in_other) = if common == was { (theirs, ours, &tb, &to) } else { (ours, theirs, &to, &tb) };
    let keep = |id: &String, elsewhere: &HashSet<String>| elsewhere.contains(id) || !bs.contains(id) || !gone(id);
    let mut out: Vec<String> = lead.iter().filter(|i| keep(i, in_other)).cloned().collect();
    // Runs of items only the other has, each after the nearest neighbour before it that is here.
    let mut after: HashMap<Option<String>, Vec<String>> = HashMap::new();
    let here = set(&out);
    let mut last: Option<String> = None;
    for id in other {
        if here.contains(id) {
            last = Some(id.clone());
        } else if !in_lead.contains(id) && keep(id, in_lead) {
            after.entry(last.clone()).or_default().push(id.clone());
        }
    }
    if !after.is_empty() {
        let mut v = after.remove(&None).unwrap_or_default();
        for id in out {
            let more = after.remove(&Some(id.clone()));
            v.push(id);
            v.extend(more.into_iter().flatten());
        }
        out = v;
    }
    out
}

/// A block two sides changed from `base`: text and fields each merged; a field both changed is `ours`.
pub fn merge_block(base: &Block, theirs: &Block, ours: &Block) -> Block {
    fn pick<T: PartialEq + Clone>(b: &T, t: &T, o: &T) -> T {
        if o == b { t.clone() } else { o.clone() }
    }
    Block {
        id: ours.id.clone(),
        kind: pick(&base.kind, &theirs.kind, &ours.kind),
        text: if theirs.kind == base.kind || base.text == theirs.text {
            merge_block_text(&theirs.kind, &base.text, &theirs.text, &ours.text)
        } else {
            pick(&base.text, &theirs.text, &ours.text)
        },
        depth: pick(&base.depth, &theirs.depth, &ours.depth),
        checked: pick(&base.checked, &theirs.checked, &ours.checked),
        extra: merge_extra(&base.extra, &theirs.extra, &ours.extra),
    }
}

impl Store {
    /// Like [`Store::update_block_text`] for a text edited from `base`: what others wrote in the block
    /// since `base` stays.
    pub fn edit_block_text(&mut self, page_id: &str, block_id: &str, base: &str, text: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row: Option<(i64, String, String)> = tx
            .prepare_cached("SELECT seq, kind, text FROM blocks WHERE page_id = ?1 AND id = ?2")?
            .query_row(params![page_id, block_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((seq, kind, now)) = row else { return Ok(false) };
        let synced = update_text(&tx, &actor, seq, page_id, block_id, &merge_block_text(&kind, base, &now, text))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(synced);
        Ok(true)
    }

    /// Like [`Store::update_block_fields`] for extra fields edited from `base`: the keys others changed
    /// since `base` stay.
    pub fn edit_block_fields(&mut self, page_id: &str, block_id: &str, base: &Map<String, Value>, patch: &BlockPatch) -> Result<bool> {
        self.require(Action::Edit)?;
        if patch_is_empty(patch) {
            return Ok(false);
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(seq) = block_seq(&tx, page_id, block_id)? else { return Ok(false) };
        let mut patch = patch.clone();
        if let Some(e) = &patch.extra {
            let now: Option<String> = tx.prepare_cached("SELECT extra FROM blocks WHERE seq = ?1")?.query_row([seq], |r| r.get(0))?;
            let now = now.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            patch.extra = Some(merge_extra(base, &now, e));
        }
        let synced = update_fields(&tx, &actor, seq, page_id, block_id, &patch)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(synced);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn apply(old: &str, edits: &[TextEdit]) -> String {
        let mut s = old.to_string();
        for e in edits.iter().rev() {
            s.replace_range(e.range.clone(), &e.text);
        }
        s
    }

    #[test]
    fn both_edits_stay() {
        assert_eq!(merge_text("hello world", "hello big world", "hello world!"), "hello big world!");
        assert_eq!(merge_text("abc", "", "abXc"), "X");
        assert_eq!(merge_text("", "one", "two"), "onetwo");
        assert_eq!(merge_text("uno dos", "uno **dos**", "uno dos tres"), "uno **dos** tres");
        assert_eq!(merge_text("a", "b", "b"), "b");
        assert_eq!(merge_text("año", "años", "¡año"), "¡años");
    }

    #[test]
    fn offsets_follow_the_text() {
        let e = text_edits("hello world", "hello big world!");
        assert_eq!(map_offset(&e, 5, false), 5);
        assert_eq!(map_offset(&e, 8, false), 12);
        assert_eq!(map_offset(&e, 11, false), 15);
        assert_eq!(map_offset(&e, 11, true), 16);
        let e = text_edits("abcdef", "af");
        assert_eq!((map_offset(&e, 3, false), map_offset(&e, 5, false), map_offset(&e, 6, false)), (1, 1, 2));
    }

    #[test]
    fn documents_merge_field_by_field() {
        let base = json!({"v":4,"title":"t","status":"todo","dueDate":"2026-12-20","subtasks":[{"id":"a","title":"A"},{"id":"b","title":"B"}]});
        let mut t = base.clone();
        t["title"] = json!("t!");
        t["dueDate"] = json!("2026-12-21");
        t["subtasks"][0]["title"] = json!("A1");
        t["subtasks"].as_array_mut().unwrap().push(json!({"id":"c","title":"C"}));
        let mut o = base.clone();
        o["title"] = json!("my t");
        o["status"] = json!("done");
        o["dueDate"] = json!("2026-12-22");
        o["subtasks"].as_array_mut().unwrap().remove(1);
        let m: Value = serde_json::from_str(&merge_block_text("task", &base.to_string(), &t.to_string(), &o.to_string())).unwrap();
        assert_eq!(m, json!({"v":4,"title":"my t!","status":"done","dueDate":"2026-12-22","subtasks":[{"id":"a","title":"A1"},{"id":"c","title":"C"}]}));
    }

    #[test]
    fn orders() {
        let v = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
        let m = |b: &str, t: &str, o: &str| merge_order(&v(b), &v(t), &v(o), |_| true).concat();
        assert_eq!(m("abc", "axbc", "abcy"), "axbcy");
        assert_eq!(m("abc", "acb", "xabc"), "xacb");
        assert_eq!(m("abc", "ac", "cab"), "ca");
        assert_eq!(m("abc", "abcz", "bca"), "bcza");
        assert_eq!(m("", "a", "b"), "ba");
    }

    fn word() -> impl Strategy<Value = String> {
        "[abñ🙂 ]{0,12}"
    }

    proptest! {
        #[test]
        fn edits_rebuild_the_text(a in word(), b in word()) {
            let e = text_edits(&a, &b);
            prop_assert_eq!(apply(&a, &e), b.clone());
            for i in (0..=a.len()).filter(|&i| a.is_char_boundary(i)) {
                for after in [false, true] {
                    prop_assert!(b.is_char_boundary(map_offset(&e, i, after)));
                }
            }
        }

        #[test]
        fn merging_loses_no_inserted_letter(base in word(), t in "[XY]{0,3}", o in "[PQ]{0,3}", i in 0usize..13, j in 0usize..13) {
            let put = |s: &str, at: usize, x: &str| {
                let at = s.char_indices().map(|c| c.0).chain([s.len()]).nth(at.min(s.chars().count())).unwrap();
                format!("{}{x}{}", &s[..at], &s[at..])
            };
            let (theirs, ours) = (put(&base, i, &t), put(&base, j, &o));
            let m = merge_text(&base, &theirs, &ours);
            prop_assert_eq!(m.chars().filter(|c| "XY".contains(*c)).collect::<String>(), t);
            prop_assert_eq!(m.chars().filter(|c| "PQ".contains(*c)).collect::<String>(), o);
            prop_assert_eq!(m.chars().filter(|c| !"XYPQ".contains(*c)).collect::<String>(), base.clone());
            prop_assert_eq!(merge_text(&base, &theirs, &base), theirs);
            prop_assert_eq!(merge_text(&base, &base, &ours), ours);
        }
    }
}
