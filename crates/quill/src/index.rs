//! The incremental index. The app drives it from a background thread, in small steps:
//!
//! 1. [`Indexer::ensure`] once per open notebook: if the index is missing or was built by another chunker
//!    version, everything is marked for a rebuild (unchanged chunks keep their vectors).
//! 2. [`Indexer::step`] while [`folio_store::Store::quill_dirty_count`] > 0: takes a batch of dirty sources
//!    (filled by triggers on every write path) and rewrites their chunks, one short transaction per source.
//! 3. Embeddings, only with a local [`Embedder`]: [`embed_fetch`] (store locked) → [`embed_compute`] (store
//!    NOT locked: the model runs) → [`embed_store`] (store locked). [`embed_step`] / [`embed_step_locked`]
//!    chain the three for callers that own the store or keep it in a mutex.
//!
//! Pausing (during a recording, on battery…) is the app's: it simply stops calling.

use std::sync::{Arc, Mutex};
use web_time::{Duration, Instant};

use anyhow::{Result, anyhow};
use folio_llm::{CancelToken, Embedder, LlmError};
use folio_store::{QUILL_SRC_EVENT, QUILL_SRC_ITEM, QUILL_SRC_PAGE, QuillChunk, QuillDirty, Store};

use crate::chunk::{CHUNKER_VERSION, ChunkCtx, chunk_event, chunk_page, embed_text};

/// `quill_meta` key of the version the index was built with.
pub const META_INDEX_VERSION: &str = "index_version";
/// `quill_meta` key of the embedding model of the stored vectors.
pub const META_EMBED_MODEL: &str = "embed_model";

/// The version written in `quill_meta`: a different one rebuilds the index.
pub fn index_version() -> String {
    format!("chunker-{CHUNKER_VERSION}")
}

/// What one [`Indexer::step`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepReport {
    pub sources: usize,
    pub inserted: usize,
    pub kept: usize,
    pub deleted: usize,
    /// Sources still waiting after this step.
    pub remaining: i64,
    pub elapsed: Duration,
}

/// What one embedding step did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EmbedReport {
    /// Chunks settled: vectors stored, or marked as refused by the model.
    pub embedded: usize,
    /// Nothing was left to embed for this model.
    pub done: bool,
}

/// Turns dirty sources into chunks.
#[derive(Clone)]
pub struct Indexer {
    offset_at: Arc<dyn Fn(i64) -> i64 + Send + Sync>,
}

impl Default for Indexer {
    fn default() -> Self {
        Self::new()
    }
}

impl Indexer {
    /// Times written in UTC (tests). The app uses [`Indexer::with_offset`] with the local zone.
    pub fn new() -> Self {
        Self { offset_at: Arc::new(|_| 0) }
    }

    /// `offset_at(utc_ms)` = the local zone's UTC offset in ms at that instant (as `cal_data::offset_at`).
    pub fn with_offset(offset_at: impl Fn(i64) -> i64 + Send + Sync + 'static) -> Self {
        Self { offset_at: Arc::new(offset_at) }
    }

    /// Rebuild if missing: when `quill_meta` has no index version, or another one, mark everything dirty and
    /// write the current version. Returns whether it did.
    pub fn ensure(&self, store: &mut Store) -> Result<bool> {
        let want = index_version();
        let have = store.quill_meta_get(META_INDEX_VERSION)?;
        if have.as_deref() == Some(want.as_str()) {
            let stats = store.quill_stats(None).ok();
            folio_log::debug("quill: index: already up to date", &[("version", folio_log::text(&want)), ("chunks", stats.as_ref().map(|s| s.chunks).into()), ("pending", stats.as_ref().map(|s| s.dirty).into())]);
            return Ok(false);
        }
        store.quill_mark_all_dirty()?;
        let dirty = store.quill_dirty_count().ok();
        store.quill_meta_set(META_INDEX_VERSION, &want)?;
        folio_log::info(
            "quill: index: rebuilding everything",
            &[("reason", if have.is_none() { "did not exist" } else { "other chunker version" }.into()), ("previous_version", have.as_deref().map(folio_log::text).into()), ("new_version", folio_log::text(&want)), ("sources_marked", dirty.into())],
        );
        Ok(true)
    }

    /// The chunks a dirty source has now (empty: it is gone or trashed).
    pub fn chunks_of(&self, store: &Store, kind: &str, id: &str) -> Result<Vec<QuillChunk>> {
        let ctx = ChunkCtx { offset_at: &*self.offset_at };
        Ok(match kind {
            QUILL_SRC_PAGE => match store.quill_page_source(id)? {
                Some(mut p) if !p.trashed => {
                    // (what a database says is also in others: its relations)
                    for b in p.blocks.iter_mut().filter(|b| b.kind == "database") {
                        if let Some(db) = store.database(b)? {
                            let now_ms = folio_store::notebooks::now_ms() as i64;
                            b.extra.insert(crate::chunk::IN_WORDS.into(), db.in_words(folio_core::database::Ctx { now_ms, offset_ms: (self.offset_at)(now_ms) }).into());
                        }
                    }
                    chunk_page(&p.id, &p.title, &p.blocks, &ctx)
                }
                _ => Vec::new(),
            },
            QUILL_SRC_EVENT | QUILL_SRC_ITEM => store.quill_event_source(kind, id)?.map(|e| vec![chunk_event(&e, &ctx)]).unwrap_or_default(),
            _ => Vec::new(),
        })
    }

    /// Index up to `budget` dirty sources (each in its own short transaction).
    pub fn step(&self, store: &mut Store, budget: usize) -> Result<StepReport> {
        let t0 = Instant::now();
        let mut rep = StepReport::default();
        let batch: Vec<QuillDirty> = store.quill_dirty_batch(budget.max(1))?;
        for d in &batch {
            let chunks = self.chunks_of(store, &d.kind, &d.id)?;
            let r = store.quill_replace_source(d, &chunks)?;
            rep.sources += 1;
            rep.inserted += r.inserted;
            rep.kept += r.kept;
            rep.deleted += r.deleted;
        }
        rep.remaining = store.quill_dirty_count()?;
        rep.elapsed = t0.elapsed();
        let fields = [
            ("sources", rep.sources.into()),
            ("chunks_new", rep.inserted.into()),
            ("chunks_kept", rep.kept.into()),
            ("chunks_deleted", rep.deleted.into()),
            ("pending", rep.remaining.into()),
            ("ms", folio_log::ms(rep.elapsed)),
        ];
        if rep.sources > 0 && rep.remaining == 0 {
            folio_log::info("quill: index: up to date after indexing", &fields);
        } else if rep.elapsed > Duration::from_millis(500) {
            folio_log::debug("quill: index: slow pass", &fields);
        }
        Ok(rep)
    }

    /// Step until nothing is dirty (tests, small notebooks). Returns the total.
    pub fn run_to_end(&self, store: &mut Store, budget: usize) -> Result<StepReport> {
        let t0 = Instant::now();
        let mut total = StepReport::default();
        loop {
            let r = self.step(store, budget)?;
            total.sources += r.sources;
            total.inserted += r.inserted;
            total.kept += r.kept;
            total.deleted += r.deleted;
            total.remaining = r.remaining;
            if r.remaining == 0 || r.sources == 0 {
                break;
            }
        }
        total.elapsed = t0.elapsed();
        Ok(total)
    }
}

/// Chunks to embed, read from the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedJob {
    pub model: String,
    pub ids: Vec<i64>,
    pub texts: Vec<String>,
}

/// Step 1 (store locked): up to `batch` chunks with no vector of `model`. `None` if there are none.
/// When the model differs from the one in `quill_meta`, the old model's vectors are dropped first.
pub fn embed_fetch(store: &mut Store, model: &str, batch: usize) -> Result<Option<EmbedJob>> {
    let have = store.quill_meta_get(META_EMBED_MODEL)?;
    if have.as_deref() != Some(model) {
        folio_log::info("quill: index: embedding model changed, deleting the previous vectors", &[("previous_model", have.as_deref().map(folio_log::text).into()), ("new_model", folio_log::text(model))]);
        store.quill_drop_other_vectors(model)?;
        store.quill_meta_set(META_EMBED_MODEL, model)?;
        store.sync_index_new_model()?;
    }
    let rows = store.quill_chunks_missing_vectors(model, batch.max(1))?;
    if rows.is_empty() {
        return Ok(None);
    }
    Ok(Some(EmbedJob {
        model: model.to_string(),
        ids: rows.iter().map(|r| r.id).collect(),
        texts: rows.iter().map(|r| embed_text(&r.chunk.title, &r.chunk.text)).collect(),
    }))
}

/// What the model gave for a job: one entry per text, `None` for a text it refused even cut down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbedOutcome {
    pub vectors: Vec<Option<Vec<f32>>>,
}

impl EmbedOutcome {
    pub fn refused(&self) -> usize {
        self.vectors.iter().filter(|v| v.is_none()).count()
    }
}

/// Failures of the embedding model: one line per model and kind every ten minutes (the app asks again
/// every few seconds while the model is down).
static FAILURES: folio_log::Throttle = folio_log::Throttle::new(Duration::from_secs(600));

/// Step 2 (store NOT locked): run the model, one result per text ([`Embedder::embed_each`]: a text it
/// refuses costs only its own vector). Checks the answer's shape. `Err` means the model itself failed:
/// nothing is stored and the same chunks are tried again on a later step.
pub fn embed_compute(job: &EmbedJob, embedder: &dyn Embedder, cancel: &CancelToken) -> Result<EmbedOutcome, LlmError> {
    if cancel.is_cancelled() {
        return Err(LlmError::cancelled());
    }
    let t = Instant::now();
    let cause = |e: &LlmError| format!("{}:{:?}", job.model, e.kind);
    let v = match embedder.embed_each(&job.texts, false, cancel) {
        Ok(v) => v,
        Err(e) => {
            // The caller may swallow this (a failing embedding model only costs the meaning search): say why here.
            if e.kind != folio_llm::ErrorKind::Cancelled {
                match FAILURES.check(&cause(&e)) {
                    Some(skipped) => folio_log::warn(
                        "quill: index: embedding model failed",
                        &[("model", folio_log::text(&job.model)), ("texts", job.texts.len().into()), ("kind", folio_log::text(format!("{:?}", e.kind))), ("message", folio_log::text(&e.message)), ("detail", e.detail.as_deref().map(folio_log::text).into()), ("ms", folio_log::since(t)), ("repeated", skipped.into())],
                    ),
                    None => folio_log::debug("quill: index: embedding model failed again", &[("kind", folio_log::text(format!("{:?}", e.kind)))]),
                }
            }
            return Err(e);
        }
    };
    if v.len() != job.texts.len() || v.iter().flatten().any(|x| x.len() != embedder.dim()) {
        folio_log::warn(
            "quill: index: embedding model returned an unexpected shape",
            &[("model", folio_log::text(&job.model)), ("requested", job.texts.len().into()), ("received", v.len().into()), ("expected_dim", embedder.dim().into()), ("got_dim", v.iter().flatten().next().map(|x| x.len()).into())],
        );
        return Err(LlmError::new(folio_llm::ErrorKind::Server, folio_i18n::tr!("quillcore-embeddings-unexpected")));
    }
    let out = EmbedOutcome { vectors: v };
    folio_log::debug("quill: index: vectors computed", &[("model", folio_log::text(&job.model)), ("texts", job.texts.len().into()), ("refused", out.refused().into()), ("ms", folio_log::since(t))]);
    Ok(out)
}

/// Step 3 (store locked): store the vectors, and mark the chunks the model refused so they are not offered
/// again until their text or the model changes ([`Store::quill_mark_unembeddable`]; they stay in the word
/// search). Chunks deleted meanwhile are skipped. Returns how many chunks were settled (stored or marked):
/// non-zero means the indexer made progress.
pub fn embed_store(store: &mut Store, job: &EmbedJob, dim: usize, outcome: EmbedOutcome) -> Result<usize> {
    let mut pairs: Vec<(i64, Vec<f32>)> = Vec::with_capacity(job.ids.len());
    let mut refused: Vec<i64> = Vec::new();
    for (id, v) in job.ids.iter().copied().zip(outcome.vectors) {
        match v {
            Some(v) => pairs.push((id, v)),
            None => refused.push(id),
        }
    }
    let stored = store.quill_put_vectors(&job.model, dim, &pairs)?;
    let marked = if refused.is_empty() { 0 } else { store.quill_mark_unembeddable(&job.model, &refused)? };
    if marked > 0 {
        // Once per chunk ever: a marked chunk is not offered again.
        folio_log::warn("quill: index: chunks the embedding model refused, left to word search", &[("model", folio_log::text(&job.model)), ("chunks", marked.into()), ("chunk_ids", folio_log::text(format!("{refused:?}")))]);
    }
    Ok(stored + marked)
}

/// The three steps with a store the caller owns (the store stays borrowed while the model runs: use
/// [`embed_step_locked`] or the separate steps when other threads need the store meanwhile).
pub fn embed_step(store: &mut Store, embedder: &dyn Embedder, batch: usize, cancel: &CancelToken) -> Result<EmbedReport> {
    let Some(job) = embed_fetch(store, embedder.model_id(), batch)? else { return Ok(EmbedReport { embedded: 0, done: true }) };
    let v = embed_compute(&job, embedder, cancel).map_err(|e| anyhow!(e))?;
    let n = embed_store(store, &job, embedder.dim(), v)?;
    Ok(EmbedReport { embedded: n, done: false })
}

/// The three steps with the store in a mutex: the lock is released while the model runs.
pub fn embed_step_locked(store: &Mutex<Store>, embedder: &dyn Embedder, batch: usize, cancel: &CancelToken) -> Result<EmbedReport> {
    let job = {
        let mut s = store.lock().map_err(|_| anyhow!("store lock poisoned"))?;
        embed_fetch(&mut s, embedder.model_id(), batch)?
    };
    let Some(job) = job else { return Ok(EmbedReport { embedded: 0, done: true }) };
    let v = embed_compute(&job, embedder, cancel).map_err(|e| anyhow!(e))?;
    let mut s = store.lock().map_err(|_| anyhow!("store lock poisoned"))?;
    let n = embed_store(&mut s, &job, embedder.dim(), v)?;
    Ok(EmbedReport { embedded: n, done: false })
}
