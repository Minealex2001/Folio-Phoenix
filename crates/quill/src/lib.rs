//! Quill's notebook side (docs/QUILL_ARQUITECTURA.md). Plain Rust, no GPUI: the app calls it from background
//! threads, holding the store lock only for short steps (never while a model generates).
//!
//! Flow of one question: [`retrieve::retrieve`] (store locked briefly) → [`ask::answer`] (no lock; streams from a
//! [`folio_llm::ChatProvider`]) → the app stores the turn with `Store::quill_*`.

pub mod agent;
pub mod ask;
pub mod chunk;
pub mod index;
pub mod prompt;
pub mod retrieve;
pub mod tools;

use folio_llm::{Egress, ProviderKind};

/// What a passage comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Page,
    Task,
    Event,
    Meeting,
}

impl SourceKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Task => "task",
            Self::Event => "event",
            Self::Meeting => "meeting",
        }
    }
    pub fn from_id(s: &str) -> Option<Self> {
        Some(match s {
            "page" => Self::Page,
            "task" => Self::Task,
            "event" => Self::Event,
            "meeting" => Self::Meeting,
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
}
