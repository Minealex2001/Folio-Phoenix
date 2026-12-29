//! Any block inside a column.
//!
//! What is written in a column (text, headings, lists, code…) lives in the JSON of the columns block. Everything
//! else (a table, a chart, a canvas, a video, a toggle…) stays a block of the page, right after the columns and one
//! level deeper, and the column says where it goes with a small entry: `{"type":"block","ref":"<its id>"}`. So it is
//! the same block as outside, with its own document when synced, and it goes with the columns when they are moved,
//! copied or deleted, because it is under them.
//!
//! A block under the columns that nobody points at goes after the last one before it that is pointed at (a paragraph
//! written after a table is in the same column); with none before it, it is shown under the columns: nothing is
//! ever lost.
//!
//! Outside a page (a template, a file, the clipboard) the ids mean nothing: [`gather`] puts the blocks whole inside
//! the columns, and [`scatter`] takes them out again.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::Block;

pub const LIST: &str = "column_list";
/// The kind of the entry of a column that points at a block of the page.
pub const REF: &str = "block";
pub const REF_KEY: &str = "ref";

/// Kinds a column holds in its own text.
pub const WRITTEN: [&str; 12] = ["paragraph", "h1", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout", "code", "equation", "divider"];

/// The canonical spelling of the kinds the old app also wrote differently.
pub fn canonical(kind: &str) -> &str {
    match kind {
        "text" => "paragraph",
        "heading1" => "h1",
        "heading2" => "h2",
        "heading3" => "h3",
        "bulleted" => "bullet",
        "checkbox" => "todo",
        k => k,
    }
}

/// Whether a column holds blocks of this kind in its own text.
pub fn written(kind: &str) -> bool {
    WRITTEN.contains(&canonical(kind)) || kind == "image"
}

/// The id an inner block points at.
pub fn target(b: &Block) -> Option<&str> {
    of_ref(&b.kind, &b.extra)
}

pub fn of_ref<'a>(kind: &str, extra: &'a Map<String, Value>) -> Option<&'a str> {
    (kind == REF).then(|| extra.get(REF_KEY)?.as_str()).flatten()
}

/// The entry that points at the block `id`.
pub fn entry(id: &str) -> Block {
    Block { id: format!("col_{}", uuid::Uuid::new_v4()), kind: REF.into(), text: String::new(), depth: 0, checked: None, extra: Map::from_iter([(REF_KEY.to_string(), Value::from(id))]) }
}

fn inner(v: &mut Value) -> impl Iterator<Item = &mut Vec<Value>> {
    v.get_mut("columns").and_then(Value::as_array_mut).into_iter().flatten().filter_map(|c| c.get_mut("blocks")?.as_array_mut())
}

fn ref_of(b: &Value) -> Option<&str> {
    (b.get("type")?.as_str()? == REF).then(|| b.get(REF_KEY)?.as_str()).flatten()
}

/// The ids a columns block points at, column after column.
pub fn refs(text: &str) -> Vec<String> {
    if !text.contains("\"ref\"") {
        return Vec::new();
    }
    let Ok(mut v) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    inner(&mut v).flat_map(|l| l.iter()).filter_map(ref_of).map(str::to_string).collect()
}

/// `text` pointing at the ids `new` says (`None`: nothing changes).
pub fn remap(text: &str, new: &HashMap<String, String>) -> Option<String> {
    if !text.contains("\"ref\"") {
        return None;
    }
    let mut v = serde_json::from_str::<Value>(text).ok()?;
    let mut any = false;
    for b in inner(&mut v).flatten() {
        if let Some(to) = ref_of(b).and_then(|id| new.get(id)) {
            b[REF_KEY] = Value::from(to.clone());
            any = true;
        }
    }
    any.then(|| v.to_string())
}

/// What to do with an entry that points at a block.
pub enum Point {
    To(String),
    Gone,
}

/// `text` with the entries `say` has something to say about pointing elsewhere or gone (`None`: nothing changes). A
/// column left with nothing has an empty paragraph.
pub fn repoint(text: &str, mut say: impl FnMut(&str) -> Option<Point>) -> Option<String> {
    let mut v = serde_json::from_str::<Value>(text).ok()?;
    let mut any = false;
    for list in inner(&mut v) {
        let had = !list.is_empty();
        list.retain_mut(|b| match ref_of(b).map(&mut say) {
            Some(Some(Point::Gone)) => {
                any = true;
                false
            }
            Some(Some(Point::To(id))) => {
                b[REF_KEY] = Value::from(id);
                any = true;
                true
            }
            _ => true,
        });
        if had && list.is_empty() {
            list.push(blank());
        }
    }
    any.then(|| v.to_string())
}

fn blank() -> Value {
    serde_json::json!({ "id": format!("col_{}", uuid::Uuid::new_v4()), "type": "paragraph", "text": "" })
}

/// `text` with entries that point at `ids` in column `col`, before its entry `at`. A column that only had an empty
/// paragraph has them in its place.
pub fn put(text: &str, col: usize, at: usize, ids: &[String]) -> Option<String> {
    let mut v = serde_json::from_str::<Value>(text).ok()?;
    let list = v.get_mut("columns")?.get_mut(col)?.get_mut("blocks")?.as_array_mut()?;
    let empty = |b: &Value| b["type"].as_str().is_none_or(|k| canonical(k) == "paragraph") && b["text"].as_str().is_none_or(|t| t.trim().is_empty());
    let alone = list.len() == 1 && empty(&list[0]);
    if alone {
        list.clear();
    }
    let at = if alone { 0 } else { at.min(list.len()) };
    let new: Vec<Value> = ids.iter().map(|id| serde_json::to_value(entry(id)).unwrap_or(Value::Null)).collect();
    list.splice(at..at, new);
    Some(v.to_string())
}

/// `text` with the entry that points at `id` one place up or down in its column.
pub fn shift(text: &str, id: &str, up: bool) -> Option<String> {
    let mut v = serde_json::from_str::<Value>(text).ok()?;
    {
        let (list, i) = inner(&mut v).find_map(|l| l.iter().position(|b| ref_of(b) == Some(id)).map(|i| (l, i)))?;
        let j = if up { i.checked_sub(1)? } else { i + 1 };
        if j >= list.len() {
            return None;
        }
        list.swap(i, j);
    }
    Some(v.to_string())
}

/// What [`slots`] has to know of a block.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub kind: &'a str,
    pub id: &'a str,
    pub text: &'a str,
    pub depth: u32,
}

/// The place of a block inside columns: the columns block, and the block pointed at that it is, is under or follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub list: usize,
    pub lead: usize,
}

/// Where each block of a page is drawn: `None`, in the page itself.
pub fn slots<'a>(n: usize, at: impl Fn(usize) -> At<'a>) -> Vec<Option<Slot>> {
    struct Open {
        ix: usize,
        depth: u32,
        refs: HashSet<String>,
        lead: Option<usize>,
    }
    let mut out: Vec<Option<Slot>> = Vec::with_capacity(n);
    let mut open: Vec<Open> = Vec::new();
    for i in 0..n {
        let b = at(i);
        while open.last().is_some_and(|o| b.depth <= o.depth) {
            open.pop();
        }
        let mut slot = None;
        for o in open.iter_mut().rev() {
            if b.depth == o.depth + 1 && o.refs.contains(b.id) {
                o.lead = Some(i);
            }
            if let Some(lead) = o.lead {
                slot = Some(Slot { list: o.ix, lead });
                break;
            }
        }
        out.push(slot);
        if b.kind == LIST {
            let refs: HashSet<String> = refs(b.text).into_iter().collect();
            if !refs.is_empty() {
                open.push(Open { ix: i, depth: b.depth, refs, lead: None });
            }
        }
    }
    out
}

fn at_of(b: &Block) -> At<'_> {
    At { kind: &b.kind, id: &b.id, text: &b.text, depth: b.depth }
}

/// After a page of `n` blocks became one of `m`, the columns that point at a block that is no longer under them put
/// right: at the next one that was written after it, or at nothing. `(block, its text)`.
pub fn settle<'a>(n: usize, old: impl Fn(usize) -> At<'a>, m: usize, new: impl Fn(usize) -> At<'a>) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let holds = |b: &At| b.kind == LIST && !refs(b.text).is_empty();
    if !(0..n).any(|i| holds(&old(i))) {
        return out;
    }
    let was = slots(n, &old);
    for l in (0..n).filter(|&l| holds(&old(l))) {
        let Some(j) = (0..m).find(|&j| new(j).id == old(l).id && new(j).kind == LIST) else { continue };
        let depth = new(j).depth;
        let under: Vec<&str> = (j + 1..m).take_while(|&i| new(i).depth > depth).filter(|&i| new(i).depth == depth + 1).map(|i| new(i).id).collect();
        let now = refs(new(j).text);
        let mut runs: HashMap<&str, HashSet<&str>> = HashMap::new();
        for (i, s) in was.iter().enumerate() {
            if let Some(s) = s.filter(|s| s.list == l && old(i).depth == old(l).depth + 1) {
                runs.entry(old(s.lead).id).or_default().insert(old(i).id);
            }
        }
        let text = repoint(new(j).text, |id| {
            let run = runs.get(id)?;
            // (one of them that has an entry of its own is somewhere else)
            let first = under.iter().find(|u| run.contains(**u) && (**u == id || !now.iter().any(|r| r == **u)));
            match first {
                Some(f) if *f == id => None,
                Some(f) => Some(Point::To(f.to_string())),
                None => Some(Point::Gone),
            }
        });
        out.extend(text.map(|t| (j, t)));
    }
    out
}

/// [`settle`] with blocks.
pub fn settled(old: &[Block], new: &[Block]) -> Vec<(usize, String)> {
    settle(old.len(), |i| at_of(&old[i]), new.len(), |i| at_of(&new[i]))
}

pub fn slots_of(blocks: &[Block]) -> Vec<Option<Slot>> {
    slots(blocks.len(), |i| at_of(&blocks[i]))
}

/// Where the block `i` and all that goes with it end: `i + 1`, but for columns, that have blocks under them.
pub fn end(blocks: &[Block], i: usize) -> usize {
    if blocks[i].kind != LIST {
        return i + 1;
    }
    (i + 1..blocks.len()).find(|&k| blocks[k].depth <= blocks[i].depth).unwrap_or(blocks.len())
}

/// The outermost columns with `i` in them.
pub fn host(blocks: &[Block], slots: &[Option<Slot>], mut i: usize) -> Option<usize> {
    let mut out = None;
    while let Some(s) = slots[i] {
        out = Some(s.list);
        i = s.list;
    }
    debug_assert!(out.is_none_or(|l| blocks[l].kind == LIST));
    out
}

/// The blocks of a page with those of its columns whole inside them, at any level.
pub fn gather(blocks: Vec<Block>) -> Vec<Block> {
    if !blocks.iter().any(|b| b.kind == LIST && b.text.contains("\"ref\"")) {
        return blocks;
    }
    let slots = slots_of(&blocks);
    let mut blocks: Vec<Option<Block>> = blocks.into_iter().map(Some).collect();
    // From the last to the first, so the columns inside a column are whole before they are taken.
    for l in (0..blocks.len()).rev() {
        if !blocks[l].as_ref().is_some_and(|b| b.kind == LIST) {
            continue;
        }
        let mut runs: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, s) in slots.iter().enumerate() {
            if let Some(s) = s.filter(|s| s.list == l)
                && blocks[i].is_some()
                && let Some(lead) = blocks[s.lead].as_ref()
            {
                runs.entry(lead.id.clone()).or_default().push(i);
            }
        }
        if runs.is_empty() {
            continue;
        }
        let depth = blocks[l].as_ref().map_or(0, |b| b.depth) + 1;
        let Ok(mut v) = serde_json::from_str::<Value>(&blocks[l].as_ref().unwrap().text) else { continue };
        for list in inner(&mut v) {
            let mut new = Vec::with_capacity(list.len());
            for b in list.drain(..) {
                let Some(id) = ref_of(&b).map(str::to_string) else {
                    new.push(b);
                    continue;
                };
                for i in runs.remove(&id).unwrap_or_default() {
                    if let Some(mut m) = blocks[i].take() {
                        m.depth = m.depth.saturating_sub(depth);
                        new.push(serde_json::to_value(&m).unwrap_or(Value::Null));
                    }
                }
            }
            *list = new;
        }
        blocks[l].as_mut().unwrap().text = v.to_string();
    }
    blocks.into_iter().flatten().collect()
}

/// The blocks written inside columns that have to be blocks of the page, taken out, under their columns. Every block
/// taken out has a new id.
pub fn scatter(blocks: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        take_out(b, &mut out);
    }
    out
}

fn take_out(mut b: Block, out: &mut Vec<Block>) {
    if b.kind != LIST {
        return out.push(b);
    }
    let Ok(mut v) = serde_json::from_str::<Value>(&b.text) else { return out.push(b) };
    let mut under: Vec<Block> = Vec::new();
    for list in inner(&mut v) {
        let items: Vec<Block> = list.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect();
        if items.len() != list.len() {
            continue;
        }
        // A block and those deeper than it that follow go together.
        let mut groups: Vec<Vec<Block>> = Vec::new();
        for i in items {
            match groups.last_mut() {
                Some(g) if i.depth > g[0].depth => g.push(i),
                _ => groups.push(vec![i]),
            }
        }
        let stays = |g: &Vec<Block>| g.iter().all(|b| written(&b.kind) || b.kind == REF) && !(g.len() > 1 && g[0].kind == "callout");
        if groups.iter().all(stays) {
            continue;
        }
        let mut new = Vec::with_capacity(list.len());
        for g in groups {
            if stays(&g) {
                new.extend(g.iter().map(|b| serde_json::to_value(b).unwrap_or(Value::Null)));
                continue;
            }
            let base = g[0].depth;
            for (k, mut m) in g.into_iter().enumerate() {
                m.id = uuid::Uuid::new_v4().to_string();
                m.depth = m.depth - base + b.depth + 1;
                if k == 0 {
                    new.push(serde_json::to_value(entry(&m.id)).unwrap_or(Value::Null));
                }
                take_out(m, &mut under);
            }
        }
        *list = new;
    }
    if !under.is_empty() {
        b.text = v.to_string();
    }
    out.push(b);
    out.append(&mut under);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn b(id: &str, kind: &str, text: &str, depth: u32) -> Block {
        Block { id: id.into(), kind: kind.into(), text: text.into(), depth, checked: None, extra: Map::new() }
    }

    fn cols(lists: &[&[Value]]) -> String {
        json!({"v": 2, "columns": lists.iter().map(|l| json!({"width": 0.5, "blocks": l})).collect::<Vec<_>>()}).to_string()
    }

    fn page() -> Vec<Block> {
        let outer = cols(&[&[json!({"id": "i1", "type": "h2", "text": "Gastos"}), json!({"id": "i2", "type": "block", "ref": "t"})], &[json!({"id": "i3", "type": "block", "ref": "n"})]]);
        let nested = cols(&[&[json!({"id": "i4", "type": "block", "ref": "v"})], &[json!({"id": "i5", "type": "paragraph", "text": "x"})]]);
        vec![
            b("a", "paragraph", "antes", 0),
            b("c", LIST, &outer, 0),
            b("t", "database", "{}", 1),
            b("p", "paragraph", "después de la tabla", 1),
            b("n", LIST, &nested, 1),
            b("v", "toggle", "plegable", 2),
            b("w", "paragraph", "dentro", 3),
            b("z", "paragraph", "fin", 0),
        ]
    }

    #[test]
    fn every_block_knows_its_column() {
        let p = page();
        let s = slots_of(&p);
        let at = |i: usize| s[i].map(|s| (p[s.list].id.as_str(), p[s.lead].id.as_str()));
        assert_eq!((0..8).map(at).collect::<Vec<_>>(), [None, None, Some(("c", "t")), Some(("c", "t")), Some(("c", "n")), Some(("n", "v")), Some(("n", "v")), None]);
    }

    #[test]
    fn what_nobody_points_at_stays_in_the_page() {
        let mut p = page();
        p[1].text = cols(&[&[json!({"id": "i", "type": "block", "ref": "no está"})], &[]]);
        let s = slots_of(&p);
        assert!(s[2].is_none() && s[3].is_none() && s[4].is_none());
        assert_eq!(s[6], Some(Slot { list: 4, lead: 5 }));
    }

    #[test]
    fn whole_and_back() {
        let p = page();
        let whole = gather(p.clone());
        assert_eq!(whole.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["a", "c", "z"]);
        let v: Value = serde_json::from_str(&whole[1].text).unwrap();
        let kinds = |c: usize| v["columns"][c]["blocks"].as_array().unwrap().iter().map(|b| b["type"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!((kinds(0), kinds(1)), (vec!["h2".into(), "database".into(), "paragraph".into()], vec![LIST.to_string()]));
        assert_eq!(v["columns"][0]["width"], 0.5);

        let back = scatter(whole);
        // The paragraph after the table is plain text: it goes back to the column's own.
        assert_eq!(back.iter().map(|b| (b.kind.as_str(), b.depth)).collect::<Vec<_>>(), [("paragraph", 0), (LIST, 0), ("database", 1), (LIST, 1), ("toggle", 2), ("paragraph", 3), ("paragraph", 0)]);
        assert_eq!(refs(&back[1].text), [back[2].id.clone(), back[3].id.clone()]);
        assert_eq!(refs(&back[3].text), [back[4].id.clone()]);
        assert!(back[2].id != "t", "a copy has its own ids");
        assert_eq!(gather(back.clone()).len(), 3);
        assert_eq!(scatter(back.clone()), back, "nothing left to take out");
    }

    #[test]
    fn a_block_goes_in_moves_and_comes_out() {
        let text = cols(&[&[json!({"id": "i", "type": "paragraph", "text": " "})], &[json!({"id": "j", "type": "h2", "text": "x"})]]);
        let one = put(&text, 0, 5, &["t".into(), "u".into()]).unwrap();
        assert_eq!(refs(&one), ["t", "u"]);
        assert_eq!(serde_json::from_str::<Value>(&one).unwrap()["columns"][0]["blocks"].as_array().unwrap().len(), 2, "the empty line it had is gone");
        assert!(shift(&one, "t", true).is_none());
        assert_eq!(refs(&shift(&one, "t", false).unwrap()), ["u", "t"]);
        assert!(put(&text, 7, 0, &["t".into()]).is_none());
    }

    #[test]
    fn whole_columns_end_where_theirs_do() {
        let p = page();
        assert_eq!((end(&p, 0), end(&p, 1), end(&p, 4)), (1, 7, 7));
        let s = slots_of(&p);
        assert_eq!((host(&p, &s, 0), host(&p, &s, 2), host(&p, &s, 6)), (None, Some(1), Some(1)));
    }

    #[test]
    fn columns_are_right_after_a_change() {
        let old = page();
        assert!(settled(&old, &old).is_empty());
        // The first of the two of a column goes: the entry points at the other.
        let mut new = old.clone();
        new.remove(2);
        let s = settled(&old, &new);
        assert_eq!((s.len(), s[0].0, refs(&s[0].1)), (1, 1, vec!["p".into(), "n".into()]));
        // Both go: so does the entry.
        new.remove(2);
        assert_eq!(refs(&settled(&old, &new)[0].1), ["n"]);
        // Out of the columns: the same as gone.
        let mut out = old.clone();
        out[4].depth = 0;
        assert_eq!(refs(&settled(&old, &out)[0].1), ["t"]);
    }

    #[test]
    fn copies_point_at_their_own_blocks() {
        let p = page();
        let new = HashMap::from([("t".to_string(), "t2".to_string())]);
        assert_eq!(refs(&remap(&p[1].text, &new).unwrap()), ["t2", "n"]);
        assert!(remap(&p[4].text, &new).is_none());
    }

    #[test]
    fn lists_with_levels_stay_written() {
        let text = cols(&[&[json!({"id": "1", "type": "bullet", "text": "a"}), json!({"id": "2", "type": "bullet", "text": "b", "depth": 1})], &[]]);
        let one = vec![b("c", LIST, &text, 0)];
        assert_eq!(scatter(one.clone()), one);
        let text = cols(&[&[json!({"id": "1", "type": "callout", "text": "a"}), json!({"id": "2", "type": "bullet", "text": "b", "depth": 1})], &[]]);
        assert_eq!(scatter(vec![b("c", LIST, &text, 0)]).iter().map(|b| b.depth).collect::<Vec<_>>(), [0, 1, 2]);
    }
}
