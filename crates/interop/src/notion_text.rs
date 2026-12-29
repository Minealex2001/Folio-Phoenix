//! «Notion-flavored Markdown», what Notion's API gives of a page (`markdown_version` v2): CommonMark with tags of its
//! own for what Markdown has no way to say. <https://developers.notion.com/guides/data-apis/notion-flavored-markdown>
//!
//! The blocks are read here (tags, lists and fences hold others at any depth); the letters of a line, with
//! `pulldown-cmark`. What a page, a person, a file or a database is, [`World`] says.

use folio_core::{Highlight, Ink, Marks, Span};
use folio_i18n::tr;
use pulldown_cmark::{Event, Options, Parser, Tag as MdTag, TagEnd};
use serde_json::{Map, json};

use crate::Tally;
use crate::notion_html::{Blocks, appearance, code_block, emoji_of, media, toggle_heading, web};

/// What the page talks about, outside it.
pub(crate) trait World {
    /// The title of a page or database that also came, and the page to open for it.
    fn page(&self, id: &str) -> Option<(String, String)>;
    fn person(&self, id: &str) -> Option<String>;
    /// Where the file of an address was kept.
    fn file(&self, url: &str) -> Option<String>;
    /// The blocks of a database shown inside the page; `None`: only a link to it.
    fn database(&mut self, id: &str) -> Option<Blocks>;
    /// The address of this page in Notion.
    fn address(&self) -> Option<String> {
        None
    }
}

/// Whether an address is of a file Notion keeps: signed, good for an hour.
pub fn kept(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else { return false };
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = host.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_ascii_lowercase();
    let query = path.split_once('?').map_or("", |q| q.1);
    let signed = query.split(['&', '#']).any(|q| q.starts_with("X-Amz-Signature="));
    let theirs = |h: &str| host == h || host.ends_with(&format!(".{h}"));
    signed
        || ["notion-static.com", "notionusercontent.com"].iter().any(|h| theirs(h))
        || ["file.notion.so", "file.notion.com"].contains(&host.as_str())
        // (an old one, by its bucket; or signed by the page itself)
        || host.ends_with(".amazonaws.com") && path.contains(".notion-static.com/")
        || ["notion.so", "notion.com"].iter().any(|h| theirs(h)) && path.starts_with("/signed/")
}

/// The name a file has in its address, or in what Notion says instead of one (`attachment:<id>:<name>`).
pub fn name_in(source: &str) -> String {
    match source.split_once("://") {
        Some((s, rest)) if s.starts_with("http") => {
            let path = rest.split(['?', '#']).next().unwrap_or("");
            path.split_once('/').map(|(_, p)| crate::names::decode_percent(p.rsplit('/').next().unwrap_or(""))).unwrap_or_default()
        }
        Some(_) => String::new(),
        None => match source.splitn(3, ':').collect::<Vec<_>>()[..] {
            ["attachment", _, name] => crate::names::decode_percent(name),
            _ => String::new(),
        },
    }
}

/// An SVG of the web as a PNG: Folio's pages show no SVG. What it links to is not read.
pub fn svg_png(svg: &[u8]) -> Option<Vec<u8>> {
    let svg = std::str::from_utf8(svg).ok().filter(|s| s.len() <= 8 << 20)?.trim_start_matches('\u{feff}').to_string();
    folio_formula::rasterize(&folio_formula::Rendered { svg, width: 0., height: 0., baseline: None }, 2.).ok()?.to_png()
}

/// A page, as blocks.
#[derive(Default)]
pub(crate) struct Text {
    pub blocks: Blocks,
    pub notes: Tally,
    /// What each discussion is about: its address and the words marked.
    pub talks: Vec<(String, String)>,
}

pub(crate) fn read(md: &str, page: &str, world: &mut dyn World) -> Text {
    let mut r = Reader { world, page, notes: Tally::default(), talks: Vec::new() };
    let mut blocks = Blocks::default();
    r.blocks(&md.replace("\r\n", "\n"), 0, &mut blocks);
    Text { blocks, notes: r.notes, talks: r.talks }
}

/// The id at the end of one of Notion's addresses (a page, a block after `#`, `collection://…`, `user://…`).
pub fn id_of(url: &str) -> Option<String> {
    let id = |s: &str| {
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        let id = hex.get(hex.len().checked_sub(32)?..)?.to_ascii_lowercase();
        crate::notion_spaces::is_bare_id(&id).then_some(id)
    };
    if let Some((scheme, rest)) = url.split_once("://")
        && !scheme.starts_with("http")
    {
        return id(rest.split(['?', '#', '/']).next()?);
    }
    crate::notion_rows::page_in_url(url).or_else(|| id(url))
}

// ------------------------------------------------------------------ tags

#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// `<x />`
    pub alone: bool,
    /// Where it ends in the text.
    pub end: usize,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str()).filter(|v| !v.is_empty())
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", "\u{a0}").replace("&amp;", "&")
}

/// The opening tag at `i`.
fn tag_at(s: &str, i: usize) -> Option<Tag> {
    let b = s.as_bytes();
    if b.get(i) != Some(&b'<') || !b.get(i + 1)?.is_ascii_lowercase() {
        return None;
    }
    let mut k = i + 1;
    while b.get(k).is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_')) {
        k += 1;
    }
    let name = s[i + 1..k].to_string();
    let mut attrs = Vec::new();
    loop {
        while b.get(k).is_some_and(|c| c.is_ascii_whitespace()) {
            k += 1;
        }
        match b.get(k)? {
            b'>' => return Some(Tag { name, attrs, alone: false, end: k + 1 }),
            b'/' if b.get(k + 1) == Some(&b'>') => return Some(Tag { name, attrs, alone: true, end: k + 2 }),
            c if c.is_ascii_alphabetic() => {
                let from = k;
                while b.get(k).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
                    k += 1;
                }
                let key = s[from..k].to_string();
                if b.get(k) != Some(&b'=') {
                    attrs.push((key, String::new()));
                    continue;
                }
                let q = *b.get(k + 1).filter(|q| matches!(q, b'"' | b'\''))?;
                let from = k + 2;
                let len = b[from..].iter().position(|c| *c == q)?;
                attrs.push((key, unescape(&s[from..from + len])));
                k = from + len + 1;
            }
            _ => return None,
        }
    }
}

/// The end of the code that starts at `i` (a run of backticks), if it is closed.
fn code_end(s: &str, i: usize) -> Option<usize> {
    let b = s.as_bytes();
    let n = b[i..].iter().take_while(|c| **c == b'`').count();
    let line = s[..i].rfind('\n').map_or(0, |p| p + 1);
    if n >= 3 && s[line..i].trim().is_empty() {
        // A fence ends at a line with as many alone.
        let mut at = i + s[i..].find('\n')? + 1;
        for l in s[at..].split_inclusive('\n') {
            let t = l.trim();
            if t.len() >= n && t.bytes().all(|c| c == b'`') {
                return Some(at + l.len());
            }
            at += l.len();
        }
        return Some(s.len());
    }
    let mut k = i + n;
    while k < b.len() {
        if b[k] == b'`' {
            let m = b[k..].iter().take_while(|c| **c == b'`').count();
            if m == n {
                return Some(k + m);
            }
            k += m;
        } else {
            k += 1;
        }
    }
    Some(i + n)
}

/// Every opening tag of the text outside code, with where it starts; `f` says where to go on from.
fn scan(s: &str, from: usize, mut f: impl FnMut(usize, Option<&Tag>) -> Option<usize>) {
    let b = s.as_bytes();
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => i = code_end(s, i).unwrap_or(b.len()),
            b'<' => {
                let t = tag_at(s, i);
                let Some(next) = f(i, t.as_ref()) else { return };
                i = next.max(i + 1);
            }
            _ => i += 1,
        }
    }
}

/// Where the content of `tag` (which ends at `from`) ends, and where its closing tag does.
fn close_of(s: &str, name: &str, from: usize) -> (usize, usize) {
    let close = format!("</{name}>");
    let mut deep = 0;
    let mut out = (s.len(), s.len());
    scan(s, from, |i, t| {
        if s[i..].starts_with(&close) {
            if deep == 0 {
                out = (i, i + close.len());
                return None;
            }
            deep -= 1;
        }
        if let Some(t) = t.filter(|t| t.name == name && !t.alone) {
            deep += 1;
            return Some(t.end);
        }
        Some(i + 1)
    });
    out
}

/// What a page mentions that has to be asked for apart: what the reader of the API follows.
#[derive(Debug, Default, PartialEq)]
pub struct Mentions {
    /// Pages and folders under it, in their order.
    pub pages: Vec<String>,
    /// Databases under it or shown in it: the address and its data source's.
    pub databases: Vec<(String, Option<String>)>,
    /// `pages` and `databases` by id, in the order they are in.
    pub inside: Vec<String>,
    /// Addresses of files of Notion.
    pub files: Vec<String>,
    /// Those of them that are shown as pictures, from wherever.
    pub pictures: Vec<String>,
    /// Blocks that did not come, by their address, with the whole tag.
    pub unknown: Vec<(String, String)>,
    /// What says less than the block has (those of `unknown`, blocks made to measure, files without an address,
    /// synced blocks that came empty), with its text: Notion may say more if asked in another way.
    pub short: Vec<(Tag, String)>,
    pub people: Vec<String>,
    /// Whether something in it is being discussed.
    pub talked: bool,
}

pub fn mentions(md: &str) -> Mentions {
    let mut m = Mentions::default();
    scan(md, 0, |i, t| {
        let Some(t) = t else { return Some(i + 1) };
        let url = t.attr("url").unwrap_or("").to_string();
        match t.name.as_str() {
            "page" | "folder" if !url.is_empty() => {
                m.inside.extend(id_of(&url));
                m.pages.push(url)
            }
            "database" if !url.is_empty() => {
                m.inside.extend(id_of(&url));
                m.databases.push((url, t.attr("data-source-url").map(str::to_string)))
            }
            "unknown" => {
                m.unknown.push((url, md[i..t.end].to_string()));
                m.short.push((t.clone(), md[i..t.end].to_string()));
            }
            "custom-block" => m.short.push((t.clone(), md[i..t.end].to_string())),
            "synced-block" | "synced-block-reference" if t.alone || md[t.end..].trim_start().starts_with("</synced-block") => m.short.push((t.clone(), md[i..t.end].to_string())),
            "image" | "file" | "video" | "audio" | "pdf" if !t.attr("source").is_some_and(|s| s.starts_with("http")) => m.short.push((t.clone(), md[i..t.end].to_string())),
            "mail" => m.files.extend(t.attr("attachments").into_iter().flat_map(|a| a.split(',')).map(|u| u.trim().to_string()).filter(|u| u.starts_with("http"))),
            "mention" if url.starts_with("user://") => m.people.push(url),
            _ => {}
        }
        if t.name == "image" {
            m.pictures.extend(t.attr("source").filter(|s| s.starts_with("http")).map(str::to_string));
        }
        m.files.extend(t.attr("source").filter(|s| s.starts_with("http")).map(str::to_string));
        m.talked |= t.attr("discussion-urls").is_some();
        Some(t.end)
    });
    let b = md.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            // (what is shown as code is not a picture)
            b'`' => i = code_end(md, i).unwrap_or(b.len()),
            b'!' if b.get(i + 1) == Some(&b'[') => match image_at(md, i) {
                Some((_, url, end)) => {
                    if url.starts_with("http") {
                        m.pictures.push(url.clone());
                        m.files.push(url);
                    }
                    i = end;
                }
                None => i += 2,
            },
            _ => i += 1,
        }
    }
    m
}

// ------------------------------------------------------------------ blocks

struct Reader<'a> {
    world: &'a mut dyn World,
    page: &'a str,
    notes: Tally,
    talks: Vec<(String, String)>,
}

/// Tags that are part of a line.
const INLINE: [&str; 9] = ["b", "i", "s", "u", "span", "mention", "date", "br", "link-preview"];

fn blank(l: &str) -> bool {
    l.trim().is_empty()
}

fn indent(l: &str) -> usize {
    l.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn cut(l: &str, n: usize) -> &str {
    let mut w = 0;
    for (i, c) in l.char_indices() {
        if w >= n || !matches!(c, ' ' | '\t') {
            return &l[i..];
        }
        w += if c == '\t' { 4 } else { 1 };
    }
    ""
}

/// The mark of a list item: its kind and how wide it is.
fn item_of(l: &str) -> Option<(&'static str, Option<bool>, usize)> {
    let t = l.trim_start();
    if let Some(r) = t.strip_prefix(['-', '*', '+']).filter(|r| r.starts_with(' ') || r.is_empty()) {
        let r = r.trim_start();
        for (m, on) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
            if let Some(r) = r.strip_prefix(m).filter(|r| r.starts_with(' ') || r.is_empty()) {
                return Some(("todo", Some(on), l.len() - r.trim_start().len()));
            }
        }
        return Some(("bullet", None, l.len() - r.len()));
    }
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    let r = t[n..].strip_prefix(['.', ')']).filter(|r| n > 0 && n < 10 && (r.starts_with(' ') || r.is_empty()))?;
    Some(("numbered", None, l.len() - r.trim_start().len()))
}

fn heading_of(l: &str) -> Option<(&'static str, &str)> {
    let n = l.bytes().take_while(|c| *c == b'#').count();
    let r = &l[n..];
    let kind = match n {
        1 => "h1",
        2 => "h2",
        3..=6 => "h3",
        _ => return None,
    };
    (r.is_empty() || r.starts_with(' ')).then(|| (kind, r.trim()))
}

fn rule(l: &str) -> bool {
    let t = l.trim();
    t.len() >= 3 && (t.bytes().all(|c| c == b'-') || t.bytes().all(|c| c == b'*') || t.bytes().all(|c| c == b'_'))
}

fn cells(l: &str) -> Vec<String> {
    let t = l.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let mut out = vec![String::new()];
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&'|') => {
                it.next();
                out.last_mut().unwrap().push('|');
            }
            '\\' => {
                out.last_mut().unwrap().push(c);
                out.last_mut().unwrap().extend(it.next());
            }
            '|' => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    if out.len() > 1 && blank(out.last().unwrap()) {
        out.pop();
    }
    out.into_iter().map(|c| c.trim().to_string()).collect()
}

/// `| --- | :-: |`
fn under_header(l: &str) -> bool {
    let t = l.trim();
    t.contains('-') && t.contains('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// `![caption](address)` at `i`, in one line: the caption, the address and where it ends. An address may have `(…)` in it:
/// Notion does not encode those of a file's name.
fn image_at(s: &str, i: usize) -> Option<(&str, String, usize)> {
    let line = i + s[i..].find('\n').unwrap_or(s.len() - i);
    let b = &s.as_bytes()[..line];
    let from = i + 2;
    let (mut k, mut deep) = (from, 0);
    loop {
        match b.get(k)? {
            b'\\' => k += 1,
            b'[' => deep += 1,
            b']' if deep == 0 => break,
            b']' => deep -= 1,
            _ => {}
        }
        k += 1;
    }
    let caption = &s[from..k];
    if b.get(k + 1) != Some(&b'(') {
        return None;
    }
    let mut k = k + 2;
    let mut url = Vec::new();
    if b.get(k) == Some(&b'<') {
        let end = k + s[k..line].find('>')?;
        url.extend_from_slice(&b[k + 1..end]);
        k = end + 1;
    } else {
        let mut deep = 0;
        loop {
            match b.get(k)? {
                b'\\' if b.get(k + 1).is_some_and(u8::is_ascii_punctuation) => {
                    k += 1;
                    url.push(b[k]);
                    k += 1;
                    continue;
                }
                b'(' => deep += 1,
                b')' if deep == 0 => break,
                b')' => deep -= 1,
                c if c.is_ascii_whitespace() => break,
                _ => {}
            }
            url.push(b[k]);
            k += 1;
        }
    }
    // (a title)
    let end = if b.get(k) == Some(&b')') { k + 1 } else { k + s[k..line].find(')')? + 1 };
    Some((caption, unescape(&String::from_utf8(url).ok()?), end))
}

/// `![caption](address)` alone in a line.
fn picture(l: &str) -> Option<(&str, String)> {
    let t = l.trim();
    let r = t.strip_prefix("![")?;
    if let Some((caption, url, end)) = image_at(t, 0)
        && end == t.len()
    {
        return Some((caption, url));
    }
    // (a caption or an address with something left open)
    let r = r.strip_suffix(')')?;
    let i = r.rfind("](")?;
    let url = r[i + 2..].trim();
    (!url.contains(char::is_whitespace) && !r[..i].contains("](")).then(|| (&r[..i], unescape(url)))
}

impl Reader<'_> {
    fn blocks(&mut self, s: &str, depth: u32, out: &mut Blocks) {
        let mut at = 0;
        while at < s.len() {
            let line = |at: usize| s[at..].split('\n').next().unwrap_or("");
            let next = |at: usize| (at + line(at).len() + 1).min(s.len());
            let l = line(at);
            if blank(l) {
                at = next(at);
                continue;
            }
            let start = at + (l.len() - l.trim_start().len());
            let t = l.trim();
            if t.starts_with("```") {
                let end = code_end(s, start).unwrap_or(s.len());
                let n = t.bytes().take_while(|c| *c == b'`').count();
                let body = s[next(at).min(end)..end].trim_end_matches('\n');
                // (the closing fence, if there is one)
                let body = match body.rsplit_once('\n') {
                    Some((b, last)) if last.trim().len() >= n && last.trim().bytes().all(|c| c == b'`') => b,
                    None if body.trim().len() >= n && body.trim().bytes().all(|c| c == b'`') => "",
                    _ => body,
                };
                let margin = indent(l);
                let text: Vec<&str> = body.split('\n').map(|x| cut(x, margin)).collect();
                code_block(t[n..].trim(), &text.join("\n"), depth, out);
                at = end;
                continue;
            }
            if t == "$$" {
                let from = next(at);
                let mut to = from;
                while to < s.len() && line(to).trim() != "$$" {
                    to = next(to);
                }
                out.push("equation", s[from..to].trim(), depth, None, Map::new());
                at = next(to);
                continue;
            }
            if let Some(tag) = tag_at(s, start).filter(|t| !INLINE.contains(&t.name.as_str())) {
                let (inner, end) = if tag.alone { (tag.end, tag.end) } else { close_of(s, &tag.name, tag.end) };
                self.tag(&tag, &s[tag.end..inner], depth, out);
                at = end;
                continue;
            }
            // (a closing tag left alone)
            if t.starts_with("</") && t.ends_with('>') {
                at = next(at);
                continue;
            }
            if t.starts_with('|') && under_header(line(next(at))) {
                let mut rows = Vec::new();
                let mut first = true;
                while at < s.len() && line(at).trim().starts_with('|') {
                    if !(first && !rows.is_empty() && under_header(line(at))) {
                        rows.push(cells(line(at)).iter().map(|c| self.line(c)).collect::<Vec<_>>());
                    } else {
                        first = false;
                    }
                    at = next(at);
                }
                // (a header Notion had to write although the table has none)
                if rows.first().is_some_and(|r| r.iter().all(String::is_empty)) && rows.len() > 1 {
                    rows.remove(0);
                }
                out.push("table", &crate::table::encode(&rows), depth, None, Map::new());
                continue;
            }
            if let Some((kind, text)) = heading_of(t) {
                let text = self.line(text);
                out.push(kind, &text, depth, None, Map::new());
                at = next(at);
                continue;
            }
            if rule(t) {
                out.push("divider", "", depth, None, Map::new());
                at = next(at);
                continue;
            }
            if let Some((caption, url)) = picture(t) {
                let caption = self.line(caption);
                self.file("image", &url, &caption, None, depth, out);
                at = next(at);
                continue;
            }
            if t.starts_with('>') {
                let mut inner = String::new();
                while at < s.len() && line(at).trim_start().starts_with('>') {
                    let x = &line(at).trim_start()[1..];
                    inner.push_str(x.strip_prefix(' ').unwrap_or(x));
                    inner.push('\n');
                    at = next(at);
                }
                self.lines("quote", &inner, depth, Map::new(), out);
                continue;
            }
            if let Some((kind, checked, width)) = item_of(l) {
                let margin = indent(l);
                let mut text = l[width.min(l.len())..].to_string();
                at = next(at);
                // The lines that go on with it, then what is inside: all more to the right than the mark.
                while at < s.len() && !blank(line(at)) && indent(line(at)) > margin && self.starts_text(line(at)) {
                    text.push('\n');
                    text.push_str(line(at).trim());
                    at = next(at);
                }
                let text = self.line(&text);
                out.push(kind, &text, depth, checked, Map::new());
                let from = at;
                let mut end = at;
                while at < s.len() && (blank(line(at)) || indent(line(at)) > margin) {
                    let x = line(at);
                    let k = at + (x.len() - x.trim_start().len());
                    // What a fence or a tag holds may be anywhere.
                    let to = if x.trim_start().starts_with("```") {
                        code_end(s, k).unwrap_or(s.len())
                    } else if let Some(g) = tag_at(s, k).filter(|g| !g.alone && !INLINE.contains(&g.name.as_str())) {
                        close_of(s, &g.name, g.end).1
                    } else {
                        next(at)
                    };
                    at = to.max(next(at)).min(s.len());
                    if !blank(x) {
                        end = at;
                    }
                }
                let inner = &s[from..end];
                if !blank(inner) {
                    let least = inner.split('\n').filter(|l| !blank(l)).map(indent).min().unwrap_or(0);
                    let inner: Vec<&str> = inner.split('\n').map(|l| cut(l, least)).collect();
                    self.blocks(&inner.join("\n"), depth + 1, out);
                }
                at = end.max(from);
                continue;
            }
            // A paragraph: up to a blank line or something else.
            let mut text = t.to_string();
            // (a tag that is part of the line may go on in the next ones)
            at = next(at);
            while at < s.len() && !blank(line(at)) && self.starts_text(line(at)) {
                text.push('\n');
                text.push_str(line(at).trim());
                at = next(at);
            }
            let text = self.line(&text);
            if !text.trim().is_empty() {
                out.push("paragraph", &text, depth, None, Map::new());
            }
        }
    }

    /// Whether a line is only text: nothing of its own starts in it.
    fn starts_text(&self, l: &str) -> bool {
        let t = l.trim();
        let block = t.starts_with("```")
            || t == "$$"
            || t.starts_with("</")
            || t.starts_with('>')
            || heading_of(t).is_some()
            || rule(t)
            || item_of(l).is_some()
            || picture(t).is_some()
            || tag_at(t, 0).is_some_and(|t| !INLINE.contains(&t.name.as_str()));
        !block
    }

    /// The text of a tag and what it holds after a blank line.
    fn parts(inner: &str) -> (String, &str) {
        if inner.starts_with("\n\n") {
            return (String::new(), inner);
        }
        let inner = inner.strip_prefix('\n').unwrap_or(inner);
        // A block straight after the tag: there is no text.
        match inner.find("\n\n") {
            Some(i) => (inner[..i].trim_matches('\n').to_string(), &inner[i..]),
            None => (inner.trim_matches('\n').to_string(), ""),
        }
    }

    /// A block with its text and, one level in, what it holds.
    fn own(&mut self, kind: &str, inner: &str, checked: Option<bool>, extra: Map<String, serde_json::Value>, depth: u32, out: &mut Blocks) {
        let (text, rest) = Self::parts(inner);
        let text = self.line(&text);
        if kind == "paragraph" && text.trim().is_empty() && blank(rest) {
            return;
        }
        out.push(kind, &text, depth, checked, extra);
        self.blocks(rest, depth + 1, out);
    }

    /// Text in several paragraphs that is one block; the rest, inside it.
    fn lines(&mut self, kind: &str, inner: &str, depth: u32, extra: Map<String, serde_json::Value>, out: &mut Blocks) {
        let mut own = Blocks::default();
        self.blocks(inner, 0, &mut own);
        let is_line = |b: &Map<String, serde_json::Value>| b["type"] == "paragraph" && !b.contains_key("depth") && !b.contains_key("extra");
        let n = own.0.iter().take_while(|b| is_line(b)).count();
        let text: Vec<&str> = own.0[..n].iter().filter_map(|b| b["text"].as_str()).collect();
        out.push(kind, &text.join("\n"), depth, None, extra);
        for mut b in own.0.into_iter().skip(n) {
            let d = b.get("depth").and_then(serde_json::Value::as_u64).unwrap_or(0) + u64::from(depth) + 1;
            b.insert("depth".into(), json!(d.min(8)));
            out.0.push(b);
        }
    }

    /// The tags called `name` right inside `inner`.
    fn within(inner: &str, name: &str) -> Vec<(Tag, String)> {
        let mut out = Vec::new();
        scan(inner, 0, |_, t| {
            let t = t?;
            if t.alone {
                if t.name == name {
                    out.push((t.clone(), String::new()));
                }
                return Some(t.end);
            }
            let (to, end) = close_of(inner, &t.name, t.end);
            if t.name == name {
                out.push((t.clone(), inner[t.end..to].to_string()));
            }
            Some(end)
        });
        out
    }

    /// `at`: the page of its own that a file may have.
    fn file(&mut self, kind: &str, url: &str, caption: &str, at: Option<&str>, depth: u32, out: &mut Blocks) {
        if let Some(path) = self.world.file(url) {
            let kind = match kind {
                "pdf" => "file",
                // (a file, or a page of HTML, shown inside)
                "embed" | "bookmark" => crate::mdin::media_kind(&path),
                k => k,
            };
            return media(kind, &path, caption, depth, out);
        }
        if url.starts_with("http") && !kept(url) {
            return if kind == "image" { media("image", url, caption, depth, out) } else { web(url, caption, depth, out) };
        }
        // It did not come: its name, that opens where it is.
        let own = crate::inline::plain(caption);
        let name = Some(own).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| name_in(url));
        self.notes.add(&tr!("store-import-note-notion-no-file"), Some(if name.is_empty() { self.page } else { &name }));
        let link = at.map(str::to_string).or_else(|| self.world.address());
        if name.is_empty() && link.is_none() {
            return;
        }
        let text = if name.is_empty() { format!("({kind})") } else { name };
        out.push("paragraph", &crate::inline::to_folio(&[Span { text, marks: Marks::default(), link }]), depth, None, Map::new());
    }

    /// A block Notion does not give: what it is, and a link to it.
    fn unread(&mut self, kind: &str, url: Option<&str>, title: &str, depth: u32, out: &mut Blocks) {
        let name = match kind {
            "button" => tr!("store-import-notion-button"),
            "form" => tr!("store-import-notion-form"),
            "custom_block" | "custom_page" => tr!("store-import-notion-custom"),
            k => k.replace(['_', '-'], " "),
        };
        let of = if name.is_empty() { self.page.to_string() } else { format!("{name} · {}", self.page) };
        self.notes.add(&tr!("store-import-note-notion-unknown"), Some(&of));
        let link = url.filter(|u| u.starts_with("https://")).map(str::to_string).or_else(|| self.world.address());
        let title = if title.is_empty() { name } else { title.to_string() };
        match link {
            Some(u) if kind != "button" => web(&u, &title, depth, out),
            link if !title.is_empty() => out.push("paragraph", &crate::inline::to_folio(&[Span { text: title, marks: Marks::default(), link }]), depth, None, Map::new()),
            _ => {}
        }
    }

    fn tag(&mut self, t: &Tag, inner: &str, depth: u32, out: &mut Blocks) {
        let mut extra = Map::new();
        if let Some(c) = t.attr("color") {
            appearance(c, &mut extra);
        }
        self.talk(t, inner);
        match t.name.as_str() {
            "p" => self.own("paragraph", inner, None, extra, depth, out),
            "h1" | "h2" | "h3" | "h4" => {
                let (text, rest) = Self::parts(inner);
                let text = self.line(&text);
                out.push(if t.name == "h4" { "h3" } else { &t.name }, &text, depth, None, extra);
                self.blocks(rest, depth, out);
            }
            "toggle" => {
                let level = t.attr("heading").and_then(|h| h.strip_prefix('h')).and_then(|n| n.parse::<u8>().ok());
                if let Some(l) = level {
                    toggle_heading(l, &mut extra);
                }
                let (text, rest) = Self::parts(inner);
                let marks = Marks { bold: level.is_some(), ..Marks::default() };
                let text = crate::inline::to_folio(&self.spans(&text, marks));
                out.push("toggle", &text, depth, None, extra);
                self.blocks(rest, depth + 1, out);
            }
            "quote" => self.own("quote", inner, None, extra, depth, out),
            "ul" | "ol" => {
                for (li, inner) in Self::within(inner, "li") {
                    let mut extra = extra.clone();
                    if let Some(c) = li.attr("color") {
                        appearance(c, &mut extra);
                    }
                    self.talk(&li, &inner);
                    self.own(if t.name == "ol" { "numbered" } else { "bullet" }, &inner, None, extra, depth, out);
                }
            }
            "li" => self.own("bullet", inner, None, extra, depth, out),
            "todo" => self.own("todo", inner, Some(t.attr("checked") == Some("true")), extra, depth, out),
            "callout" => {
                let icon = t.attr("icon").map(|i| if i.is_ascii() { emoji_of(i).unwrap_or("💡") } else { i }).unwrap_or("💡");
                extra.insert("icon".into(), json!(icon));
                self.lines("callout", inner, depth, extra, out);
            }
            "columns" => {
                let columns = Self::within(inner, "column")
                    .into_iter()
                    .map(|(t, inner)| {
                        let mut c = Blocks::default();
                        self.blocks(&inner, 0, &mut c);
                        (t.attr("ratio").or(t.attr("width")).and_then(|w| w.trim_end_matches('%').parse::<f64>().ok()).map(|w| w / 100.), c)
                    })
                    .collect();
                out.columns(columns, depth, &mut self.notes, self.page);
            }
            "tabs" => {
                self.notes.add(&tr!("store-import-note-notion-tabs"), Some(self.page));
                for (tab, inner) in Self::within(inner, "tab") {
                    let (text, rest) = Self::parts(&inner);
                    let icon = tab.attr("icon").and_then(|i| if i.is_ascii() { emoji_of(i) } else { Some(i) }).map(|i| format!("{i} ")).unwrap_or_default();
                    let text = format!("{icon}{}", crate::inline::to_folio(&self.spans(&text, Marks { bold: true, ..Marks::default() })));
                    out.push("toggle", &text, depth, None, Map::new());
                    self.blocks(rest, depth + 1, out);
                }
            }
            "mail" => {
                extra.insert("icon".into(), json!("✉️"));
                let bold = |s: &str| crate::inline::to_folio(&[Span { text: s.to_string(), marks: Marks { bold: true, ..Marks::default() }, link: None }]);
                let who = |k: &str| t.attr(k).map(plain_line).unwrap_or_default();
                let mut text = bold(t.attr("subject").unwrap_or(""));
                let people = [who("from"), who("to"), who("cc")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" → ");
                if !people.is_empty() {
                    text = format!("{text}\n{people}");
                }
                out.push("callout", text.trim(), depth, None, extra);
                self.blocks(inner, depth + 1, out);
                for u in t.attr("attachments").into_iter().flat_map(|a| a.split(',')).map(str::trim).filter(|u| !u.is_empty()) {
                    self.file("file", u, "", None, depth + 1, out);
                }
            }
            "meeting-notes" => {
                let (text, rest) = Self::parts(inner);
                // (the title ends where the first part starts, with or without a blank line)
                let (text, rest) = match text.find("<meeting-notes-") {
                    Some(i) => (text[..i].to_string(), &inner[inner.find("<meeting-notes-").unwrap_or(0)..]),
                    None => (text, rest),
                };
                let text = crate::inline::to_folio(&self.spans(text.trim(), Marks { bold: true, ..Marks::default() }));
                out.push("toggle", &text, depth, None, Map::new());
                self.blocks(rest, depth + 1, out);
            }
            "meeting-notes-section-notes" => self.blocks(inner, depth, out),
            "meeting-notes-section-summary" => self.section(&tr!("store-import-notion-summary"), inner, depth, out),
            "meeting-notes-section-transcript" => self.section(&tr!("store-import-notion-transcript"), inner, depth, out),
            "equation" => out.push("equation", unescape(inner.trim()).trim(), depth, None, Map::new()),
            "table-of-contents" => out.push("toc", "", depth, None, Map::new()),
            "image" | "file" | "video" | "audio" | "pdf" => {
                let caption = self.line(inner.trim());
                self.file(&t.name, t.attr("source").unwrap_or(""), &caption, t.attr("url").filter(|u| u.starts_with("https://")), depth, out);
            }
            "bookmark" | "embed" => {
                let caption = self.line(inner.trim());
                let url = t.attr("source").or(t.attr("url")).unwrap_or("");
                self.file(&t.name, url, &caption, None, depth, out);
            }
            "external_object_instance" => {
                let name = self.line(inner.trim());
                match t.attr("url").or(t.attr("source")) {
                    Some(u) => web(u, &name, depth, out),
                    None => self.unread(t.attr("integration").unwrap_or(""), None, &crate::inline::plain(&name), depth, out),
                }
            }
            "page" | "folder" => self.link(t.attr("url").unwrap_or(""), inner, depth, out),
            "database" => {
                let url = t.attr("url").unwrap_or("");
                let of = [t.attr("data-source-url"), Some(url)].into_iter().flatten().filter_map(id_of).collect::<Vec<_>>();
                let here = t.attr("inline") != Some("false");
                if here && let Some(b) = of.iter().find_map(|id| self.world.database(id)) {
                    for mut b in b.0 {
                        if depth > 0 {
                            let d = b.get("depth").and_then(serde_json::Value::as_u64).unwrap_or(0) + u64::from(depth);
                            b.insert("depth".into(), json!(d.min(8)));
                        }
                        out.0.push(b);
                    }
                    return;
                }
                let known = of.iter().find(|id| self.world.page(id).is_some());
                self.link(&known.cloned().unwrap_or_else(|| url.to_string()), inner, depth, out);
            }
            "synced-block" | "synced-block-reference" => {
                if blank(inner) {
                    self.unread("synced_block", t.attr("url"), "", depth, out);
                }
                self.blocks(inner, depth, out);
            }
            "custom-block" => self.unread("custom_block", t.attr("url"), t.attr("title").unwrap_or(""), depth, out),
            "unknown" => self.unread(t.attr("alt").unwrap_or(""), t.attr("url"), "", depth, out),
            // (written by `folio_connect::notion`: a button that adds what it holds)
            "template-button" => {
                let (text, rest) = Self::parts(inner);
                let label = crate::inline::plain(&self.line(&text));
                let mut own = Blocks::default();
                self.blocks(rest, 0, &mut own);
                let blocks = own.0.into_iter().filter_map(|mut b| {
                    if let Some(serde_json::Value::Object(e)) = b.remove("extra") {
                        b.extend(e);
                    }
                    b.insert("id".into(), json!(crate::composite::new_inner_id("tpl")));
                    serde_json::from_value(serde_json::Value::Object(b)).ok()
                });
                let made = crate::composite::Template { label, blocks: blocks.collect(), extra: Map::new() };
                out.push(crate::composite::TEMPLATE, &made.encode(), depth, None, Map::new());
            }
            "table" => {
                let rows: Vec<Vec<String>> = Self::within(inner, "tr")
                    .into_iter()
                    .map(|(_, r)| {
                        let mut row = Vec::new();
                        scan(&r, 0, |i, c| {
                            let Some(c) = c.filter(|c| c.name == "td" || c.name == "th") else { return Some(i + 1) };
                            let (to, end) = if c.alone { (c.end, c.end) } else { close_of(&r, &c.name, c.end) };
                            self.talk(c, &r[c.end..to]);
                            row.push(self.line(r[c.end..to].trim()));
                            Some(end)
                        });
                        row
                    })
                    .collect();
                if !rows.is_empty() {
                    out.push("table", &crate::table::encode(&rows), depth, None, Map::new());
                }
            }
            // A tag Notion added later: what it holds.
            _ => self.blocks(inner, depth, out),
        }
    }

    fn section(&mut self, name: &str, inner: &str, depth: u32, out: &mut Blocks) {
        if blank(inner) {
            return;
        }
        out.push("toggle", name, depth, None, Map::new());
        self.blocks(inner, depth + 1, out);
    }

    fn talk(&mut self, t: &Tag, about: &str) {
        for u in t.attr("discussion-urls").into_iter().flat_map(|u| u.split(',')) {
            let about = crate::inline::plain(&self.line(about.split("\n\n").next().unwrap_or("")));
            self.talks.push((u.trim().to_string(), about.chars().take(120).collect()));
        }
    }

    /// A page of the import in a line of its own.
    fn link(&mut self, url: &str, inner: &str, depth: u32, out: &mut Blocks) {
        let id = id_of(url);
        let known = id.as_ref().and_then(|i| self.world.page(i));
        let title = crate::inline::plain(&self.line(inner.trim()));
        let title = if title.is_empty() { known.clone().map(|k| k.0).filter(|t| !t.is_empty()).unwrap_or_else(|| tr!("common-untitled")) } else { title };
        let to = match known {
            Some((_, id)) => format!("folio://open/{id}"),
            _ => {
                self.notes.add(&tr!("store-import-note-notion-unshared"), Some(&title));
                url.to_string()
            }
        };
        out.push("paragraph", &crate::inline::to_folio(&[Span { text: title, marks: Marks::default(), link: Some(to) }]), depth, None, Map::new());
    }

    // -------------------------------------------------------------- the letters

    fn line(&mut self, md: &str) -> String {
        crate::inline::to_folio(&self.spans(md, Marks::default()))
    }

    fn to(&self, url: &str) -> String {
        match id_of(url).filter(|_| url.starts_with("collection://") || crate::notion_rows::page_in_url(url).is_some()).and_then(|i| self.world.page(&i)) {
            Some((_, id)) => format!("folio://open/{id}"),
            None => url.to_string(),
        }
    }

    fn spans(&mut self, md: &str, base: Marks) -> Vec<Span> {
        let md = citations(md);
        let mut out: Vec<Span> = Vec::new();
        let mut marks = vec![base];
        let mut links: Vec<Option<String>> = vec![None];
        let mut names: Vec<String> = Vec::new();
        // The words of a mention, when it brings them.
        let mut mention: Option<(Tag, String)> = None;
        let mut picture = 0;
        let mut talks: Vec<(usize, String)> = Vec::new();
        let opts = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_MATH;
        let now = |m: &[Marks]| *m.last().unwrap_or(&base);
        for ev in Parser::new_ext(&md, opts) {
            let mut text = |t: &str, m: Marks, links: &[Option<String>], mention: &mut Option<(Tag, String)>| match mention {
                Some((_, s)) => s.push_str(t),
                None => out.push(Span { text: t.to_string(), marks: m, link: links.last().cloned().flatten() }),
            };
            match ev {
                Event::Text(t) => text(&t, now(&marks), &links, &mut mention),
                Event::Code(t) => text(&t, Marks { code: true, ..now(&marks) }, &links, &mut mention),
                Event::InlineMath(t) | Event::DisplayMath(t) => text(&format!("\\({t}\\)"), Marks { math: true, ..Marks::default() }, &links, &mut mention),
                Event::SoftBreak | Event::HardBreak => text("\n", now(&marks), &links, &mut mention),
                Event::Start(t) => {
                    let mut m = now(&marks);
                    match t {
                        MdTag::Strong => m.bold = true,
                        MdTag::Emphasis => m.italic = true,
                        MdTag::Strikethrough => m.strike = true,
                        MdTag::Link { dest_url, .. } => {
                            links.push(Some(self.to(&dest_url)));
                            continue;
                        }
                        MdTag::Image { dest_url, .. } => {
                            picture += 1;
                            links.push(Some(self.world.file(&dest_url).unwrap_or_else(|| dest_url.to_string())));
                            continue;
                        }
                        _ => continue,
                    }
                    marks.push(m);
                }
                Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough) => {
                    marks.pop();
                }
                Event::End(TagEnd::Link) => {
                    links.pop();
                }
                Event::End(TagEnd::Image) if picture > 0 => {
                    picture -= 1;
                    links.pop();
                }
                Event::InlineHtml(h) | Event::Html(h) => {
                    let h = h.trim();
                    if let Some(name) = h.strip_prefix("</").map(|n| n.trim_end_matches('>').trim()) {
                        if name == "mention" {
                            if let Some((t, words)) = mention.take() {
                                let s = self.mention(&t, words.trim());
                                out.push(Span { marks: now(&marks), ..s });
                            }
                        } else if names.last().is_some_and(|n| n == name) {
                            names.pop();
                            marks.pop();
                            if let Some((from, url)) = talks.pop() {
                                if !url.is_empty() {
                                    let about: String = out[from.min(out.len())..].iter().map(|s| s.text.as_str()).collect();
                                    for u in url.split(',') {
                                        self.talks.push((u.trim().to_string(), about.chars().take(120).collect()));
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    let Some(t) = tag_at(h, 0) else {
                        text(h, now(&marks), &links, &mut mention);
                        continue;
                    };
                    let mut m = now(&marks);
                    match t.name.as_str() {
                        "b" => m.bold = true,
                        "i" => m.italic = true,
                        "s" => m.strike = true,
                        "u" => m.underline = links.last().is_none_or(Option::is_none),
                        "span" => match t.attr("color") {
                            Some(c) if c.ends_with("_bg") || c.ends_with("_background") => m.highlight = Some(Highlight::from_name(c.split('_').next().unwrap_or(c))),
                            Some(c) => m.ink = Ink::from_name(c).or(m.ink),
                            None => {}
                        },
                        "br" => {
                            text("\n", m, &links, &mut mention);
                            continue;
                        }
                        "date" => {
                            text(&date(&t), m, &links, &mut mention);
                            continue;
                        }
                        "mention" if t.alone => {
                            let s = self.mention(&t, "");
                            out.push(Span { marks: m, ..s });
                            continue;
                        }
                        "mention" => {
                            mention = Some((t, String::new()));
                            continue;
                        }
                        "link-preview" => {
                            let u = t.attr("url").unwrap_or("").to_string();
                            out.push(Span { text: u.clone(), marks: m, link: Some(u) });
                            continue;
                        }
                        _ => {
                            text(h, m, &links, &mut mention);
                            continue;
                        }
                    }
                    if !t.alone {
                        talks.push((out.len(), t.attr("discussion-urls").unwrap_or("").to_string()));
                        names.push(t.name);
                        marks.push(m);
                    }
                }
                _ => {}
            }
        }
        folio_core::merge_spans(&out)
    }

    fn mention(&self, t: &Tag, words: &str) -> Span {
        let url = t.attr("url").unwrap_or("");
        let plain = |text: String| Span { text, marks: Marks::default(), link: None };
        if url.starts_with("user://") {
            let name = if words.is_empty() { id_of(url).and_then(|i| self.world.person(&i)).unwrap_or_default() } else { words.trim_start_matches('@').to_string() };
            return plain(format!("@{name}"));
        }
        let known = id_of(url).and_then(|i| self.world.page(&i));
        let text = if words.is_empty() { known.map(|k| k.0).filter(|t| !t.is_empty()).unwrap_or_else(|| if url.starts_with("http") { url.to_string() } else { tr!("common-untitled") }) } else { words.to_string() };
        let to = self.to(url);
        if to.starts_with("http") || to.starts_with("folio://") { Span { text, marks: Marks::default(), link: Some(to) } } else { plain(text) }
    }
}

fn plain_line(s: &str) -> String {
    crate::inline::to_folio(&[Span { text: s.to_string(), marks: Marks::default(), link: None }])
}

/// `[^https://…]`, a source of what Notion's assistant wrote, as a link.
fn citations(md: &str) -> std::borrow::Cow<'_, str> {
    if !md.contains("[^http") {
        return md.into();
    }
    let mut out = String::new();
    let mut rest = md;
    while let Some(i) = rest.find("[^http") {
        out.push_str(&rest[..i]);
        let url = &rest[i + 2..];
        let Some(end) = url.find(']') else {
            rest = &rest[i..];
            break;
        };
        out.push_str(&format!("[↗](<{}>)", &url[..end]));
        rest = &url[end + 1..];
    }
    out.push_str(rest);
    out.into()
}

/// `<date start="2026-01-02" start-time="10:00" end="…" />` in words.
fn date(t: &Tag) -> String {
    let one = |day: Option<&str>, time: Option<&str>| {
        let day = day?;
        Some(folio_core::database::value::pretty_date(&match time {
            Some(h) => format!("{day}T{h}"),
            None => day.to_string(),
        }))
    };
    let a = one(t.attr("start"), t.attr("start-time")).unwrap_or_default();
    match one(t.attr("end").or(t.attr("start").filter(|_| t.attr("end-time").is_some())), t.attr("end-time")) {
        Some(b) => format!("{a} → {b}"),
        None => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[derive(Default)]
    struct Here(Vec<String>);
    const P: &str = "11111111111111111111111111111111";
    const D: &str = "22222222222222222222222222222222";

    impl World for Here {
        fn page(&self, id: &str) -> Option<(String, String)> {
            (id == P).then(|| ("La página".into(), id.into()))
        }
        fn person(&self, _: &str) -> Option<String> {
            Some("Ana".into())
        }
        fn file(&self, url: &str) -> Option<String> {
            url.contains("X-Amz").then(|| "files/1/a.png".into())
        }
        fn database(&mut self, id: &str) -> Option<Blocks> {
            self.0.push(id.into());
            let mut b = Blocks::default();
            b.push("database", "{}", 0, None, Map::new());
            (id == D).then_some(b)
        }
    }

    fn got(md: &str) -> Vec<(String, String, u64)> {
        read(md, "x", &mut Here::default()).blocks.0.iter().map(|b| (b["type"].as_str().unwrap().into(), b["text"].as_str().unwrap().into(), b.get("depth").and_then(Value::as_u64).unwrap_or(0))).collect()
    }

    #[track_caller]
    fn is(md: &str, want: &[(&str, &str, u64)]) {
        let g = got(md);
        assert_eq!(g.iter().map(|b| (b.0.as_str(), b.1.as_str(), b.2)).collect::<Vec<_>>(), want, "{md}");
    }

    #[test]
    fn plain_markdown() {
        is("# A\n\nuno\\\ndos **tres** \\<p> 1 &lt; 2\n\n- a\n  - b\n\n    dentro\n- c\n\n1. n\n\n- [x] h\n- [ ] p\n\n---\n\n> cita\n\nfin", &[
            ("h1", "A", 0), ("paragraph", "uno\ndos **tres** <p> 1 < 2", 0), ("bullet", "a", 0), ("bullet", "b", 1), ("paragraph", "dentro", 2), ("bullet", "c", 0), ("numbered", "n", 0),
            ("todo", "h", 0), ("todo", "p", 0), ("divider", "", 0), ("quote", "cita", 0), ("paragraph", "fin", 0),
        ]);
        is("````python\n<quote>\n```\n````\n\n$$\nE=mc^2\n$$\n\nsea $x$", &[("code", "<quote>\n```", 0), ("equation", "E=mc^2", 0), ("paragraph", "sea \\(x\\)", 0)]);
        is("- a\n\n  ```js\n  x\n    y\n  ```\n- b", &[("bullet", "a", 0), ("code", "x\n  y", 1), ("bullet", "b", 0)]);
        assert_eq!(crate::table::parse(&got("| A | B |\n| --- | --- |\n| 1 \\| 2 | **x**<br />y |")[0].1), [["A", "B"], ["1 | 2", "**x**\ny"]]);
    }

    #[test]
    fn tags_hold_blocks() {
        is("<quote color=\"purple_bg\">\nTítulo\n\n- hijo\n\n<callout icon=\"💡\" color=\"yellow_bg\">\nDentro\n\nOtra línea\n\n- lista\n</callout>\n</quote>\n\nfuera", &[
            ("quote", "Título", 0), ("bullet", "hijo", 1), ("callout", "Dentro\nOtra línea", 1), ("bullet", "lista", 2), ("paragraph", "fuera", 0),
        ]);
        is("<toggle heading=\"h2\">\nPliega\n\noculto\n\n<toggle>\nOtro\n\nhondo\n</toggle>\n</toggle>", &[("toggle", "**Pliega**", 0), ("paragraph", "oculto", 1), ("toggle", "Otro", 1), ("paragraph", "hondo", 2)]);
        is("<ul>\n<li color=\"red\">\nuno\n\ndentro\n</li>\n<li>dos</li>\n</ul>\n<ol type=\"a\"><li>tres</li></ol>", &[("bullet", "uno", 0), ("paragraph", "dentro", 1), ("bullet", "dos", 0), ("numbered", "tres", 0)]);
        is("<p />\n\n<todo checked=\"true\" color=\"red\">hecho</todo>\n<table-of-contents color=\"gray\" />\n<equation>x < y</equation>", &[("todo", "hecho", 0), ("toc", "", 0), ("equation", "x < y", 0)]);
        // A closing tag written inside code closes nothing.
        is("<callout>\nusa `</callout>` aquí\n</callout>\n\nfin", &[("callout", "usa `</callout>` aquí", 0), ("paragraph", "fin", 0)]);
        is("<tabs>\n<tab icon=\"🅰️\">\nUna\n\ntexto\n</tab>\n<tab>\nDos\n</tab>\n</tabs>", &[("toggle", "🅰️ **Una**", 0), ("paragraph", "texto", 1), ("toggle", "**Dos**", 0)]);
        let t = got("<table header-row=\"true\"><colgroup><col width=\"1\" /></colgroup><tr color=\"red\"><td>a</td><td color=\"blue_bg\">**b**</td></tr><tr><td></td><td>d</td></tr></table>");
        assert_eq!(crate::table::parse(&t[0].1), [["a", "**b**"], ["", "d"]]);
        let c = got("<columns>\n<column ratio=\"50\">\nizq\n</column>\n<column ratio=\"50\">\n## der\n</column>\n</columns>");
        assert_eq!(c[0].0, "column_list");
        // Any block, and the width of each.
        let c = got(&format!("<columns><column ratio=\"30\">\n<toggle>t</toggle>\n</column><column ratio=\"70\">\n<database url=\"https://www.notion.so/{D}\" data-source-url=\"collection://{D}\" inline=\"true\">DB</database>\n</column><column></column></columns>"));
        let v: serde_json::Value = serde_json::from_str(&c[0].1).unwrap();
        assert_eq!((&v["columns"][0]["width"], &v["columns"][0]["blocks"][0]["type"], &v["columns"][1]["blocks"][0]["type"]), (&json!(0.3), &json!("toggle"), &json!("database")));
        assert_eq!(v["columns"].as_array().unwrap().len(), 3, "an empty one leaves its room");
    }

    #[test]
    fn pages_files_people_and_dates() {
        let md = format!(
            "<page url=\"https://www.notion.so/{P}\">Hija</page>\n<page url=\"https://www.notion.so/{D}\">Ajena</page>\n\nVe a <mention url=\"https://www.notion.so/{P}\" /> con <mention url=\"user://{D}\">Ana P</mention> el <date start=\"2026-01-02\" start-time=\"10:30\" end=\"2026-01-03\" />\n\n\
<database url=\"https://www.notion.so/9\" data-source-url=\"collection://{D}\" inline=\"true\">DB</database>\n\n![Un pie](https://s3.aws/a.png?X-Amz-Signature=1&b=2)\n\n<pdf source=\"https://s3.aws/b?X-Amz-Signature=1&amp;c=3\">El PDF</pdf>\n<bookmark source=\"https://a.es/\">A</bookmark>\n<video source=\"https://youtu.be/x\"></video>\n\n\
<span color=\"blue_bg\">**marca**</span> <u>sub</u>[^https://f.es/x] <span discussion-urls=\"discussion://1\">hablado</span>"
        );
        is(&md, &[
            ("paragraph", &format!("[Hija](folio://open/{P})"), 0),
            ("paragraph", &format!("[Ajena](https://www.notion.so/{D})"), 0),
            ("paragraph", &format!("Ve a [La página](folio://open/{P}) con @Ana P el 2 ene 2026, 10:30 → 3 ene 2026"), 0),
            ("database", "{}", 0), ("image", "Un pie", 0), ("file", "El PDF", 0), ("bookmark", "A", 0), ("embed", "", 0),
            ("paragraph", "**=={blue}marca==** <u>sub</u>[↗](https://f.es/x) hablado", 0),
        ]);
        let t = read(&md, "x", &mut Here::default());
        assert_eq!(t.talks, [("discussion://1".to_string(), "hablado".to_string())]);
        let m = mentions(&format!("{md}\n\n`<page url=\"no\">`\n\n<unknown url=\"https://www.notion.so/a#{P}\" alt=\"form\" />"));
        assert_eq!((m.pages.len(), m.databases.len(), m.people.len(), m.talked), (2, 1, 1, true));
        assert_eq!(m.files, ["https://s3.aws/b?X-Amz-Signature=1&c=3", "https://a.es/", "https://youtu.be/x", "https://s3.aws/a.png?X-Amz-Signature=1&b=2"]);
        assert_eq!(m.unknown.len(), 1);
    }

    #[test]
    fn what_notion_keeps_for_itself_is_said() {
        // An address has the brackets of the name of its file, and what is code is not a picture.
        let m = mentions("![a [b]](https://s3.aws/x/foto%20(1).png?X-Amz-Signature=1&amp;b=2)\n\n`![c](https://a.es/c.png)` ![d](https://a.es/d\\).png \"t\")\n\n```\n![e](https://a.es/e.png)\n```");
        assert_eq!(m.pictures, ["https://s3.aws/x/foto%20(1).png?X-Amz-Signature=1&b=2", "https://a.es/d).png"]);
        is("![a](https://s3.aws/x/foto%20(1).png?X-Amz-Signature=1)", &[("image", "a", 0)]);
        // A page of HTML shown inside is a file.
        assert_eq!(got("<embed source=\"https://s3.aws/x.html?X-Amz-Signature=1\"></embed>")[0].0, "image", "(the test keeps a picture)");
        let t = read(&format!("<unknown url=\"https://www.notion.so/x#{P}\" alt=\"button\" />\n\n<unknown url=\"https://www.notion.so/x#{P}\" alt=\"google_maps\" />\n\n<custom-block url=\"https://www.notion.so/x#{P}\" title=\"Reloj\" />\n\n<external_object_instance integration=\"figma\">Boceto</external_object_instance>\n\n<file source=\"attachment:1:a%20b.pdf\" url=\"https://www.notion.so/{P}\"></file>\n\n<video source=\"\">Un vídeo</video>\n\n<synced-block-reference url=\"https://www.notion.so/x#{D}\"></synced-block-reference>"), "Casa", &mut Here::default());
        let b: Vec<(&str, &str)> = t.blocks.0.iter().map(|b| (b["type"].as_str().unwrap(), b["text"].as_str().unwrap())).collect();
        let button = format!("[Botón de Notion](https://www.notion.so/x#{P})");
        let file = format!("[a b.pdf](https://www.notion.so/{P})");
        assert_eq!(b, [("paragraph", button.as_str()), ("bookmark", "google maps"), ("bookmark", "Reloj"), ("paragraph", "Boceto"), ("paragraph", file.as_str()), ("paragraph", "Un vídeo"), ("bookmark", "synced block")]);
        assert_eq!(t.notes.0[0].2, ["Botón de Notion · Casa", "google maps · Casa", "Bloque a medida de Notion · Casa", "figma · Casa", "synced block · Casa"]);
        assert_eq!(t.notes.0[1].2, ["a b.pdf", "Un vídeo"]);
        assert!(svg_png(b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"/>").unwrap().starts_with(b"\x89PNG"));
        assert!(svg_png(b"<svg").is_none());
        // A file that is no longer to be had is not a dead address.
        let t = read("<pdf source=\"https://file.notion.so/f/un%20libro.pdf?x=1\"></pdf>", "Casa", &mut Here::default());
        assert_eq!((t.blocks.0[0]["type"].as_str(), t.blocks.0[0]["text"].as_str()), (Some("paragraph"), Some("un libro.pdf")));
    }

    #[test]
    fn colours_are_the_ones_of_notion() {
        for i in Ink::ALL {
            let id = i.id();
            is(&format!("un <span color=\"{id}\">color **y** más</span>"), &[("paragraph", &format!("un ~={{{id}}}color **y** más=~"), 0)]);
            let h = Highlight::from_name(id);
            is(&format!("<span color=\"{id}_bg\">fondo</span>"), &[("paragraph", &format!("{}fondo==", h.opener()), 0)]);
            for (color, key) in [(id.to_string(), "textColorRole"), (format!("{id}_background"), "backgroundRole")] {
                let mut extra = serde_json::Map::new();
                appearance(&color, &mut extra);
                assert_eq!(extra["appearance"], json!({ key: id }), "{color}");
            }
        }
        is("<span color=\"default\">a</span>", &[("paragraph", "a", 0)]);
    }

    #[test]
    fn broken_text_is_read_to_the_end() {
        for md in ["<quote>\nsin cerrar\n\n- a", "</quote>\n\nx", "<callout", "```\nx", "$$\nx", "- \n\n\n  - ", "<p>", "| a |", "a < b <- c", "<ul><li></ul>", "\\", "<mention url=\"x\">sin"] {
            got(md);
            mentions(md);
        }
        is("a < b", &[("paragraph", "a < b", 0)]);
    }
}
