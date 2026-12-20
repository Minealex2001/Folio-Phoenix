//! Hybrid retrieval: FTS5 (bm25) always, cosine over stored vectors when a local [`Embedder`] and vectors
//! of its model exist, fused with Reciprocal Rank Fusion (k = 60). The page open in the editor comes
//! first (its chunks marked `from_open_page`), then the rest by fused score, at most
//! [`RetrieveOptions::per_source_cap`] passages per page or event, within a character budget.
//! Trashed pages are never returned (the store filters them even before the indexer catches up).
//!
//! The vector search is exact and brute force over f32 in Rust (no SQLite extension: nothing to break with
//! SQLCipher). See the measurements in the module tests (`bench_vectors_20k`).

use std::collections::HashMap;

use anyhow::{Result, anyhow};
use folio_llm::{CancelToken, Embedder, LlmError};
use folio_store::{QuillChunkRow, Store};

use crate::{OpenPage, Source, SourceKind};

/// The RRF constant of the original paper (Cormack et al., 2009).
pub const RRF_K: f64 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct RetrieveOptions {
    /// Total characters of passage text given to the model (depends on the model's context).
    pub budget_chars: usize,
    /// Of which, at most this much from the open page.
    pub open_page_chars: usize,
    pub max_sources: usize,
    /// At most this many passages of one page (or event) besides the open page.
    pub per_source_cap: usize,
    /// Candidates taken from each ranking before fusing.
    pub candidates: usize,
}

impl Default for RetrieveOptions {
    fn default() -> Self {
        Self { budget_chars: 12_000, open_page_chars: 4_000, max_sources: 12, per_source_cap: 3, candidates: 40 }
    }
}

impl RetrieveOptions {
    /// Options for a model with a context of `context_tokens` (≈ 3.5 characters per token in Spanish;
    /// about half the context goes to sources, the rest to the prompt, history and the answer).
    pub fn for_context(context_tokens: usize) -> Self {
        let budget = (context_tokens * 35 / 10 / 2).clamp(2_000, 60_000);
        Self { budget_chars: budget, open_page_chars: budget / 3, max_sources: (budget / 800).clamp(4, 24), ..Self::default() }
    }
}

/// The question as a vector of the embedding model.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryVector {
    pub model: String,
    pub vec: Vec<f32>,
}

/// Embed the question (local model; do it before locking the store).
pub fn query_vector(embedder: &dyn Embedder, question: &str, cancel: &CancelToken) -> Result<QueryVector, LlmError> {
    let mut v = embedder.embed(&[question.to_string()], true, cancel)?;
    let vec = v.pop().filter(|v| v.len() == embedder.dim()).ok_or_else(|| LlmError::new(folio_llm::ErrorKind::Server, folio_i18n::tr!("quillcore-embeddings-unexpected")))?;
    Ok(QueryVector { model: embedder.model_id().to_string(), vec })
}

/// Embed (if an embedder is given; on failure, lexical only) and retrieve. The store stays borrowed while the
/// question is embedded: the app may prefer [`query_vector`] first and then [`retrieve_with`].
pub fn retrieve(
    store: &Store,
    embedder: Option<&dyn Embedder>,
    question: &str,
    open: Option<&OpenPage>,
    opts: &RetrieveOptions,
    cancel: &CancelToken,
) -> Result<Vec<Source>> {
    let qv = match embedder {
        Some(e) => match query_vector(e, question, cancel) {
            Ok(v) => Some(v),
            Err(e) if e.kind == folio_llm::ErrorKind::Cancelled => return Err(anyhow!(e)),
            Err(e) => {
                folio_log::warn(
                    "quill: retrieve: embedding model failed, searching by text only",
                    &[("kind", folio_log::text(format!("{:?}", e.kind))), ("message", folio_log::text(&e.message)), ("detail", e.detail.as_deref().map(folio_log::text).into())],
                );
                None
            }
        },
        None => None,
    };
    retrieve_with(store, qv.as_ref(), None, question, open, opts, cancel)
}

fn cancelled(cancel: &CancelToken) -> Result<()> {
    if cancel.is_cancelled() { Err(anyhow!(LlmError::cancelled())) } else { Ok(()) }
}

/// The `k` stored vectors of `qv.model` closest to `qv` by cosine, best first.
pub fn vector_top(store: &Store, qv: &QueryVector, k: usize) -> Result<Vec<(i64, f32)>> {
    let qn = norm(&qv.vec);
    if qn == 0.0 || k == 0 {
        return Ok(Vec::new());
    }
    let mut top: Vec<(i64, f32)> = Vec::with_capacity(k + 1);
    let mut worst = f32::NEG_INFINITY;
    store.quill_for_each_vector(&qv.model, &mut |id, v| {
        if v.len() != qv.vec.len() {
            return true;
        }
        let n = norm(v);
        if n == 0.0 {
            return true;
        }
        let s = dot(&qv.vec, v) / (qn * n);
        if top.len() < k || s > worst {
            let pos = top.partition_point(|(_, x)| *x >= s);
            top.insert(pos, (id, s));
            top.truncate(k);
            worst = top.last().map(|x| x.1).unwrap_or(f32::NEG_INFINITY);
        }
        true
    })?;
    Ok(top)
}

/// The vectors of one model in memory, normalised and contiguous, so a query is one pass of dot products
/// (reading 20k × 768 floats out of SQLite on every question is far slower than the maths). Reloaded only
/// when [`Store::quill_vector_stamp`] changes; trashed pages are still filtered when the rows are read.
#[derive(Default)]
pub struct VectorCache {
    model: String,
    dim: usize,
    stamp: (i64, i64, i64),
    ids: Vec<i64>,
    data: Vec<f32>,
    loaded: bool,
}

impl VectorCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reload if the model changed or vectors were added/removed since the last load.
    pub fn refresh(&mut self, store: &Store, model: &str) -> Result<()> {
        let stamp = store.quill_vector_stamp(model)?;
        if self.loaded && self.model == model && self.stamp == stamp {
            return Ok(());
        }
        self.model = model.to_string();
        self.stamp = stamp;
        self.ids.clear();
        self.data.clear();
        self.dim = 0;
        let (ids, data, dim) = (&mut self.ids, &mut self.data, &mut self.dim);
        store.quill_for_each_vector(model, &mut |id, v| {
            if *dim == 0 {
                *dim = v.len();
            }
            let n = norm(v);
            if v.len() == *dim && n > 0.0 {
                ids.push(id);
                data.extend(v.iter().map(|x| x / n));
            }
            true
        })?;
        self.loaded = true;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The `k` closest vectors to `qv` (refreshing first), best first.
    pub fn top(&mut self, store: &Store, qv: &QueryVector, k: usize) -> Result<Vec<(i64, f32)>> {
        self.refresh(store, &qv.model)?;
        let qn = norm(&qv.vec);
        if qn == 0.0 || k == 0 || self.dim != qv.vec.len() {
            return Ok(Vec::new());
        }
        let q: Vec<f32> = qv.vec.iter().map(|x| x / qn).collect();
        let mut top: Vec<(i64, f32)> = Vec::with_capacity(k + 1);
        let mut worst = f32::NEG_INFINITY;
        for (id, v) in self.ids.iter().zip(self.data.chunks_exact(self.dim)) {
            let s = dot(&q, v);
            if top.len() < k || s > worst {
                let pos = top.partition_point(|(_, x)| *x >= s);
                top.insert(pos, (*id, s));
                top.truncate(k);
                worst = top.last().map(|x| x.1).unwrap_or(f32::NEG_INFINITY);
            }
        }
        Ok(top)
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: &[f32]) -> f32 {
    dot(a, a).sqrt()
}

/// Reciprocal Rank Fusion of several rankings (best first): id → Σ 1 / (k + rank), rank starting at 1.
pub fn rrf(rankings: &[Vec<i64>]) -> HashMap<i64, f64> {
    let mut score: HashMap<i64, f64> = HashMap::new();
    for list in rankings {
        for (i, id) in list.iter().enumerate() {
            *score.entry(*id).or_default() += 1.0 / (RRF_K + i as f64 + 1.0);
        }
    }
    score
}

fn to_source(r: &QuillChunkRow, from_open_page: bool, attached: bool) -> Source {
    let c = &r.chunk;
    Source {
        n: 0,
        kind: SourceKind::from_id(&c.kind).unwrap_or(SourceKind::Page),
        page_id: c.page_id.clone(),
        block_id: c.block_ids.first().cloned(),
        event_id: c.event_id.clone(),
        title: c.title.clone(),
        text: c.text.clone(),
        from_open_page,
        attached,
        dates: String::new(),
    }
}

/// Retrieve with an already computed question vector (or none: lexical only). With a [`VectorCache`] (kept
/// by the app per open notebook) the vector search runs in memory; without one it reads the vectors from
/// the store every time (fine for small notebooks and tests).
pub fn retrieve_with(
    store: &Store,
    qv: Option<&QueryVector>,
    cache: Option<&mut VectorCache>,
    question: &str,
    open: Option<&OpenPage>,
    opts: &RetrieveOptions,
    cancel: &CancelToken,
) -> Result<Vec<Source>> {
    retrieve_pages(store, qv, cache, question, open, &[], opts, cancel)
}

/// How much of the budget each context page (the open one and the attached ones) may take: the open page's
/// share for one page; with more, up to two thirds of the budget split evenly between them.
pub fn page_share(opts: &RetrieveOptions, pages: usize) -> usize {
    if pages == 0 {
        return 0;
    }
    let total = opts.open_page_chars.saturating_mul(pages).min((opts.budget_chars * 2 / 3).max(opts.open_page_chars)).min(opts.budget_chars);
    total / pages
}

/// [`retrieve_with`] with pages the user attached to the conversation: like the open page, each one is given
/// first (its best chunks, then the rest in page order) within an even share of the budget ([`page_share`]),
/// its passages marked `attached`; the rest of the notebook is searched as usual after them.
#[allow(clippy::too_many_arguments)]
pub fn retrieve_pages(
    store: &Store,
    qv: Option<&QueryVector>,
    cache: Option<&mut VectorCache>,
    question: &str,
    open: Option<&OpenPage>,
    attached: &[OpenPage],
    opts: &RetrieveOptions,
    cancel: &CancelToken,
) -> Result<Vec<Source>> {
    cancelled(cancel)?;
    let t_search = std::time::Instant::now();
    let lexical = store.quill_search(question, opts.candidates)?;
    cancelled(cancel)?;
    let cached = cache.is_some();
    let vector = match (qv, cache) {
        (Some(qv), Some(c)) => c.top(store, qv, opts.candidates)?,
        (Some(qv), None) => vector_top(store, qv, opts.candidates)?,
        (None, _) => Vec::new(),
    };
    cancelled(cancel)?;
    if folio_log::enabled(folio_log::Level::Debug) {
        // Scores only: never the question or the passages.
        let bm25: Vec<f64> = lexical.iter().map(|h| h.bm25).collect();
        folio_log::debug(
            "quill: retrieve: candidates",
            &[
                ("text", lexical.len().into()),
                ("text_bm25_best", bm25.iter().copied().fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.min(x)))).into()),
                ("text_bm25_worst", bm25.iter().copied().fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.max(x)))).into()),
                ("vectors", vector.len().into()),
                ("cosine_max", vector.first().map(|v| v.1).into()),
                ("cosine_min", vector.last().map(|v| v.1).into()),
                ("with_question_vector", qv.is_some().into()),
                ("vector_model", qv.map(|q| folio_log::text(&q.model)).into()),
                ("vector_cache", cached.into()),
                ("question_chars", question.chars().count().into()),
                ("ms", folio_log::since(t_search)),
            ],
        );
    }
    let score = rrf(&[lexical.iter().map(|h| h.row.id).collect(), vector.iter().map(|(id, _)| *id).collect()]);

    let mut rows: HashMap<i64, QuillChunkRow> = lexical.into_iter().map(|h| (h.row.id, h.row)).collect();
    let missing: Vec<i64> = vector.iter().map(|(id, _)| *id).filter(|id| !rows.contains_key(id)).collect();
    for r in store.quill_chunks_by_ids(&missing)? {
        rows.insert(r.id, r);
    }

    let mut out: Vec<Source> = Vec::new();
    let mut used = 0usize;

    // 1. The context pages (the open one first, then the attached ones): each one's best-scoring chunks first,
    //    then the rest in page order, within its share.
    let mut pages: Vec<(&str, bool)> = Vec::new();
    if let Some(o) = open {
        pages.push((o.page_id.as_str(), true));
    }
    for a in attached {
        if !pages.iter().any(|(id, _)| *id == a.page_id) {
            pages.push((a.page_id.as_str(), false));
        }
    }
    let share = page_share(opts, pages.len());
    for (pid, is_open) in &pages {
        let mut own = store.quill_chunks_of_page(pid)?;
        own.sort_by(|a, b| {
            let (sa, sb) = (score.get(&a.id).copied().unwrap_or(0.0), score.get(&b.id).copied().unwrap_or(0.0));
            sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal).then(a.ord.cmp(&b.ord))
        });
        let mut own_used = 0usize;
        for r in &own {
            let len = r.chunk.text.chars().count();
            if own_used > 0 && own_used + len > share {
                continue;
            }
            if out.len() >= opts.max_sources {
                break;
            }
            own_used += len;
            out.push(to_source(r, *is_open, !*is_open));
        }
        used += own_used;
    }

    // 2. The rest by fused score.
    let mut ranked: Vec<(i64, f64)> = score.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    let mut per_source: HashMap<String, usize> = HashMap::new();
    for (id, _) in ranked {
        if out.len() >= opts.max_sources {
            break;
        }
        let Some(r) = rows.get(&id) else { continue };
        if r.chunk.page_id.as_deref().is_some_and(|p| pages.iter().any(|(id, _)| *id == p)) {
            continue;
        }
        let key = format!("{}:{}", r.source_kind, r.source_id);
        let n = per_source.entry(key).or_default();
        if *n >= opts.per_source_cap {
            continue;
        }
        let len = r.chunk.text.chars().count();
        if used + len > opts.budget_chars {
            continue;
        }
        *n += 1;
        used += len;
        out.push(to_source(r, false, false));
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.n = i as u32 + 1;
    }
    date_sources(store, &mut out);
    folio_log::debug(
        "quill: retrieve: sources chosen",
        &[("sources", out.len().into()), ("from_open_page", out.iter().filter(|s| s.from_open_page).count().into()), ("attached", out.iter().filter(|s| s.attached).count().into()), ("chars", used.into()), ("budget_chars", opts.budget_chars.into()), ("max_sources", opts.max_sources.into())],
    );
    Ok(out)
}

/// When a page was created and last edited, in Spanish («creada el 3 de marzo de 2025; editada el 14 de
/// diciembre de 2026»); empty when the notebook does not know. Created later than edited cannot happen; the
/// same day is said once.
pub fn page_dates_es(store: &Store, page_id: &str) -> String {
    let (created, edited) = store.quill_page_dates(page_id).unwrap_or((None, None));
    let day = |ms: i64| ms.div_euclid(86_400_000);
    match (created.map(day), edited.map(day)) {
        (Some(c), Some(e)) if c == e => folio_i18n::tr!("quillcore-dates-created-edited", date = crate::chunk::date_loc(c).as_str()),
        (Some(c), Some(e)) => folio_i18n::tr!("quillcore-dates-created-then-edited", created = crate::chunk::date_loc(c).as_str(), edited = crate::chunk::date_loc(e).as_str()),
        (Some(c), None) => folio_i18n::tr!("quillcore-dates-created", date = crate::chunk::date_loc(c).as_str()),
        (None, Some(e)) => folio_i18n::tr!("quillcore-dates-edited", date = crate::chunk::date_loc(e).as_str()),
        (None, None) => String::new(),
    }
}

/// Fill [`Source::dates`] of the passages that come from a page (once per page). When the title or the passage
/// names an earlier year («Perfil (2025)», «marzo de 2025»), that is said too: a note created or imported today
/// can be about years ago, and small models only trust what is written next to the text.
pub fn date_sources(store: &Store, sources: &mut [Source]) {
    let this_year = folio_core::calendar::date::civil_from_days(crate::chunk::today_utc()).0 as i32;
    let mut known: HashMap<String, String> = HashMap::new();
    for s in sources.iter_mut() {
        if s.kind == SourceKind::Memory || !s.dates.is_empty() {
            continue;
        }
        let Some(p) = s.page_id.clone() else { continue };
        let mut d = known.entry(p).or_insert_with_key(|p| page_dates_es(store, p)).clone();
        if let Some(y) = earlier_year(&format!("{}\n{}", s.title, s.text), this_year) {
            if !d.is_empty() {
                d.push_str("; ");
            }
            d.push_str(&folio_i18n::tr!("quillcore-dates-old-content", year = y.to_string().as_str()));
        }
        s.dates = d;
    }
}

/// The newest year before `this_year` named in `text` (four digits on their own, 1970..), if any. A year of
/// `this_year` or later anywhere means the text is current: then `None`.
pub fn earlier_year(text: &str, this_year: i32) -> Option<i32> {
    let mut best: Option<i32> = None;
    let b = text.as_bytes();
    let mut i = 0;
    while i + 4 <= b.len() {
        let w = &b[i..i + 4];
        let before = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        let after = i + 4 == b.len() || !b[i + 4].is_ascii_alphanumeric();
        if before && after && w.iter().all(u8::is_ascii_digit) {
            let y: i32 = std::str::from_utf8(w).ok()?.parse().ok()?;
            if y >= this_year && y <= this_year + 1 {
                return None;
            }
            if (1970..this_year).contains(&y) {
                best = Some(best.map_or(y, |b| b.max(y)));
            }
            i += 4;
            continue;
        }
        i += 1;
    }
    best
}
