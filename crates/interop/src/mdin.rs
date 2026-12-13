//! Markdown (CommonMark + GFM, wikilinks, Obsidian callouts, Notion asides) to Folio blocks.
//!
//! Raw HTML is never rendered: the only HTML read is Folio's own `<!-- folio … -->` markers and
//! Notion's `<aside>` callouts (text only, tags dropped); any other HTML block is kept as a code
//! block so nothing is lost and nothing runs.

use folio_core::{Block, Marks, Span};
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
}

pub trait Resolver {
    fn resolve(&mut self, dest: &str, wiki: bool) -> Target;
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
        Target::Drop => None,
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
    quote: u32,
    quote_kind: Option<String>,
    /// Block that later paragraphs of the same quote, callout or `<aside>` are added to.
    merge_into: Option<usize>,
    aside: bool,
    marks: Marks,
    link: Vec<Option<String>>,
    image: Option<(Target, String)>,
    code: Option<(String, String)>,
    html: Option<String>,
    table: Option<(Vec<Vec<String>>, Vec<String>)>,
    skip: bool,
}

/// Parse a Markdown body (front matter already removed).
pub fn parse(md: &str, r: &mut dyn Resolver) -> Parsed {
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
        quote: 0,
        quote_kind: None,
        merge_into: None,
        aside: false,
        marks: Marks::default(),
        link: Vec::new(),
        image: None,
        code: None,
        html: None,
        table: None,
        skip: false,
    };
    for ev in Parser::new_ext(md, opts) {
        b.event(ev);
    }
    b.flush();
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
        self.items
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
        let Some(c) = self.cur.take() else { return };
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
        let merge = kind == "quote" || kind == "callout";
        self.push_block(Block { id: String::new(), kind, text: out_text, depth: c.depth, checked: c.checked, extra });
        if merge && (self.quote > 0 || self.aside) {
            self.merge_into = Some(self.out.len() - 1);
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
                Target::Drop => None,
                t => url_of(&t),
            }
        });
        self.pending_refs.extend(hashes);
        out
    }

    /// A block written whole by a `folio-block` marker.
    fn block_from(&mut self, v: &Value) -> Option<Block> {
        let o = v.as_object()?;
        let kind = o.get("type")?.as_str()?.to_string();
        let mut b = Block { id: String::new(), kind, text: String::new(), depth: 0, checked: None, extra: Map::new() };
        b.depth = self.depth();
        self.apply(&mut b, o);
        Some(b)
    }

    fn apply(&mut self, b: &mut Block, o: &Map<String, Value>) {
        if let Some(k) = o.get("type").and_then(Value::as_str) {
            b.kind = k.to_string();
        }
        let media = matches!(b.kind.as_str(), "image" | "file" | "audio" | "video");
        if let Some(t) = o.get("text").and_then(Value::as_str) {
            b.text = if media {
                self.address(t)
            } else if b.kind == "drive" {
                crate::drive::rewrite_urls(t, &mut |u| self.address(u))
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
                self.push_block(b);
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
            self.pending_refs.extend(sub.refs.into_iter().map(|(h, _)| h));
            let text = sub.blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
            self.push_block(Block { id: String::new(), kind: "callout".into(), text, depth: self.depth(), checked: None, extra });
            self.aside = !closed;
            self.merge_into = if closed { None } else { Some(self.out.len() - 1) };
            return;
        }
        if lower.starts_with("</aside") {
            self.flush();
            self.aside = false;
            self.merge_into = None;
            return;
        }
        if t.starts_with("<!--") && t.ends_with("-->") {
            return;
        }
        self.flush();
        self.notes.add("HTML conservado como bloque de código (no se interpreta)", None);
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
                    // the exports of the old Folio write them this way).
                    let kind = match lang.to_ascii_lowercase().as_str() {
                        "mermaid" => "mermaid",
                        "math" => "equation",
                        _ => "code",
                    };
                    let mut extra = Map::new();
                    if kind == "code" && !lang.is_empty() {
                        extra.insert("codeLanguage".into(), Value::String(lang));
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
                    self.notes.add("Encabezados de nivel 4 a 6 pasados a nivel 3", None);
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
                if t == Target::Drop {
                    self.notes.add("Enlaces no seguidos (fuera de la carpeta, inexistentes o no seguros)", Some(&dest_url));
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
                let t = self.r.resolve(&dest_url, wiki);
                if t == Target::Drop {
                    self.notes.add("Imágenes no encontradas o fuera de la carpeta", Some(&dest_url));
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
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                self.items = self.items.saturating_sub(1);
            }
            TagEnd::TableCell => {
                let c = self.cur.take();
                if let Some((_, row)) = self.table.as_mut() {
                    row.push(c.map(|c| to_folio(&c.spans)).unwrap_or_default());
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
                        let label = if alt.is_empty() { "Página".to_string() } else { alt };
                        self.link.push(Some(format!("folio://open/{id}")));
                        self.push_text(&label, false);
                        self.link.pop();
                    }
                    Target::Drop => self.push_text(&alt, false),
                }
            }
            _ => {}
        }
    }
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
