//! Markdown (CommonMark + GFM, wikilinks, Obsidian callouts, Notion asides) to Folio blocks.
//!
//! Raw HTML is never rendered: the only HTML read is Folio's own `<!-- folio … -->` markers,
//! Notion's `<aside>` callouts (text only, tags dropped) and `<details>` (a toggle); any other HTML block is kept as a code
//! block so nothing is lost and nothing runs.

use folio_i18n::tr;
use folio_core::{Block, Highlight, Ink, Marks, Span};
use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use serde_json::{Map, Value};

use crate::Tally;
use crate::inline::{rewrite_links, to_folio};

/// What a link address points to once resolved.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A page (its id in the notebook).
    Page(String),
    /// A file copied into the notebook: the address blocks keep (`attachments/<hash>.<ext>`).
    Asset { address: String, hash: Option<String> },
    /// Kept as written (web addresses, anchors, Folio links to pages outside the import).
    Url(String),
    /// Not followed (outside the import folder, unsafe scheme, missing): the label stays as text.
    Drop,
    /// A page that is not in the import (the note says why): the label stays as text.
    Missing(&'static str),
}

/// `![[Note]]` that shows another page inside this one (Obsidian's note embed).
#[derive(Debug, Clone, PartialEq)]
pub enum Embed {
    /// A page of the import, optionally one heading's section (`heading`) or one block (`block`: its anchor name,
    /// which the importer swaps for the block's id once the blocks exist).
    Page { id: String, heading: Option<String>, block: Option<String> },
    /// The note is not in the import (the name as written).
    Missing(String),
}

pub trait Resolver {
    fn resolve(&mut self, dest: &str, wiki: bool) -> Target;
    /// Whether the wiki image `![[dest]]` is a page embed (importers of Obsidian vaults say so).
    fn embed(&mut self, _dest: &str) -> Option<Embed> {
        None
    }
}

/// The `pageEmbed` block text: `{"pageId":…}` plus `heading` or `blockId`, or `{"missing":"name"}`.
fn embed_json(e: &Embed) -> String {
    let mut m = Map::new();
    match e {
        Embed::Page { id, heading, block } => {
            m.insert("pageId".into(), Value::String(id.clone()));
            if let Some(h) = heading {
                m.insert("heading".into(), Value::String(h.clone()));
            }
            if let Some(b) = block {
                m.insert("blockId".into(), Value::String(b.clone()));
            }
        }
        Embed::Missing(n) => {
            m.insert("missing".into(), Value::String(n.clone()));
        }
    }
    Value::Object(m).to_string()
}

pub struct Parsed {
    pub blocks: Vec<Block>,
    /// (attachment hash, block index).
    pub refs: Vec<(String, usize)>,
    pub notes: Tally,
}

pub const MARK_ATTR: &str = "<!-- folio ";
pub const MARK_BLOCK: &str = "<!-- folio-block ";
pub const MARK_END: &str = "<!-- /folio-block -->";

fn url_of(t: &Target) -> Option<String> {
    match t {
        Target::Page(id) => Some(format!("folio://open/{id}")),
        Target::Asset { address, .. } => Some(address.clone()),
        Target::Url(u) => Some(u.clone()),
        Target::Drop | Target::Missing(_) => None,
    }
}

struct Cur {
    kind: String,
    spans: Vec<Span>,
    checked: Option<bool>,
    depth: u32,
    extra: Map<String, Value>,
    /// The single asset link of the text, if every linked run points to it.
    assets: Vec<String>,
    /// A list item's own block (not yet written).
    item: bool,
}

struct Builder<'r> {
    r: &'r mut dyn Resolver,
    out: Vec<Block>,
    refs: Vec<(String, usize)>,
    pending_refs: Vec<String>,
    notes: Tally,
    cur: Option<Cur>,
    lists: Vec<bool>,
    items: u32,
    /// The open `<details>`: how many list items were open when each began.
    folds: Vec<u32>,
    quote: u32,
    quote_kind: Option<String>,
    /// Block that later paragraphs of the same quote, callout or `<aside>` are added to.
    merge_into: Option<usize>,
    aside: bool,
    /// The callout being read: what comes after its first words and is not one more line of them goes inside of it.
    held: Option<usize>,
    marks: Marks,
    link: Vec<Option<String>>,
    image: Option<(Target, String)>,
    embed: Option<Embed>,
    code: Option<(String, String)>,
    html: Option<String>,
    table: Option<(Vec<Vec<String>>, Vec<String>)>,
    skip: bool,
}

/// The first words of the diagram types Mermaid draws (<https://mermaid.js.org/intro/syntax-reference.html>).
const MERMAID_STARTS: &[&str] = &[
    "flowchart", "graph", "sequencediagram", "classdiagram", "statediagram", "statediagram-v2", "erdiagram", "journey",
    "gantt", "pie", "quadrantchart", "requirementdiagram", "gitgraph", "c4context", "c4container", "c4component",
    "c4dynamic", "c4deployment", "mindmap", "timeline", "zenuml", "sankey-beta", "xychart-beta", "block-beta",
    "packet-beta", "kanban", "architecture-beta", "radar-beta",
];

/// A fence label that names no language.
fn is_plain_label(low: &str) -> bool {
    matches!(low, "" | "text" | "txt" | "plain" | "plaintext" | "none" | "nohighlight" | "code")
}

/// Whether a code block is a Mermaid diagram: its first line that is not blank, a `%%` comment or front matter
/// starts with a diagram type.
fn looks_like_mermaid(code: &str) -> bool {
    let Some(first) = code.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("%%") && *l != "---") else {
        return false;
    };
    let word = first.split(|c: char| c.is_whitespace() || c == ':' || c == ';').next().unwrap_or("").to_ascii_lowercase();
    MERMAID_STARTS.contains(&word.as_str())
}

/// The app's id (`crates/app/src/code.rs`, the old app's 32 languages) for a fence label (lower case), with the
/// usual short names; no label at all is plain text (the app would otherwise show its default, Dart).
pub(crate) fn code_language(low: &str) -> Option<&'static str> {
    const IDS: &[&str] = &[
        "dart", "typescript", "javascript", "python", "json", "yaml", "markdown", "diff", "sql", "bash", "cpp", "java", "kotlin",
        "rust", "go", "xml", "css", "csharp", "php", "ruby", "swift", "r", "scala", "perl", "objectivec", "powershell",
        "dockerfile", "toml", "ini", "graphql", "protobuf", "plaintext",
    ];
    let id = match low {
        l if is_plain_label(l) => "plaintext",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "yml" => "yaml",
        "md" => "markdown",
        "sh" | "shell" | "zsh" | "console" => "bash",
        "c" | "c++" | "h" | "hpp" | "cc" => "cpp",
        "kt" | "kts" => "kotlin",
        "rs" => "rust",
        "golang" => "go",
        "html" | "xhtml" | "svg" => "xml",
        "c#" | "cs" => "csharp",
        "rb" => "ruby",
        "objc" | "objective-c" => "objectivec",
        "ps1" | "pwsh" => "powershell",
        "docker" => "dockerfile",
        "proto" => "protobuf",
        other => other,
    };
    IDS.iter().copied().find(|x| *x == id)
}

/// Removes the placeholders Confluence leaves for macros it does not convert to Markdown (its MCP server and its
/// exports, seen by the owner 2026-12-15): «[anchor macro]» before headings goes, and a line that is only another
/// macro («[toc macro]») is left out. Code fences are not touched.
pub(crate) fn drop_confluence_macros(md: &str) -> std::borrow::Cow<'_, str> {
    if !md.contains(" macro]") {
        return std::borrow::Cow::Borrowed(md);
    }
    let mut out = String::with_capacity(md.len());
    let mut fence: Option<&str> = None;
    for line in md.split_inclusive('\n') {
        let t = line.trim();
        if let Some(f) = fence {
            if t.starts_with(f) {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = Some(&t[..3]);
            out.push_str(line);
            continue;
        }
        let cleaned = ["[anchor macro]", "[Anchor macro]", "[ANCHOR MACRO]"].iter().fold(line.to_string(), |s, p| s.replace(p, ""));
        let c = cleaned.trim();
        let only_macro = c.len() > 8
            && c.starts_with('[')
            && c.ends_with(" macro]")
            && c[1..c.len() - 1].chars().all(|ch| ch.is_alphanumeric() || " -_".contains(ch));
        if only_macro || (c.is_empty() && !t.is_empty()) {
            continue;
        }
        if cleaned.len() == line.len() {
            out.push_str(line);
        } else {
            // «## [anchor macro] 3.1» → «## 3.1»: the space the macro left after the heading marks goes.
            let marks = c.chars().take_while(|ch| *ch == '#').count();
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(indent);
            if marks > 0 && c[marks..].starts_with(' ') {
                out.push_str(&c[..marks]);
                out.push(' ');
                out.push_str(c[marks..].trim_start());
            } else {
                out.push_str(c);
            }
            if line.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Parse a Markdown body (front matter already removed).
pub fn parse(md: &str, r: &mut dyn Resolver) -> Parsed {
    let md = drop_confluence_macros(md);
    let md = &*hold_inks(&md);
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_MATH;
    let mut b = Builder {
        r,
        out: Vec::new(),
        refs: Vec::new(),
        pending_refs: Vec::new(),
        notes: Tally::default(),
        cur: None,
        lists: Vec::new(),
        items: 0,
        folds: Vec::new(),
        quote: 0,
        quote_kind: None,
        merge_into: None,
        aside: false,
        held: None,
        marks: Marks::default(),
        link: Vec::new(),
        image: None,
        embed: None,
        code: None,
        html: None,
        table: None,
        skip: false,
    };
    for ev in Parser::new_ext(md, opts) {
        b.event(ev);
    }
    b.flush();
    if md.contains(HELD) {
        // What was no colour after all (it was in code, in an address…).
        for x in &mut b.out {
            x.text = x.text.replace(HELD, "~");
            if let Ok(t) = serde_json::to_string(&x.extra)
                && t.contains(HELD)
            {
                x.extra = serde_json::from_str(&t.replace(HELD, "~")).unwrap_or_default();
            }
        }
    }
    Parsed { blocks: b.out, refs: b.refs, notes: b.notes }
}

fn level(l: HeadingLevel) -> (&'static str, bool) {
    match l {
        HeadingLevel::H1 => ("h1", false),
        HeadingLevel::H2 => ("h2", false),
        HeadingLevel::H3 => ("h3", false),
        _ => ("h3", true),
    }
}

fn ext_kind(addr: &str) -> &'static str {
    let e = addr.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match e.as_str() {
        "mp3" | "wav" | "ogg" | "m4a" | "flac" | "aac" | "opus" => "audio",
        "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" => "video",
        _ => "file",
    }
}

/// The block kind for an address: `image` for pictures, else audio, video or `file`.
pub(crate) fn media_kind(addr: &str) -> &'static str {
    let e = addr.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match e.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "heic" | "ico" | "tif" | "tiff" => "image",
        _ => ext_kind(addr),
    }
}

/// Text of an HTML fragment with the tags dropped and the common entities decoded.
fn strip_tags(html: &str) -> String {
    let mut o = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => o.push(c),
            _ => {}
        }
    }
    o.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// JSON of a marker comment (`>` was written as `>` so `-->` cannot occur inside).
fn marker_json(html: &str, prefix: &str) -> Option<Value> {
    let t = html.trim();
    let body = t.strip_prefix(prefix)?.strip_suffix("-->")?;
    let body = body.strip_suffix('/').unwrap_or(body).trim();
    serde_json::from_str(body).ok()
}

impl Builder<'_> {
    fn depth(&self) -> u32 {
        self.items + self.folds.len() as u32 + u32::from(self.held.is_some())
    }

    /// Markdown found inside an HTML block, as blocks here.
    fn push_inner(&mut self, md: &str) {
        if md.trim().is_empty() {
            return;
        }
        let sub = parse(md, &mut *self.r);
        self.notes.merge(sub.notes);
        let (from, depth) = (self.out.len(), self.depth());
        self.refs.extend(sub.refs.into_iter().map(|(h, ix)| (h, ix + from)));
        self.out.extend(sub.blocks.into_iter().map(|mut b| {
            b.depth += depth;
            b
        }));
    }

    /// `<details><summary>Title</summary>…</details>`: a toggle, what it holds one level in. The opening and the
    /// closing tags usually come in HTML blocks of their own, with ordinary Markdown between them.
    fn details(&mut self, html: &str) -> bool {
        let low = html.to_ascii_lowercase();
        let tag = |from: usize| {
            ["<details", "</details", "<summary", "</summary"]
                .iter()
                .enumerate()
                .filter_map(|(n, t)| {
                    let i = low[from..].find(t)? + from;
                    let after = low[i + t.len()..].chars().next();
                    (after.is_none_or(|c| c == '>' || c.is_whitespace())).then_some((i, n))
                })
                .min()
        };
        if tag(0).is_none() {
            return false;
        }
        self.flush();
        self.merge_into = None;
        let end_of = |i: usize| low[i..].find('>').map_or(html.len(), |e| i + e + 1);
        let mut at = 0;
        let mut title: Option<usize> = None;
        while let Some((i, n)) = tag(at) {
            self.push_inner(&html[at..i]);
            at = end_of(i);
            match n {
                0 => {
                    title = Some(self.out.len());
                    self.push_block(Block { id: String::new(), kind: "toggle".into(), text: String::new(), depth: self.depth(), checked: None, extra: Map::new() });
                    self.folds.push(self.items);
                }
                1 => {
                    self.folds.pop();
                }
                2 => {
                    let close = low[at..].find("</summary").map_or(html.len(), |e| at + e);
                    let sub = parse(html[at..close].trim(), &mut *self.r);
                    let text = sub.blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" ");
                    let ix = title.take().or_else(|| self.out.iter().rposition(|b| b.kind == "toggle").filter(|&ix| ix + 1 == self.out.len() && self.out[ix].text.is_empty()));
                    match ix {
                        Some(ix) => {
                            self.refs.extend(sub.refs.into_iter().map(|(h, _)| (h, ix)));
                            self.out[ix].text = text;
                        }
                        None => self.push_inner(&html[at..close]),
                    }
                    at = end_of(close.min(low.len()));
                }
                _ => {}
            }
        }
        self.push_inner(&html[at.min(html.len())..]);
        true
    }

    fn text_kind(&self) -> String {
        if self.quote > 0 || self.aside {
            if self.quote_kind.is_some() || self.aside { "callout".into() } else { "quote".into() }
        } else {
            "paragraph".into()
        }
    }

    fn ensure_cur(&mut self) {
        if self.cur.is_none() {
            let kind = self.text_kind();
            self.cur = Some(Cur { kind, spans: Vec::new(), checked: None, depth: self.depth(), extra: Map::new(), assets: Vec::new(), item: false });
        }
    }

    fn push_text(&mut self, t: &str, code: bool) {
        if let Some((_, alt)) = self.image.as_mut() {
            alt.push_str(t);
            return;
        }
        self.ensure_cur();
        let mut marks = self.marks;
        marks.code = code;
        let link = self.link.last().cloned().flatten();
        let c = self.cur.as_mut().unwrap();
        match &link {
            Some(l) => c.assets.retain(|a| a == l),
            None if !t.trim().is_empty() => c.assets.clear(),
            None => {}
        }
        c.spans.push(Span { text: t.to_string(), marks, link });
    }

    /// `$$…$$`: an equation block when it opens a plain paragraph (Obsidian, Notion and Folio's
    /// own export write it on lines of its own); inside other text it stays as written.
    fn display_math(&mut self, t: &str) {
        let alone = self.image.is_none() && self.cur.as_ref().is_some_and(|c| c.kind == "paragraph" && !c.item && c.spans.is_empty());
        if !alone {
            self.push_text(&format!("$${t}$$"), false);
            return;
        }
        self.cur = None;
        let text = t.trim_matches('\n').trim_end().to_string();
        self.push_block(Block { id: String::new(), kind: "equation".into(), text, depth: self.depth(), checked: None, extra: Map::new() });
    }

    fn push_block(&mut self, b: Block) {
        let ix = self.out.len();
        for h in self.pending_refs.drain(..) {
            self.refs.push((h, ix));
        }
        self.out.push(b);
    }

    fn flush(&mut self) {
        let Some(mut c) = self.cur.take() else { return };
        c.spans = highlights(std::mem::take(&mut c.spans));
        let text = to_folio(&c.spans);
        let mut kind = c.kind;
        let mut extra = c.extra;
        let mut out_text = text;
        if kind == "paragraph" && !c.spans.is_empty() && c.assets.len() == 1 && c.spans.iter().all(|s| s.link.as_deref() == Some(c.assets[0].as_str())) {
            let addr = c.assets[0].clone();
            kind = ext_kind(&addr).to_string();
            out_text = c.spans.iter().map(|s| s.text.as_str()).collect::<String>().trim().to_string();
            extra.insert("url".into(), Value::String(addr));
        }
        if (kind == "quote" || kind == "callout") && self.merge_into.is_none() {
            // Obsidian callout: `> [!type] Title`.
            if let Some(rest) = out_text.strip_prefix("\\[!").or_else(|| out_text.strip_prefix("[!"))
                && let Some(end) = rest.find(']')
            {
                kind = "callout".into();
                out_text = rest[end + 1..].trim_start_matches(['-', '+']).trim().to_string();
            }
        }
        if let Some(ix) = self.merge_into
            && (kind == "quote" || kind == "callout")
            && ix + 1 == self.out.len()
        {
            let t = &mut self.out[ix].text;
            if !t.is_empty() {
                t.push('\n');
            }
            t.push_str(&out_text);
            for h in self.pending_refs.drain(..) {
                self.refs.push((h, ix));
            }
            return;
        }
        // More words of a callout after a list or a picture of it.
        if self.held.is_some() && (kind == "quote" || kind == "callout") {
            kind = "paragraph".into();
        }
        let merge = kind == "quote" || kind == "callout";
        let holds = kind == "callout";
        self.push_block(Block { id: String::new(), kind, text: out_text, depth: c.depth, checked: c.checked, extra });
        if merge && (self.quote > 0 || self.aside) {
            self.merge_into = Some(self.out.len() - 1);
            if holds {
                self.held = self.merge_into;
            }
        }
    }

    fn address(&mut self, s: &str) -> String {
        let t = s.trim();
        if t.is_empty() || t.starts_with("http://") || t.starts_with("https://") || t.starts_with("attachments/") || t.contains('\n') || t.contains("](") {
            return s.to_string();
        }
        match self.r.resolve(t, false) {
            Target::Asset { address, hash } => {
                if let Some(h) = hash {
                    self.pending_refs.push(h);
                }
                address
            }
            other => url_of(&other).unwrap_or_else(|| s.to_string()),
        }
    }

    fn links_in(&mut self, text: &str) -> String {
        let mut hashes = Vec::new();
        let r = &mut *self.r;
        let out = rewrite_links(text, |u| {
            if u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:") {
                return None;
            }
            match r.resolve(u, false) {
                Target::Asset { address, hash } => {
                    hashes.extend(hash);
                    Some(address)
                }
                Target::Drop | Target::Missing(_) => None,
                t => url_of(&t),
            }
        });
        self.pending_refs.extend(hashes);
        out
    }

    /// A block written whole by a `folio-block` marker.
    fn block_from(&mut self, v: &Value) -> Option<Vec<Block>> {
        let o = v.as_object()?;
        // Columns with blocks of the page in them: those are taken out first, and each is read as what it is.
        if o.get("type")? == folio_core::columns::LIST {
            let depth = o.get("depth").and_then(Value::as_u64).map_or(self.depth(), |d| d.min(64) as u32);
            let list = Block { id: String::new(), kind: folio_core::columns::LIST.into(), text: o.get("text").and_then(Value::as_str).unwrap_or_default().to_string(), depth, checked: None, extra: Map::new() };
            let mut parts = folio_core::columns::scatter(vec![list]);
            if parts.len() > 1 {
                for (i, b) in parts.iter_mut().enumerate() {
                    let mut own = Map::from_iter([("type".to_string(), Value::from(b.kind.clone())), ("text".into(), Value::from(b.text.clone())), ("extra".into(), Value::Object(b.extra.clone()))]);
                    if i == 0 {
                        own = Map::from_iter(o.iter().map(|(k, v)| (k.clone(), v.clone())));
                        own.insert("text".into(), Value::from(b.text.clone()));
                    }
                    self.apply(b, &own);
                }
                return Some(parts);
            }
        }
        let kind = o.get("type")?.as_str()?.to_string();
        let mut b = Block { id: String::new(), kind, text: String::new(), depth: 0, checked: None, extra: Map::new() };
        b.depth = self.depth();
        self.apply(&mut b, o);
        Some(vec![b])
    }

    fn apply(&mut self, b: &mut Block, o: &Map<String, Value>) {
        if let Some(k) = o.get("type").and_then(Value::as_str) {
            b.kind = k.to_string();
        }
        let media = matches!(b.kind.as_str(), "image" | "file" | "audio" | "video");
        if let Some(t) = o.get("text").and_then(Value::as_str) {
            b.text = if b.kind == "pageEmbed" {
                // A Folio export: the target page has a new id in this import.
                match serde_json::from_str::<Value>(t) {
                    Ok(Value::Object(mut m)) => {
                        if let Some(Target::Page(new)) = m.get("pageId").and_then(Value::as_str).map(|id| self.r.resolve(&format!("folio://open/{id}"), false)) {
                            m.insert("pageId".into(), Value::String(new));
                        }
                        Value::Object(m).to_string()
                    }
                    _ => t.to_string(),
                }
            } else if media {
                self.address(t)
            } else if b.kind == "drive" {
                crate::drive::rewrite_urls(t, &mut |u| self.address(u))
            } else if crate::composite::is_composite(&b.kind) {
                let t = crate::composite::rewrite_media(t, &mut |u| self.address(u));
                self.links_in(&t)
            } else {
                self.links_in(t)
            };
        }
        if let Some(c) = o.get("checked") {
            b.checked = c.as_bool();
        }
        if let Some(d) = o.get("depth").and_then(Value::as_u64) {
            b.depth = d.min(64) as u32;
        }
        if let Some(Value::Object(e)) = o.get("extra") {
            let mut e = e.clone();
            if let Some(u) = e.get("url").and_then(Value::as_str).map(str::to_string) {
                let a = self.address(&u);
                e.insert("url".into(), Value::String(a));
            }
            b.extra = e;
        }
    }

    fn html_block(&mut self, html: String) {
        let t = html.trim();
        if t == MARK_END {
            self.skip = false;
            return;
        }
        if self.skip {
            return;
        }
        if t.starts_with(MARK_BLOCK) {
            self.flush();
            if let Some(b) = marker_json(t, MARK_BLOCK).and_then(|v| self.block_from(&v)) {
                for b in b {
                    self.push_block(b);
                }
                self.merge_into = None;
                self.skip = !t.ends_with("/-->");
            }
            return;
        }
        if t.starts_with(MARK_ATTR) {
            self.flush();
            if let (Some(Value::Object(o)), Some(_)) = (marker_json(t, MARK_ATTR), self.out.last()) {
                let mut b = self.out.pop().unwrap();
                let ix = self.out.len();
                self.apply(&mut b, &o);
                for h in self.pending_refs.drain(..) {
                    self.refs.push((h, ix));
                }
                self.out.push(b);
            }
            return;
        }
        let lower = t.to_ascii_lowercase();
        if lower.starts_with("<aside") {
            self.flush();
            let closed = lower.contains("</aside>");
            let inner = strip_tags(t);
            let inner = inner.trim();
            let mut extra = Map::new();
            let mut text = inner.to_string();
            if let Some(first) = inner.chars().next().filter(|c| !c.is_alphanumeric() && !c.is_ascii()) {
                let mut icon = String::from(first);
                let rest: String = inner.chars().skip(1).collect();
                let rest_trim = rest.trim_start_matches('\u{fe0f}');
                if rest.len() != rest_trim.len() {
                    icon.push('\u{fe0f}');
                }
                extra.insert("icon".into(), Value::String(icon));
                text = rest_trim.trim().to_string();
            }
            // Notion writes Markdown inside the tag (CommonMark would show it raw).
            let sub = parse(&text, &mut *self.r);
            // Its first lines are its words; the rest goes inside of it.
            let lines = sub.blocks.iter().take_while(|b| b.kind == "paragraph" && b.depth == 0).count();
            let text = sub.blocks[..lines].iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
            let (depth, more) = (self.depth(), sub.blocks.len() > lines);
            let (own, of_kids): (Vec<_>, Vec<_>) = sub.refs.into_iter().partition(|(_, ix)| *ix < lines);
            self.pending_refs.extend(own.into_iter().map(|(h, _)| h));
            self.push_block(Block { id: String::new(), kind: "callout".into(), text, depth, checked: None, extra });
            let at = self.out.len() - 1;
            self.refs.extend(of_kids.into_iter().map(|(h, ix)| (h, at + 1 + ix - lines)));
            for mut b in sub.blocks.into_iter().skip(lines) {
                b.depth += depth + 1;
                self.push_block(b);
            }
            self.aside = !closed;
            self.held = (!closed).then_some(at);
            self.merge_into = self.held.filter(|_| !more);
            return;
        }
        if lower.starts_with("</aside") {
            self.flush();
            self.aside = false;
            self.merge_into = None;
            self.held = None;
            return;
        }
        if t.starts_with("<!--") && t.ends_with("-->") {
            return;
        }
        if self.details(t) {
            return;
        }
        self.flush();
        self.notes.add(&tr!("store-import-note-html"), None);
        let mut extra = Map::new();
        extra.insert("codeLanguage".into(), Value::String("html".into()));
        self.push_block(Block { id: String::new(), kind: "code".into(), text: t.to_string(), depth: self.depth(), checked: None, extra });
    }

    fn event(&mut self, ev: Event<'_>) {
        if let Some(h) = self.html.as_mut() {
            match ev {
                Event::Html(t) | Event::Text(t) => h.push_str(&t),
                Event::End(TagEnd::HtmlBlock) => {
                    let h = self.html.take().unwrap();
                    self.html_block(h);
                }
                _ => {}
            }
            return;
        }
        if self.skip {
            if let Event::Start(Tag::HtmlBlock) = ev {
                self.html = Some(String::new());
            }
            return;
        }
        if let Some((_, s)) = self.code.as_mut() {
            match ev {
                Event::Text(t) => s.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, mut s) = self.code.take().unwrap();
                    if s.ends_with('\n') {
                        s.pop();
                    }
                    // ```mermaid is a diagram and ```math an equation (GitHub, GitLab, Obsidian and
                    // the exports of the old Folio write them this way). A fence with no language whose
                    // first line is a Mermaid diagram is one too (Confluence's code macro gives it so).
                    let low = lang.to_ascii_lowercase();
                    let kind = match low.as_str() {
                        "mermaid" | "mmd" => "mermaid",
                        "math" => "equation",
                        _ if is_plain_label(&low) && looks_like_mermaid(&s) => "mermaid",
                        _ => "code",
                    };
                    if matches!(low.as_str(), "dataview" | "dataviewjs") {
                        self.notes.add(&tr!("store-import-note-dataview"), None);
                    }
                    let mut extra = Map::new();
                    if kind == "code" {
                        // The app's id for the usual labels; one it does not know stays as written.
                        let id = code_language(&low).map(str::to_string).unwrap_or(lang);
                        extra.insert("codeLanguage".into(), Value::String(id));
                    }
                    self.push_block(Block { id: String::new(), kind: kind.into(), text: s, depth: self.depth(), checked: None, extra });
                }
                _ => {}
            }
            return;
        }
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.push_text(&t, false),
            Event::Code(t) => self.push_text(&t, true),
            // Folio has no inline equations: `$…$` stays in the text as it was written.
            Event::InlineMath(t) => self.push_text(&format!("${t}$"), false),
            Event::DisplayMath(t) => self.display_math(&t),
            Event::SoftBreak | Event::HardBreak => self.push_text("\n", false),
            Event::InlineHtml(h) | Event::Html(h) => {
                let l = h.trim().to_ascii_lowercase();
                match l.as_str() {
                    "<br>" | "<br/>" | "<br />" => self.push_text("\n", false),
                    "<u>" => self.marks.underline = true,
                    "</u>" => self.marks.underline = false,
                    // HTML highlights: Notion's `<mark class="highlight-yellow">`, Highlightr's
                    // `<mark style="background: #FFF3A3A6;">` / `<mark class="hltr-green">`.
                    _ if l == "<mark>" || l.starts_with("<mark ") => self.marks.highlight = Some(mark_colour(&l)),
                    "</mark>" => self.marks.highlight = None,
                    _ if l.starts_with("<!--") => {}
                    _ => self.push_text(&h, false),
                }
            }
            Event::FootnoteReference(f) => self.push_text(&format!("[^{f}]"), false),
            Event::Rule => {
                self.flush();
                self.merge_into = None;
                self.push_block(Block { id: String::new(), kind: "divider".into(), text: String::new(), depth: self.depth(), checked: None, extra: Map::new() });
            }
            Event::TaskListMarker(done) => {
                if let Some(c) = self.cur.as_mut().filter(|c| c.item) {
                    c.kind = "todo".into();
                    c.checked = Some(done);
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if self.cur.as_ref().is_some_and(|c| c.item && c.spans.is_empty()) {
                    return;
                }
                self.flush();
                self.ensure_cur();
            }
            Tag::Heading { level: l, .. } => {
                self.flush();
                self.merge_into = None;
                let (k, approx) = level(l);
                if approx {
                    self.notes.add(&tr!("store-import-note-headings"), None);
                }
                self.cur = Some(Cur { kind: k.into(), spans: Vec::new(), checked: None, depth: self.depth(), extra: Map::new(), assets: Vec::new(), item: false });
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.quote += 1;
                if self.quote == 1 {
                    self.merge_into = None;
                    self.quote_kind = kind.map(|k| match k {
                        BlockQuoteKind::Note => "note",
                        BlockQuoteKind::Tip => "tip",
                        BlockQuoteKind::Important => "important",
                        BlockQuoteKind::Warning => "warning",
                        BlockQuoteKind::Caution => "caution",
                    }.to_string());
                }
            }
            Tag::CodeBlock(k) => {
                self.flush();
                self.merge_into = None;
                let lang = match k {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::HtmlBlock => {
                self.html = Some(String::new());
            }
            Tag::List(first) => {
                self.flush();
                self.merge_into = None;
                self.lists.push(first.is_some());
            }
            Tag::Item => {
                self.flush();
                self.merge_into = None;
                let kind = if self.lists.last() == Some(&true) { "numbered" } else { "bullet" };
                let depth = self.depth();
                self.items += 1;
                self.cur = Some(Cur { kind: kind.into(), spans: Vec::new(), checked: None, depth, extra: Map::new(), assets: Vec::new(), item: true });
            }
            Tag::Table(_) => {
                self.flush();
                self.merge_into = None;
                self.table = Some((Vec::new(), Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((_, row)) = self.table.as_mut() {
                    row.clear();
                }
            }
            Tag::TableCell => {
                self.cur = Some(Cur { kind: "cell".into(), spans: Vec::new(), checked: None, depth: 0, extra: Map::new(), assets: Vec::new(), item: false });
            }
            Tag::Emphasis => self.marks.italic = true,
            Tag::Strong => self.marks.bold = true,
            Tag::Strikethrough => self.marks.strike = true,
            Tag::Link { link_type, dest_url, .. } => {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                let t = self.r.resolve(&dest_url, wiki);
                match &t {
                    Target::Drop => self.notes.add(&tr!("store-import-note-links-dropped"), Some(&dest_url)),
                    Target::Missing(why) => self.notes.add(why, Some(&dest_url)),
                    _ => {}
                }
                let url = url_of(&t);
                if let (Target::Asset { address, hash }, true) = (&t, self.image.is_none()) {
                    self.ensure_cur();
                    if let Some(h) = hash {
                        self.pending_refs.push(h.clone());
                    }
                    let c = self.cur.as_mut().unwrap();
                    if c.spans.iter().all(|s| s.text.trim().is_empty()) {
                        c.assets = vec![address.clone()];
                    }
                }
                self.link.push(url);
            }
            Tag::Image { link_type, dest_url, .. } => {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                self.embed = if wiki { self.r.embed(&dest_url) } else { None };
                let t = if self.embed.is_some() { Target::Drop } else { self.r.resolve(&dest_url, wiki) };
                if matches!(t, Target::Drop | Target::Missing(_)) && self.embed.is_none() {
                    self.notes.add(&tr!("store-import-note-images-missing"), Some(&dest_url));
                }
                self.image = Some((t, String::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
                if self.quote == 0 {
                    self.quote_kind = None;
                    self.merge_into = None;
                    self.held = None;
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                self.items = self.items.saturating_sub(1);
                // (a `<details>` nobody closed ends with its list item)
                self.folds.retain(|n| *n <= self.items);
            }
            TagEnd::TableCell => {
                let c = self.cur.take();
                if let Some((_, row)) = self.table.as_mut() {
                    row.push(c.map(|c| to_folio(&highlights(c.spans))).unwrap_or_default());
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some((rows, row)) = self.table.as_mut() {
                    rows.push(std::mem::take(row));
                }
            }
            TagEnd::Table => {
                if let Some((rows, _)) = self.table.take() {
                    let text = crate::table::encode(&rows);
                    self.push_block(Block { id: String::new(), kind: "table".into(), text, depth: self.depth(), checked: None, extra: Map::new() });
                }
            }
            TagEnd::Emphasis => self.marks.italic = false,
            TagEnd::Strong => self.marks.bold = false,
            TagEnd::Strikethrough => self.marks.strike = false,
            TagEnd::Link => {
                self.link.pop();
            }
            TagEnd::Image => {
                let Some((t, alt)) = self.image.take() else { return };
                if let Some(e) = self.embed.take() {
                    let alone = self.quote == 0 && !self.aside && self.cur.as_ref().is_none_or(|c| (c.kind == "paragraph" || c.item) && c.spans.iter().all(|s| s.text.trim().is_empty()));
                    if alone {
                        self.cur = None;
                        self.push_block(Block { id: String::new(), kind: "pageEmbed".into(), text: embed_json(&e), depth: self.depth(), checked: None, extra: Map::new() });
                    } else {
                        // Inside a sentence, a quote or a callout there is no room for a page: a link.
                        self.notes.add(&tr!("store-import-note-inline-embeds"), None);
                        match e {
                            Embed::Page { id, .. } => {
                                self.link.push(Some(format!("folio://open/{id}")));
                                let shown = if alt.is_empty() { tr!("store-import-page") } else { alt.to_string() };
                                self.push_text(&shown, false);
                                self.link.pop();
                            }
                            Embed::Missing(n) => self.push_text(&n, false),
                        }
                    }
                    return;
                }
                match t {
                    Target::Asset { .. } | Target::Url(_) => {
                        let addr = url_of(&t).unwrap();
                        let keep_item = self.cur.as_ref().is_some_and(|c| c.item || !c.spans.iter().all(|s| s.text.trim().is_empty()));
                        if keep_item {
                            self.flush();
                        } else {
                            self.cur = None;
                        }
                        if let Target::Asset { hash: Some(h), .. } = &t {
                            self.pending_refs.push(h.clone());
                        }
                        let mut extra = Map::new();
                        let text = if alt.trim().is_empty() {
                            addr
                        } else {
                            extra.insert("url".into(), Value::String(addr));
                            alt
                        };
                        self.push_block(Block { id: String::new(), kind: "image".into(), text, depth: self.depth(), checked: None, extra });
                    }
                    Target::Page(id) => {
                        let label = if alt.is_empty() { tr!("store-import-page") } else { alt };
                        self.link.push(Some(format!("folio://open/{id}")));
                        self.push_text(&label, false);
                        self.link.pop();
                    }
                    Target::Drop | Target::Missing(_) => self.push_text(&alt, false),
                }
            }
            _ => {}
        }
    }
}

/// The colour of an HTML `<mark …>` (lower-cased): a `background` in its style, the nearest of
/// Folio's; else a colour name in its class (`highlight-pink`, `highlight-blue_background`,
/// `hltr-green`); else yellow.
fn mark_colour(tag: &str) -> Highlight {
    if let Some(at) = tag.find("background") {
        let rest = tag[at..].trim_start_matches("background-color").trim_start_matches("background");
        let value = rest.trim_start().trim_start_matches(':').trim_start();
        let end = value.find([';', '"', '\'', '>']).unwrap_or(value.len());
        // `rgba(…)` holds commas and spaces: up to its closing parenthesis.
        let end = if value.starts_with("rgb") { value.find(')').map(|p| p + 1).unwrap_or(end) } else { end };
        if let Some(h) = Highlight::from_css(&value[..end]) {
            return h;
        }
    }
    if let Some(at) = tag.find("class=") {
        let v = tag[at + 6..].trim_start_matches(['"', '\'']);
        let v = &v[..v.find(['"', '\'', '>']).unwrap_or(v.len())];
        for c in v.split_whitespace() {
            let name = c.trim_start_matches("highlight-").trim_start_matches("hltr-").trim_end_matches("_background");
            if name != c {
                return Highlight::from_name(name);
            }
        }
    }
    Highlight::Yellow
}

/// Stands for the `~` of a coloured text while the Markdown is read: to CommonMark `~={red}text=~` would be
/// struck text.
const HELD: char = '\u{F8F2}';

/// `~={red}text=~` (Folio's letter colours, and Obsidian's Fast Text Color), found by Folio's own rule
/// inside each paragraph, with [`HELD`] for its two `~`.
fn hold_inks(md: &str) -> std::borrow::Cow<'_, str> {
    if !md.contains("~={") {
        return md.into();
    }
    let mut chars: Vec<char> = md.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if folio_core::ink_open(&chars, i, chars.len()).is_some() {
            let blank = |k: &usize| chars[*k] == '\n' && chars[k + 1..].iter().find(|c| !matches!(c, ' ' | '\t' | '\r')).is_none_or(|c| *c == '\n');
            let end = (i..chars.len()).find(blank).unwrap_or(chars.len());
            if let Some(after) = folio_core::skip_ink(&chars, i, end) {
                chars[i] = HELD;
                chars[after - 1] = HELD;
                // (what is inside may be escaped: it stays as it is)
                i = after;
                continue;
            }
        }
        i += 1;
    }
    chars.into_iter().collect::<String>().into()
}

/// The coloured texts [`hold_inks`] found, as the ink mark.
fn inks(spans: Vec<Span>) -> Vec<Span> {
    if !spans.iter().any(|s| s.text.contains(HELD)) {
        return spans;
    }
    let chars: Vec<(char, usize)> = spans.iter().enumerate().flat_map(|(i, s)| s.text.chars().map(move |c| (c, i))).collect();
    let held = |k: usize| chars[k].0 == HELD && !spans[chars[k].1].marks.code;
    // (what `ink_open` reads begins with a `~`)
    let flat: Vec<char> = chars.iter().map(|c| if c.0 == HELD { '~' } else { c.0 }).collect();
    let mut out: Vec<Span> = Vec::new();
    let mut put = |c: char, si: usize, ink: Option<Ink>| {
        let mut marks = spans[si].marks;
        marks.ink = ink.or(marks.ink);
        match out.last_mut() {
            Some(l) if l.marks == marks && l.link == spans[si].link => l.text.push(c),
            _ => out.push(Span { text: c.to_string(), marks, link: spans[si].link.clone() }),
        }
    };
    let mut i = 0;
    while i < chars.len() {
        if held(i)
            && let Some((start, ink)) = folio_core::ink_open(&flat, i, flat.len())
            && let Some(close) = (start + 1..chars.len()).find(|&k| held(k) && chars[k - 1].0 == '=')
        {
            (start..close - 1).for_each(|k| put(chars[k].0, chars[k].1, Some(ink)));
            i = close + 1;
            continue;
        }
        put(chars[i].0, chars[i].1, None);
        i += 1;
    }
    out
}

/// `==text==` (Obsidian's highlight; CommonMark leaves it as text): the pairs, found by Folio's own
/// rule (no space inside the markers, never in code or across a link), become the highlight mark.
/// Unpaired `==` stays text. It runs over the whole block so a pair can enclose other emphasis.
fn highlights(spans: Vec<Span>) -> Vec<Span> {
    let spans = inks(spans);
    if !spans.iter().any(|s| s.text.contains("==")) {
        return spans;
    }
    // One entry per char: (char, its span), so marks and links survive.
    let chars: Vec<(char, usize)> = spans.iter().enumerate().flat_map(|(i, s)| s.text.chars().map(move |c| (c, i))).collect();
    let plain = |k: usize| !spans[chars[k].1].marks.code && !spans[chars[k].1].marks.math;
    let pair = |k: usize| k + 1 < chars.len() && chars[k].0 == '=' && chars[k + 1].0 == '=' && plain(k) && plain(k + 1);
    let link = |k: usize| &spans[chars[k].1].link;
    let mut on: Vec<Option<Highlight>> = vec![None; chars.len()];
    let flat: Vec<char> = chars.iter().map(|c| c.0).collect();
    let mut drop = vec![false; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        // `=={green}`: Folio's own colours (Quill and pasted Folio text write them).
        let open = if pair(i) { folio_core::highlight_open(&flat, i, flat.len()) } else { None };
        if let Some((start, colour)) = open {
            let mut j = start + 1;
            let mut close = None;
            while j + 1 < chars.len() && link(j) == link(i) {
                if pair(j) && !chars[j - 1].0.is_whitespace() {
                    close = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(j) = close {
                drop[i..start].iter_mut().for_each(|x| *x = true);
                drop[j] = true;
                drop[j + 1] = true;
                on[start..j].iter_mut().for_each(|x| *x = Some(colour));
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }
    let mut out: Vec<Span> = Vec::new();
    for (k, &(c, si)) in chars.iter().enumerate() {
        if drop[k] {
            continue;
        }
        let mut marks = spans[si].marks;
        marks.highlight = on[k].or(marks.highlight);
        match out.last_mut() {
            Some(l) if l.marks == marks && l.link == spans[si].link => l.text.push(c),
            _ => out.push(Span { text: c.to_string(), marks, link: spans[si].link.clone() }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Keep;
    impl Resolver for Keep {
        fn resolve(&mut self, d: &str, wiki: bool) -> Target {
            if wiki {
                return Target::Page(format!("id-{d}"));
            }
            if d.ends_with(".pdf") || d.ends_with(".png") {
                return Target::Asset { address: format!("attachments/{d}"), hash: Some(d.into()) };
            }
            Target::Url(d.to_string())
        }
    }

    fn kinds(md: &str) -> Vec<(String, String, u32, Option<bool>)> {
        parse(md, &mut Keep).blocks.into_iter().map(|b| (b.kind, b.text, b.depth, b.checked)).collect()
    }

    #[test]
    fn letter_colours_are_read() {
        let one = |md: &str| kinds(md).into_iter().map(|k| k.1).collect::<Vec<_>>();
        for t in [
            "a ~={red}rojo **y** más=~ b",
            "~={red}a=~~={blue}b=~ y ~={green}c=~",
            "~={red}a **b**=~ [~={red}l=~](https://a.es)",
            "==~={red}a=~== =={purple}~={gray}b=~==",
            "~~x ~={pink}a=~~~ y",
        ] {
            assert_eq!(one(t), [t]);
        }
        // Not a colour: as it was written.
        assert_eq!(one("`~={red}a=~` y ~=a=~"), ["`~={red}a=~` y ~~=a=~~"]);
        assert_eq!(one("```\n~={red}a=~\n```"), ["~={red}a=~"]);
        assert_eq!(folio_core::parse_inline(&one(r"\~={red}a=\~")[0])[0].text, "~={red}a=~");
        // (a paragraph does not end inside the next one)
        assert_eq!(folio_core::parse_inline(&one("~={red}a\n\nb=~")[0])[0].text, "~={red}a");
        assert_eq!(one("| ~={red}t=~ |\n| - |\n| x |")[0].matches("~={red}t=~").count(), 1);
    }

    #[test]
    fn highlight_markdown() {
        let k = kinds("Di ==hola **mundo**== ya, a == b, `==c==`, ==x\n\n<mark class=\"highlight-yellow\">n</mark> y\n\n| ==t== |\n| - |\n\n<mark style=\"background: #BBFABBA6;\">v</mark> <mark class=\"highlight-red_background\">r</mark> <mark class=\"hltr-blue\">a</mark> <mark style=\"background-color: rgba(255, 184, 108, 0.4)\">o</mark> =={pink}p== <mark class=\"x\">m</mark>\n");
        assert_eq!(k[0].1, "Di ==hola **mundo**== ya, a == b, `==c==`, ==x");
        assert_eq!(k[1].1, "==n== y");
        assert_eq!(k[3].1, "=={green}v== =={red}r== =={blue}a== =={orange}o== =={pink}p== ==m==");
        assert_eq!(crate::table::parse(&k[2].1), vec![vec!["==t=="]]);
    }

    /// A Confluence page brought through its MCP server (owner, 2026-12-15): «[anchor macro]» before headings, a
    /// pipe table and a diagram in a fence with no language.
    #[test]
    fn confluence_markdown() {
        let md = "## [anchor macro]3.1 Estilo y capas\nTexto.\n\n| Capa | Paquete |\n| --- | --- |\n| Web | `web/` |\n\n[toc macro]\n\n### [anchor macro] 3.2 Diagrama\n\n```\nflowchart LR\n  A --> B\n```\n\n```\nSELECT 1\n```\n\n```sh\nls\n```\n\n```groovy\nx\n```\n\n```\n[anchor macro]\n```\n";
        let b = parse(md, &mut Keep).blocks;
        let k: Vec<(&str, &str)> = b.iter().map(|b| (b.kind.as_str(), b.text.as_str())).collect();
        assert_eq!(k[0], ("h2", "3.1 Estilo y capas"));
        assert_eq!(k[1], ("paragraph", "Texto."));
        assert_eq!(k[2].0, "table");
        assert_eq!(crate::table::parse(k[2].1), vec![vec!["Capa", "Paquete"], vec!["Web", "`web/`"]]);
        assert_eq!(k[3], ("h3", "3.2 Diagrama"));
        assert_eq!(k[4], ("mermaid", "flowchart LR\n  A --> B"));
        let lang = |i: usize| b[i].extra.get("codeLanguage").and_then(Value::as_str);
        assert_eq!((k[5], lang(5)), (("code", "SELECT 1"), Some("plaintext")));
        assert_eq!(lang(6), Some("bash"));
        assert_eq!(lang(7), Some("groovy"));
        // Inside code nothing is touched.
        assert_eq!(k[8], ("code", "[anchor macro]"));
        assert_eq!(b.len(), 9);
        assert_eq!(drop_confluence_macros("sin macros"), "sin macros");
    }

    #[test]
    fn block_structure() {
        let md = "# T\n\npara **b**\n\n- a\n  - [x] b\n1. n\n\n> q1\n> q2\n\n> [!NOTE]\n> c\n\n```rust\nfn x() {}\n```\n\n---\n\n| a | b |\n|---|---|\n| c | d |\n";
        let k = kinds(md);
        let names: Vec<&str> = k.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, ["h1", "paragraph", "bullet", "todo", "numbered", "quote", "callout", "code", "divider", "table"]);
        assert_eq!(k[3].2, 1);
        assert_eq!(k[3].3, Some(true));
        assert_eq!(k[5].1, "q1\nq2");
        assert_eq!(k[1].1, "para **b**");
    }

    #[test]
    fn a_callout_holds_what_is_not_its_words() {
        let all = |md: &str| parse(md, &mut Keep).blocks.iter().map(|b| (b.kind.clone(), b.text.clone(), b.depth)).collect::<Vec<_>>();
        let is = |md: &str, want: &[(&str, &str, u32)]| assert_eq!(all(md), want.iter().map(|(k, t, d)| (k.to_string(), t.to_string(), *d)).collect::<Vec<_>>(), "{md}");
        is("> [!NOTE]\n> uno\n> dos\n>\n> - a\n>   - b\n>\n> tres\n\nfuera\n", &[("callout", "uno\ndos", 0), ("bullet", "a", 1), ("bullet", "b", 2), ("paragraph", "tres", 1), ("paragraph", "fuera", 0)]);
        is("<aside>\n💡 ojo\n\n- a\n- b\n</aside>\n\nfuera\n", &[("callout", "ojo", 0), ("bullet", "a", 1), ("bullet", "b", 1), ("paragraph", "fuera", 0)]);
        is("> cita\n>\n> - a\n", &[("quote", "cita", 0), ("bullet", "a", 0)]);
    }

    #[test]
    fn files_images_wikilinks_and_html() {
        let p = parse("![](a.png)\n\n[Informe](b.pdf)\n\nver [[Nota]]\n\n<div onclick=x>hi</div>\n\n<aside>\n💡 ojo\n</aside>\n", &mut Keep);
        let k: Vec<_> = p.blocks.iter().map(|b| (b.kind.as_str(), b.text.as_str())).collect();
        assert_eq!(k[0], ("image", "attachments/a.png"));
        assert_eq!(k[1], ("file", "Informe"));
        assert_eq!(p.blocks[1].extra["url"], "attachments/b.pdf");
        assert_eq!(k[2], ("paragraph", "ver [Nota](folio://open/id-Nota)"));
        assert_eq!(k[3].0, "code");
        assert_eq!(k[4], ("callout", "ojo"));
        assert_eq!(p.blocks[4].extra["icon"], "💡");
        assert_eq!(p.refs, vec![("a.png".to_string(), 0), ("b.pdf".to_string(), 1)]);
    }

    #[test]
    fn markers() {
        let md = "- x\n\n  <!-- folio {\"type\":\"toggle\",\"extra\":{\"c\":1}} -->\n\n<!-- folio-block {\"type\":\"task\",\"text\":\"{}\",\"depth\":2} -->\n\nreadable\n\n<!-- /folio-block -->\n\n<!-- folio-block {\"type\":\"paragraph\"} /-->\n\nend\n";
        let p = parse(md, &mut Keep);
        let k: Vec<_> = p.blocks.iter().map(|b| (b.kind.as_str(), b.text.as_str(), b.depth)).collect();
        assert_eq!(k, [("toggle", "x", 0), ("task", "{}", 2), ("paragraph", "", 0), ("paragraph", "end", 0)]);
        assert_eq!(p.blocks[0].extra["c"], 1);
    }
}
