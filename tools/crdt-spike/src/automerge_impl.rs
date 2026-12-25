use crate::model::*;
use crate::tree_fix;
use automerge::marks::{ExpandMark, Mark as AmMark};
use automerge::transaction::Transactable;
use automerge::{ActorId, AutoCommit, ChangeHash, Cursor, ObjType, ReadDoc, ScalarValue, Value, ROOT};
use automerge::ObjId as ExId;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

fn actor(peer: u64) -> ActorId {
    let mut b = [0u8; 16];
    b[8..].copy_from_slice(&peer.to_be_bytes());
    ActorId::from(&b[..])
}

fn heads_enc(h: &[ChangeHash]) -> Vec<u8> {
    h.iter().flat_map(|x| x.0).collect()
}
fn heads_dec(b: &[u8]) -> Vec<ChangeHash> {
    b.chunks(32).map(|c| ChangeHash(c.try_into().unwrap())).collect()
}

fn scalar_u64(v: Option<(Value<'_>, ExId)>) -> u64 {
    match v {
        Some((Value::Scalar(s), _)) => s.to_u64().or(s.to_i64().map(|x| x as u64)).unwrap(),
        o => panic!("{o:?}"),
    }
}
fn scalar_str(v: Option<(Value<'_>, ExId)>) -> String {
    match v {
        Some((Value::Scalar(s), _)) => s.to_str().unwrap().to_string(),
        _ => String::new(),
    }
}

/// Deshacer a mano: Automerge no trae. Se apuntan inserciones y borrados de texto con cursores
/// (resisten a las ediciones de otros). No cubre bloques ni marcas.
enum UOp {
    Ins { text: ExId, first: Cursor, last: Cursor },
    Del { text: ExId, before: Option<Cursor>, s: String },
}

pub struct AmPage {
    d: RefCell<AutoCommit>,
    undo: Option<Vec<UOp>>,
}

impl AmPage {
    fn open(mut d: AutoCommit, peer: u64) -> Self {
        d.set_actor(actor(peer)).unwrap();
        AmPage { d: RefCell::new(d), undo: None }
    }
    fn blocks(&self) -> ExId {
        self.d.borrow().get(ROOT, "blocks").unwrap().unwrap().1
    }
    fn order(&self) -> ExId {
        self.d.borrow().get(ROOT, "order").unwrap().unwrap().1
    }
    fn block_obj(&self, id: u64) -> Option<ExId> {
        let b = self.blocks();
        self.d.borrow().get(&b, id.to_string()).unwrap().map(|x| x.1)
    }
    fn text_obj(&self, idx: usize) -> ExId {
        let bo = self.block_obj(self.block_id(idx)).unwrap();
        self.d.borrow().get(&bo, "text").unwrap().unwrap().1
    }
}

fn am_marks(d: &AutoCommit, t: &ExId) -> Vec<Mark> {
    let mut v: Vec<Mark> = d
        .marks(t)
        .unwrap()
        .into_iter()
        .map(|m| Mark { start: m.start, end: m.end, key: m.name.to_string(), val: m.value.to_str().unwrap_or("").to_string() })
        .collect();
    v.sort();
    v
}

impl PageDoc for AmPage {
    const NAME: &'static str = "Automerge";
    fn new(peer: u64) -> Self {
        let mut d = AutoCommit::new();
        d.put_object(ROOT, "blocks", ObjType::Map).unwrap();
        d.put_object(ROOT, "order", ObjType::List).unwrap();
        Self::open(d, peer)
    }
    fn load(bytes: &[u8], peer: u64) -> Self {
        Self::open(AutoCommit::load(bytes).unwrap(), peer)
    }
    fn snapshot(&self) -> Vec<u8> {
        self.d.borrow_mut().save()
    }
    fn compact(&self) -> Option<Vec<u8>> {
        None // Automerge guarda siempre todo el historial: no hay instantánea poco profunda.
    }
    fn version(&self) -> Vec<u8> {
        heads_enc(&self.d.borrow_mut().get_heads())
    }
    fn updates_since(&self, v: &[u8]) -> Vec<u8> {
        self.d.borrow_mut().save_after(&heads_dec(v))
    }
    fn apply(&mut self, upd: &[u8]) {
        self.d.borrow_mut().load_incremental(upd).unwrap();
    }
    fn len(&self) -> usize {
        self.d.borrow().length(self.order())
    }
    fn block_id(&self, idx: usize) -> u64 {
        scalar_u64(self.d.borrow().get(self.order(), idx).unwrap())
    }
    fn insert_block(&mut self, idx: usize, id: u64, kind: &str, depth: u32) {
        let (b, o) = (self.blocks(), self.order());
        let mut d = self.d.borrow_mut();
        let m = d.put_object(&b, id.to_string(), ObjType::Map).unwrap();
        d.put(&m, "kind", kind).unwrap();
        d.put(&m, "depth", depth as i64).unwrap();
        d.put(&m, "checked", false).unwrap();
        d.put_object(&m, "text", ObjType::Text).unwrap();
        d.insert(&o, idx, id).unwrap();
    }
    fn delete_block(&mut self, idx: usize, hard: bool) {
        let id = self.block_id(idx);
        let (b, o) = (self.blocks(), self.order());
        let mut d = self.d.borrow_mut();
        d.delete(&o, idx).unwrap();
        if hard {
            d.delete(&b, id.to_string()).unwrap();
        }
    }
    fn move_block(&mut self, from: usize, to: usize) {
        // Sin mover nativo: borrar e insertar de nuevo. Dos movimientos a la vez duplican el id
        // en la lista; `materialize` se queda con la primera aparición.
        let id = self.block_id(from);
        let o = self.order();
        let mut d = self.d.borrow_mut();
        d.delete(&o, from).unwrap();
        d.insert(&o, to, id).unwrap();
    }
    fn set_checked(&mut self, idx: usize, v: bool) {
        let bo = self.block_obj(self.block_id(idx)).unwrap();
        self.d.borrow_mut().put(&bo, "checked", v).unwrap();
    }
    fn insert_text(&mut self, idx: usize, pos: usize, s: &str) {
        let t = self.text_obj(idx);
        let n = s.chars().count();
        self.d.borrow_mut().splice_text(&t, pos, 0, s).unwrap();
        if self.undo.is_some() && n > 0 {
            let d = self.d.borrow();
            let first = d.get_cursor(&t, pos, None).unwrap();
            let last = d.get_cursor(&t, pos + n - 1, None).unwrap();
            drop(d);
            self.undo.as_mut().unwrap().push(UOp::Ins { text: t, first, last });
        }
    }
    fn delete_text(&mut self, idx: usize, pos: usize, len: usize) {
        let t = self.text_obj(idx);
        let before = if self.undo.is_some() {
            let d = self.d.borrow();
            let s: String = d.text(&t).unwrap().chars().skip(pos).take(len).collect();
            let c = if pos > 0 { Some(d.get_cursor(&t, pos - 1, None).unwrap()) } else { None };
            Some((c, s))
        } else {
            None
        };
        self.d.borrow_mut().splice_text(&t, pos, len as isize, "").unwrap();
        if let Some((c, s)) = before {
            self.undo.as_mut().unwrap().push(UOp::Del { text: t, before: c, s });
        }
    }
    fn mark(&mut self, idx: usize, start: usize, end: usize, key: &str, val: &str) {
        let t = self.text_obj(idx);
        self.d
            .borrow_mut()
            .mark(&t, AmMark::new(key.to_string(), val.to_string(), start, end), ExpandMark::None)
            .unwrap();
    }
    fn text(&self, idx: usize) -> String {
        self.d.borrow().text(self.text_obj(idx)).unwrap()
    }
    fn marks(&self, idx: usize) -> Vec<Mark> {
        am_marks(&self.d.borrow(), &self.text_obj(idx))
    }
    fn materialize(&self) -> Vec<Block> {
        let d = self.d.borrow();
        let (b, o) = (self.blocks(), self.order());
        let mut seen = BTreeSet::new();
        let mut out = vec![];
        for i in 0..d.length(&o) {
            let id = scalar_u64(d.get(&o, i).unwrap());
            if !seen.insert(id) {
                continue; // duplicado por movimientos simultáneos
            }
            let Some((_, bo)) = d.get(&b, id.to_string()).unwrap() else { continue };
            let t = d.get(&bo, "text").unwrap().unwrap().1;
            out.push(Block {
                id,
                kind: scalar_str(d.get(&bo, "kind").unwrap()),
                depth: scalar_u64(d.get(&bo, "depth").unwrap()) as u32,
                checked: matches!(d.get(&bo, "checked").unwrap(), Some((Value::Scalar(s), _)) if s.to_bool() == Some(true)),
                text: d.text(&t).unwrap(),
                marks: am_marks(&d, &t),
            });
        }
        out
    }
    fn all_texts(&self) -> BTreeMap<u64, String> {
        let d = self.d.borrow();
        let b = self.blocks();
        d.keys(&b)
            .map(|k| {
                let bo = d.get(&b, &k).unwrap().unwrap().1;
                let t = d.get(&bo, "text").unwrap().unwrap().1;
                (k.parse().unwrap(), d.text(&t).unwrap())
            })
            .collect()
    }
    fn commit(&mut self) {
        self.d.borrow_mut().commit();
    }
    fn enable_undo(&mut self) {
        self.undo = Some(vec![]);
    }
    fn undo(&mut self) -> bool {
        let Some(op) = self.undo.as_mut().and_then(|u| u.pop()) else { return false };
        let mut d = self.d.borrow_mut();
        match op {
            UOp::Ins { text, first, last } => {
                let a = d.get_cursor_position(&text, &first, None).unwrap();
                let b = d.get_cursor_position(&text, &last, None).unwrap() + 1;
                d.splice_text(&text, a, (b - a) as isize, "").unwrap();
            }
            UOp::Del { text, before, s } => {
                let pos = match before {
                    Some(c) => d.get_cursor_position(&text, &c, None).unwrap() + 1,
                    None => 0,
                };
                d.splice_text(&text, pos, 0, &s).unwrap();
            }
        }
        true
    }
}

// ---------------------------------------------------------------- árbol de páginas

/// Sin árbol nativo: mapa `pid → { parent }` con último escritor gana y reparación de ciclos al leer.
pub struct AmNb {
    d: RefCell<AutoCommit>,
}

const NONE: i64 = -1;

impl AmNb {
    fn pages(&self) -> ExId {
        self.d.borrow().get(ROOT, "pages").unwrap().unwrap().1
    }
    fn open(mut d: AutoCommit, peer: u64) -> Self {
        d.set_actor(actor(peer)).unwrap();
        AmNb { d: RefCell::new(d) }
    }
}

impl TreeDoc for AmNb {
    const NAME: &'static str = "Automerge";
    const NATIVE_TREE: bool = false;
    fn new(peer: u64) -> Self {
        let mut d = AutoCommit::new();
        d.put_object(ROOT, "pages", ObjType::Map).unwrap();
        Self::open(d, peer)
    }
    fn load(bytes: &[u8], peer: u64) -> Self {
        Self::open(AutoCommit::load(bytes).unwrap(), peer)
    }
    fn snapshot(&self) -> Vec<u8> {
        self.d.borrow_mut().save()
    }
    fn version(&self) -> Vec<u8> {
        heads_enc(&self.d.borrow_mut().get_heads())
    }
    fn updates_since(&self, v: &[u8]) -> Vec<u8> {
        self.d.borrow_mut().save_after(&heads_dec(v))
    }
    fn apply(&mut self, upd: &[u8]) {
        self.d.borrow_mut().load_incremental(upd).unwrap();
    }
    fn create(&mut self, id: u64, parent: Option<u64>) {
        let p = self.pages();
        let mut d = self.d.borrow_mut();
        let m = d.put_object(&p, id.to_string(), ObjType::Map).unwrap();
        d.put(&m, "parent", parent.map(|x| x as i64).unwrap_or(NONE)).unwrap();
    }
    fn move_page(&mut self, id: u64, parent: Option<u64>) {
        let p = self.pages();
        let mut d = self.d.borrow_mut();
        let m = d.get(&p, id.to_string()).unwrap().unwrap().1;
        d.put(&m, "parent", parent.map(|x| x as i64).unwrap_or(NONE)).unwrap();
    }
    fn delete(&mut self, id: u64) {
        let p = self.pages();
        self.d.borrow_mut().delete(&p, id.to_string()).unwrap();
    }
    fn parents(&self) -> BTreeMap<u64, Option<u64>> {
        let p = self.pages();
        let d = self.d.borrow();
        let mut out = BTreeMap::new();
        for k in d.keys(&p) {
            let m = d.get(&p, &k).unwrap().unwrap().1;
            let par = match d.get(&m, "parent").unwrap() {
                Some((Value::Scalar(s), _)) => s.to_i64().unwrap(),
                _ => NONE,
            };
            out.insert(k.parse().unwrap(), if par == NONE { None } else { Some(par as u64) });
        }
        tree_fix::repair(&mut out);
        out
    }
    fn cycles_repaired(&self) -> usize {
        let p = self.pages();
        let d = self.d.borrow();
        let mut out = BTreeMap::new();
        for k in d.keys(&p) {
            let m = d.get(&p, &k).unwrap().unwrap().1;
            let par = match d.get(&m, "parent").unwrap() {
                Some((Value::Scalar(s), _)) => s.to_i64().unwrap(),
                _ => NONE,
            };
            out.insert(k.parse().unwrap(), if par == NONE { None } else { Some(par as u64) });
        }
        tree_fix::repair(&mut out)
    }
}

#[allow(dead_code)]
fn _unused(_: ScalarValue) {}
