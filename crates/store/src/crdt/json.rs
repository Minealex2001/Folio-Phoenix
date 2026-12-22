//! Block payloads that are JSON documents, as CRDT structure (Folio Cloud C1c).
//!
//! A JSON object maps to a `LoroMap` (one entry per key: per-key last writer wins), an array to
//! either a *collection* or a *positional list*, a string either to a value or to a `LoroText`.
//!
//! - **Collection** (arrays of objects that each carry a unique string `id`, at the paths a
//!   [`Shape`] declares): a `LoroMap` marked `"\0" = "coll"` with `"\0items"` (id → item map) and
//!   `"\0order"` (movable list of ids). Concurrent adds both survive, concurrent moves converge
//!   without duplicates, edits of different fields of one item merge. Deleting is soft: the id leaves
//!   the order, the item map stays with `"\0deleted"` (HLC), `"\0seen"` (fingerprint of the item as
//!   the deleter saw it) and `"\0prev"` (the id before it). A deleted item whose content no longer
//!   matches `seen` was edited where the deletion had not been seen: a conflict, shown until a person
//!   resolves it (same table and same `resolve_conflict` as blocks).
//! - **Positional list** (any other array): a `LoroMovableList`. Same length as before: each element
//!   is updated in place (`set`, or recursion into its container), so edits of two different cells
//!   of a table merge. Different length: the whole list is replaced by a new one (last writer wins
//!   for the whole array, never a mix that duplicates elements).
//! - **Text**: strings at the paths a [`Shape`] calls long text become `LoroText` (character merge);
//!   an existing `LoroText` stays text. Every other string is a plain value.
//! - **Opaque**: paths a [`Shape`] declares opaque (stroke points) are one plain value, whole.
//!
//! Keys starting with `"\0"` are this module's: a JSON document that uses such a key anywhere, or a
//! number that does not fit in an `i64` or `f64` exactly, is not converted (the block keeps it as raw
//! text, as before C1c).
//!
//! Reading builds every object with its keys sorted (fingerprints are the same on every device);
//! the text written back to a row takes its key order from the row it replaces (`order_like`).

use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow};
use loro::{Container, ContainerTrait, LoroMap, LoroMovableList, LoroText, LoroValue, UpdateOptions, ValueOrContainer};
use serde_json::{Map, Value};

use super::io;
use super::page::{json_to_loro, loro_to_json};
use super::values::{self, Dispute};

const MARK: &str = "\u{0}";
const ITEMS: &str = "\u{0}items";
const ORDER: &str = "\u{0}order";
const DELETED: &str = "\u{0}deleted";
const SEEN: &str = "\u{0}seen";
const PREV: &str = "\u{0}prev";
/// On collections that must not be left empty by a merge: the last local write left it empty on
/// purpose.
const EMPTY: &str = "\u{0}empty";

/// What a block kind's JSON looks like: which arrays are collections, which strings are long text,
/// which keys stay on each device. See the module comment of `crdt/mod.rs` for the table of kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Database,
    Canvas,
    Task,
    Kanban,
    Drive,
    Columns,
    Template,
    PageEmbed,
    Table,
    /// A structure read back without knowing its kind (the kind changed concurrently).
    Generic,
}

impl Shape {
    /// The shape of a block kind whose text is a JSON document; `None`: not structured.
    pub fn of(kind: &str) -> Option<Shape> {
        Some(match kind {
            "database" => Shape::Database,
            "canvas" => Shape::Canvas,
            "task" => Shape::Task,
            "kanban" => Shape::Kanban,
            "drive" => Shape::Drive,
            "column_list" => Shape::Columns,
            "template_button" => Shape::Template,
            "pageEmbed" => Shape::PageEmbed,
            "table" => Shape::Table,
            _ => return None,
        })
    }

    /// Prefix of the block's own document, for the kinds that get one (`db:<block>`, `canvas:<block>`).
    pub fn external(self) -> Option<&'static str> {
        match self {
            Shape::Database => Some("db"),
            Shape::Canvas => Some("canvas"),
            _ => None,
        }
    }

    fn collection(self, p: &[String]) -> bool {
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        match self {
            Shape::Database => matches!(p.as_slice(), ["properties"] | ["rows"] | ["views"]),
            Shape::Canvas => matches!(p.as_slice(), ["nodes"] | ["edges"] | ["strokes"] | ["groups"]),
            Shape::Task => matches!(p.as_slice(), ["subtasks"] | ["descriptionBlocks"]),
            Shape::Kanban => matches!(p.as_slice(), ["columns"]),
            Shape::Drive => matches!(p.as_slice(), ["folders"] | ["entries"]),
            Shape::Template => matches!(p.as_slice(), ["blocks"]),
            Shape::Columns => matches!(p.as_slice(), ["columns", "*", "blocks"]),
            Shape::PageEmbed | Shape::Table | Shape::Generic => false,
        }
    }

    fn opaque(self, p: &[String]) -> bool {
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        matches!(self, Shape::Canvas) && matches!(p.as_slice(), ["strokes", "*", "points"] | ["strokes", "*", "pressures"])
    }

    fn keep_one(self, p: &[String]) -> bool {
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        matches!(self, Shape::Database) && matches!(p.as_slice(), ["properties"] | ["views"])
    }

    /// Top-level keys that are this device's view state: never synced; the row keeps its own.
    pub fn local_keys(self) -> &'static [&'static str] {
        match self {
            Shape::Canvas => &["viewportX", "viewportY", "viewportScale"],
            Shape::Database => &["activeViewId"],
            _ => &[],
        }
    }
}

/// Is `v` a JSON document this module converts without losing anything?
pub(crate) fn convertible(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.as_i64().is_some() || (n.as_u64().is_none() && n.as_f64().is_some_and(f64::is_finite)),
        Value::Array(a) => a.iter().all(convertible),
        Value::Object(o) => o.iter().all(|(k, v)| !k.starts_with(MARK) && convertible(v)),
        _ => true,
    }
}

/// The JSON object a block text holds, if it is one this module converts.
pub(crate) fn parse_doc(text: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(o)) if o.values().all(convertible) && o.keys().all(|k| !k.starts_with(MARK)) => Some(o),
        _ => None,
    }
}

/// `o` without the keys that stay on each device.
pub(crate) fn strip_local(shape: Shape, mut o: Map<String, Value>) -> Map<String, Value> {
    for k in shape.local_keys() {
        o.shift_remove(*k);
    }
    o
}

// ------------------------------------------------------------------ paths

fn esc(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

fn unesc(s: &str) -> String {
    s.replace("~1", "/").replace("~0", "~")
}

/// A position inside the document: the pattern path (`*` for array elements, to ask the shape) and
/// the concrete path (keys, indices and item ids, to name a conflict).
#[derive(Default)]
struct Path {
    pat: Vec<String>,
    ptr: Vec<String>,
}

impl Path {
    fn push(&mut self, pat: &str, ptr: &str) {
        self.pat.push(pat.to_string());
        self.ptr.push(esc(ptr));
    }
    fn pop(&mut self) {
        self.pat.pop();
        self.ptr.pop();
    }
    fn ptr_with(&self, id: &str) -> String {
        let mut v = self.ptr.clone();
        v.push(esc(id));
        v.join("/")
    }
}

// ------------------------------------------------------------------ writing

/// What a sync needs besides the document.
pub(crate) struct Sync<'a> {
    shape: Shape,
    /// Database: ids of the properties of type text (their cells are long text), and of those whose
    /// cells are values two people may set at once (`values.rs`).
    text_props: HashSet<String>,
    value_props: HashSet<String>,
    /// Who writes (the entries of `values.rs` are per device).
    peer: u64,
    /// Inside a map made by this very write: nobody can have written in it at the same time.
    pub fresh: bool,
    hlc: &'a mut dyn FnMut() -> Result<String>,
    /// An item came back (with whatever dispute it had).
    pub revived: bool,
    /// Conflicting items settled by this write (deleted again, or edited and so kept).
    pub settled: Vec<String>,
}

impl<'a> Sync<'a> {
    pub fn new(shape: Shape, value: &Map<String, Value>, peer: u64, hlc: &'a mut dyn FnMut() -> Result<String>) -> Sync<'a> {
        let mut text_props = HashSet::new();
        let mut value_props = HashSet::new();
        if shape == Shape::Database {
            for p in value.get("properties").and_then(Value::as_array).into_iter().flatten() {
                let (Some(id), Some(t)) = (p.get("id").and_then(Value::as_str), p.get("type").and_then(Value::as_str)) else { continue };
                if t == "text" {
                    text_props.insert(id.to_string());
                } else if values::cell_type(t) {
                    value_props.insert(id.to_string());
                }
            }
        }
        Sync { shape, text_props, value_props, peer, fresh: false, hlc, revived: false, settled: Vec::new() }
    }

    /// The register the value at `p` belongs to (see `values.rs`).
    fn register(&self, p: &[String]) -> Option<String> {
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        match (self.shape, p.as_slice()) {
            (Shape::Database, ["rows", "*", "values", pid]) if self.value_props.contains(*pid) => Some(pid.to_string()),
            (Shape::Task, [k]) => values::of_task(k).map(String::from),
            (Shape::Task, ["subtasks", "*", k]) => values::of_subtask(k).map(String::from),
            _ => None,
        }
    }

    /// The registers of `touched` were written in `m`.
    fn note(&self, m: &LoroMap, touched: Vec<String>) -> Result<()> {
        for reg in touched {
            values::written(m, &reg, self.peer)?;
        }
        Ok(())
    }

    pub fn is_text(&self, p: &[String]) -> bool {
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        match self.shape {
            Shape::Database => matches!(p.as_slice(), ["rows", "*", "values", pid] if self.text_props.contains(*pid)),
            Shape::Canvas => matches!(p.as_slice(), ["nodes", "*", "text"] | ["nodes", "*", "folioBlockText"]),
            Shape::Task => matches!(
                p.as_slice(),
                ["title"] | ["description"] | ["blockedReason"] | ["subtasks", "*", "title"] | ["subtasks", "*", "description"] | ["descriptionBlocks", "*", "text"]
            ),
            Shape::Template => matches!(p.as_slice(), ["blocks", "*", "text"]),
            Shape::Columns => matches!(p.as_slice(), ["columns", "*", "blocks", "*", "text"]),
            _ => false,
        }
    }
}

/// Make the map `m` (a document root) say `new`. `old`: what the rows said before this write, when
/// it is known to match the document (unchanged parts are then not even looked at).
pub(crate) fn sync_root(m: &LoroMap, new: &Map<String, Value>, old: Option<&Map<String, Value>>, cx: &mut Sync) -> Result<()> {
    let mut path = Path::default();
    sync_object(m, new, old, cx, &mut path)
}

/// Apply what [`super::fast::diff`] found changed (`new`: the whole new value). Only valid when the
/// text before matched the document (as `old` for [`sync_root`]).
pub(crate) fn sync_changes(m: &LoroMap, new: &Map<String, Value>, changes: Vec<super::fast::Change>, cx: &mut Sync) -> Result<()> {
    use super::fast::Change;
    let mut path = Path::default();
    let mut touched: Vec<String> = Vec::new();
    for c in changes {
        let (k, list) = match c {
            Change::Key(k, old) => {
                if cx.shape.local_keys().contains(&k.as_str()) {
                    continue;
                }
                let Some(v) = new.get(&k) else { continue };
                path.push(&k, &k);
                sync_slot(&Slot::Key(m, &k), v, old.as_ref(), cx, &mut path)?;
                touched.extend(cx.register(&path.pat).filter(|r| !touched.contains(r)));
                path.pop();
                continue;
            }
            Change::Elems(k, list) => (k, list),
        };
        if cx.shape.local_keys().contains(&k.as_str()) {
            continue;
        }
        let Some(Value::Array(arr)) = new.get(&k) else { continue };
        path.push(&k, &k);
        match m.get(&k) {
            Some(ValueOrContainer::Container(Container::Map(cm))) if is_coll(&cm) && cx.shape.collection(&path.pat) => {
                let (items, _) = coll_parts(&cm)?;
                let mut irregular = false;
                for (i, before) in &list {
                    let x = &arr[*i];
                    let id = id_of(x);
                    match (as_map(items.get(id)), x.as_object()) {
                        (Some(im), Some(o)) if item_state(&im) == ItemState::Live => {
                            path.push("*", id);
                            sync_object(&im, o, before.as_object(), cx, &mut path)?;
                            path.pop();
                        }
                        _ => irregular = true,
                    }
                }
                if irregular {
                    // An item waiting as a conflict, or gone: the full comparison knows what to do.
                    sync_coll(&cm, arr, None, cx, &mut path)?;
                }
            }
            Some(ValueOrContainer::Container(Container::MovableList(l))) if l.len() == arr.len() && !cx.shape.collection(&path.pat) => {
                for (i, before) in &list {
                    path.push("*", &i.to_string());
                    sync_slot(&Slot::At(&l, *i), &arr[*i], Some(before), cx, &mut path)?;
                    path.pop();
                }
            }
            _ => {
                sync_slot(&Slot::Key(m, &k), &new[&k], None, cx, &mut path)?;
                touched.extend(cx.register(&path.pat).filter(|r| !touched.contains(r)));
            }
        }
        path.pop();
    }
    cx.note(m, touched)
}

/// Where a value goes: a key of a map, an element of a list, or the end of a list.
enum Slot<'a> {
    Key(&'a LoroMap, &'a str),
    At(&'a LoroMovableList, usize),
    Push(&'a LoroMovableList),
}

impl Slot<'_> {
    fn current(&self) -> Option<ValueOrContainer> {
        match self {
            Slot::Key(m, k) => m.get(k),
            Slot::At(l, i) => l.get(*i),
            Slot::Push(_) => None,
        }
    }
    fn put(&self, v: LoroValue) -> Result<()> {
        match self {
            Slot::Key(m, k) => m.insert(k, v)?,
            Slot::At(l, i) => l.set(*i, v)?,
            Slot::Push(l) => l.push(v)?,
        }
        Ok(())
    }
    fn put_container<C: ContainerTrait>(&self, c: C) -> Result<C> {
        Ok(match self {
            Slot::Key(m, k) => m.insert_container(k, c)?,
            Slot::At(l, i) => l.set_container(*i, c)?,
            Slot::Push(l) => l.push_container(c)?,
        })
    }
}

fn as_map(v: Option<ValueOrContainer>) -> Option<LoroMap> {
    match v {
        Some(ValueOrContainer::Container(Container::Map(m))) => Some(m),
        _ => None,
    }
}

fn mark_of(m: &LoroMap) -> Option<String> {
    match m.get(MARK) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

fn is_coll(m: &LoroMap) -> bool {
    mark_of(m).as_deref() == Some("coll")
}

fn sync_object(m: &LoroMap, new: &Map<String, Value>, old: Option<&Map<String, Value>>, cx: &mut Sync, path: &mut Path) -> Result<()> {
    let gone: Vec<String> = m.keys().filter(|k| !k.starts_with(MARK) && !new.contains_key(k.as_str())).map(|k| k.to_string()).collect();
    let mut touched: Vec<String> = Vec::new();
    let track = !cx.fresh;
    for k in gone {
        if track {
            path.push(&k, &k);
            touched.extend(cx.register(&path.pat).filter(|r| !touched.contains(r)));
            path.pop();
        }
        m.delete(&k)?;
    }
    let mut keys: Vec<&String> = new.keys().collect();
    keys.sort();
    let root = path.pat.is_empty();
    for k in keys {
        if root && cx.shape.local_keys().contains(&k.as_str()) {
            continue; // this device's view state: never in the document
        }
        let v = &new[k];
        let was = old.and_then(|o| o.get(k));
        if was == Some(v) && m.get(k).is_some() {
            continue;
        }
        path.push(k, k);
        let reg = if track { cx.register(&path.pat).filter(|r| !touched.contains(r)) } else { None };
        match reg {
            Some(reg) => {
                let same = matches!(m.get(k), Some(ValueOrContainer::Value(c)) if c == json_to_loro(v));
                if !same {
                    sync_slot(&Slot::Key(m, k), v, was, cx, path)?;
                    touched.push(reg);
                }
            }
            None => sync_slot(&Slot::Key(m, k), v, was, cx, path)?,
        }
        path.pop();
    }
    cx.note(m, touched)
}

/// [`sync_object`] for a map this write has just made.
fn fill_object(m: &LoroMap, new: &Map<String, Value>, cx: &mut Sync, path: &mut Path) -> Result<()> {
    let was = std::mem::replace(&mut cx.fresh, true);
    let r = sync_object(m, new, None, cx, path);
    cx.fresh = was;
    r
}

fn sync_slot(slot: &Slot, v: &Value, old: Option<&Value>, cx: &mut Sync, path: &mut Path) -> Result<()> {
    let cur = slot.current();
    // (a value two people may set at once is one value, whatever it is made of)
    if cx.shape.opaque(&path.pat) || cx.register(&path.pat).is_some() {
        return put_value(slot, cur, json_to_loro(v));
    }
    match v {
        Value::Object(o) => match as_map(cur).filter(|m| mark_of(m).is_none()) {
            Some(cm) => sync_object(&cm, o, old.and_then(Value::as_object), cx, path),
            None => {
                let cm = slot.put_container(LoroMap::new())?;
                fill_object(&cm, o, cx, path)
            }
        },
        Value::Array(a) => {
            let old_a = old.and_then(Value::as_array).map(Vec::as_slice);
            if cx.shape.collection(&path.pat) && ids_ok(a) {
                match as_map(cur).filter(is_coll) {
                    Some(cm) => sync_coll(&cm, a, old_a, cx, path),
                    None => {
                        let cm = slot.put_container(LoroMap::new())?;
                        new_coll(&cm)?;
                        sync_coll(&cm, a, None, cx, path)
                    }
                }
            } else {
                match cur {
                    Some(ValueOrContainer::Container(Container::MovableList(l))) if l.len() == a.len() => {
                        for (i, x) in a.iter().enumerate() {
                            let was = old_a.and_then(|o| o.get(i));
                            if was == Some(x) {
                                continue;
                            }
                            path.push("*", &i.to_string());
                            sync_slot(&Slot::At(&l, i), x, was, cx, path)?;
                            path.pop();
                        }
                        Ok(())
                    }
                    _ => {
                        let l = slot.put_container(LoroMovableList::new())?;
                        for (i, x) in a.iter().enumerate() {
                            path.push("*", &i.to_string());
                            sync_slot(&Slot::Push(&l), x, None, cx, path)?;
                            path.pop();
                        }
                        Ok(())
                    }
                }
            }
        }
        Value::String(s) => {
            let is_text_now = matches!(cur, Some(ValueOrContainer::Container(Container::Text(_))));
            if is_text_now || cx.is_text(&path.pat) {
                match cur {
                    Some(ValueOrContainer::Container(Container::Text(t))) => {
                        if t.to_string() != *s {
                            t.update(s, UpdateOptions::default()).map_err(|e| anyhow!("text update: {e:?}"))?;
                        }
                    }
                    _ => {
                        let t = slot.put_container(LoroText::new())?;
                        if !s.is_empty() {
                            t.insert(0, s)?;
                        }
                    }
                }
                Ok(())
            } else {
                put_value(slot, cur, json_to_loro(v))
            }
        }
        _ => put_value(slot, cur, json_to_loro(v)),
    }
}

fn put_value(slot: &Slot, cur: Option<ValueOrContainer>, v: LoroValue) -> Result<()> {
    if let Some(ValueOrContainer::Value(c)) = &cur {
        if *c == v {
            return Ok(());
        }
    }
    slot.put(v)
}

/// Every element an object with a string `id`, no id twice.
pub(crate) fn ids_ok(a: &[Value]) -> bool {
    let mut seen = HashSet::new();
    a.iter().all(|x| x.get("id").and_then(Value::as_str).is_some_and(|id| !id.is_empty() && seen.insert(id)))
}

pub(crate) fn id_of(x: &Value) -> &str {
    x.get("id").and_then(Value::as_str).unwrap_or("")
}

fn new_coll(cm: &LoroMap) -> Result<()> {
    cm.insert(MARK, "coll")?;
    cm.insert_container(ITEMS, LoroMap::new())?;
    cm.insert_container(ORDER, LoroMovableList::new())?;
    Ok(())
}

fn coll_parts(cm: &LoroMap) -> Result<(LoroMap, LoroMovableList)> {
    let items = as_map(cm.get(ITEMS)).ok_or_else(|| anyhow!("collection without items"))?;
    let order = match cm.get(ORDER) {
        Some(ValueOrContainer::Container(Container::MovableList(l))) => l,
        _ => return Err(anyhow!("collection without order")),
    };
    Ok((items, order))
}

fn order_ids(l: &LoroMovableList) -> Vec<String> {
    l.to_vec()
        .into_iter()
        .map(|v| match v {
            LoroValue::String(s) => s.to_string(),
            other => format!("{other:?}"),
        })
        .collect()
}

fn sync_coll(cm: &LoroMap, a: &[Value], old: Option<&[Value]>, cx: &mut Sync, path: &mut Path) -> Result<()> {
    let (items, order) = coll_parts(cm)?;
    let old_by_id: HashMap<&str, &Value> = old.map(|o| o.iter().map(|x| (id_of(x), x)).collect()).unwrap_or_default();
    let new_ids: Vec<&str> = a.iter().map(id_of).collect();
    let new_set: HashSet<&str> = new_ids.iter().copied().collect();
    let mut added: HashSet<String> = HashSet::new();
    path.push("*", "");
    for x in a {
        let id = id_of(x);
        let obj = x.as_object().expect("ids_ok checked objects");
        let was = old_by_id.get(id).copied();
        let item = as_map(items.get(id));
        if was == Some(x) && item.is_some() {
            continue;
        }
        path.ptr.pop();
        path.ptr.push(esc(id));
        match item {
            Some(im) => match item_state(&im) {
                ItemState::Live => sync_object(&im, obj, was.and_then(Value::as_object), cx, path)?,
                ItemState::Conflict => {
                    // Shown as it is and written back unchanged: still waiting for a person.
                    if read_item(&im) != *obj {
                        sync_object(&im, obj, None, cx, path)?;
                        undelete(&im)?;
                        cx.settled.push(path.ptr.join("/"));
                        added.insert(id.to_string());
                    }
                }
                ItemState::Gone => {
                    sync_object(&im, obj, None, cx, path)?;
                    undelete(&im)?;
                    cx.revived = true;
                    added.insert(id.to_string());
                }
            },
            None => {
                let im = items.insert_container(id, LoroMap::new())?;
                fill_object(&im, obj, cx, path)?;
                added.insert(id.to_string());
            }
        }
    }
    path.pop();
    // Removed: what the rows had (or, not knowing them, what the document shows) and the new text lacks.
    let removed: Vec<String> = match old {
        Some(o) => o.iter().map(id_of).filter(|id| !new_set.contains(id)).map(String::from).collect(),
        None => {
            let mut v: Vec<String> = order_ids(&order).into_iter().filter(|id| !new_set.contains(id.as_str())).collect();
            for k in items.keys() {
                if !new_set.contains(k.as_str()) && !v.iter().any(|x| x == k.as_str()) {
                    v.push(k.to_string());
                }
            }
            v
        }
    };
    let mut order_changed = !added.is_empty() || old.is_none_or(|o| o.iter().map(id_of).ne(new_ids.iter().copied()));
    for id in removed {
        let Some(im) = as_map(items.get(&id)) else { continue };
        match item_state(&im) {
            ItemState::Live => {
                soft_delete(&order, &im, &id, &(cx.hlc)()?)?;
                order_changed = true;
            }
            ItemState::Conflict => {
                soft_delete(&order, &im, &id, &(cx.hlc)()?)?;
                cx.settled.push(path.ptr_with(&id));
            }
            ItemState::Gone => {}
        }
    }
    if order_changed {
        let in_order: HashSet<String> = order_ids(&order).into_iter().collect();
        // Items waiting as conflicts outside the order join it where the text has them (a person
        // moved one; it stays a conflict, as a moved block does).
        let joins = |id: &str| in_order.contains(id) || added.contains(id) || as_map(items.get(id)).is_some_and(|im| item_state(&im) == ItemState::Conflict);
        let target: Vec<String> = new_ids.iter().filter(|id| joins(id)).map(|s| s.to_string()).collect();
        reconcile_list(&order, &target)?;
    }
    if cx.shape.keep_one(&path.pat) {
        let empty = a.is_empty();
        if !matches!(cm.get(EMPTY), Some(ValueOrContainer::Value(LoroValue::Bool(b))) if b == empty) {
            cm.insert(EMPTY, empty)?;
        }
    }
    Ok(())
}

/// Make `list` list `target` (ids not in `target` stay where they are), with the fewest moves; see
/// `page::reconcile_order`.
pub(crate) fn reconcile_list(list: &LoroMovableList, target: &[String]) -> Result<()> {
    let mut cur = order_ids(list);
    let mut seen = HashSet::new();
    let dups: Vec<usize> = cur.iter().enumerate().filter(|(_, id)| !seen.insert((*id).clone())).map(|(i, _)| i).collect();
    for &i in dups.iter().rev() {
        list.delete(i, 1)?;
        cur.remove(i);
    }
    if cur == target {
        return Ok(());
    }
    let pos: HashMap<&str, usize> = target.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let keep: HashSet<String> = {
        let seq: Vec<(usize, &String)> = cur.iter().filter_map(|id| pos.get(id.as_str()).map(|&p| (p, id))).collect();
        super::page::lis(&seq.iter().map(|(p, _)| *p).collect::<Vec<_>>()).into_iter().map(|i| seq[i].1.clone()).collect()
    };
    let mut at: HashMap<String, usize> = cur.iter().enumerate().map(|(i, s)| (s.clone(), i)).collect();
    let reindex = |cur: &Vec<String>, at: &mut HashMap<String, usize>, from: usize| {
        for (i, s) in cur.iter().enumerate().skip(from) {
            at.insert(s.clone(), i);
        }
    };
    for (ti, id) in target.iter().enumerate() {
        if keep.contains(id) {
            continue;
        }
        let dest = if ti == 0 { 0 } else { at.get(&target[ti - 1]).map_or(0, |i| i + 1) };
        match at.get(id).copied() {
            Some(j) => {
                let to = if j < dest { dest - 1 } else { dest };
                if j != to {
                    list.mov(j, to)?;
                    let v = cur.remove(j);
                    cur.insert(to, v);
                    reindex(&cur, &mut at, j.min(to));
                }
            }
            None => {
                list.insert(dest, id.as_str())?;
                cur.insert(dest, id.clone());
                reindex(&cur, &mut at, dest);
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemState {
    Live,
    Conflict,
    Gone,
}

fn str_at(m: &LoroMap, k: &str) -> Option<String> {
    match m.get(k) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

fn item_state(im: &LoroMap) -> ItemState {
    if str_at(im, DELETED).is_none() {
        return ItemState::Live;
    }
    let fp = fingerprint(&read_item(im));
    if str_at(im, SEEN).as_deref() == Some(fp.as_str()) { ItemState::Gone } else { ItemState::Conflict }
}

/// The item as JSON (keys sorted, nested collections as the document shows them), the same on
/// every device whatever the kind.
fn read_item(im: &LoroMap) -> Map<String, Value> {
    Read::new(Shape::Generic).object(im)
}

fn fingerprint(o: &Map<String, Value>) -> String {
    io::hash_hex(&Value::Object(o.clone()).to_string())
}

fn soft_delete(order: &LoroMovableList, im: &LoroMap, id: &str, hlc: &str) -> Result<()> {
    let ids = order_ids(order);
    let mut prev: Option<String> = None;
    let mut first = true;
    for (i, x) in ids.iter().enumerate().rev() {
        if x == id {
            if first {
                prev = ids[..i].iter().rev().find(|p| *p != id).cloned();
                first = false;
            }
            order.delete(i, 1)?;
        }
    }
    let fp = fingerprint(&read_item(im));
    im.insert(DELETED, hlc)?;
    im.insert(SEEN, fp)?;
    match prev.or_else(|| str_at(im, PREV)) {
        Some(p) => im.insert(PREV, p)?,
        None => im.insert(PREV, LoroValue::Null)?,
    }
    Ok(())
}

fn undelete(im: &LoroMap) -> Result<()> {
    im.insert(DELETED, LoroValue::Null)?;
    im.insert(SEEN, LoroValue::Null)?;
    Ok(())
}

// ------------------------------------------------------------------ reading

/// An item in conflict: its path and the device that deleted it.
pub(crate) type Contested = (String, Option<u64>);

/// A document read back as JSON.
pub(crate) struct ReadOut {
    pub value: Map<String, Value>,
    /// Items in conflict (paths, see [`Path`]).
    pub conflicts: Vec<Contested>,
    /// Fields with several values (`values.rs`).
    pub disputes: Vec<Dispute>,
}

struct Read {
    shape: Shape,
    path: Path,
    conflicts: Vec<Contested>,
    disputes: Vec<Dispute>,
    /// Deleted (not conflicting) item ids, by collection pattern path.
    gone: HashMap<String, HashSet<String>>,
}

impl Read {
    fn new(shape: Shape) -> Read {
        Read { shape, path: Path::default(), conflicts: Vec::new(), disputes: Vec::new(), gone: HashMap::new() }
    }

    fn object(&mut self, m: &LoroMap) -> Map<String, Value> {
        let mut marks = false;
        let mut keys: Vec<String> = m
            .keys()
            .filter(|k| {
                let mark = k.starts_with(MARK);
                marks |= mark;
                !mark
            })
            .map(|k| k.to_string())
            .collect();
        if marks {
            self.disputes.extend(values::disputes(m, &self.path.ptr.join("/")));
        }
        keys.sort();
        let mut out = Map::new();
        for k in keys {
            self.path.push(&k, &k);
            let v = match m.get(&k) {
                Some(x) => self.any(x),
                None => Value::Null,
            };
            self.path.pop();
            out.insert(k, v);
        }
        out
    }

    fn any(&mut self, x: ValueOrContainer) -> Value {
        match x {
            ValueOrContainer::Value(v) => loro_to_json(&v),
            ValueOrContainer::Container(Container::Map(m)) => {
                if is_coll(&m) {
                    Value::Array(self.coll(&m))
                } else {
                    Value::Object(self.object(&m))
                }
            }
            ValueOrContainer::Container(Container::MovableList(l)) => {
                let mut out = Vec::with_capacity(l.len());
                for i in 0..l.len() {
                    self.path.push("*", &i.to_string());
                    out.push(l.get(i).map_or(Value::Null, |x| self.any(x)));
                    self.path.pop();
                }
                Value::Array(out)
            }
            ValueOrContainer::Container(Container::List(l)) => Value::Array(l.to_vec().iter().map(loro_to_json).collect()),
            ValueOrContainer::Container(Container::Text(t)) => Value::String(t.to_string()),
            ValueOrContainer::Container(_) => Value::Null,
        }
    }

    fn coll(&mut self, cm: &LoroMap) -> Vec<Value> {
        let Ok((items, order)) = coll_parts(cm) else { return Vec::new() };
        let mut out: Vec<(String, Value)> = Vec::new();
        let mut seen = HashSet::new();
        let mut gone: Vec<(String, String)> = Vec::new(); // (deleted stamp, id)
        let mut conflicts_out: Vec<(String, Option<String>, Value)> = Vec::new();
        let pat = self.path.pat.join("/");
        for id in order_ids(&order) {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(im) = as_map(items.get(&id)) else { continue };
            match item_state(&im) {
                ItemState::Live => out.push((id.clone(), self.item(&im, &id))),
                ItemState::Conflict => {
                    self.conflicts.push((self.path.ptr_with(&id), im.get_last_editor(DELETED)));
                    out.push((id.clone(), self.item(&im, &id)));
                }
                ItemState::Gone => gone.push((str_at(&im, DELETED).unwrap_or_default(), id.clone())),
            }
        }
        let mut rest: Vec<String> = items.keys().map(|k| k.to_string()).filter(|k| !seen.contains(k)).collect();
        rest.sort();
        for id in rest {
            let Some(im) = as_map(items.get(&id)) else { continue };
            match item_state(&im) {
                ItemState::Conflict => {
                    self.conflicts.push((self.path.ptr_with(&id), im.get_last_editor(DELETED)));
                    let v = self.item(&im, &id);
                    conflicts_out.push((id.clone(), str_at(&im, PREV), v));
                }
                _ => gone.push((str_at(&im, DELETED).unwrap_or_default(), id.clone())),
            }
        }
        // Conflicts outside the order: after the item that was before them (top if none, end if gone).
        for (id, prev, v) in conflicts_out {
            let at = match prev {
                None => 0,
                Some(p) => out.iter().position(|(x, _)| *x == p).map_or(out.len(), |i| i + 1),
            };
            out.insert(at, (id, v));
        }
        // A collection that must not be empty, emptied by a merge (no one asked for it): the item
        // deleted last comes back.
        if out.is_empty() && self.shape.keep_one(&self.path.pat) && !matches!(cm.get(EMPTY), Some(ValueOrContainer::Value(LoroValue::Bool(true)))) {
            if let Some((_, id)) = gone.iter().max().cloned() {
                if let Some(im) = as_map(items.get(&id)) {
                    out.push((id.clone(), self.item(&im, &id)));
                    gone.retain(|(_, g)| *g != id);
                }
            }
        }
        let set = self.gone.entry(pat).or_default();
        set.extend(gone.into_iter().map(|(_, id)| id));
        out.into_iter().map(|(_, v)| v).collect()
    }

    fn item(&mut self, im: &LoroMap, id: &str) -> Value {
        self.path.push("*", id);
        let o = self.object(im);
        self.path.pop();
        Value::Object(o)
    }
}

/// Read a document root (`page` block `json` map, or the root map of a block's own document).
pub(crate) fn read_root(m: &LoroMap, shape: Shape) -> ReadOut {
    let mut rx = Read::new(shape);
    let mut value = rx.object(m);
    fixup(shape, &mut value, &rx.gone);
    rx.conflicts.sort();
    let mut disputes = rx.disputes;
    if shape == Shape::Database {
        // A cell of a column that is gone, or that is of another type now.
        let live: HashSet<&str> = value
            .get("properties")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|p| p.get("type").and_then(Value::as_str).is_some_and(values::cell_type))
            .map(id_of)
            .collect();
        disputes.retain(|d| live.contains(d.reg.as_str()));
    }
    disputes.sort_by(|a, b| (&a.at, &a.reg).cmp(&(&b.at, &b.reg)));
    ReadOut { value, conflicts: rx.conflicts, disputes }
}

/// Settle the field `reg` of the map at `at` with `side` (see `values.rs`). Returns false if it is not there.
pub(crate) fn choose(root: &LoroMap, at: &str, reg: &str, side: &values::Side, peer: u64) -> Result<bool> {
    let Some(m) = walk(root, at.split('/').filter(|_| !at.is_empty()).map(unesc)).and_then(|x| as_map(Some(x))) else { return Ok(false) };
    values::choose(&m, reg, side, peer)?;
    Ok(true)
}

/// What is at a concrete path of the document.
fn walk(root: &LoroMap, segs: impl Iterator<Item = String>) -> Option<ValueOrContainer> {
    let mut cur = ValueOrContainer::Container(Container::Map(root.clone()));
    for s in segs {
        cur = match cur {
            ValueOrContainer::Container(Container::Map(m)) if is_coll(&m) => coll_parts(&m).ok()?.0.get(&s)?,
            ValueOrContainer::Container(Container::Map(m)) => m.get(&s)?,
            ValueOrContainer::Container(Container::MovableList(l)) => l.get(s.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// References left dangling by a merge: what the text shows must still be a canvas the app draws.
/// Edges to a node deleted elsewhere are not shown (they stay in the document; the next local write
/// deletes them, as the app does when it deletes a node), nor are deleted nodes in a group's or a
/// frame's list of children. Only ids of items deleted in the document count: a reference to an id
/// the document never had is the app's own data and is left as it is.
fn fixup(shape: Shape, v: &mut Map<String, Value>, gone: &HashMap<String, HashSet<String>>) {
    if shape != Shape::Canvas {
        return;
    }
    let Some(dead) = gone.get("nodes").filter(|s| !s.is_empty()) else { return };
    let is_dead = |x: &Value| x.as_str().is_some_and(|s| dead.contains(s));
    if let Some(Value::Array(edges)) = v.get_mut("edges") {
        edges.retain(|e| !(e.get("fromNodeId").is_some_and(is_dead) || e.get("toNodeId").is_some_and(is_dead)));
    }
    if let Some(Value::Array(groups)) = v.get_mut("groups") {
        for g in groups {
            if let Some(Value::Array(kids)) = g.get_mut("childNodeIds") {
                kids.retain(|k| !is_dead(k));
            }
        }
    }
    if let Some(Value::Array(nodes)) = v.get_mut("nodes") {
        for n in nodes {
            if let Some(Value::Array(kids)) = n.get_mut("frameChildIds") {
                kids.retain(|k| !is_dead(k));
            }
        }
    }
}

// ------------------------------------------------------------------ resolving

/// Settle the conflicting item at `ptr` (from [`ReadOut::conflicts`]): keep it (back in its
/// collection, after the item that was before it) or delete it after all. Returns false if there is
/// no such item.
pub(crate) fn resolve(root: &LoroMap, ptr: &str, keep: bool, hlc: &str) -> Result<bool> {
    let segs: Vec<String> = ptr.split('/').map(unesc).collect();
    let Some((id, above)) = segs.split_last() else { return Ok(false) };
    let Some(cm) = walk(root, above.iter().cloned()).and_then(|x| as_map(Some(x))).filter(is_coll) else { return Ok(false) };
    let (items, order) = coll_parts(&cm)?;
    let Some(im) = as_map(items.get(id)) else { return Ok(false) };
    if item_state(&im) != ItemState::Conflict {
        return Ok(false);
    }
    if keep {
        undelete(&im)?;
        let ids = order_ids(&order);
        if !ids.iter().any(|x| x == id) {
            let at = match str_at(&im, PREV) {
                None => 0,
                Some(p) => ids.iter().position(|x| *x == p).map_or(ids.len(), |i| i + 1),
            };
            order.insert(at, id.as_str())?;
        }
    } else {
        soft_delete(&order, &im, id, hlc)?;
    }
    Ok(true)
}

// ------------------------------------------------------------------ text

/// `v` with its keys (and the items of its collections) in the order `tpl` has them; new keys and
/// items keep their place after those.
pub(crate) fn order_like(v: Value, tpl: &Value) -> Value {
    match (v, tpl) {
        (Value::Object(mut o), Value::Object(t)) => {
            let mut out = Map::new();
            for (k, tv) in t {
                if let Some(x) = o.shift_remove(k) {
                    out.insert(k.clone(), order_like(x, tv));
                }
            }
            for (k, x) in o {
                out.insert(k, x);
            }
            Value::Object(out)
        }
        (Value::Array(a), Value::Array(t)) => {
            let by_id: HashMap<&str, &Value> = t.iter().filter_map(|x| x.get("id").and_then(Value::as_str).map(|id| (id, x))).collect();
            Value::Array(
                a.into_iter()
                    .enumerate()
                    .map(|(i, x)| {
                        let tx = x.get("id").and_then(Value::as_str).and_then(|id| by_id.get(id).copied()).or_else(|| t.get(i));
                        match tx {
                            Some(tx) => order_like(x, tx),
                            None => x,
                        }
                    })
                    .collect(),
            )
        }
        (v, _) => v,
    }
}

/// The text a row shows for a structured value: the device's own view keys taken from `row` (its
/// current text), keys in the row's order.
pub(crate) fn to_text(shape: Shape, value: &Map<String, Value>, row: Option<&str>) -> String {
    let row_v: Option<Value> = row.and_then(|r| serde_json::from_str(r).ok());
    let mut o = value.clone();
    if let Some(Value::Object(r)) = &row_v {
        for k in shape.local_keys() {
            if let Some(x) = r.get(*k) {
                o.insert((*k).to_string(), x.clone());
            }
        }
    }
    let v = match &row_v {
        Some(t) => order_like(Value::Object(o), t),
        None => Value::Object(o),
    };
    v.to_string()
}

/// Does the row text `view` say what `value` holds (the device's own view keys aside)?
pub(crate) fn same(shape: Shape, view: &str, value: &Map<String, Value>) -> bool {
    match serde_json::from_str::<Value>(view) {
        Ok(Value::Object(o)) => strip_local(shape, o) == *value,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loro::LoroDoc;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn write(doc: &LoroDoc, shape: Shape, v: &Value) {
        let o = obj(v.clone());
        let mut n = 0;
        let mut h = || -> Result<String> {
            n += 1;
            Ok(format!("{n:020}"))
        };
        let mut cx = Sync::new(shape, &o, 1, &mut h);
        sync_root(&doc.get_map("root"), &o, None, &mut cx).unwrap();
        doc.commit();
    }

    fn read(doc: &LoroDoc, shape: Shape) -> Value {
        Value::Object(read_root(&doc.get_map("root"), shape).value)
    }

    #[test]
    fn values_round_trip() {
        let d = LoroDoc::new();
        let v = json!({"properties":[{"id":"p","name":"N","type":"text"}],"rows":[{"id":"r1","values":{"p":"hola"}},{"id":"r2","values":{"p":"x","n":1.5}}],"views":[{"id":"v","type":"table","sorts":[{"propertyId":"p","desc":true}]}],"extra":{"a":[1,2,[3]],"b":null}});
        write(&d, Shape::Database, &v);
        assert_eq!(read(&d, Shape::Database), v);
        let v2 = json!({"properties":[{"id":"p","name":"N2","type":"text"}],"rows":[{"id":"r2","values":{"p":"y","n":1.5}}],"views":[{"id":"v","type":"table","sorts":[]}],"extra":{"a":[1,2],"c":true}});
        write(&d, Shape::Database, &v2);
        assert_eq!(read(&d, Shape::Database), v2);
    }

    #[test]
    fn order_like_keeps_the_row_order() {
        let tpl = json!({"z":1,"a":{"y":1,"b":2},"rows":[{"id":"x","k":1,"a":2}]});
        let v = json!({"a":{"b":3,"y":1},"new":1,"rows":[{"a":2,"id":"x","k":1}],"z":2});
        let out = order_like(v, &tpl).to_string();
        assert_eq!(out, r#"{"z":2,"a":{"y":1,"b":3},"rows":[{"id":"x","k":1,"a":2}],"new":1}"#);
    }
}
