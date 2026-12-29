//! Notion's «HTML» export: a page as Notion writes it (`Title <id>.html`, an `article` with a `header` and a
//! `page-body`), which says more than the Markdown one: columns, toggles, colours, covers, icons, comments and the
//! type of every property. The CSV files and the folders are the same in both, so the importer does the rest as with
//! Markdown: this gives it the page's text as `folio-block` markers and its properties written as the CSV writes them.
//!
//! What is still written in the file but not in the page (the styles, the text for debugging of a database) is left.

use folio_core::{Highlight, Marks, Span};
use folio_i18n::tr;
use htmd::node::{Node, NodeType};
use serde_json::{Map, Value, json};

use crate::Tally;
use crate::look::{Appearance, canon};

/// A property of a row: its name, its type as Notion calls it and its value as the CSV writes it.
pub(crate) type Prop = (String, String, String);

#[derive(Default)]
pub(crate) struct Page {
    pub title: String,
    pub description: String,
    /// An emoji, or the address of a picture.
    pub icon: Option<String>,
    pub cover: Option<String>,
    pub props: Vec<Prop>,
    pub body: String,
    pub notes: Tally,
    /// The pictures of the people named in it.
    pub faces: Vec<String>,
}

/// The name of a page of the export (attachments keep their own names, without an id).
pub(crate) fn is_page(name: &str) -> bool {
    crate::htmlin::is_html(name) && crate::import::strip_notion_id(crate::import::stem_of(name)).1
}

fn class(n: &Node, name: &str) -> bool {
    n.attr("class").is_some_and(|c| c.split_whitespace().any(|x| x == name))
}

fn tag<'a>(n: &'a Node) -> &'a str {
    n.tag_name().unwrap_or("")
}

fn find<'a>(n: &Node<'a>, t: &str, c: &str) -> Option<Node<'a>> {
    n.find(|x| (t.is_empty() || tag(x) == t) && (c.is_empty() || class(x, c)))
}

/// The text inside, as written (`<br>` is a line end).
fn words(n: &Node, out: &mut String) {
    for k in n.children().iter() {
        if let Some(t) = k.text() {
            out.push_str(&t);
        } else if tag(&k) == "br" {
            out.push('\n');
        } else if !matches!(tag(&k), "style" | "script") {
            words(&k, out);
        }
    }
}

fn text_of(n: &Node) -> String {
    let mut s = String::new();
    words(n, &mut s);
    s.trim().to_string()
}

/// Icons of Notion's own set, by name: the emoji that says the same.
pub(crate) fn emoji_of(icon: &str) -> Option<&'static str> {
    let name = icon.rsplit('/').next().unwrap_or(icon).split(['.', '_', '?']).next().unwrap_or("");
    Some(match name {
        "clipping" | "list" | "list-indent" | "checklist" | "table" => "📋",
        "circle-dot" | "circle" | "record" => "🔘",
        "run" => "🏃",
        "arrow-right" | "arrow-right-line" => "➡️",
        "arrow-left" => "⬅️",
        "arrow-up" => "⬆️",
        "arrow-down" => "⬇️",
        "checkmark" | "checkmark-square" | "verified" | "badge" => "✅",
        "target" | "bullseye" => "🎯",
        "light-bulb" | "lightbulb" => "💡",
        "video-game" => "🎮",
        "book" | "book-closed" | "library" => "📚",
        "phone" | "call" => "📞",
        "question-mark" | "help-alternate" => "❓",
        "exclamation-mark" | "warning" | "alert" => "⚠️",
        "code" | "command-line" | "snippet" => "💻",
        "hammer" | "wrench" | "tools" | "gear" | "cog" => "🛠️",
        "currency" | "currency-coin" | "cash" | "credit-card" | "piggy-bank" => "💰",
        "skull" => "💀",
        "document" | "page" | "drafts" | "notebook" | "note" | "compose" => "📄",
        "upload-document" | "download" | "upload" | "save" => "💾",
        "bell" => "🔔",
        "trophy" | "medal" => "🏆",
        "bug" => "🐛",
        "meeting" | "people" | "groups" => "👥",
        "user" | "user-circle" => "👤",
        "color-palette" | "paint-bucket" | "paint-brush" => "🎨",
        "flag" | "flag-checkered" => "🏁",
        "calendar" | "calendar-day" | "calendar-week" | "calendar-month" => "📅",
        "clock" | "alarm" | "stopwatch" | "timeline" => "⏰",
        "set-square" | "ruler" => "📐",
        "computer-chip" | "computer" | "laptop" => "🖥️",
        "playback-play" | "movie" | "video-camera" | "clapperboard" => "🎬",
        "music" | "headphones" => "🎵",
        "comment" | "chat" | "speech-bubble" => "💬",
        "archive" | "package" | "box" => "📦",
        "folder" => "📁",
        "bookmark" => "🔖",
        "bomb" => "💣",
        "search" => "🔎",
        "fire" => "🔥",
        "activity" | "graph" | "chart-line" | "trending-up" => "📈",
        "star" => "⭐",
        "heart" => "❤️",
        "home" => "🏠",
        "mail" | "inbox" => "📬",
        "pin" | "location" | "map-pin" => "📌",
        "lock" => "🔒",
        "key" => "🔑",
        "link" => "🔗",
        "globe" | "earth" => "🌍",
        "rocket" => "🚀",
        "camera" | "photo-landscape" => "📷",
        "graduate" | "school" => "🎓",
        "briefcase" => "💼",
        "gift" => "🎁",
        "airplane" => "✈️",
        "car" => "🚗",
        "cart" | "shopping-bag" => "🛒",
        "leaf" | "potted-plant" => "🌱",
        "sun" => "☀️",
        "moon" => "🌙",
        "coffee" => "☕",
        "emoji-grinning-smiling-eyes" | "emoji" => "😄",
        "rename" | "pencil" | "edit" => "✏️",
        "thumbs-up" => "👍",
        _ => return None,
    })
}

#[derive(Clone, Default)]
struct Ctx {
    marks: Marks,
    link: Option<String>,
    depth: u32,
}

impl Ctx {
    fn plain(&self) -> Ctx {
        Ctx { depth: self.depth, ..Ctx::default() }
    }
    fn inside(&self) -> Ctx {
        Ctx { depth: self.depth + 1, ..Ctx::default() }
    }
}

/// The blocks read from Notion, one after another: shared by its HTML export and the connection to it.
#[derive(Default)]
pub(crate) struct Blocks(pub Vec<Map<String, Value>>);

impl Blocks {
    pub fn push(&mut self, kind: &str, text: &str, depth: u32, checked: Option<bool>, extra: Map<String, Value>) {
        let mut o = Map::new();
        o.insert("type".into(), json!(kind));
        o.insert("text".into(), json!(text));
        if depth > 0 {
            o.insert("depth".into(), json!(depth.min(8)));
        }
        if let Some(c) = checked {
            o.insert("checked".into(), json!(c));
        }
        if !extra.is_empty() {
            o.insert("extra".into(), Value::Object(extra));
        }
        self.0.push(o);
    }

    /// Side by side, each with its share of the width if it says one; one below another only if they are too many.
    pub fn columns(&mut self, columns: Vec<(Option<f64>, Blocks)>, depth: u32, notes: &mut Tally, page: &str) {
        // (an empty one is there to leave room, if there is something to leave it to)
        let columns = if columns.iter().filter(|c| !c.1.0.is_empty()).count() == 0 { Vec::new() } else { columns };
        if !(crate::composite::MIN_COLUMNS..=crate::composite::MAX_COLUMNS).contains(&columns.len()) {
            if columns.len() > 1 {
                notes.add(&tr!("store-import-note-notion-columns"), Some(page));
            }
            for mut b in columns.into_iter().flat_map(|c| c.1.0) {
                let d = b.get("depth").and_then(Value::as_u64).unwrap_or(0) + u64::from(depth);
                if d > 0 {
                    b.insert("depth".into(), json!(d.min(8)));
                }
                self.0.push(b);
            }
            return;
        }
        let columns: Vec<Value> = columns
            .into_iter()
            .map(|(width, c)| {
                let blocks: Vec<Value> = c
                    .0
                    .into_iter()
                    .map(|mut b| {
                        // (a block of the page says these in `extra`; one inside a column, itself)
                        if let Some(Value::Object(e)) = b.remove("extra") {
                            b.extend(e);
                        }
                        b.insert("id".into(), json!(crate::composite::new_inner_id("col")));
                        Value::Object(b)
                    })
                    .collect();
                match width {
                    Some(w) => json!({ "blocks": blocks, "width": w }),
                    None => json!({ "blocks": blocks }),
                }
            })
            .collect();
        self.push(crate::composite::COLUMNS, &json!({"v": 2, "columns": columns}).to_string(), depth, None, Map::new());
    }

    /// As the importer reads them.
    pub fn markers(&self) -> String {
        let mut out = String::new();
        for b in &self.0 {
            // `-->` cannot appear inside a comment: JSON escapes keep it out.
            let json = Value::Object(b.clone()).to_string().replace("-->", "--\\u003e");
            out.push_str(&format!("{}{json} /-->\n\n", crate::mdin::MARK_BLOCK));
        }
        out
    }
}

/// `gray`, `blue_background`…: the look of a whole block.
pub(crate) fn appearance(color: &str, extra: &mut Map<String, Value>) {
    let (name, bg) = match color.strip_suffix("_background").or_else(|| color.strip_suffix("_bg")) {
        Some(n) => (n, true),
        None => (color, false),
    };
    let role = match name {
        "default" | "" => return,
        "pink" => Some("tertiary"),
        "brown" => Some("warning"),
        n => canon(n),
    };
    let a = if bg { Appearance::default().with_bg(role) } else { Appearance::default().with_text(role) };
    if let Some(v) = a.to_value() {
        extra.insert("appearance".into(), v);
    }
}

/// The size of a heading that also folds: a toggle in bold.
pub(crate) fn toggle_heading(level: u8, extra: &mut Map<String, Value>) {
    let scale = match level {
        1 => 1.45,
        2 => 1.3,
        _ => 1.15,
    };
    let mut a = crate::look::read(extra);
    a.scale = scale;
    if let Some(v) = a.to_value() {
        extra.insert("appearance".into(), v);
    }
}

pub(crate) fn code_block(language: &str, text: &str, depth: u32, out: &mut Blocks) {
    let low = language.to_ascii_lowercase();
    if low == "mermaid" {
        return out.push("mermaid", text, depth, None, Map::new());
    }
    let mut extra = Map::new();
    extra.insert("codeLanguage".into(), json!(crate::mdin::code_language(&low).unwrap_or("plaintext")));
    out.push("code", text, depth, None, extra);
}

/// A picture, a file or a player, with what is written under it.
pub(crate) fn media(kind: &str, address: &str, caption: &str, depth: u32, out: &mut Blocks) {
    let mut extra = Map::new();
    if caption.is_empty() {
        return out.push(kind, address, depth, None, extra);
    }
    extra.insert("url".into(), json!(address));
    out.push(kind, caption, depth, None, extra);
}

/// A web address in a block of its own.
pub(crate) fn web(url: &str, title: &str, depth: u32, out: &mut Blocks) {
    let mut extra = Map::new();
    extra.insert("url".into(), json!(url));
    out.push(if crate::notion_rows::plays_inside(url) { "embed" } else { "bookmark" }, title, depth, None, extra);
}

struct Comment {
    who: String,
    when: String,
    text: String,
}

struct Body {
    out: Blocks,
    line: Vec<Span>,
    comments: Vec<Comment>,
    notes: Tally,
    title: String,
}

pub(crate) fn read(html: &str) -> Page {
    let Ok(tree) = htmd::HtmlToMarkdown::new().html_to_tree(html) else { return Page::default() };
    let root = tree.root();
    let article = find(&root, "article", "page").unwrap_or_else(|| root.clone());
    let mut p = Page::default();
    if let Some(h) = find(&article, "header", "") {
        p.title = find(&h, "", "page-title").map(|n| text_of(&n)).unwrap_or_default();
        p.description = find(&h, "", "page-description").map(|n| text_of(&n)).unwrap_or_default();
        p.cover = find(&h, "img", "page-cover-image").and_then(|n| n.attr("src").map(|s| s.to_string())).filter(|s| !s.is_empty());
        p.icon = find(&h, "", "page-header-icon").and_then(|n| icon(&n));
        if let Some(t) = find(&h, "table", "properties") {
            properties(&t, &mut p.props);
        }
    }
    faces(&article, &mut p.faces);
    let mut b = Body { out: Blocks::default(), line: Vec::new(), comments: Vec::new(), notes: Tally::default(), title: p.title.clone() };
    // The page's own comments are out of its body.
    for k in article.children().iter() {
        if tag(&k) != "header" {
            b.walk(&k, &Ctx::default());
            b.flush("paragraph", &Ctx::default());
        }
    }
    comments(&mut b.out, std::mem::take(&mut b.comments).into_iter().map(|c| (c.who, c.when, crate::inline::to_folio(&[Span { text: c.text, marks: Marks::default(), link: None }]))));
    p.body = b.out.markers();
    p.notes = b.notes;
    p
}

fn faces(n: &Node, out: &mut Vec<String>) {
    if class(n, "user-icon") {
        out.extend(n.attr("src").map(|s| s.to_string()).filter(|s| !s.starts_with("http") && !s.is_empty()));
    }
    n.children().iter().for_each(|k| faces(&k, out));
}

/// The comments, at the end of the page: who, when and what (Folio's inline text).
pub(crate) fn comments(out: &mut Blocks, list: impl Iterator<Item = (String, String, String)>) {
    let list: Vec<_> = list.collect();
    if list.is_empty() {
        return;
    }
    out.push("toggle", &tr!("store-import-notion-comments", n = list.len()), 0, None, Map::new());
    for (who, when, text) in list {
        let bold = Marks { bold: true, ..Marks::default() };
        let head = crate::inline::to_folio(&[Span { text: who, marks: bold, link: None }, Span { text: if when.is_empty() { String::new() } else { format!(" · {when}") }, marks: Marks::default(), link: None }]);
        out.push("paragraph", &format!("{head}\n{text}"), 1, None, Map::new());
    }
}

fn icon(n: &Node) -> Option<String> {
    if let Some(img) = find(n, "img", "icon") {
        let src = img.attr("src")?.to_string();
        return if class(&img, "notion-static-icon") { emoji_of(&src).map(str::to_string) } else { Some(src).filter(|s| !s.is_empty()) };
    }
    let e = find(n, "span", "icon")?;
    let t = text_of(&e);
    if !t.is_empty() { Some(t) } else { e.attr("data-emoji").map(|e| e.to_string()).filter(|e| !e.is_empty()) }
}

fn properties(table: &Node, out: &mut Vec<Prop>) {
    fn rows<'a>(n: &Node<'a>, out: &mut Vec<Node<'a>>) {
        if class(n, "property-row") {
            return out.push(n.clone());
        }
        // (by hand: `children` borrows the node, `first_child` does not)
        let mut k = n.first_child();
        while let Some(c) = k {
            rows(&c, out);
            k = c.next_sibling();
        }
    }
    let mut all = Vec::new();
    rows(table, &mut all);
    for r in all {
        let ty = r.attr("class").and_then(|c| c.split_whitespace().find_map(|x| x.strip_prefix("property-row-").map(str::to_string))).unwrap_or_default();
        let (Some(th), Some(td)) = (r.find(|n| tag(n) == "th"), r.find(|n| tag(n) == "td")) else { continue };
        let name = text_of(&th);
        if name.is_empty() {
            continue;
        }
        let value = match ty.as_str() {
            "checkbox" => if td.find(|n| class(n, "checkbox-on")).is_some() { "Yes" } else { "No" }.to_string(),
            "relation" | "file" | "files" | "multi_select" | "person" | "people" => {
                let mut items = Vec::new();
                each(&td, &ty, &mut items);
                if items.is_empty() { text_of(&td) } else { items.join(", ") }
            }
            _ => text_of(&td),
        };
        out.push((name, ty, value));
    }
}

/// The values of a property that holds several.
fn each(n: &Node, ty: &str, out: &mut Vec<String>) {
    for k in n.children().iter() {
        let href = k.attr("href").map(|h| h.trim().to_string()).filter(|_| tag(&k) == "a");
        match href {
            Some(h) if ty == "relation" => {
                let t = text_of(&k);
                out.push(if h.is_empty() { t } else { format!("{t} ({})", h.replace(' ', "%20").replace('(', "%28").replace(')', "%29")) });
            }
            Some(h) if ty.starts_with("file") => out.push(if h.is_empty() { text_of(&k) } else { h.replace(' ', "%20").replace(',', "%2C") }),
            _ if class(&k, "selected-value") || class(&k, "user") => out.push(text_of(&k)),
            _ => each(&k, ty, out),
        }
    }
}

const LINES: [&str; 8] = ["div", "section", "main", "article", "header", "footer", "body", "figcaption"];

impl Body {
    /// Ends the line. Whether there was one.
    fn flush(&mut self, kind: &str, ctx: &Ctx) -> bool {
        self.end(kind, ctx, None, Map::new(), false)
    }

    /// (`empty`: also when there is no text)
    fn end(&mut self, kind: &str, ctx: &Ctx, checked: Option<bool>, extra: Map<String, Value>, empty: bool) -> bool {
        let mut line = std::mem::take(&mut self.line);
        if let Some(s) = line.first_mut() {
            s.text = s.text.trim_start().to_string();
        }
        if let Some(s) = line.last_mut() {
            s.text = s.text.trim_end().to_string();
        }
        line.retain(|s| !s.text.is_empty());
        if line.iter().all(|s| s.text.trim().is_empty()) && !empty {
            return false;
        }
        // (a heading is bold already)
        if matches!(kind, "h1" | "h2" | "h3") {
            line.iter_mut().for_each(|s| s.marks.bold = false);
        }
        self.out.push(kind, &crate::inline::to_folio(&line), ctx.depth, checked, extra);
        true
    }

    fn add(&mut self, s: &str, ctx: &Ctx) {
        match self.line.last_mut() {
            _ if s.is_empty() => {}
            Some(l) if l.marks == ctx.marks && l.link == ctx.link && !l.marks.math => l.text.push_str(s),
            _ => self.line.push(Span { text: s.to_string(), marks: ctx.marks, link: ctx.link.clone() }),
        }
    }

    fn kids(&mut self, n: &Node, ctx: &Ctx) {
        for k in n.children().iter() {
            self.walk(&k, ctx);
        }
    }

    /// `n`'s text on a line of its own; what it holds that is not text, after it and one level in.
    fn block(&mut self, kind: &str, n: &Node, ctx: &Ctx, checked: Option<bool>, extra: Map<String, Value>, empty: bool) {
        let at = self.out.0.len();
        self.kids(n, &ctx.inside());
        if self.out.0.len() == at {
            self.end(kind, ctx, checked, extra, empty);
            return;
        }
        // Blocks inside: the text before them (now the first, a paragraph) is the block's own.
        self.flush("paragraph", &ctx.inside());
        let first = &mut self.out.0[at];
        if first["type"] == "paragraph" && first.get("depth") == Some(&json!((ctx.depth + 1).min(8))) && !first.contains_key("extra") {
            let text = first["text"].as_str().unwrap_or("").to_string();
            let mut own = Blocks::default();
            own.push(kind, &text, ctx.depth, checked, extra);
            self.out.0[at] = own.0.remove(0);
        } else {
            let mut own = Blocks::default();
            own.push(kind, "", ctx.depth, checked, extra);
            self.out.0.insert(at, own.0.remove(0));
        }
    }

    fn look(n: &Node) -> Map<String, Value> {
        let mut extra = Map::new();
        if let Some(c) = n.attr("class").and_then(|c| c.split_whitespace().find_map(|x| x.strip_prefix("block-color-").map(str::to_string))) {
            appearance(&c, &mut extra);
        }
        extra
    }

    fn walk(&mut self, n: &Node, ctx: &Ctx) {
        if n.node_type() == NodeType::Text {
            if let Some(t) = n.text() {
                // (Notion keeps white space as written; the line ends between elements are not text)
                let gap = t.trim().is_empty() && t.contains('\n');
                self.add(if gap { "" } else { &t }, ctx);
            }
            return;
        }
        let mut c = ctx.clone();
        let t = tag(n).to_string();
        match t.as_str() {
            "" => self.kids(n, ctx),
            "style" | "script" | "link" | "head" | "title" | "input" => {}
            "br" => self.add("\n", ctx),
            _ if class(n, "katex") || class(n, "katex-display") => {
                let tex = n.find(|x| tag(x) == "annotation").map(|a| text_of(&a)).unwrap_or_default();
                if !tex.is_empty() {
                    c.marks = Marks { math: true, ..Marks::default() };
                    self.line.push(Span { text: format!("\\({tex}\\)"), marks: c.marks, link: None });
                }
            }
            "strong" | "b" | "em" | "i" | "u" | "ins" | "s" | "del" | "strike" | "code" | "span" | "mark" => {
                match t.as_str() {
                    "strong" | "b" => c.marks.bold = true,
                    "em" | "i" => c.marks.italic = true,
                    "u" | "ins" => c.marks.underline = ctx.link.is_none(),
                    "s" | "del" | "strike" => c.marks.strike = true,
                    "code" => c.marks.code = true,
                    _ => {}
                }
                if class(n, "icon") {
                    // The icon of the page a link goes to.
                    if let Some(e) = icon_text(n) {
                        self.add(&format!("{e} "), ctx);
                    }
                    return;
                }
                let color = n.attr("data-notion-highlight").map(|c| c.to_string()).or_else(|| n.attr("class").and_then(|c| c.split_whitespace().find_map(|x| x.strip_prefix("highlight-").map(str::to_string))));
                match color.as_deref() {
                    Some(b) if b.ends_with("_background") => c.marks.highlight = Some(Highlight::from_name(b.trim_end_matches("_background"))),
                    Some(k) if k != "default" => self.notes.add(&tr!("store-import-note-notion-colors"), Some(&self.title)),
                    _ => {}
                }
                self.kids(n, &c);
            }
            "a" => {
                let to = n.attr("href").map(|h| h.trim().to_string()).unwrap_or_default();
                if class(n, "bookmark") {
                    return self.bookmark(n, &to, ctx);
                }
                // (a link inside its own page has nowhere to go: the blocks get new names)
                c.link = Some(to).filter(|t| !t.is_empty() && !t.starts_with('#'));
                c.marks.underline = false;
                self.kids(n, &c);
            }
            "img" if class(n, "icon") => {}
            "img" => {
                if let Some(src) = n.attr("src").filter(|s| !s.is_empty()) {
                    self.flush("paragraph", ctx);
                    media("image", &src, "", ctx.depth, &mut self.out);
                }
            }
            "p" | "h1" | "h2" | "h3" | "h4" | "blockquote" => {
                self.flush("paragraph", ctx);
                let kind = match t.as_str() {
                    "p" => "paragraph",
                    "h4" => "h3",
                    "blockquote" => "quote",
                    h => h,
                };
                self.block(kind, n, &ctx.plain(), None, Self::look(n), false);
            }
            "hr" => {
                self.flush("paragraph", ctx);
                self.out.push("divider", "", ctx.depth, None, Map::new());
            }
            "pre" => {
                self.flush("paragraph", ctx);
                let code = n.find(|x| tag(x) == "code");
                let lang = code.as_ref().and_then(|c| c.attr("class").and_then(|c| c.split_whitespace().find_map(|x| x.strip_prefix("language-").map(str::to_string)))).unwrap_or_default();
                let mut s = String::new();
                words(code.as_ref().unwrap_or(n), &mut s);
                code_block(&lang, s.trim_end_matches('\n'), ctx.depth, &mut self.out);
            }
            "ul" | "ol" => {
                self.flush("paragraph", ctx);
                let item = ctx.plain();
                for li in n.children().iter() {
                    if tag(&li) != "li" {
                        self.walk(&li, &ctx.inside());
                        continue;
                    }
                    if class(n, "to-do-list") {
                        let on = li.find(|x| class(x, "checkbox-on")).is_some();
                        self.block("todo", &li, &item, Some(on), Map::new(), true);
                    } else if class(n, "toggle") {
                        if li.find(|x| tag(x) == "details").is_none() && li.find(|x| class(x, "user")).is_some() {
                            self.comment(&li);
                        } else {
                            self.kids(&li, &item);
                        }
                    } else {
                        self.block(if t == "ol" { "numbered" } else { "bullet" }, &li, &item, None, Self::look(&li), true);
                    }
                }
            }
            "details" => self.toggle(n, &ctx.plain()),
            "aside" => self.callout(n, &ctx.plain()),
            "nav" => {
                self.flush("paragraph", ctx);
                if class(n, "table_of_contents") {
                    self.out.push("toc", "", ctx.depth, None, Map::new());
                }
            }
            "figure" => self.figure(n, &ctx.plain()),
            "table" => self.table(n, &ctx.plain()),
            "div" if class(n, "column-list") => {
                self.flush("paragraph", ctx);
                let mut columns = Vec::new();
                for k in n.children().iter().filter(|k| class(k, "column")) {
                    let before = std::mem::take(&mut self.out);
                    self.kids(&k, &Ctx::default());
                    self.flush("paragraph", &Ctx::default());
                    let width = k.attr("style").and_then(|s| s.split(';').find_map(|s| s.trim().strip_prefix("width:")?.trim().strip_suffix('%')?.parse::<f64>().ok())).map(|w| w / 100.);
                    columns.push((width, std::mem::replace(&mut self.out, before)));
                }
                self.out.columns(columns, ctx.depth, &mut self.notes, &self.title);
            }
            "div" if class(n, "collection-content") => {
                self.flush("paragraph", ctx);
                let name = find(n, "", "collection-title").map(|t| text_of(&t)).unwrap_or_default();
                let to = n.find(|x| tag(x) == "a").and_then(|a| a.attr("href").map(|h| h.to_string())).unwrap_or_default();
                let name = if name.is_empty() { tr!("common-untitled") } else { name };
                self.line.push(Span { text: name, marks: Marks::default(), link: Some(to).filter(|t| !t.is_empty()) });
                self.flush("paragraph", ctx);
            }
            // What hangs from the block before.
            "div" if class(n, "indented") => {
                self.flush("paragraph", ctx);
                // (inside a block, `ctx` is already one level in; a paragraph ends before it)
                let within = n.parent().is_some_and(|p| ["li", "details", "blockquote", "aside"].contains(&tag(&p)));
                let c = if within { ctx.plain() } else { ctx.inside() };
                self.kids(n, &c);
                self.flush("paragraph", &c);
                self.flush("paragraph", ctx);
            }
            d if LINES.contains(&d) => {
                self.flush("paragraph", ctx);
                self.kids(n, &c);
                self.flush("paragraph", ctx);
            }
            _ => self.kids(n, &c),
        }
    }

    fn toggle(&mut self, n: &Node, ctx: &Ctx) {
        self.flush("paragraph", ctx);
        let mut extra = Self::look(n);
        let mut own = false;
        for k in n.children().iter() {
            if tag(&k) != "summary" || own {
                self.kids_of(&k, ctx);
                continue;
            }
            own = true;
            let level = [("h1", 1), ("h2", 2), ("h3", 3), ("h4", 4)].into_iter().find_map(|(h, l)| k.find(|x| tag(x) == h).map(|h| (h, l)));
            let mut c = ctx.clone();
            let from = match &level {
                Some((h, l)) => {
                    toggle_heading(*l, &mut extra);
                    c.marks.bold = true;
                    h
                }
                None => &k,
            };
            self.kids(from, &c);
            self.end("toggle", ctx, None, std::mem::take(&mut extra), true);
        }
    }

    /// One level inside a toggle or a callout.
    fn kids_of(&mut self, n: &Node, ctx: &Ctx) {
        self.walk(n, &ctx.inside());
        self.flush("paragraph", &ctx.inside());
    }

    fn callout(&mut self, n: &Node, ctx: &Ctx) {
        self.flush("paragraph", ctx);
        let mut extra = Self::look(n);
        // The first `div` holds the icon alone.
        if let Some(k) = n.children().iter().find(|k| k.node_type() != NodeType::Text).filter(|k| k.find(|x| class(x, "icon")).is_some() && text_of(k).chars().count() < 8) {
            extra.insert("icon".into(), json!(icon(&k).filter(|i| !i.contains('/')).unwrap_or_else(|| "💡".into())));
        }
        // Its paragraphs are lines of the callout; the rest goes inside it.
        let before = std::mem::take(&mut self.out);
        for k in n.children().iter().filter(|k| k.node_type() != NodeType::Text).skip(usize::from(extra.contains_key("icon"))) {
            self.kids(&k, &Ctx::default());
            self.flush("paragraph", &Ctx::default());
        }
        let inside = std::mem::replace(&mut self.out, before).0;
        let is_line = |b: &Map<String, Value>| b["type"] == "paragraph" && !b.contains_key("depth");
        let lines = inside.iter().take_while(|b| is_line(b)).count();
        let text: Vec<&str> = inside[..lines].iter().filter_map(|b| b["text"].as_str()).collect();
        self.out.push("callout", &text.join("\n"), ctx.depth, None, extra);
        for mut b in inside.into_iter().skip(lines) {
            let d = b.get("depth").and_then(Value::as_u64).unwrap_or(0) + u64::from(ctx.depth) + 1;
            b.insert("depth".into(), json!(d.min(8)));
            self.out.0.push(b);
        }
    }

    fn bookmark(&mut self, n: &Node, to: &str, ctx: &Ctx) {
        self.flush("paragraph", ctx);
        let title = find(n, "", "bookmark-title").map(|t| text_of(&t)).unwrap_or_default();
        web(to, &title, ctx.depth, &mut self.out);
    }

    fn figure(&mut self, n: &Node, ctx: &Ctx) {
        self.flush("paragraph", ctx);
        let caption = n.find(|x| tag(x) == "figcaption").map(|c| text_of(&c)).unwrap_or_default();
        if class(n, "equation") || class(n, "block-equation") || n.find(|x| class(x, "katex-display")).is_some() {
            let tex = n.find(|x| tag(x) == "annotation").map(|a| text_of(&a)).unwrap_or_default();
            return self.out.push("equation", &tex, ctx.depth, None, Map::new());
        }
        if let Some(b) = find(n, "a", "bookmark") {
            let to = b.attr("href").map(|h| h.to_string()).unwrap_or_default();
            return self.bookmark(&b, &to, ctx);
        }
        let image = n.find(|x| tag(x) == "img" && !class(x, "icon"));
        if let Some(src) = image.as_ref().and_then(|i| i.attr("src")).filter(|s| !s.is_empty()) {
            return media("image", &src, &caption, ctx.depth, &mut self.out);
        }
        if let Some(s) = find(n, "div", "source") {
            let a = s.find(|x| tag(x) == "a");
            let to = a.as_ref().and_then(|a| a.attr("href").map(|h| h.trim().to_string()));
            match to {
                Some(to) if to.starts_with("http://") || to.starts_with("https://") => return web(&to, &caption, ctx.depth, &mut self.out),
                Some(to) if !to.is_empty() => {
                    let kind = crate::mdin::media_kind(&to);
                    return media(kind, &to, &caption, ctx.depth, &mut self.out);
                }
                // A file whose address Notion left empty.
                Some(_) => {
                    let name = text_of(&s);
                    self.notes.add(&tr!("store-import-note-notion-no-file"), Some(if name.is_empty() { &self.title } else { &name }));
                    if !name.is_empty() {
                        self.add(&name, ctx);
                        self.flush("paragraph", ctx);
                    }
                    return;
                }
                None => {}
            }
        }
        self.kids(n, ctx);
        self.flush("paragraph", ctx);
    }

    fn table(&mut self, n: &Node, ctx: &Ctx) {
        self.flush("paragraph", ctx);
        fn rows(n: &Node, b: &mut Body, out: &mut Vec<Vec<String>>, after: &mut Vec<Map<String, Value>>) {
            for k in n.children().iter() {
                match tag(&k) {
                    "tr" => {
                        out.push(Vec::new());
                        rows(&k, b, out, after);
                    }
                    "td" | "th" => {
                        let before = std::mem::take(&mut b.out);
                        b.kids(&k, &Ctx::default());
                        b.flush("paragraph", &Ctx::default());
                        let mut lines = Vec::new();
                        for x in std::mem::replace(&mut b.out, before).0 {
                            match x["type"].as_str() {
                                Some("image" | "file" | "audio" | "video") => after.push(x),
                                _ => lines.push(x["text"].as_str().unwrap_or("").to_string()),
                            }
                        }
                        if out.is_empty() {
                            out.push(Vec::new());
                        }
                        if let Some(r) = out.last_mut() {
                            r.push(lines.join("\n"));
                        }
                    }
                    "" => {}
                    _ => rows(&k, b, out, after),
                }
            }
        }
        let (mut cells, mut after) = (Vec::new(), Vec::new());
        rows(n, self, &mut cells, &mut after);
        self.out.push("table", &crate::table::encode(&cells), ctx.depth, None, Map::new());
        self.out.0.extend(after);
    }

    fn comment(&mut self, li: &Node) {
        let when = li.find(|x| tag(x) == "time").map(|t| text_of(&t)).unwrap_or_default();
        let user = find(li, "", "user");
        let who = user.as_ref().map(|u| text_of(u).trim_end_matches(&when).trim().to_string()).unwrap_or_default();
        let whole = text_of(li);
        let head = user.map(|u| text_of(&u)).unwrap_or_default();
        let text = whole.strip_prefix(&head).unwrap_or(&whole).trim_start();
        let text = text.strip_prefix(&when).unwrap_or(text).trim().to_string();
        self.comments.push(Comment { who, when, text });
    }
}

fn icon_text(n: &Node) -> Option<String> {
    let t = text_of(n);
    if t.is_empty() { n.attr("data-emoji").map(|e| e.to_string()).filter(|e| !e.is_empty()) } else { Some(t) }
}
