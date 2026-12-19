//! UI-side document model: core `Block`s pre-digested for rendering.
//!
//! No GPUI types in here: everything is plain data so the structural logic on
//! top of it (`doc`, `ops`, `history`) can be unit-tested without a window.
//!
//! `prepare_blocks` is pure and `Send`, so it runs on the background executor
//! together with `load_blocks`. It only classifies blocks and computes running
//! numbers (cheap, O(n)); inline Markdown is parsed lazily, the first time a
//! block is rendered (`DocBlock::inline`), so opening a page of 10,000 blocks
//! costs only what its visible rows need.

use std::cell::OnceCell;
use std::ops::Range;
use std::sync::Arc;

use folio_core::{Block, Marks, Span};

use crate::table::Table;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Paragraph,
    H1,
    H2,
    H3,
    Bullet,
    /// Running number among consecutive numbered blocks at the same depth.
    Numbered(u32),
    Todo,
    Quote,
    Callout { icon: Option<Arc<str>> },
    Divider,
    Code { language: Option<Arc<str>> },
    Toggle,
    /// Table; `source` holds one of the two encodings (see `table.rs`).
    Table,
    /// Image; `source` is the attachment path or URL (see `image.rs`).
    Image,
    /// Anything we do not render natively (mermaid, kanban, ...).
    Other(Arc<str>),
}

impl Kind {
    /// Kinds that turn into a text field when clicked.
    pub fn is_editable(&self) -> bool {
        self.is_text() || matches!(self, Kind::Code { .. }) || crate::formula_view::is_source_kind(self)
    }

    /// Kinds whose `text` is Markdown-inline and can be edited as text.
    pub fn is_text(&self) -> bool {
        matches!(
            self,
            Kind::Paragraph
                | Kind::H1
                | Kind::H2
                | Kind::H3
                | Kind::Bullet
                | Kind::Numbered(_)
                | Kind::Todo
                | Kind::Quote
                | Kind::Callout { .. }
                | Kind::Toggle
        )
    }

    /// Bullet, numbered and todo items (the kinds Enter continues and Tab indents).
    pub fn is_list_like(&self) -> bool {
        matches!(self, Kind::Bullet | Kind::Numbered(_) | Kind::Todo)
    }

    /// Canonical `type` string used in `blocks.jsonl`.
    pub fn type_name(&self) -> String {
        match self {
            Kind::Paragraph => "paragraph".into(),
            Kind::H1 => "h1".into(),
            Kind::H2 => "h2".into(),
            Kind::H3 => "h3".into(),
            Kind::Bullet => "bullet".into(),
            Kind::Numbered(_) => "numbered".into(),
            Kind::Todo => "todo".into(),
            Kind::Quote => "quote".into(),
            Kind::Callout { .. } => "callout".into(),
            Kind::Divider => "divider".into(),
            Kind::Code { .. } => "code".into(),
            Kind::Toggle => "toggle".into(),
            Kind::Table => "table".into(),
            Kind::Image => "image".into(),
            Kind::Other(name) => name.to_string(),
        }
    }

    /// Same kind ignoring payloads such as the running number.
    pub fn same_family(&self, other: &Kind) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Like `same_family`, but kinds we do not render natively compare by name.
    pub fn same_choice(&self, other: &Kind) -> bool {
        match (self, other) {
            (Kind::Other(a), Kind::Other(b)) => a == b,
            _ => self.same_family(other),
        }
    }

    /// Kinds whose whole content is their `source` text, so "Convertir en" can turn one into
    /// another without losing anything: text, code, table, equation and Mermaid.
    pub fn is_convertible(&self) -> bool {
        self.is_text()
            || matches!(self, Kind::Code { .. } | Kind::Table)
            || matches!(self, Kind::Other(n) if &**n == "equation" || &**n == "mermaid")
    }
}

/// The `source` of a `from` block rewritten for a `to` block: a table leaves as Markdown pipe
/// text, and text becomes a table by reading it as one (a pasted Markdown table keeps its cells).
pub fn convert_source(from: &Kind, to: &Kind, src: &str) -> String {
    use crate::table::Style;
    match (matches!(from, Kind::Table), matches!(to, Kind::Table)) {
        (true, false) => {
            let mut t = Table::parse(src);
            t.style = Style::Pipe { lead: true, trail: true, spaced: true, crlf: false, final_newline: false };
            t.encode()
        }
        (false, true) => {
            let mut t = Table::parse(src.trim());
            t.style = Style::json();
            t.encode()
        }
        _ => src.to_string(),
    }
}

/// Displayed text of a block plus its formatted runs (see `DocBlock::inline`).
#[derive(Debug, Clone)]
pub struct Inline {
    /// Text as displayed (inline markers removed).
    pub display: Arc<str>,
    /// Only runs that carry formatting; sorted and non-overlapping.
    pub runs: Vec<InlineRun>,
}

/// A run of formatted text inside `Inline::display`.
#[derive(Debug, Clone)]
pub struct InlineRun {
    pub range: Range<usize>,
    pub marks: Marks,
    pub link: bool,
    /// The run is a `folio://open/<id>` mention of that page (see `mention.rs`).
    pub mention: Option<String>,
    /// The mention links to this block of the page (`folio://open/<id>#<block>`).
    pub block: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DocBlock {
    /// In-memory identity, unique within the page and stable across undo.
    /// (Persistent ids may repeat in damaged data, so lists key on this.)
    pub uid: u64,
    pub id: String,
    /// `type` string as loaded; replaced by the canonical name once the kind
    /// is changed, so untouched blocks round-trip unchanged.
    pub type_name: String,
    pub kind: Kind,
    pub depth: u32,
    pub checked: bool,
    /// `checked` as loaded, for non-todo blocks.
    pub checked_raw: Option<bool>,
    /// Original block text (Markdown-inline source, or raw payload).
    pub source: String,
    /// Parsed on first use (see `inline`), reset by `refresh`/`set_kind`.
    inline: OnceCell<Inline>,
    /// Table blocks: `source` parsed, on first use (see `table`).
    table: OnceCell<Arc<Table>>,
    /// Code blocks: highlighted runs of `source`, on first use (see `code_tokens`).
    hl: OnceCell<Arc<Vec<crate::code::Token>>>,
    /// Toggle blocks: children (deeper blocks that follow) are hidden.
    pub collapsed: bool,
    /// Unknown fields, preserved for a lossless round trip.
    pub extra: Map<String, Value>,
}

impl DocBlock {
    pub fn new_text(uid: u64, id: String, kind: Kind, depth: u32, text: String) -> Self {
        let mut b = DocBlock {
            uid,
            id,
            type_name: kind.type_name(),
            kind,
            depth,
            checked: false,
            checked_raw: None,
            source: text,
            inline: OnceCell::new(),
            table: OnceCell::new(),
            hl: OnceCell::new(),
            collapsed: false,
            extra: Map::new(),
        };
        b.refresh();
        b
    }

    /// Displayed text and formatted runs, parsed from `source` the first time
    /// they are asked for.
    pub fn inline(&self) -> &Inline {
        self.inline.get_or_init(|| match &self.kind {
            k if k.is_text() => {
                let (display, runs) = inline_runs(&self.source);
                Inline { display, runs }
            }
            Kind::Code { .. } => Inline { display: Arc::from(self.source.as_str()), runs: Vec::new() },
            _ => Inline { display: Arc::from(""), runs: Vec::new() },
        })
    }

    /// The parsed table of a `table` block (cached until the block changes).
    pub fn table(&self) -> &Arc<Table> {
        self.table.get_or_init(|| Arc::new(Table::parse(&self.source)))
    }

    /// Highlighted runs of a code block's source (cached until the block changes).
    pub fn code_tokens(&self) -> &Arc<Vec<crate::code::Token>> {
        self.hl.get_or_init(|| Arc::new(crate::code::highlight(self.code_language(), &self.source)))
    }

    /// Language id of a code block (the old app's default when none is stored).
    pub fn code_language(&self) -> &str {
        crate::code::effective_language(self.extra.get("codeLanguage").and_then(Value::as_str))
    }

    /// Whether a code block wraps long lines (`codeWrap`; off by default, like the old app).
    pub fn code_wrap(&self) -> bool {
        self.extra.get("codeWrap").and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn display(&self) -> &Arc<str> {
        &self.inline().display
    }

    pub fn runs(&self) -> &[InlineRun] {
        &self.inline().runs
    }

    /// Whether the inline text has been parsed yet (tests).
    #[cfg(test)]
    pub fn inline_parsed(&self) -> bool {
        self.inline.get().is_some()
    }

    /// Forget the parsed text; it is rebuilt from `source` when next needed.
    pub fn refresh(&mut self) {
        self.inline = OnceCell::new();
        self.table = OnceCell::new();
        self.hl = OnceCell::new();
    }

    /// Change the kind (canonical type name from now on).
    pub fn set_kind(&mut self, kind: Kind) {
        self.type_name = kind.type_name();
        self.kind = kind;
        self.inline = OnceCell::new();
        self.table = OnceCell::new();
        self.hl = OnceCell::new();
    }

    /// Back to a core block, for saving.
    pub fn to_core(&self) -> Block {
        let checked = if matches!(self.kind, Kind::Todo) {
            Some(self.checked)
        } else {
            self.checked_raw
        };
        Block {
            id: self.id.clone(),
            kind: self.type_name.clone(),
            text: self.source.clone(),
            depth: self.depth,
            checked,
            extra: self.extra.clone(),
        }
    }
}

/// Recompute the running numbers of numbered blocks.
pub fn renumber(blocks: &mut [DocBlock]) {
    // counters[d] = number of the last numbered block at depth d, 0 if the
    // run at that depth was interrupted.
    let mut counters: Vec<u32> = Vec::new();
    for b in blocks.iter_mut() {
        let depth = b.depth as usize;
        counters.truncate(depth + 1);
        while counters.len() < depth + 1 {
            counters.push(0);
        }
        if let Kind::Numbered(n) = &mut b.kind {
            counters[depth] += 1;
            *n = counters[depth];
        } else {
            counters[depth] = 0;
        }
    }
}

pub fn prepare_blocks(blocks: Vec<Block>) -> Vec<DocBlock> {
    let mut out = Vec::with_capacity(blocks.len());
    for (i, block) in blocks.into_iter().enumerate() {
        let kind = match block.kind.as_str() {
            "paragraph" | "text" => Kind::Paragraph,
            "h1" | "heading1" => Kind::H1,
            "h2" | "heading2" => Kind::H2,
            "h3" | "heading3" => Kind::H3,
            "bullet" | "bulleted" => Kind::Bullet,
            "numbered" => Kind::Numbered(0),
            "todo" | "checkbox" => Kind::Todo,
            "quote" => Kind::Quote,
            "callout" => Kind::Callout {
                icon: block
                    .extra
                    .get("icon")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(Arc::from),
            },
            "divider" => Kind::Divider,
            "code" => Kind::Code {
                language: block
                    .extra
                    .get("codeLanguage")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(Arc::from),
            },
            "toggle" => Kind::Toggle,
            "table" => Kind::Table,
            "image" => Kind::Image,
            other => Kind::Other(Arc::from(other)),
        };

        out.push(DocBlock {
            uid: i as u64,
            id: block.id,
            type_name: block.kind,
            kind,
            depth: block.depth,
            checked: block.checked.unwrap_or(false),
            checked_raw: block.checked,
            source: block.text,
            inline: OnceCell::new(),
            table: OnceCell::new(),
            hl: OnceCell::new(),
            collapsed: false,
            extra: block.extra,
        });
    }
    renumber(&mut out);
    out
}

/// Parse Markdown-inline text into display text plus formatted runs.
pub fn inline_runs(text: &str) -> (Arc<str>, Vec<InlineRun>) {
    let spans: Vec<Span> = folio_core::parse_inline(text);
    let mut display = String::with_capacity(text.len());
    let mut runs = Vec::new();
    for span in spans {
        let start = display.len();
        display.push_str(&span.text);
        let end = display.len();
        let m = span.marks;
        let formatted = m.bold || m.italic || m.code || m.strike || m.underline || m.highlight.is_some() || m.math;
        if (formatted || span.link.is_some()) && end > start {
            runs.push(InlineRun {
                range: start..end,
                marks: m,
                link: span.link.is_some(),
                mention: span.link.as_deref().and_then(crate::mention::page_id_of),
                block: span.link.as_deref().and_then(crate::mention::target_of).and_then(|(_, b)| b),
            });
        }
    }
    (Arc::from(display), runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(kind: &str, text: &str, depth: u32) -> Block {
        Block {
            id: format!("p_{text}"),
            kind: kind.into(),
            text: text.into(),
            depth,
            checked: None,
            extra: Map::new(),
        }
    }

    #[test]
    fn numbering_restarts_and_nests() {
        let blocks = prepare_blocks(vec![
            block("numbered", "a", 0),
            block("numbered", "b", 0),
            block("numbered", "c", 1),
            block("numbered", "d", 1),
            block("numbered", "e", 0),
            block("paragraph", "x", 0),
            block("numbered", "f", 0),
        ]);
        let nums: Vec<_> = blocks
            .iter()
            .map(|b| match b.kind {
                Kind::Numbered(n) => n,
                _ => 0,
            })
            .collect();
        assert_eq!(nums, vec![1, 2, 1, 2, 3, 0, 1]);
    }

    #[test]
    fn roundtrip_keeps_unmodified_fields() {
        let mut b = block("text", "hi **x**", 2);
        b.extra.insert("foo".into(), Value::from(3));
        b.checked = Some(true);
        let doc = prepare_blocks(vec![b.clone()]);
        assert_eq!(doc[0].to_core(), b);
    }

    #[test]
    fn kind_change_uses_canonical_name() {
        let mut doc = prepare_blocks(vec![block("text", "x", 0)]);
        doc[0].set_kind(Kind::Todo);
        let core = doc[0].to_core();
        assert_eq!(core.kind, "todo");
        assert_eq!(core.checked, Some(false));
    }

    /// Regression guard for the first-frame/load time of huge pages: preparing
    /// a page must not parse inline Markdown (that happens when a row is first
    /// rendered), so its cost stays O(n) with a tiny constant.
    #[test]
    fn preparing_a_10k_page_parses_nothing_until_rows_are_rendered() {
        let raw = crate::stress::stress_blocks(10_000);
        assert_eq!(raw.len(), 10_000);
        let t = std::time::Instant::now();
        let blocks = prepare_blocks(raw);
        let took = t.elapsed();
        assert!(blocks.iter().all(|b| !b.inline_parsed()), "inline text was parsed eagerly");
        // ~1 ms optimized, a few ms unoptimized; eager parsing was 10-16 ms.
        assert!(took < std::time::Duration::from_millis(250), "prepare_blocks took {took:?}");
        // Asking for the text parses just that block.
        let styled = blocks.iter().find(|b| b.kind.is_text() && b.source.contains("**")).expect("a bold block");
        assert!(!styled.display().contains("**"));
        assert!(styled.runs().iter().any(|r| r.marks.bold));
        assert_eq!(blocks.iter().filter(|b| b.inline_parsed()).count(), 1);
    }

    #[test]
    fn lazy_inline_follows_source_changes_after_refresh() {
        let mut b = prepare_blocks(vec![block("paragraph", "a **b**", 0)]).remove(0);
        assert_eq!(&**b.display(), "a b");
        b.source = "plain".into();
        b.refresh();
        assert_eq!(&**b.display(), "plain");
        assert!(b.runs().is_empty());
        b.set_kind(Kind::Code { language: None });
        assert_eq!(&**b.display(), "plain");
    }

    #[test]
    fn editable_kinds() {
        assert!(Kind::Quote.is_editable());
        assert!(Kind::Toggle.is_editable());
        assert!(!Kind::Divider.is_editable());
        assert!(Kind::Code { language: None }.is_editable());
        assert!(!Kind::Code { language: None }.is_text());
        assert!(!Kind::Image.is_editable());
    }

    #[test]
    fn convert_source_moves_tables_to_and_from_text() {
        let md = "| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let json = convert_source(&Kind::Paragraph, &Kind::Table, md);
        let t = Table::parse(&json);
        assert!(json.trim_start().starts_with('{'));
        assert_eq!(t.rows, vec![vec!["a".to_string(), "b".into()], vec!["1".into(), "2".into()]]);
        assert!(t.header);
        let back = convert_source(&Kind::Table, &Kind::Code { language: None }, &json);
        assert_eq!(back, "| a | b |\n| --- | --- |\n| 1 | 2 |");
        let mermaid = Kind::Other("mermaid".into());
        assert_eq!(convert_source(&Kind::Code { language: None }, &mermaid, "graph TD; A-->B"), "graph TD; A-->B");
        assert!(mermaid.is_convertible() && !Kind::Image.is_convertible());
        assert!(!mermaid.same_choice(&Kind::Other("equation".into())));
    }
}
