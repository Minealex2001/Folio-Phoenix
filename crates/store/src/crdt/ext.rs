//! A block's own document (`db:<block>`, `canvas:<block>`): databases and canvases, so opening a
//! page never loads a big board and a cell edit never rewrites the page document.

use anyhow::Result;
use loro::{LoroDoc, VersionVector};
use rusqlite::Connection;

use super::io::{self, Cache, Loaded};
use super::json::{self, Shape};

/// The id of the document of block `block`, for a kind that has one.
pub(crate) fn doc_id(shape: Shape, block: &str) -> Option<String> {
    shape.external().map(|p| format!("{p}:{block}"))
}

/// Is `id` a block's own document? Returns its shape and block id.
pub(crate) fn parse_id(id: &str) -> Option<(Shape, &str)> {
    if let Some(b) = id.strip_prefix("db:") {
        return Some((Shape::Database, b));
    }
    id.strip_prefix("canvas:").map(|b| (Shape::Canvas, b))
}

/// Short, stable mark of a version (the order of its entries fixed), for a block's `rev`.
pub(crate) fn version_mark(vv: &VersionVector) -> String {
    let mut v: Vec<(u64, i32)> = vv.iter().map(|(p, c)| (*p, *c)).collect();
    v.sort_unstable();
    io::hash_hex(&format!("{v:?}"))
}

/// Build a block's document from its text, deterministically (a peer derived from the text, as
/// `page::genesis`): two devices that build it from the same text make the same operations, which
/// Loro takes as one. `None`: the text is not a JSON document this layer converts.
pub(crate) fn genesis(id: &str, shape: Shape, text: &str) -> Result<Option<LoroDoc>> {
    let Some(o) = json::parse_doc(text) else { return Ok(None) };
    let o = json::strip_local(shape, o);
    let doc = io::new_doc();
    doc.set_peer_id(io::h64(&[b"folio-genesis-3", id.as_bytes(), text.as_bytes()]))?;
    // Building deletes nothing, so the clock is never read.
    let mut clock = || -> Result<String> { Ok(String::new()) };
    let mut cx = json::Sync::new(shape, &o, 0, &mut clock);
    cx.fresh = true;
    json::sync_root(&doc.get_map("root"), &o, None, &mut cx)?;
    doc.commit();
    Ok(Some(doc))
}

/// The block documents touched by one write, saved together at the end.
pub(crate) struct ExtSink<'a> {
    conn: &'a Connection,
    peer: u64,
    cache: &'a mut Cache,
    pub docs: Vec<Loaded>,
}

impl<'a> ExtSink<'a> {
    pub fn new(conn: &'a Connection, peer: u64, cache: &'a mut Cache) -> ExtSink<'a> {
        ExtSink { conn, peer, cache, docs: Vec::new() }
    }

    /// The document `id`, loaded, or built from `seed` (the block's text before this write), or
    /// empty. Returns its index in `docs` and whether it was just built from `seed`.
    pub fn get(&mut self, id: &str, shape: Shape, seed: Option<&str>) -> Result<(usize, bool)> {
        if let Some(i) = self.docs.iter().position(|l| l.id == id) {
            return Ok((i, false));
        }
        let (l, seeded) = match io::load(self.conn, self.cache, id, self.peer)? {
            Some(l) => (l, false),
            None => {
                let built = match seed {
                    Some(t) => genesis(id, shape, t)?,
                    None => None,
                };
                let seeded = built.is_some();
                let doc = built.unwrap_or_else(io::new_doc);
                io::write_as(self.conn, id, &doc, self.peer)?;
                let vv_before = doc.oplog_vv();
                (Loaded { id: id.to_string(), doc, generation: 0, new: true, vv_before }, seeded)
            }
        };
        self.docs.push(l);
        Ok((self.docs.len() - 1, seeded))
    }

    /// Save every document touched (new ones whole, the others their changes) and hand them back
    /// for the handle's cache.
    pub fn save(self) -> Result<Vec<Loaded>> {
        let mut docs = self.docs;
        for l in &mut docs {
            io::save_local(self.conn, l)?;
        }
        Ok(docs)
    }
}

/// Load a block's document, building it from the block's current text if it does not exist (saved
/// at once). `None`: no such block, or its text is not a JSON document.
pub(crate) fn ensure(conn: &Connection, cache: &mut Cache, peer: u64, id: &str) -> Result<Option<Loaded>> {
    if let Some(l) = io::load(conn, cache, id, peer)? {
        return Ok(Some(l));
    }
    let Some((shape, block)) = parse_id(id) else { return Ok(None) };
    let text: Option<String> = conn
        .prepare_cached("SELECT text FROM blocks WHERE id = ?1 AND kind = ?2")?
        .query_row([block, if shape == Shape::Database { "database" } else { "canvas" }], |r| r.get(0))
        .ok();
    let Some(doc) = text.as_deref().map(|t| genesis(id, shape, t)).transpose()?.flatten() else { return Ok(None) };
    io::write_as(conn, id, &doc, peer)?;
    let vv_before = doc.oplog_vv();
    let mut l = Loaded { id: id.to_string(), doc, generation: 0, new: true, vv_before };
    io::save_local(conn, &mut l)?;
    Ok(Some(l))
}
