use crate::model::*;
use crate::tree_fix;
use loro::{
    ExpandType, ExportMode, LoroDoc, LoroMap, LoroMovableList, LoroText, LoroValue, StyleConfig, StyleConfigMap,
    TextDelta, TreeID, TreeParentId, UndoManager, ValueOrContainer, VersionVector,
};
use std::collections::BTreeMap;

fn styles() -> StyleConfigMap {
    let mut m = StyleConfigMap::new();
    for k in ["link", "mention", "highlight"] {
        m.insert(k.into(), StyleConfig { expand: ExpandType::None });
    }
    for k in ["bold", "italic"] {
        m.insert(k.into(), StyleConfig { expand: ExpandType::After });
    }
    m
}

pub struct LoroPage {
    doc: LoroDoc,
    undo: Option<UndoManager>,
}

fn s(v: Option<ValueOrContainer>) -> String {
    match v.map(|v| v.get_deep_value()) {
        Some(LoroValue::String(x)) => x.to_string(),
        _ => String::new(),
    }
}

impl LoroPage {
    fn blocks(&self) -> LoroMap {
        self.doc.get_map("blocks")
    }
    fn order(&self) -> LoroMovableList {
        self.doc.get_movable_list("order")
    }
    fn block(&self, idx: usize) -> LoroMap {
        let id = self.block_id(idx);
        self.blocks().get(&id.to_string()).unwrap().into_container().unwrap().into_map().unwrap()
    }
    fn text_of(&self, idx: usize) -> LoroText {
        self.block(idx).get("text").unwrap().into_container().unwrap().into_text().unwrap()
    }
    fn open(doc: LoroDoc, peer: u64) -> Self {
        doc.set_peer_id(peer).unwrap();
        doc.config_text_style(styles());
        LoroPage { doc, undo: None }
    }
}

fn marks_of(t: &LoroText) -> Vec<Mark> {
    let mut out: Vec<Mark> = vec![];
    let mut pos = 0;
    for d in t.to_delta() {
        if let TextDelta::Insert { insert, attributes } = d {
            let n = insert.chars().count();
            if let Some(attrs) = attributes {
                for (k, v) in attrs {
                    let val = match v {
                        LoroValue::String(x) => x.to_string(),
                        other => format!("{other:?}"),
                    };
                    if let Some(l) = out.iter_mut().find(|m| m.key == k && m.val == val && m.end == pos) {
                        l.end = pos + n;
                    } else {
                        out.push(Mark { start: pos, end: pos + n, key: k, val });
                    }
                }
            }
            pos += n;
        }
    }
    out.sort();
    out
}

impl PageDoc for LoroPage {
    const NAME: &'static str = "Loro";
    fn new(peer: u64) -> Self {
        Self::open(LoroDoc::new(), peer)
    }
    fn load(bytes: &[u8], peer: u64) -> Self {
        let doc = LoroDoc::new();
        doc.import(bytes).unwrap();
        Self::open(doc, peer)
    }
    fn snapshot(&self) -> Vec<u8> {
        self.doc.export(ExportMode::Snapshot).unwrap()
    }
    fn compact(&self) -> Option<Vec<u8>> {
        // Historial poco profundo: solo el estado actual y lo mínimo para seguir editando.
        self.doc.export(ExportMode::shallow_snapshot(&self.doc.state_frontiers())).ok()
    }
    fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }
    fn updates_since(&self, v: &[u8]) -> Vec<u8> {
        let vv = VersionVector::decode(v).unwrap();
        self.doc.export(ExportMode::updates_owned(vv)).unwrap()
    }
    fn apply(&mut self, upd: &[u8]) {
        self.doc.import(upd).unwrap();
    }
    fn len(&self) -> usize {
        self.order().len()
    }
    fn block_id(&self, idx: usize) -> u64 {
        match self.order().get(idx).unwrap().get_deep_value() {
            LoroValue::I64(x) => x as u64,
            o => panic!("{o:?}"),
        }
    }
    fn insert_block(&mut self, idx: usize, id: u64, kind: &str, depth: u32) {
        let m = self.blocks().insert_container(&id.to_string(), LoroMap::new()).unwrap();
        m.insert("kind", kind).unwrap();
        m.insert("depth", depth as i64).unwrap();
        m.insert("checked", false).unwrap();
        m.insert_container("text", LoroText::new()).unwrap();
        self.order().insert(idx, id as i64).unwrap();
    }
    fn delete_block(&mut self, idx: usize, hard: bool) {
        let id = self.block_id(idx);
        self.order().delete(idx, 1).unwrap();
        if hard {
            self.blocks().delete(&id.to_string()).unwrap();
        }
    }
    fn move_block(&mut self, from: usize, to: usize) {
        self.order().mov(from, to).unwrap();
    }
    fn set_checked(&mut self, idx: usize, v: bool) {
        self.block(idx).insert("checked", v).unwrap();
    }
    fn insert_text(&mut self, idx: usize, pos: usize, s: &str) {
        self.text_of(idx).insert(pos, s).unwrap();
    }
    fn delete_text(&mut self, idx: usize, pos: usize, len: usize) {
        self.text_of(idx).delete(pos, len).unwrap();
    }
    fn mark(&mut self, idx: usize, start: usize, end: usize, key: &str, val: &str) {
        self.text_of(idx).mark(start..end, key, val).unwrap();
    }
    fn text(&self, idx: usize) -> String {
        self.text_of(idx).to_string()
    }
    fn marks(&self, idx: usize) -> Vec<Mark> {
        marks_of(&self.text_of(idx))
    }
    fn materialize(&self) -> Vec<Block> {
        let order = self.order();
        let blocks = self.blocks();
        (0..order.len())
            .map(|i| {
                let id = self.block_id(i);
                let m = blocks.get(&id.to_string()).unwrap().into_container().unwrap().into_map().unwrap();
                let t = m.get("text").unwrap().into_container().unwrap().into_text().unwrap();
                Block {
                    id,
                    kind: s(m.get("kind")),
                    depth: match m.get("depth").unwrap().get_deep_value() {
                        LoroValue::I64(x) => x as u32,
                        _ => 0,
                    },
                    checked: matches!(m.get("checked").unwrap().get_deep_value(), LoroValue::Bool(true)),
                    text: t.to_string(),
                    marks: marks_of(&t),
                }
            })
            .collect()
    }
    fn all_texts(&self) -> BTreeMap<u64, String> {
        let b = self.blocks();
        b.keys()
            .map(|k| {
                let t = b.get(&k).unwrap().into_container().unwrap().into_map().unwrap();
                (k.parse().unwrap(), t.get("text").unwrap().get_deep_value().into_string().map(|x| x.to_string()).unwrap())
            })
            .collect()
    }
    fn commit(&mut self) {
        self.doc.commit();
    }
    fn enable_undo(&mut self) {
        let mut u = UndoManager::new(&self.doc);
        u.set_merge_interval(0);
        self.undo = Some(u);
    }
    fn undo(&mut self) -> bool {
        self.doc.commit();
        self.undo.as_mut().unwrap().undo().unwrap()
    }
}

// ---------------------------------------------------------------- árbol de páginas

pub struct LoroNb {
    doc: LoroDoc,
}

impl LoroNb {
    fn find(&self, id: u64) -> Option<TreeID> {
        let t = self.doc.get_tree("pages");
        t.nodes().into_iter().find(|n| !t.is_node_deleted(n).unwrap_or(true) && self.pid(*n) == id)
    }
    fn pid(&self, n: TreeID) -> u64 {
        let t = self.doc.get_tree("pages");
        match t.get_meta(n).unwrap().get("pid").unwrap().get_deep_value() {
            LoroValue::I64(x) => x as u64,
            _ => unreachable!(),
        }
    }
    fn open(doc: LoroDoc, peer: u64) -> Self {
        doc.set_peer_id(peer).unwrap();
        LoroNb { doc }
    }
}

impl TreeDoc for LoroNb {
    const NAME: &'static str = "Loro";
    const NATIVE_TREE: bool = true;
    fn new(peer: u64) -> Self {
        Self::open(LoroDoc::new(), peer)
    }
    fn load(bytes: &[u8], peer: u64) -> Self {
        let d = LoroDoc::new();
        d.import(bytes).unwrap();
        Self::open(d, peer)
    }
    fn snapshot(&self) -> Vec<u8> {
        self.doc.export(ExportMode::Snapshot).unwrap()
    }
    fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }
    fn updates_since(&self, v: &[u8]) -> Vec<u8> {
        self.doc.export(ExportMode::updates_owned(VersionVector::decode(v).unwrap())).unwrap()
    }
    fn apply(&mut self, upd: &[u8]) {
        self.doc.import(upd).unwrap();
    }
    fn create(&mut self, id: u64, parent: Option<u64>) {
        let t = self.doc.get_tree("pages");
        let p: TreeParentId = parent.map(|p| self.find(p).unwrap()).into();
        let n = t.create(p).unwrap();
        t.get_meta(n).unwrap().insert("pid", id as i64).unwrap();
    }
    fn move_page(&mut self, id: u64, parent: Option<u64>) {
        let t = self.doc.get_tree("pages");
        let n = self.find(id).unwrap();
        let p: TreeParentId = parent.map(|p| self.find(p).unwrap()).into();
        // En Loro un movimiento que crearía un ciclo da error al aplicarlo en local.
        t.mov(n, p).unwrap();
    }
    fn delete(&mut self, id: u64) {
        let t = self.doc.get_tree("pages");
        t.delete(self.find(id).unwrap()).unwrap();
    }
    fn parents(&self) -> BTreeMap<u64, Option<u64>> {
        let t = self.doc.get_tree("pages");
        let mut out = BTreeMap::new();
        for n in t.nodes() {
            if t.is_node_deleted(&n).unwrap_or(true) {
                continue;
            }
            let p = match t.parent(n) {
                Some(TreeParentId::Node(p)) => Some(self.pid(p)),
                _ => None,
            };
            out.insert(self.pid(n), p);
        }
        out
    }
    fn cycles_repaired(&self) -> usize {
        let mut p = self.parents();
        tree_fix::repair(&mut p)
    }
}
