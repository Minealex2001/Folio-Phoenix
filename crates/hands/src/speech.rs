//! The voice of the system.

use std::ops::Range;

use crate::Failed;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// `es-ES`, `ca`…
    pub lang: String,
}

/// The voices of the computer.
pub fn voices() -> Vec<Voice> {
    Vec::new()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct How {
    /// The `id` of a [`Voice`]; `None` (or one that is no longer there): the best for `lang`.
    pub voice: Option<String>,
    /// The language of the text: `es`, `pt-BR`…
    pub lang: String,
    pub speed: Speed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// This word begins now: bytes of the text given to [`Speaker::say`]. Some voices never say it.
    Word(Range<usize>),
    /// All said, or broken half way: nothing more comes. Not sent after [`Speaker::stop`].
    End,
}

/// One voice speaking; it goes quiet when dropped.
#[derive(Default)]
pub struct Speaker {}

impl Speaker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts saying `text` and returns, silencing what it was saying. `on` is called from another thread, or from the
    /// main one in macOS: it must return soon.
    pub fn say(&self, _text: &str, _how: &How, _on: impl Fn(Said) + Send + Sync + 'static) -> Result<(), Failed> {
        Err(Failed::NotHere)
    }

    /// Quiet at once. Nothing is called for that text any more.
    pub fn stop(&self) {}
}
