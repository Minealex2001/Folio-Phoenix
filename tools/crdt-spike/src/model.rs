use std::collections::BTreeMap;

/// Una marca de texto con formato nativo (enlace, mención, resaltado…). Posiciones en caracteres.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
    pub key: String,
    pub val: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: u64,
    pub kind: String,
    pub depth: u32,
    pub checked: bool,
    pub text: String,
    pub marks: Vec<Mark>,
}

/// Documento CRDT de una página: lista ordenada de bloques con texto enriquecido.
/// Los índices de texto son de caracteres (los datos del spike son ASCII).
pub trait PageDoc: Sized {
    const NAME: &'static str;
    /// Documento nuevo y vacío (solo para quien lo crea; las demás réplicas salen de `fork`/`load`).
    fn new(peer: u64) -> Self;
    /// Abre desde bytes guardados y adopta la identidad `peer`.
    fn load(bytes: &[u8], peer: u64) -> Self;
    fn fork(&self, peer: u64) -> Self {
        Self::load(&self.snapshot(), peer)
    }
    /// Estado completo con historial (lo que se guarda en disco normalmente).
    fn snapshot(&self) -> Vec<u8>;
    /// La mejor compactación que ofrece la librería (historial poco profundo, GC…).
    /// `None` si la librería no ofrece nada más pequeño que `snapshot`.
    fn compact(&self) -> Option<Vec<u8>>;
    /// Versión opaca (vector de versión / cabezas).
    fn version(&self) -> Vec<u8>;
    /// Cambios desde una versión: lo que se sella y se envía.
    fn updates_since(&self, v: &[u8]) -> Vec<u8>;
    fn apply(&mut self, upd: &[u8]);

    fn len(&self) -> usize;
    fn block_id(&self, idx: usize) -> u64;
    fn insert_block(&mut self, idx: usize, id: u64, kind: &str, depth: u32);
    /// `hard`: además de quitarlo del orden, borra el mapa del bloque (y su texto).
    fn delete_block(&mut self, idx: usize, hard: bool);
    fn move_block(&mut self, from: usize, to: usize);
    fn set_checked(&mut self, idx: usize, v: bool);
    fn insert_text(&mut self, idx: usize, pos: usize, s: &str);
    fn delete_text(&mut self, idx: usize, pos: usize, len: usize);
    fn mark(&mut self, idx: usize, start: usize, end: usize, key: &str, val: &str);
    fn text(&self, idx: usize) -> String;
    fn marks(&self, idx: usize) -> Vec<Mark>;
    fn materialize(&self) -> Vec<Block>;
    /// Texto de todos los bloques que existen en los datos, también los quitados del orden.
    fn all_texts(&self) -> BTreeMap<u64, String>;
    /// Cierra el cambio actual (un paso de deshacer, un lote).
    fn commit(&mut self) {}
    fn enable_undo(&mut self);
    fn undo(&mut self) -> bool;
}

/// Documento CRDT de la libreta: árbol de páginas con mover.
pub trait TreeDoc: Sized {
    const NAME: &'static str;
    const NATIVE_TREE: bool;
    fn new(peer: u64) -> Self;
    fn load(bytes: &[u8], peer: u64) -> Self;
    fn fork(&self, peer: u64) -> Self {
        Self::load(&self.snapshot(), peer)
    }
    fn snapshot(&self) -> Vec<u8>;
    fn version(&self) -> Vec<u8>;
    fn updates_since(&self, v: &[u8]) -> Vec<u8>;
    fn apply(&mut self, upd: &[u8]);
    fn create(&mut self, id: u64, parent: Option<u64>);
    fn move_page(&mut self, id: u64, parent: Option<u64>);
    fn delete(&mut self, id: u64);
    /// Páginas vivas con su padre, ya reparado si la librería no evita ciclos sola.
    fn parents(&self) -> BTreeMap<u64, Option<u64>>;
    /// Cuántos ciclos hubo que romper al leer (0 siempre en un árbol nativo).
    fn cycles_repaired(&self) -> usize;
}

pub fn blocks_eq(a: &[Block], b: &[Block]) -> bool {
    a == b
}
