use crate::model::*;
use crate::tree_fix;
use std::collections::{BTreeMap, BTreeSet};
use yrs::types::text::YChange;
use yrs::types::Attrs;
use yrs::undo::{Options as UndoOptions, UndoManager};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{
    Any, Array, Number, ArrayRef, Doc, GetString, Map, MapPrelim, MapRef, Out, ReadTxn, StateVector, Text, TextPrelim, TextRef,
    Transact, Update,
};

fn out_i64(o: Option<Out>) -> i64 {
    match o {
        Some(Out::Any(Any::Number(Number::Int(x)))) => x,
        Some(Out::Any(Any::Number(Number::Float(x)))) => x as i64,
        o => panic!("{o:?}"),
    }
}
fn out_u64(o: Option<Out>) -> u64 {
    out_i64(o) as u64
}
fn out_str(o: Option<Out>) -> String {
    match o {
        Some(Out::Any(Any::String(s))) => s.to_string(),
        _ => String::new(),
    }
}

pub struct YPage {
    doc: Doc,
    blocks: MapRef,
    order: ArrayRef,
    undo: Option<UndoManager<()>>,
}

/// Los guardados llevan un byte delante con la codificación: 1 = v1, 2 = v2 (más densa).
fn tagged_v1(doc: &Doc) -> Vec<u8> {
    let mut v = vec![1u8];
    v.extend(doc.transact().encode_state_as_update_v1(&StateVector::default()));
    v
}
fn load_tagged(doc: &Doc, bytes: &[u8]) {
    let u = match bytes[0] {
        1 => Update::decode_v1(&bytes[1..]).unwrap(),
        2 => Update::decode_v2(&bytes[1..]).unwrap(),
        _ => panic!("guardado desconocido"),
    };
    doc.transact_mut_with("remote").apply_update(u).unwrap();
}

fn decode(b: &[u8]) -> Update {
    Update::decode_v1(b).unwrap()
}

impl YPage {
    fn open(doc: Doc) -> Self {
        let blocks = doc.get_or_insert_map("blocks");
        let order = doc.get_or_insert_array("order");
        YPage { doc, blocks, order, undo: None }
    }
    fn block_map(&self, id: u64) -> Option<MapRef> {
        let t = self.doc.transact();
        match self.blocks.get(&t, &id.to_string()) {
            Some(Out::YMap(m)) => Some(m),
            _ => None,
        }
    }
    fn text_ref(&self, idx: usize) -> TextRef {
        let id = self.block_id(idx);
        let m = self.block_map(id).unwrap_or_else(|| {
            let t = self.doc.transact();
            let got = self.blocks.get(&t, &id.to_string());
            let keys: Vec<String> = self.blocks.keys(&t).map(|k| k.to_string()).collect();
            panic!("sin mapa para el bloque {id} (idx {idx}); get={got:?}; claves={keys:?}")
        });
        let t = self.doc.transact();
        match m.get(&t, "text") {
            Some(Out::YText(x)) => x,
            o => panic!("{o:?}"),
        }
    }
}

fn y_marks(doc: &Doc, t: &TextRef) -> Vec<Mark> {
    y_marks_in(&doc.transact(), t)
}

impl PageDoc for YPage {
    const NAME: &'static str = "Yrs";
    fn new(peer: u64) -> Self {
        Self::open(Doc::with_client_id(peer))
    }
    fn load(bytes: &[u8], peer: u64) -> Self {
        let doc = Doc::with_client_id(peer);
        load_tagged(&doc, bytes);
        Self::open(doc)
    }
    fn snapshot(&self) -> Vec<u8> {
        tagged_v1(&self.doc)
    }
    fn compact(&self) -> Option<Vec<u8>> {
        // Yrs recoge basura de lo borrado al confirmar cada transacción (GC activado). Lo que queda
        // por ganar es la codificación v2, más densa.
        let mut v = vec![2u8];
        v.extend(self.doc.transact().encode_state_as_update_v2(&StateVector::default()));
        Some(v)
    }
    fn version(&self) -> Vec<u8> {
        self.doc.transact().state_vector().encode_v1()
    }
    fn updates_since(&self, v: &[u8]) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(&StateVector::decode_v1(v).unwrap())
    }
    fn apply(&mut self, upd: &[u8]) {
        self.doc.transact_mut_with("remote").apply_update(decode(upd)).unwrap();
    }
    fn len(&self) -> usize {
        self.order.len(&self.doc.transact()) as usize
    }
    fn block_id(&self, idx: usize) -> u64 {
        out_u64(self.order.get(&self.doc.transact(), idx as u32))
    }
    fn insert_block(&mut self, idx: usize, id: u64, kind: &str, depth: u32) {
        let mut t = self.doc.transact_mut();
        let m = self.blocks.insert(&mut t, id.to_string(), MapPrelim::default());
        m.insert(&mut t, "kind", kind);
        m.insert(&mut t, "depth", depth as i64);
        m.insert(&mut t, "checked", false);
        m.insert(&mut t, "text", TextPrelim::new(""));
        self.order.insert(&mut t, idx as u32, id as i64);
    }
    fn delete_block(&mut self, idx: usize, hard: bool) {
        let id = self.block_id(idx);
        let mut t = self.doc.transact_mut();
        self.order.remove(&mut t, idx as u32);
        if hard {
            self.blocks.remove(&mut t, &id.to_string());
        }
    }
    fn move_block(&mut self, from: usize, to: usize) {
        // Yrs 0.28 no tiene mover en la lista: borrar e insertar de nuevo (igual que Automerge).
        let id = self.block_id(from);
        let mut t = self.doc.transact_mut();
        self.order.remove(&mut t, from as u32);
        self.order.insert(&mut t, to as u32, id as i64);
    }
    fn set_checked(&mut self, idx: usize, v: bool) {
        let m = self.block_map(self.block_id(idx)).unwrap();
        m.insert(&mut self.doc.transact_mut(), "checked", v);
    }
    fn insert_text(&mut self, idx: usize, pos: usize, s: &str) {
        // Yjs/Yrs: lo que se escribe pegado a un texto con formato hereda el formato, y no hay
        // «expandir: nada» por marca. Para que un enlace o resaltado no se estire al escribir justo
        // al lado, se apaga a mano el atributo de las marcas que tocan la posición por fuera.
        let marks = self.marks(idx);
        let mut attrs = Attrs::new();
        for key in ["link", "mention", "highlight"] {
            let inside = marks.iter().any(|m| m.key == key && m.start < pos && pos < m.end);
            let touches = marks.iter().any(|m| m.key == key && (m.end == pos || m.start == pos));
            if touches && !inside {
                attrs.insert(key.into(), Any::Null);
            }
        }
        let t = self.text_ref(idx);
        if attrs.is_empty() {
            t.insert(&mut self.doc.transact_mut(), pos as u32, s);
        } else {
            t.insert_with_attributes(&mut self.doc.transact_mut(), pos as u32, s, attrs);
        }
    }
    fn delete_text(&mut self, idx: usize, pos: usize, len: usize) {
        let t = self.text_ref(idx);
        t.remove_range(&mut self.doc.transact_mut(), pos as u32, len as u32);
    }
    fn mark(&mut self, idx: usize, start: usize, end: usize, key: &str, val: &str) {
        let t = self.text_ref(idx);
        let mut a = Attrs::new();
        a.insert(key.into(), Any::from(val.to_string()));
        t.format(&mut self.doc.transact_mut(), start as u32, (end - start) as u32, a);
    }
    fn text(&self, idx: usize) -> String {
        self.text_ref(idx).get_string(&self.doc.transact())
    }
    fn marks(&self, idx: usize) -> Vec<Mark> {
        y_marks(&self.doc, &self.text_ref(idx))
    }
    fn materialize(&self) -> Vec<Block> {
        let t = self.doc.transact();
        let mut seen = BTreeSet::new();
        let mut out = vec![];
        for i in 0..self.order.len(&t) {
            let id = out_u64(self.order.get(&t, i));
            if !seen.insert(id) {
                continue;
            }
            let Some(Out::YMap(m)) = self.blocks.get(&t, &id.to_string()) else { continue };
            let Some(Out::YText(tx)) = m.get(&t, "text") else { continue };
            out.push(Block {
                id,
                kind: out_str(m.get(&t, "kind")),
                depth: out_u64(m.get(&t, "depth")) as u32,
                checked: matches!(m.get(&t, "checked"), Some(Out::Any(Any::Bool(true)))),
                text: tx.get_string(&t),
                marks: y_marks_in(&t, &tx),
            });
        }
        out
    }
    fn all_texts(&self) -> BTreeMap<u64, String> {
        let t = self.doc.transact();
        self.blocks
            .iter(&t)
            .map(|(k, v)| {
                let Out::YMap(m) = v else { panic!() };
                let Some(Out::YText(tx)) = m.get(&t, "text") else { panic!() };
                (k.parse().unwrap(), tx.get_string(&t))
            })
            .collect()
    }
    fn enable_undo(&mut self) {
        let mut u = UndoManager::with_options(undo_options());
        u.expand_scope(&self.doc, &self.blocks);
        u.expand_scope(&self.doc, &self.order);
        self.undo = Some(u);
    }
    fn undo(&mut self) -> bool {
        self.undo.as_mut().unwrap().undo_blocking()
    }
}

fn y_marks_in<T: ReadTxn>(txn: &T, t: &TextRef) -> Vec<Mark> {
    let mut out: Vec<Mark> = vec![];
    let mut pos = 0;
    for d in t.diff(txn, YChange::identity) {
        let n = match &d.insert {
            Out::Any(Any::String(s)) => s.chars().count(),
            _ => 1,
        };
        if let Some(attrs) = d.attributes {
            for (k, v) in attrs.iter() {
                let val = match v {
                    Any::String(s) => s.to_string(),
                    Any::Null => continue,
                    o => format!("{o:?}"),
                };
                if let Some(l) = out.iter_mut().find(|m| m.key == **k && m.val == val && m.end == pos) {
                    l.end = pos + n;
                } else {
                    out.push(Mark { start: pos, end: pos + n, key: k.to_string(), val });
                }
            }
        }
        pos += n;
    }
    out.sort();
    out
}

// ---------------------------------------------------------------- árbol de páginas

/// Sin árbol nativo: mapa `pid → { parent }` con último escritor gana y reparación de ciclos al leer.
pub struct YNb {
    doc: Doc,
    pages: MapRef,
}

impl YNb {
    fn open(doc: Doc) -> Self {
        let pages = doc.get_or_insert_map("pages");
        YNb { doc, pages }
    }
    fn raw(&self) -> BTreeMap<u64, Option<u64>> {
        let t = self.doc.transact();
        let mut out = BTreeMap::new();
        for (k, v) in self.pages.iter(&t) {
            let Out::YMap(m) = v else { continue };
            let p = match m.get(&t, "parent") {
                Some(o) => out_i64(Some(o)),
                _ => -1,
            };
            out.insert(k.parse().unwrap(), if p < 0 { None } else { Some(p as u64) });
        }
        out
    }
    fn page(&self, id: u64) -> MapRef {
        let t = self.doc.transact();
        match self.pages.get(&t, &id.to_string()) {
            Some(Out::YMap(m)) => m,
            o => panic!("{o:?}"),
        }
    }
}

impl TreeDoc for YNb {
    const NAME: &'static str = "Yrs";
    const NATIVE_TREE: bool = false;
    fn new(peer: u64) -> Self {
        Self::open(Doc::with_client_id(peer))
    }
    fn load(bytes: &[u8], peer: u64) -> Self {
        let doc = Doc::with_client_id(peer);
        load_tagged(&doc, bytes);
        Self::open(doc)
    }
    fn snapshot(&self) -> Vec<u8> {
        tagged_v1(&self.doc)
    }
    fn version(&self) -> Vec<u8> {
        self.doc.transact().state_vector().encode_v1()
    }
    fn updates_since(&self, v: &[u8]) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(&StateVector::decode_v1(v).unwrap())
    }
    fn apply(&mut self, upd: &[u8]) {
        self.doc.transact_mut_with("remote").apply_update(decode(upd)).unwrap();
    }
    fn create(&mut self, id: u64, parent: Option<u64>) {
        let mut t = self.doc.transact_mut();
        let m = self.pages.insert(&mut t, id.to_string(), MapPrelim::default());
        m.insert(&mut t, "parent", parent.map(|x| x as i64).unwrap_or(-1));
    }
    fn move_page(&mut self, id: u64, parent: Option<u64>) {
        let m = self.page(id);
        m.insert(&mut self.doc.transact_mut(), "parent", parent.map(|x| x as i64).unwrap_or(-1));
    }
    fn delete(&mut self, id: u64) {
        self.pages.remove(&mut self.doc.transact_mut(), &id.to_string());
    }
    fn parents(&self) -> BTreeMap<u64, Option<u64>> {
        let mut p = self.raw();
        tree_fix::repair(&mut p);
        p
    }
    fn cycles_repaired(&self) -> usize {
        let mut p = self.raw();
        tree_fix::repair(&mut p)
    }
}

/// En wasm `Options::default()` no existe: no hay reloj del sistema y hay que dar uno
/// (en el navegador sería `Date.now()`). Aquí, uno fijo: con plazo de captura 0 no se usa.
#[cfg(target_family = "wasm")]
fn undo_options() -> UndoOptions<()> {
    UndoOptions {
        capture_timeout_millis: 0,
        tracked_origins: Default::default(),
        capture_transaction: None,
        timestamp: std::sync::Arc::new(|| 0u64),
        init_undo_stack: Vec::new(),
        init_redo_stack: Vec::new(),
    }
}
#[cfg(not(target_family = "wasm"))]
fn undo_options() -> UndoOptions<()> {
    UndoOptions { capture_timeout_millis: 0, ..Default::default() }
}
