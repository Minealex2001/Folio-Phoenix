//! Quill's notebook side (docs/QUILL_ARQUITECTURA.md). Plain Rust, no GPUI: the app calls it from background
//! threads, holding the store lock only for short steps (never while a model generates).
//!
//! Flow of one question: [`retrieve::retrieve`] (store locked briefly) → [`ask::answer`] (no lock; streams from a
//! [`folio_llm::ChatProvider`]) → the app stores the turn with `Store::quill_*`.

pub mod flows;
#[cfg(not(target_arch = "wasm32"))]
pub mod hearing;
pub mod cloud;
pub mod pictures;
pub mod actions;
pub mod agent;
pub mod ask;
pub mod budget;
pub mod chunk;
pub mod ext_mcp;
pub mod external;
pub mod index;
pub mod meeting_ai;
pub mod learning;
pub mod levels;
pub mod memory;
pub mod permits;
pub mod orders;
pub mod plan;
pub mod prompt;
pub mod providers;
pub mod reach;
pub mod read_more;
pub mod read_tools;
pub mod retrieve;
pub mod tools;
pub mod web;
pub mod prices;
pub mod tasks;
pub mod usage;
pub mod voices;
pub mod web_need;
pub mod web_turn;
pub mod wide;
pub mod writer;

use folio_llm::{Egress, ProviderKind};

/// What a passage comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Page,
    Task,
    Event,
    Meeting,
    /// A memory of Quill (`quill_memories`): the citation opens Quill › Memoria on it ([`Source::memory_id`]).
    Memory,
    /// A web page Quill read (`leer_web`): its address is [`Source::web_url`]; the citation opens it in the browser.
    Web,
}

impl SourceKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Task => "task",
            Self::Event => "event",
            Self::Meeting => "meeting",
            Self::Memory => "memory",
            Self::Web => "web",
        }
    }
    pub fn from_id(s: &str) -> Option<Self> {
        Some(match s {
            "page" => Self::Page,
            "task" => Self::Task,
            "event" => Self::Event,
            "meeting" => Self::Meeting,
            "memory" => Self::Memory,
            "web" => Self::Web,
            _ => return None,
        })
    }
}

/// One passage given to the model, numbered `[1]`, `[2]`… in the prompt. Opening a citation goes to
/// `page_id` + `block_id` (the exact block), or to the event.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// 1-based number used in the prompt and in the answer's markers.
    pub n: u32,
    pub kind: SourceKind,
    pub page_id: Option<String>,
    /// First block of the passage (the one a citation opens).
    pub block_id: Option<String>,
    pub event_id: Option<String>,
    /// Page title / event title, as shown on the citation chip.
    pub title: String,
    /// The passage text given to the model.
    pub text: String,
    /// The passage is (part of) the page open in the editor.
    pub from_open_page: bool,
    /// The passage is (part of) a page the user attached to the conversation («Añadir página…», «@»).
    pub attached: bool,
    /// When it was written, in Spanish, as given to the model in `fecha="…"` («creada el …; editada el …»,
    /// «guardado el …»). Empty when unknown.
    pub dates: String,
    /// It is of another notebook ([`wide`]).
    pub notebook: Option<wide::Far>,
}

impl Source {
    /// A memory as a source: its id goes in `block_id` (memories have no page; see [`Source::memory_id`]).
    pub fn memory(id: i64, title: impl Into<String>, text: impl Into<String>) -> Self {
        Source { n: 0, kind: SourceKind::Memory, page_id: None, block_id: Some(id.to_string()), event_id: None, title: title.into(), text: text.into(), from_open_page: false, attached: false, dates: String::new(), notebook: None }
    }

    /// A web page as a source: its address goes in `block_id` (web pages have no page; see [`Source::web_url`]),
    /// `title` is the page's title (or its site).
    pub fn web(url: impl Into<String>, title: impl Into<String>, text: impl Into<String>) -> Self {
        Source { n: 0, kind: SourceKind::Web, page_id: None, block_id: Some(url.into()), event_id: None, title: title.into(), text: text.into(), from_open_page: false, attached: false, dates: String::new(), notebook: None }
    }

    /// The address a [`SourceKind::Web`] source stands for.
    pub fn web_url(&self) -> Option<&str> {
        if self.kind == SourceKind::Web { self.block_id.as_deref() } else { None }
    }

    /// The memory a [`SourceKind::Memory`] source stands for.
    pub fn memory_id(&self) -> Option<i64> {
        if self.kind == SourceKind::Memory { self.block_id.as_deref().and_then(|b| b.parse().ok()) } else { None }
    }
}

/// Number sources `1..` in order (after joining retrieval, memory and tool sources).
pub fn renumber(sources: &mut [Source]) {
    for (i, s) in sources.iter_mut().enumerate() {
        s.n = i as u32 + 1;
    }
}

/// A source the answer actually cites.
#[derive(Clone, Debug, PartialEq)]
pub struct Citation {
    pub n: u32,
    pub source: Source,
}

/// The page open in the editor, given as context (it stays the context when the conversation goes full screen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenPage {
    pub page_id: String,
    pub title: String,
}

/// One earlier turn of the conversation (plain text, citations already stripped to markers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub question: String,
    pub answer: String,
}

/// A finished answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The visible text, with `[n]` markers as the model wrote them (only markers of real sources survive).
    pub text: String,
    pub citations: Vec<Citation>,
    /// The notebook does not say: the answer is Quill's «no lo sé».
    pub unknown: bool,
    pub provider: ProviderKind,
    pub model: String,
    pub egress: Egress,
    pub truncated: bool,
    /// The provider searched the web by itself this turn (`ChatRequest::native_web_search`); its pages are among
    /// the citations.
    pub native_search: Option<NativeSearch>,
}

/// What a provider's own web search did in a turn.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NativeSearch {
    /// The engine, as shown («Google (por Gemini)»).
    pub engine: String,
    pub searches: u32,
    /// Gemini: Google's «Search Suggestions» (HTML), to show with the answer, unmodified.
    pub entry_point_html: Option<String>,
    /// Grounded with Google Search (Gemini): the terms only allow keeping it in this user's chat history (no
    /// memory, no «Guardar como página»).
    pub google_grounded: bool,
}
