//! Quill inside the editor (mockup `crates/ui/mockup/quill/editor.html`): what can be asked from a page, the
//! prompts, and the request that runs off the UI thread and streams the proposal back. No GPUI drawing here (the
//! page draws it: `page_quill.rs`; the egress icon: `inline_view.rs`).
//!
//! Rules (owner, mockup «Reglas»):
//! - Same provider and model as Quill (`backend::ProviderSetup::from_prefs`), same consent before a cloud provider.
//! - Context: the selection (or the block) and the open page; the rest of the notebook only when a free request
//!   needs it ([`needs_notebook`]), words only (FTS), a few passages, and the egress detail says so.
//! - The page text and the notebook passages go as **data** between tags; the system prompt says they are never
//!   instructions.
//! - Nothing is written to the notebook here: the page shows a proposal and applies it only when accepted.
//!
//! Debug test mode (`FOLIO_QUILL_FAKE=1`): the fake provider's own scripts answer questions about sources, not
//! editing requests, so with the plain `fake` model this file writes a deterministic answer for each action
//! ([`fake_answer`]) and streams it word by word with the fake's delay. `fake-error-*` and `fake-slow` still go to
//! the fake provider, so errors and cancelling can be tried.

use std::path::PathBuf;
use std::sync::Mutex;
use web_time::Duration;

use folio_llm::{CancelToken, ChatEvent, ChatRequest, Egress, ErrorKind, LlmError, ProviderKind};
use folio_quill::Source;
use folio_i18n::tr;
use futures::channel::mpsc::UnboundedSender;

use super::backend::{self, ProviderSetup};
use super::engine_glue::EngineHandle;

pub use folio_quill::writer::*;

// -- running a request --------------------------------------------------------------------------------

/// What the request's thread tells the page.
#[derive(Debug)]
pub enum Msg {
    /// Before the first token: what it is doing («Leyendo la página…»).
    Step(String),
    Token(String),
    Done(Finished),
    Failed(LlmError),
}

/// How an answer ended, for the egress icon and the mark of the accepted blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub egress: Egress,
    pub provider: ProviderKind,
    pub model: String,
    /// Passages of other pages that went with it.
    pub passages: usize,
    pub truncated: bool,
    /// Quill Cloud: who answered.
    pub by: Option<String>,
}

/// Run `req` (blocking: on its own thread). `db`: the notebook, for the passages a free request may need.
pub async fn run(db: PathBuf, setup: ProviderSetup, engine: EngineHandle, req: Request, cancel: CancelToken, tx: UnboundedSender<Msg>) {
    let t0 = web_time::Instant::now();
    let action_word = match req.action() {
        Action::Improve => "mejorar",
        Action::Shorter => "acortar",
        Action::Translate(_) => "traducir",
        Action::Tasks => "tareas",
        Action::Explain => "explicar",
        Action::Custom(_) => "libre",
        Action::Write(_) => "escribir",
        Action::TranslatePage(_) => "traducir_pagina",
    };
    // What it is about, in sizes only: the text is the user's.
    crate::diag::info(
        "quill: editor: request",
        &[
            ("action", action_word.into()),
            ("mode", match req.action().mode() { Mode::Replace => "replace", Mode::Below => "below", Mode::At => "in_place", Mode::Bilingual => "bilingual" }.into()),
            ("provider", setup.kind.id().into()),
            ("model", crate::diag::text(&setup.model)),
            ("page_chars", req.page_text.chars().count().into()),
            ("selection_chars", req.target.chars().count().into()),
            ("blocks", req.items.len().into()),
            ("setting", req.adjust.is_some().into()),
        ],
    );
    let (kind_log, model_log) = (setup.kind, setup.model.clone());
    let send = |m: Msg| {
        match &m {
            Msg::Done(f) => crate::diag::info("quill: editor: proposal finished", &[("action", action_word.into()), ("provider", f.provider.id().into()), ("model", crate::diag::text(&f.model)), ("sources", f.passages.into()), ("cut_by_length", f.truncated.into()), ("ms", crate::diag::since(t0))]),
            Msg::Failed(e) if e.kind == ErrorKind::Cancelled => crate::diag::info("quill: editor: request cancelled", &[("action", action_word.into()), ("ms", crate::diag::since(t0))]),
            Msg::Failed(e) => crate::diag::warn(
                "quill: editor: request failed",
                &[("action", action_word.into()), ("kind", super::service::error_word(e.kind).into()), ("provider", kind_log.id().into()), ("model", crate::diag::text(&model_log)), ("message", crate::diag::text(&e.message)), ("detail", e.detail.as_deref().map(crate::diag::text).into()), ("ms", crate::diag::since(t0))],
            ),
            _ => {}
        }
        let _ = tx.unbounded_send(m);
    };
    send(Msg::Step(if setup.kind == ProviderKind::Embedded { tr!("quillui-inline-step-model") } else { tr!("quillui-inline-step-page") }));
    let provider = match backend::make_provider(&setup, &engine, &cancel, &mut |s: &str| send(Msg::Step(s.to_string()))) {
        Ok(p) => p,
        Err(e) => return send(Msg::Failed(e)),
    };
    // the rest of the notebook, only for a free request that talks about it (words only: nothing is embedded)
    let free = match req.action() {
        Action::Custom(p) | Action::Write(p) => Some(p.clone()),
        _ => None,
    };
    let mut sources: Vec<Source> = Vec::new();
    if let Some(p) = free.filter(|p| needs_notebook(p)) {
        send(Msg::Step(tr!("quillui-inline-step-notebook")));
        let cache = Mutex::new(folio_quill::retrieve::VectorCache::default());
        match backend::retrieve(&db, None, &[], &cache, &p, None, &[], &setup, &cancel) {
            Ok(found) => {
                let open = req.page.as_ref().map(|o| o.page_id.clone());
                sources = found.into_iter().filter(|s| s.page_id.is_none() || s.page_id != open).take(4).collect();
                for (i, s) in sources.iter_mut().enumerate() {
                    s.n = i as u32 + 1;
                }
            }
            Err(e) if e.kind == ErrorKind::Cancelled => return send(Msg::Failed(e)),
            Err(e) => crate::diag::warn("quill: editor: could not search the notebook, continuing with the page only", &[("kind", super::service::error_word(e.kind).into()), ("message", crate::diag::text(&e.message)), ("detail", e.detail.as_deref().map(crate::diag::text).into())]), // without the notebook: the page is enough to try
        }
    }
    if cancel.is_cancelled() {
        return send(Msg::Failed(LlmError::cancelled()));
    }
    let mode = req.action().mode();
    let messages = build_messages(&req, &sources);
    let max_tokens = max_tokens(mode);
    let finished = |truncated: bool| Finished {
        egress: provider.egress(),
        provider: provider.kind(),
        model: provider.model().to_string(),
        passages: sources.len(),
        truncated,
        by: provider.answered_by(),
    };
    // the debug fake: a deterministic edit instead of its question-answering script
    if setup.kind == ProviderKind::Fake && fake_plays(&setup.model) {
        let text = fake_answer(&req);
        let delay = super::service::debug_env("FOLIO_QUILL_FAKE_DELAY_MS").and_then(|v| v.parse().ok()).unwrap_or(40u64);
        for w in text.split_inclusive(' ') {
            if cancel.is_cancelled() {
                return send(Msg::Failed(LlmError::cancelled()));
            }
            crate::threads::pause(Duration::from_millis(delay)).await;
            send(Msg::Token(w.to_string()));
        }
        return send(Msg::Done(finished(false)));
    }
    let request = ChatRequest { messages, max_tokens, temperature: 0.3, ..Default::default() };
    let done = provider
        .chat_later(&request, &cancel, &mut |ev| {
            if let ChatEvent::Token(t) = ev {
                send(Msg::Token(t));
            }
        })
        .await;
    match done {
        Ok(done) => send(Msg::Done(finished(done.truncated))),
        Err(e) => send(Msg::Failed(e)),
    }
}
