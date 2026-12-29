//! Folio core: UI-agnostic model and storage for Folio vaults (format v1).
//!
//! PUBLIC API CONTRACT — the app crate is written against these signatures.
//! Implementations may move into submodules, but names, fields and
//! signatures re-exported from here must stay as declared.

use std::path::{Path, PathBuf};

pub mod calendar;
pub mod columns;
pub mod database;
pub mod canvas;
pub mod emoji;
pub mod extensions;
mod inline;
pub mod meeting;
mod queue;
pub mod heard;
pub mod icon;
pub mod table;
pub mod webdav;
mod vault;
mod write;

pub use inline::highlight_open;
pub use queue::{SaveError, SaveQueue, SaveQueueOptions};
pub use write::{
    ReadOnlyVault, TreeRepairReport, blocks_to_jsonl, page_meta_to_canonical_json,
};

use serde::{Deserialize, Serialize};

/// One line of `pages/<id[0:2]>/<id>/blocks.jsonl`.
///
/// `text` is Markdown-inline for text blocks (bold, italic, code, strike,
/// links) and block-specific payload (often JSON) for special blocks such as
/// `table`, `kanban`, `canvas`, `mermaid`. Unknown fields are preserved in
/// `extra` so a load → save round-trip never drops data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    #[serde(default, deserialize_with = "de_id")]
    pub id: String,
    /// paragraph | h1 | h2 | h3 | bullet | numbered | todo | toggle | code |
    /// quote | divider | callout | table | image | mermaid | equation | ...
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_string")]
    pub text: String,
    #[serde(default, deserialize_with = "de_depth", skip_serializing_if = "is_zero")]
    pub depth: u32,
    #[serde(default, deserialize_with = "de_opt_bool", skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

fn de_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    use serde_json::Value;
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn de_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    de_id(d)
}

fn de_depth<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64()
        .map(|n| n.min(u32::MAX as u64) as u32)
        .or_else(|| v.as_f64().map(|f| f.max(0.0) as u32))
        .unwrap_or(0))
}

fn de_opt_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool())
}

/// Subset of `meta.json` the shell needs; everything else is kept in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageMeta {
    #[serde(default, deserialize_with = "de_id")]
    pub id: String,
    #[serde(default, deserialize_with = "de_string")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<String>,
    #[serde(default, rename = "trashedAt")]
    pub trashed_at: Option<serde_json::Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// A page in sidebar order with its nesting depth (0 = root).
#[derive(Debug, Clone, PartialEq)]
pub struct PageTreeEntry {
    pub meta: PageMeta,
    pub depth: u32,
}

/// Inline formatting flags for a run of text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub underline: bool,
    /// Highlighted, in one of the highlighter colours (see [`Highlight`]).
    pub highlight: Option<Highlight>,
    /// Inline maths `\( … \)`: the span's text is the whole source, delimiters included (never
    /// merged with a neighbour, so each formula is one span).
    pub math: bool,
}

/// Colour of a highlight. Stored in block text as `==text==` (yellow, Obsidian's syntax) or
/// `=={green}text==` for the others: the `{name}` right after the opening `==` is part of the
/// marker (lower-case ASCII letters only, so `=={x y}==` or `=={1}==` stay text); an unknown name
/// reads as yellow. The closing marker is always `==`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Highlight {
    #[default]
    Yellow,
    Green,
    Pink,
    Blue,
    Orange,
}

impl Highlight {
    pub const ALL: [Highlight; 5] = [Highlight::Yellow, Highlight::Green, Highlight::Pink, Highlight::Blue, Highlight::Orange];

    /// The name written in `=={name}`.
    pub fn id(self) -> &'static str {
        match self {
            Highlight::Yellow => "yellow",
            Highlight::Green => "green",
            Highlight::Pink => "pink",
            Highlight::Blue => "blue",
            Highlight::Orange => "orange",
        }
    }

    /// By name: ours, and the usual highlighter / Notion colour names mapped to the closest one.
    /// Anything else is yellow.
    pub fn from_name(name: &str) -> Highlight {
        match name.trim().to_ascii_lowercase().as_str() {
            "green" | "teal" | "lime" => Highlight::Green,
            "pink" | "red" | "purple" | "magenta" => Highlight::Pink,
            "blue" | "cyan" => Highlight::Blue,
            "orange" | "brown" => Highlight::Orange,
            _ => Highlight::Yellow,
        }
    }

    /// The colour written in exports: the default palette of Obsidian's Highlightr plugin (its
    /// `settingsData.ts`), which writes `<mark style="background: #RRGGBBA6;">`.
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Highlight::Yellow => (0xFF, 0xF3, 0xA3),
            Highlight::Green => (0xBB, 0xFA, 0xBB),
            Highlight::Pink => (0xFF, 0xB8, 0xEB),
            Highlight::Blue => (0xAD, 0xCC, 0xFF),
            Highlight::Orange => (0xFF, 0xB8, 0x6C),
        }
    }

    /// The closest of the five to an RGB colour, by hue (so a dark green is still green); greys are yellow.
    pub fn nearest(r: u8, g: u8, b: u8) -> Highlight {
        fn hue(r: u8, g: u8, b: u8) -> Option<f32> {
            let (r, g, b) = (r as f32 / 255., g as f32 / 255., b as f32 / 255.);
            let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
            let d = mx - mn;
            if d < 0.08 {
                return None;
            }
            let h = if mx == r { ((g - b) / d).rem_euclid(6.) } else if mx == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
            Some(h * 60.)
        }
        let Some(h) = hue(r, g, b) else { return Highlight::Yellow };
        let dist = |x: Highlight| {
            let (r, g, b) = x.rgb();
            let d = (h - hue(r, g, b).unwrap_or(0.)).abs();
            d.min(360. - d)
        };
        Highlight::ALL.into_iter().min_by(|x, y| dist(*x).total_cmp(&dist(*y))).unwrap_or_default()
    }

    /// `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(…)` / `rgba(…)`: the nearest of the five, if it reads.
    pub fn from_css(css: &str) -> Option<Highlight> {
        let c = css.trim().trim_end_matches(';').trim();
        if let Some(hex) = c.strip_prefix('#') {
            let v: Vec<u8> = match hex.len() {
                3 | 4 => hex.chars().take(3).map(|ch| ch.to_digit(16).map(|d| (d * 17) as u8)).collect::<Option<_>>()?,
                6 | 8 => (0..3).map(|i| hex.get(i * 2..i * 2 + 2).and_then(|x| u8::from_str_radix(x, 16).ok())).collect::<Option<_>>()?,
                _ => return None,
            };
            return Some(Highlight::nearest(v[0], v[1], v[2]));
        }
        let inner = c.strip_prefix("rgba(").or_else(|| c.strip_prefix("rgb("))?.strip_suffix(')')?;
        let v: Vec<u8> = inner.split(',').take(3).map(|n| n.trim().parse::<f32>().ok().map(|f| f.clamp(0., 255.) as u8)).collect::<Option<_>>()?;
        (v.len() == 3).then(|| Highlight::nearest(v[0], v[1], v[2]))
    }

    /// The opening marker in block text: `==` or `=={name}`.
    pub fn opener(self) -> String {
        match self {
            Highlight::Yellow => "==".into(),
            other => format!("=={{{}}}", other.id()),
        }
    }
}

/// A run of plain text with uniform formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub marks: Marks,
    pub link: Option<String>,
}

/// Handle on a vault `repo/` directory. Read-only unless opened with
/// [`Vault::open_writable`]; every write method refuses a read-only handle.
#[derive(Debug, Clone)]
pub struct Vault {
    repo_dir: PathBuf,
    writable: bool,
}

impl Vault {
    /// `repo_dir` is the directory that contains `tree.json` and `pages/`.
    /// The returned vault is read-only: all write methods return
    /// [`ReadOnlyVault`].
    pub fn open(repo_dir: impl AsRef<Path>) -> anyhow::Result<Self> {
        let repo_dir = repo_dir.as_ref().to_path_buf();
        anyhow::ensure!(repo_dir.is_dir(), "{} is not a directory", repo_dir.display());
        Ok(Self { repo_dir, writable: false })
    }

    pub fn repo_dir(&self) -> &Path {
        &self.repo_dir
    }

    /// Display name from `vault/meta.json`, if present.
    pub fn display_name(&self) -> Option<String> {
        vault::display_name(&self.repo_dir)
    }

    /// Non-trashed pages, depth-first in `tree.json` order. Pages present on
    /// disk but missing from `tree.json` are appended at depth 0.
    pub fn page_tree(&self) -> anyhow::Result<Vec<PageTreeEntry>> {
        vault::page_tree(&self.repo_dir)
    }

    pub fn load_blocks(&self, page_id: &str) -> anyhow::Result<Vec<Block>> {
        vault::load_blocks(&self.repo_dir, page_id)
    }
}

/// Parse Folio's Markdown-inline subset into formatted runs:
/// `**bold**`, `*italic*` / `_italic_`, `` `code` ``, `~~strike~~`,
/// `<u>underline</u>`, `==highlight==` / `=={green}highlight==`, `[label](url)`. Unbalanced markers stay literal.
pub fn parse_inline(text: &str) -> Vec<Span> {
    inline::parse(text)
}

/// Write formatted runs back as Folio's Markdown-inline text: the inverse of [`parse_inline`].
/// `parse_inline(&spans_to_inline(&s))` gives back `s` (adjacent equal runs merged), except that
/// emphasis cannot start or end on a space, so such spaces lose that mark. For every text `t`,
/// `parse_inline(&spans_to_inline(&parse_inline(t)))` equals `parse_inline(t)`.
pub fn spans_to_inline(spans: &[Span]) -> String {
    inline::spans_to_inline(spans)
}

/// [`spans_to_inline`] for a Markdown file: highlights in a colour other than yellow are written as
/// Obsidian's Highlightr plugin writes them (`<mark style="background: #RRGGBBA6;">…</mark>`).
pub fn spans_to_markdown_inline(spans: &[Span]) -> String {
    inline::spans_to_markdown_inline(spans)
}

/// Adjacent runs with the same marks and link joined, empty runs dropped (math runs stay apart only
/// in [`parse_inline`]'s output; here they join like any other equal runs).
pub fn merge_spans(spans: &[Span]) -> Vec<Span> {
    inline::merge_spans(spans)
}

/// Serialize a block as one canonical JSONL line (sorted keys, no
/// whitespace), matching the Flutter app's encoder.
pub fn block_to_canonical_json(block: &Block) -> String {
    let value = serde_json::to_value(block).expect("block serializes");
    serde_json::to_string(&sort_value(value)).expect("value serializes")
}

/// Default location of Folio vaults on this machine
/// (`%APPDATA%/Folio/folio_vaults` on Windows), if it exists.
pub fn default_vaults_dir() -> Option<PathBuf> {
    vault::default_dir()
}

/// `repo/` directories under `vaults_dir` that contain a `tree.json`.
pub fn discover_vaults(vaults_dir: &Path) -> Vec<PathBuf> {
    vault::discover(vaults_dir)
}

/// Recursively sort object keys the way Dart does (UTF-16 code unit order).
fn sort_value(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            Value::Object(entries.into_iter().map(|(k, v)| (k, sort_value(v))).collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(sort_value).collect()),
        other => other,
    }
}

/// Canonical JSON of an arbitrary line (public helper for tools/tests).
pub fn canonicalize_json_line(line: &str) -> anyhow::Result<String> {
    let v: serde_json::Value = serde_json::from_str(line)?;
    Ok(serde_json::to_string(&sort_value(v))?)
}

/// Lowercase and drop the common Spanish accents, so "titulo" finds "Título".
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}
