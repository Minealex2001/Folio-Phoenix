//! Quill's index between the devices that sync a notebook: the vectors, which are what takes long to make.
//!
//! Every device cuts its pages into chunks by itself (it is cheap, and gives the same chunks). The vectors of a page go
//! to the server as one sealed file, and its id is made from the page, the embedding model and the hashes of its
//! chunks ([`IndexPage::digest`]). So nothing has to say which files there are: a device that has the page and the same
//! model knows the id, and asks for it before making the vectors. With another model, or a page that is no longer the
//! same, there is no such file and the device makes its own.
//!
//! - Asked for once per page and model, and only for pages with no vector at all: a page being written changes a
//!   chunk or two, and making those is faster than asking.
//! - [`Store::sync_index_hold`]: while the engine is asking, the indexer leaves those pages alone
//!   ([`Store::quill_chunks_missing_vectors`]). It runs out by itself, so without a connection nothing waits for long.
//! - Sent when the page has all its vectors and has not changed for a while.
//! - Only pages: the events of a subscription are each person's.
//!
//! A vector travels as one signed byte per number (a quarter of the size; the search only compares directions).

use anyhow::{Context as _, Result, bail};
use rusqlite::{OptionalExtension as _, params};
use sha2::{Digest as _, Sha256};

use crate::Store;
use crate::roles::Action;

/// `quill_meta`: the embedding model of the index (written by `folio-quill`).
const META_MODEL: &str = "embed_model";
/// `quill_meta`: until when (ms) the indexer leaves the pages not asked for alone.
pub(crate) const META_HOLD: &str = "sync_hold";
const VERSION: u8 = 1;
/// More waiting sources than someone writing leaves: the notebook is being indexed.
const MANY_DIRTY: i64 = 20;
/// How long the indexer waits each time it is told to.
pub const INDEX_HOLD_MS: i64 = 120_000;
const MAX_DIM: usize = 8192;

/// The vectors of a page: which file they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexPage {
    pub page: String,
    pub digest: [u8; 32],
}

fn digest(model: &str, page: &str, hashes: &[String]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"folio/quill-index/v1\0");
    for s in [model, page].into_iter().chain(hashes.iter().map(String::as_str)) {
        h.update((s.len() as u32).to_be_bytes());
        h.update(s);
    }
    h.finalize().into()
}

impl Store {
    fn index_model(&self) -> Result<Option<String>> {
        self.quill_meta_get(META_MODEL)
    }

    fn chunk_hashes(&self, page: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT hash FROM quill_chunks WHERE source_kind = 'page' AND source_id = ?1 ORDER BY ord")?;
        Ok(st.query_map([page], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Up to `limit` pages whose vectors may be on the server: none here, and not asked for yet.
    pub fn sync_index_ask(&self, limit: usize) -> Result<Vec<IndexPage>> {
        self.require(Action::Read)?;
        let Some(model) = self.index_model()? else { return Ok(Vec::new()) };
        let mut st = self.conn.prepare_cached(
            "SELECT c.source_id FROM quill_chunks c
              WHERE c.source_kind = 'page' AND c.ord = 0
                AND NOT EXISTS (SELECT 1 FROM quill_shared s WHERE s.page_id = c.source_id AND s.asked = ?1)
                AND NOT EXISTS (SELECT 1 FROM quill_dirty d WHERE d.kind = 'page' AND d.id = c.source_id)
                AND NOT EXISTS (SELECT 1 FROM quill_chunks o JOIN quill_vectors v ON v.chunk_id = o.id
                                 WHERE o.source_kind = 'page' AND o.source_id = c.source_id AND v.model = ?1)
              LIMIT ?2",
        )?;
        let pages: Vec<String> = st.query_map(params![model, limit as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        pages.into_iter().map(|page| Ok(IndexPage { digest: digest(&model, &page, &self.chunk_hashes(&page)?), page })).collect()
    }

    /// Whether the notebook is still being indexed for the first time (or after a lot arrived).
    pub fn sync_index_busy(&self) -> Result<bool> {
        self.require(Action::Read)?;
        Ok(self.quill_dirty_count()? > MANY_DIRTY)
    }

    /// The index changed model: if the notebook syncs, give the engine time to ask before making the vectors again.
    pub fn sync_index_new_model(&mut self) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        if self.kv_get("local.sync.notebook")?.is_some() {
            self.sync_index_hold(crate::store::now_ms() + INDEX_HOLD_MS)?;
        }
        Ok(())
    }

    /// Leave the pages not asked for alone until `until` (ms); 0: no longer.
    pub fn sync_index_hold(&mut self, until: i64) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        if until == 0 && self.quill_meta_get(META_HOLD)?.is_none_or(|v| v == "0") {
            return Ok(());
        }
        self.quill_meta_set(META_HOLD, &until.to_string())
    }

    /// The server was asked for a page's vectors. `content`: what it had, already open. Returns whether they serve.
    pub fn sync_index_asked(&mut self, p: &IndexPage, content: Option<&[u8]>) -> Result<bool> {
        self.require(Action::DerivedIndex)?;
        let Some(model) = self.index_model()? else { return Ok(false) };
        let took = match content {
            Some(c) => self.take_vectors(&model, p, c)?,
            None => false,
        };
        self.conn.execute(
            "INSERT INTO quill_shared(page_id, asked, sent) SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM pages WHERE id = ?1)
             ON CONFLICT(page_id) DO UPDATE SET asked = excluded.asked, sent = COALESCE(excluded.sent, sent)",
            params![p.page, model, took.then_some(&p.digest[..])],
        )?;
        Ok(took)
    }

    fn take_vectors(&mut self, model: &str, p: &IndexPage, content: &[u8]) -> Result<bool> {
        let (dim, vectors) = decode(content, &p.digest)?;
        // Changed since it was asked for, or another model: not these.
        if digest(model, &p.page, &self.chunk_hashes(&p.page)?) != p.digest {
            return Ok(false);
        }
        let ids: Vec<i64> = {
            let mut st = self.conn.prepare_cached("SELECT id FROM quill_chunks WHERE source_kind = 'page' AND source_id = ?1 ORDER BY ord")?;
            st.query_map([&p.page], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        if ids.len() != vectors.len() {
            bail!("vectors for {} chunks of {}", vectors.len(), ids.len());
        }
        let (mut put, mut refused) = (Vec::new(), Vec::new());
        for (id, v) in ids.into_iter().zip(vectors) {
            match v {
                Some(v) => put.push((id, v)),
                None => refused.push(id),
            }
        }
        self.quill_put_vectors(model, dim, &put)?;
        self.quill_mark_unembeddable(model, &refused)?;
        Ok(true)
    }

    /// Up to `limit` pages to send: with all their vectors, not on the server like this, and unchanged for `quiet_ms`.
    pub fn sync_index_send(&mut self, now: i64, quiet_ms: i64, limit: usize) -> Result<Vec<IndexPage>> {
        self.require(Action::DerivedIndex)?;
        let Some(model) = self.index_model()? else { return Ok(Vec::new()) };
        let mut pages: Vec<(String, Vec<String>, bool)> = Vec::new();
        {
            let mut st = self.conn.prepare_cached(
                "SELECT c.source_id, c.hash, EXISTS (SELECT 1 FROM quill_vectors v WHERE v.chunk_id = c.id AND v.model = ?1)
                   FROM quill_chunks c WHERE c.source_kind = 'page' ORDER BY c.source_id, c.ord",
            )?;
            let mut rows = st.query([&model])?;
            while let Some(r) = rows.next()? {
                let (page, hash, has): (String, String, bool) = (r.get(0)?, r.get(1)?, r.get(2)?);
                match pages.last_mut().filter(|p| p.0 == page) {
                    Some(p) => {
                        p.1.push(hash);
                        p.2 &= has;
                    }
                    None => pages.push((page, vec![hash], has)),
                }
            }
        }
        let tx = self.conn.transaction()?;
        let mut out = Vec::new();
        {
            let mut get = tx.prepare_cached("SELECT sent, seen, seen_at FROM quill_shared WHERE page_id = ?1")?;
            let mut see = tx.prepare_cached(
                "INSERT INTO quill_shared(page_id, seen, seen_at) SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM pages WHERE id = ?1)
                 ON CONFLICT(page_id) DO UPDATE SET seen = excluded.seen, seen_at = excluded.seen_at",
            )?;
            for (page, hashes, all) in pages {
                if !all {
                    continue;
                }
                let d = digest(&model, &page, &hashes);
                let row = get.query_row([&page], |r| Ok((r.get::<_, Option<Vec<u8>>>(0)?, r.get::<_, Option<Vec<u8>>>(1)?, r.get::<_, i64>(2)?))).optional()?;
                let (sent, seen, at) = row.unwrap_or_default();
                if sent.as_deref() == Some(&d[..]) {
                    continue;
                }
                // (A clock put back counts as quiet.)
                if seen.as_deref() != Some(&d[..]) {
                    see.execute(params![page, &d[..], now])?;
                    if quiet_ms > 0 {
                        continue;
                    }
                } else if (0..quiet_ms).contains(&(now - at)) {
                    continue;
                }
                if out.len() < limit {
                    out.push(IndexPage { page, digest: d });
                }
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// What is sent of a page; `None`: it is no longer the same.
    pub fn sync_index_content(&self, p: &IndexPage) -> Result<Option<Vec<u8>>> {
        self.require(Action::Read)?;
        let Some(model) = self.index_model()? else { return Ok(None) };
        let mut st = self.conn.prepare_cached(
            "SELECT c.hash, v.vec FROM quill_chunks c LEFT JOIN quill_vectors v ON v.chunk_id = c.id AND v.model = ?2
              WHERE c.source_kind = 'page' AND c.source_id = ?1 ORDER BY c.ord",
        )?;
        let rows: Vec<(String, Option<Vec<u8>>)> = st.query_map(params![p.page, model], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let hashes: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
        if digest(&model, &p.page, &hashes) != p.digest {
            return Ok(None);
        }
        let mut vectors = Vec::with_capacity(rows.len());
        for (_, v) in rows {
            let Some(v) = v else { return Ok(None) };
            vectors.push(Some(crate::quill::quill_blob_to_vec(&v)).filter(|v| !v.is_empty()));
        }
        encode(&p.digest, &vectors)
    }

    pub fn sync_index_sent(&mut self, p: &IndexPage) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        self.conn.execute(
            "INSERT INTO quill_shared(page_id, sent) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM pages WHERE id = ?1)
             ON CONFLICT(page_id) DO UPDATE SET sent = excluded.sent",
            params![p.page, &p.digest[..]],
        )?;
        Ok(())
    }

    /// The files of the index in use.
    pub fn sync_index_used(&self) -> Result<Vec<IndexPage>> {
        self.require(Action::Read)?;
        let mut st = self.conn.prepare_cached("SELECT page_id, sent FROM quill_shared WHERE sent IS NOT NULL")?;
        let rows: Vec<(String, Vec<u8>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(page, d)| Ok(IndexPage { page, digest: d.try_into().ok().context("a digest of another length")? })).collect()
    }

    /// The server no longer has them: they go again.
    pub fn sync_index_gone(&mut self, pages: &[IndexPage]) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction()?;
        for p in pages {
            tx.execute("UPDATE quill_shared SET sent = NULL WHERE page_id = ?1 AND sent = ?2", params![p.page, &p.digest[..]])?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// `version (u8) || digest (32) || dim (u16) || chunks (u32) || for each: 0, or 1 || scale (f32) || dim × i8` (big-endian).
fn encode(digest: &[u8; 32], vectors: &[Option<Vec<f32>>]) -> Result<Option<Vec<u8>>> {
    let dim = vectors.iter().flatten().map(Vec::len).next().unwrap_or(0);
    if dim > MAX_DIM || vectors.iter().flatten().any(|v| v.len() != dim || v.iter().any(|x| !x.is_finite())) {
        return Ok(None);
    }
    let mut o = Vec::with_capacity(39 + vectors.len() * (dim + 5));
    o.push(VERSION);
    o.extend_from_slice(digest);
    o.extend_from_slice(&(dim as u16).to_be_bytes());
    o.extend_from_slice(&(vectors.len() as u32).to_be_bytes());
    for v in vectors {
        let Some(v) = v else {
            o.push(0);
            continue;
        };
        let scale = v.iter().fold(0f32, |m, x| m.max(x.abs())) / 127.0;
        o.push(1);
        o.extend_from_slice(&scale.to_be_bytes());
        o.extend(v.iter().map(|x| if scale > 0.0 { (x / scale).round() as i8 as u8 } else { 0 }));
    }
    Ok(Some(o))
}

fn decode(mut b: &[u8], digest: &[u8; 32]) -> Result<(usize, Vec<Option<Vec<f32>>>)> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
        let (x, rest) = b.split_at_checked(n).context("cut short")?;
        *b = rest;
        Ok(x)
    }
    if take(&mut b, 1)?[0] != VERSION {
        bail!("another version of the index");
    }
    if take(&mut b, 32)? != digest {
        bail!("the vectors of something else");
    }
    let dim = u16::from_be_bytes(take(&mut b, 2)?.try_into()?) as usize;
    let n = u32::from_be_bytes(take(&mut b, 4)?.try_into()?) as usize;
    if dim > MAX_DIM || n > b.len() {
        bail!("{n} vectors of {dim} do not fit");
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(match take(&mut b, 1)?[0] {
            0 => None,
            1 if dim > 0 => {
                let scale = f32::from_be_bytes(take(&mut b, 4)?.try_into()?);
                if !scale.is_finite() || !(scale * 128.0).is_finite() {
                    bail!("not a number");
                }
                Some(take(&mut b, dim)?.iter().map(|x| *x as i8 as f32 * scale).collect())
            }
            x => bail!("unknown mark {x}"),
        });
    }
    if !b.is_empty() {
        bail!("{} bytes too many", b.len());
    }
    Ok((dim, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{QuillChunk, QuillDirty};

    fn index(s: &mut Store, page: &str, texts: &[&str]) {
        let chunks: Vec<QuillChunk> = texts
            .iter()
            .map(|t| QuillChunk { kind: "page".into(), page_id: Some(page.into()), title: "T".into(), text: t.to_string(), hash: format!("h-{t}"), ..Default::default() })
            .collect();
        let d = s.quill_dirty_batch(1000).unwrap().into_iter().find(|d| d.id == page).unwrap_or(QuillDirty { kind: "page".into(), id: page.into(), ..Default::default() });
        s.quill_replace_source(&d, &chunks).unwrap();
    }

    fn embed(s: &mut Store, model: &str) -> usize {
        let v: Vec<(i64, Vec<f32>)> = s.quill_chunks_missing_vectors(model, 100).unwrap().iter().map(|r| (r.id, vec![0.6, -0.8, r.chunk.text.len() as f32 / 100.0])).collect();
        s.quill_put_vectors(model, 3, &v).unwrap()
    }

    fn open(dir: &tempfile::TempDir, name: &str) -> Store {
        Store::create(dir.path().join(name), crate::StoreOptions::default()).unwrap()
    }

    fn two() -> (Store, Store, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut a = open(&dir, "a.folio");
        let page = a.create_page(None, "P").unwrap().id;
        let mut b = open(&dir, "b.folio");
        b.conn.execute("INSERT INTO pages(id, title, sort_key) VALUES (?1, 'P', 'a')", [&page]).unwrap();
        for s in [&mut a, &mut b] {
            s.quill_meta_set(META_MODEL, "m").unwrap();
            index(s, &page, &["one", "two"]);
        }
        (a, b, page, dir)
    }

    #[test]
    fn a_page_goes_when_quiet_and_serves_the_other() {
        let (mut a, mut b, page, _dir) = two();
        assert!(a.sync_index_send(0, 100, 9).unwrap().is_empty(), "no vectors yet");
        assert_eq!(embed(&mut a, "m"), 2);
        assert!(a.sync_index_send(1_000, 100, 9).unwrap().is_empty(), "just seen");
        assert!(a.sync_index_send(1_050, 100, 9).unwrap().is_empty());
        let go = a.sync_index_send(1_100, 100, 9).unwrap();
        assert_eq!(go.len(), 1);
        let content = a.sync_index_content(&go[0]).unwrap().unwrap();
        a.sync_index_sent(&go[0]).unwrap();
        assert!(a.sync_index_send(9_000, 100, 9).unwrap().is_empty());
        assert_eq!(a.sync_index_used().unwrap(), go);

        // The other one asks for the same file, and meanwhile its indexer leaves the page alone.
        let ask = b.sync_index_ask(9).unwrap();
        assert_eq!(ask, go);
        b.sync_index_hold(crate::store::now_ms() + 60_000).unwrap();
        assert!(b.quill_chunks_missing_vectors("m", 9).unwrap().is_empty());
        assert!(b.sync_index_asked(&ask[0], Some(&content)).unwrap());
        assert!(b.sync_index_ask(9).unwrap().is_empty() && b.quill_chunks_missing_vectors("m", 9).unwrap().is_empty());
        let mut n = 0;
        b.quill_for_each_vector("m", &mut |_, v| {
            n += 1;
            assert!((v[0] - 0.6).abs() < 0.01 && (v[1] + 0.8).abs() < 0.01, "{v:?}");
            true
        })
        .unwrap();
        assert_eq!(n, 2);
        assert!(b.sync_index_send(9_000_000, 0, 9).unwrap().is_empty(), "it is there already");
        // Gone from the server: again.
        b.sync_index_gone(&ask).unwrap();
        assert_eq!(b.sync_index_send(9_000_000, 0, 9).unwrap(), ask);
        // A change is another file, and making one chunk is not worth asking.
        index(&mut b, &page, &["one", "three"]);
        assert!(b.sync_index_ask(9).unwrap().is_empty());
        assert_eq!(embed(&mut b, "m"), 1);
        assert_ne!(b.sync_index_send(9_000_000, 0, 9).unwrap()[0].digest, ask[0].digest);
        assert!(b.sync_index_content(&ask[0]).unwrap().is_none());
    }

    #[test]
    fn not_on_the_server_another_model_or_damaged() {
        let (mut a, mut b, page, _dir) = two();
        embed(&mut a, "m");
        let go = a.sync_index_send(0, 0, 9).unwrap().remove(0);
        let content = a.sync_index_content(&go).unwrap().unwrap();
        // Nothing there: this device makes them, hold or not.
        b.sync_index_hold(i64::MAX).unwrap();
        assert!(!b.sync_index_asked(&go, None).unwrap());
        assert_eq!(b.quill_chunks_missing_vectors("m", 9).unwrap().len(), 2);
        // Damaged in any way: refused, and nothing written.
        for i in 0..content.len() {
            assert!(decode(&content[..i], &go.digest).is_err());
        }
        assert!(decode(&content, &[0; 32]).is_err());
        let mut huge = content.clone();
        huge[35..39].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(b.sync_index_asked(&go, Some(&huge)).is_err());
        // With another model it is another file, and that page is asked for again.
        b.quill_meta_set(META_MODEL, "n").unwrap();
        let ask = b.sync_index_ask(9).unwrap();
        assert!(ask[0].page == page && ask[0].digest != go.digest);
        assert!(!b.sync_index_asked(&go, Some(&content)).unwrap());
        assert_eq!(b.quill_stats(Some("n")).unwrap().vectorised, 0);
    }

    #[test]
    fn the_hold_runs_out() {
        let (_, mut b, _, _dir) = two();
        b.sync_index_hold(crate::store::now_ms() - 1).unwrap();
        assert_eq!(b.quill_chunks_missing_vectors("m", 9).unwrap().len(), 2);
    }
}
