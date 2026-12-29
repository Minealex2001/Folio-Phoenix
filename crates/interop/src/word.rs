//! Word documents (`.docx`), also those Google Docs, LibreOffice and Pages save, as blocks.
//!
//! The format is ECMA-376 (<https://ecma-international.org/publications-and-standards/standards/ecma-376/>), part 1:
//! a ZIP with the text in `word/document.xml` (§ 17), its styles, lists, notes and comments in other parts, and the
//! pictures in `word/media/`. What a page of Folio has no place for (fonts, margins, headers) stays behind.
//!
//! The document is not trusted: its parts are read with a limit, and nothing it links to is opened.

use std::collections::HashMap;
use std::io::{Read, Seek};

use folio_core::{Highlight, Ink, Marks, Span};
use folio_i18n::tr;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde_json::{Map, Value, json};

use crate::Tally;
use crate::htmlin::INLINE;
use crate::notion_html::Blocks;

pub(crate) fn is_word(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["docx", "docm", "dotx"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Word's format before 2007, which is another one.
pub(crate) fn is_old_word(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case("doc"))
}

#[derive(Default)]
pub(crate) struct Doc {
    /// The document's title, if it begins with one (the «Title» style).
    pub title: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    /// As the importer reads them; pictures as [`INLINE`] and their number, from `first`.
    pub body: String,
    /// Name and bytes of each picture and file.
    pub files: Vec<(String, Vec<u8>)>,
    pub notes: Tally,
}

// ------------------------------------------------------------------ XML

/// An element, with the names as written without their prefix.
#[derive(Default)]
pub(crate) struct Node {
    pub name: String,
    attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
    /// Of a piece of text (whose name is empty).
    text: String,
}

/// Deeper than this is not a document anybody wrote.
const DEEP: usize = 200;

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }

    /// The first one called `name`, however deep.
    fn find(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find_map(|k| if k.name == name { Some(k) } else { k.find(name) })
    }

    pub fn text(&self) -> String {
        let mut out = self.text.clone();
        for k in &self.kids {
            out.push_str(&k.text());
        }
        out
    }

    /// `w:val` of a child.
    fn val(&self, name: &str) -> Option<&str> {
        self.child(name)?.attr("val")
    }

    /// A property that is on or off (`<w:b/>`, `<w:b w:val="0"/>`); nothing if it is not said.
    fn on(&self, name: &str) -> Option<bool> {
        self.child(name).map(|n| !matches!(n.attr("val"), Some("0" | "false" | "off" | "none")))
    }
}

pub(crate) fn parse(xml: &str) -> (Node, bool) {
    let mut r = Reader::from_str(xml);
    r.config_mut().check_end_names = false;
    let head = |e: &BytesStart| Node {
        name: e.local_name().as_ref().to_string(),
        attrs: e.attributes().with_checks(false).flatten().map(|a| (a.key.local_name().as_ref().to_string(), quick_xml::escape::unescape(&a.value).map(|v| v.into_owned()).unwrap_or_else(|_| a.value.to_string()))).collect(),
        ..Default::default()
    };
    let mut open = vec![Node::default()];
    let mut over = 0;
    let mut whole = true;
    fn add(open: &mut [Node], s: &str) {
        let Some(up) = open.last_mut() else { return };
        match up.kids.last_mut() {
            Some(k) if k.name.is_empty() => k.text.push_str(s),
            _ => up.kids.push(Node { text: s.to_string(), ..Default::default() }),
        }
    }
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if open.len() <= DEEP => open.push(head(&e)),
            Ok(Event::Start(_)) => over += 1,
            Ok(Event::Empty(e)) => {
                if let Some(up) = open.last_mut() {
                    up.kids.push(head(&e));
                }
            }
            Ok(Event::End(_)) if over > 0 => over -= 1,
            Ok(Event::End(_)) => {
                if open.len() > 1
                    && let Some(n) = open.pop()
                    && let Some(up) = open.last_mut()
                {
                    up.kids.push(n);
                }
            }
            Ok(Event::Text(t)) => add(&mut open, &t),
            Ok(Event::CData(t)) => add(&mut open, &t),
            Ok(Event::GeneralRef(e)) => add(&mut open, &quick_xml::escape::unescape(&format!("&{};", &*e)).map(|v| v.into_owned()).unwrap_or_default()),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => {
                whole = false;
                break;
            }
        }
    }
    while open.len() > 1 {
        if let Some(n) = open.pop()
            && let Some(up) = open.last_mut()
        {
            up.kids.push(n);
        }
    }
    (open.pop().unwrap_or_default(), whole)
}

// ------------------------------------------------------------------ the parts

struct Parts<R: Read + Seek> {
    zip: zip::ZipArchive<R>,
    /// What each part may take once decompressed, and all of them.
    most: u64,
    left: u64,
}

impl<R: Read + Seek> Parts<R> {
    fn bytes(&mut self, name: &str, most: u64) -> Option<Vec<u8>> {
        let e = self.zip.by_name(name.trim_start_matches('/')).ok()?;
        let most = most.min(self.left);
        let mut v = Vec::new();
        e.take(most + 1).read_to_end(&mut v).ok()?;
        if v.len() as u64 > most {
            return None;
        }
        self.left -= v.len() as u64;
        Some(v)
    }

    fn xml(&mut self, name: &str) -> Option<(Node, bool)> {
        let b = self.bytes(name, self.most)?;
        // (Word writes UTF-8; the standard also lets UTF-16 in)
        let text = match b.get(..2) {
            Some([0xff, 0xfe]) => encoding_rs::UTF_16LE.decode(&b).0.into_owned(),
            Some([0xfe, 0xff]) => encoding_rs::UTF_16BE.decode(&b).0.into_owned(),
            _ => String::from_utf8_lossy(&b).into_owned(),
        };
        Some(parse(&text))
    }

    /// The relationships of a part: identifier, kind (its last word), target (a part or, outside, an address).
    fn links(&mut self, part: &str) -> HashMap<String, Rel> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let at = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let Some((x, _)) = self.xml(&at) else { return HashMap::new() };
        let Some(all) = x.child("Relationships") else { return HashMap::new() };
        all.kids
            .iter()
            .filter(|r| r.name == "Relationship")
            .map(|r| {
                let outside = r.attr("TargetMode") == Some("External");
                let t = r.attr("Target").unwrap_or("");
                let target = if outside { t.to_string() } else { inside(dir, t) };
                (r.attr("Id").unwrap_or("").to_string(), Rel { kind: r.attr("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string(), target, outside })
            })
            .collect()
    }
}

struct Rel {
    kind: String,
    target: String,
    outside: bool,
}

/// `../media/a.png` from `word` → `media/a.png`.
fn inside(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { Vec::new() } else { dir.split('/').filter(|p| !p.is_empty()).collect() };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

#[derive(Default, Clone)]
struct Style {
    name: String,
    based: String,
    /// 1 to 9.
    level: Option<u32>,
    /// How deep its name says it is, when its list does not.
    under: u32,
    num: Option<(String, u32)>,
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    mono: bool,
}

fn mono(font: &str) -> bool {
    let f = font.to_ascii_lowercase();
    ["courier", "consolas", "mono", "menlo", "monaco", "cascadia", "source code", "fira code", "lucida console"].iter().any(|m| f.contains(m)) && !f.contains("monotype")
}

fn font(rpr: &Node) -> bool {
    rpr.child("rFonts").and_then(|f| f.attr("ascii").or_else(|| f.attr("hAnsi"))).is_some_and(mono)
}

/// The list a paragraph (or a style) is in, and how deep.
fn num_of(ppr: &Node) -> Option<(String, u32)> {
    let n = ppr.child("numPr")?;
    Some((n.val("numId").unwrap_or("").to_string(), n.val("ilvl").and_then(|l| l.parse().ok()).unwrap_or(0)))
}

fn styles(x: Option<Node>) -> HashMap<String, Style> {
    let mut all: HashMap<String, Style> = HashMap::new();
    let Some(root) = x.as_ref().and_then(|x| x.child("styles")) else { return all };
    for s in root.kids.iter().filter(|k| k.name == "style") {
        let name = s.val("name").unwrap_or("").to_lowercase();
        let ppr = s.child("pPr");
        let level = name
            .strip_prefix("heading ")
            .and_then(|n| n.trim().parse::<u32>().ok())
            .or_else(|| ppr.and_then(|p| p.val("outlineLvl")).and_then(|l| l.parse::<u32>().ok()).filter(|l| *l < 9).map(|l| l + 1));
        let r = s.child("rPr");
        let on = |k: &str| r.and_then(|r| r.on(k));
        all.insert(
            s.attr("styleId").unwrap_or("").to_string(),
            Style { name, based: s.val("basedOn").unwrap_or("").to_string(), level, under: 0, num: ppr.and_then(num_of), bold: on("b"), italic: on("i"), strike: on("strike"), mono: r.is_some_and(font) },
        );
    }
    // What each one takes from the one it is based on.
    let ids: Vec<String> = all.keys().cloned().collect();
    for id in ids {
        let mut s = all[&id].clone();
        let mut up = s.based.clone();
        for _ in 0..12 {
            let Some(b) = all.get(&up) else { break };
            s.level = s.level.or(b.level);
            s.num = s.num.or_else(|| b.num.clone());
            s.bold = s.bold.or(b.bold);
            s.italic = s.italic.or(b.italic);
            s.strike = s.strike.or(b.strike);
            s.mono |= b.mono;
            up = b.based.clone();
        }
        // «List Bullet 2» is Word's second level, though in the document it is a list of its own.
        if let (Some(_), Some(deep)) = (&s.num, s.name.strip_prefix("list bullet ").or_else(|| s.name.strip_prefix("list number ")).and_then(|n| n.parse::<u32>().ok()))
        {
            s.under = deep.clamp(1, 9) - 1;
        }
        all.insert(id, s);
    }
    all
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Bullet,
    Number,
    Box(bool),
    None,
}

/// The mark of each level of each list.
fn lists(x: Option<Node>, styles: &HashMap<String, Style>) -> HashMap<String, Vec<Mark>> {
    let Some(root) = x.as_ref().and_then(|x| x.child("numbering")) else { return HashMap::new() };
    let mark = |l: &Node| {
        let text = l.val("lvlText").unwrap_or("");
        match l.val("numFmt").unwrap_or("decimal") {
            "bullet" => match text.chars().next() {
                // (the last ones are Wingdings' boxes)
                Some('☐' | '□' | '\u{f0a8}' | '\u{f06f}' | '\u{f071}') => Mark::Box(false),
                Some('☑' | '☒' | '\u{f0fe}' | '\u{f0fd}') => Mark::Box(true),
                _ => Mark::Bullet,
            },
            "none" => Mark::None,
            _ => Mark::Number,
        }
    };
    let level = |l: &Node| l.attr("ilvl").and_then(|i| i.parse::<usize>().ok()).filter(|i| *i < 9);
    let mut kinds: HashMap<&str, Vec<Mark>> = HashMap::new();
    let mut by_style: HashMap<&str, &str> = HashMap::new();
    for a in root.kids.iter().filter(|k| k.name == "abstractNum") {
        let mut v = vec![Mark::Bullet; 9];
        for l in a.kids.iter().filter(|k| k.name == "lvl") {
            if let Some(i) = level(l) {
                v[i] = mark(l);
            }
        }
        let id = a.attr("abstractNumId").unwrap_or("");
        kinds.insert(id, v);
        if let Some(s) = a.val("numStyleLink") {
            by_style.insert(id, s);
        }
    }
    let mut out: HashMap<String, Vec<Mark>> = HashMap::new();
    let mut linked = Vec::new();
    for n in root.kids.iter().filter(|k| k.name == "num") {
        let id = n.attr("numId").unwrap_or("").to_string();
        let of = n.val("abstractNumId").unwrap_or("");
        let mut v = kinds.get(of).cloned().unwrap_or_else(|| vec![Mark::Bullet; 9]);
        for o in n.kids.iter().filter(|k| k.name == "lvlOverride") {
            if let (Some(i), Some(l)) = (level(o), o.child("lvl")) {
                v[i] = mark(l);
            }
        }
        if let Some(s) = by_style.get(of) {
            linked.push((id.clone(), styles.get(*s).and_then(|s| s.num.clone()).map(|n| n.0).unwrap_or_default()));
        }
        out.insert(id, v);
    }
    for (id, other) in linked {
        if let Some(v) = out.get(&other).cloned() {
            out.insert(id, v);
        }
    }
    out
}

// ------------------------------------------------------------------ the text

#[derive(Default)]
struct Field {
    /// Its instruction, until its result begins.
    what: String,
    shown: bool,
}

struct Body<'a> {
    out: Blocks,
    line: Vec<Span>,
    styles: &'a HashMap<String, Style>,
    lists: &'a HashMap<String, Vec<Mark>>,
    rels: &'a HashMap<String, Rel>,
    /// The pictures, by part: their number.
    files: Vec<(String, String)>,
    first: usize,
    fields: Vec<Field>,
    notes: Tally,
    /// Footnotes and endnotes in the order they are named.
    feet: Vec<String>,
    remarks: Vec<String>,
    /// What cannot be inside a line (pictures, text boxes), for after it.
    after: Vec<After<'a>>,
    /// The checkbox of the paragraph.
    tick: Option<bool>,
    /// An index was already placed.
    toc: bool,
    /// The last block is code and its next line may follow.
    code_open: bool,
    title: Option<String>,
    began: bool,
    /// Inside a cell.
    cell: bool,
}

enum After<'a> {
    File { part: String, alt: String },
    Address { url: String, alt: String },
    Box(&'a Node),
    Rule,
}

const PLAIN: Marks = Marks { bold: false, italic: false, code: false, strike: false, underline: false, highlight: None, ink: None, math: false };

/// The highlighter closest to one of Word's colours (§ 17.18.40) or to a background (`FFF2CC`).
fn highlight(v: &str) -> Option<Highlight> {
    Some(match v {
        "yellow" | "darkYellow" => Highlight::Yellow,
        "green" | "darkGreen" => Highlight::Green,
        "cyan" | "blue" | "darkBlue" | "darkCyan" => Highlight::Blue,
        "magenta" | "darkMagenta" => Highlight::Pink,
        "red" | "darkRed" => Highlight::Red,
        "lightGray" | "darkGray" => Highlight::Gray,
        _ => {
            if v.len() != 6 {
                return None;
            }
            let n = |i: usize| i64::from_str_radix(v.get(i..i + 2)?, 16).ok();
            let (r, g, b) = (n(0)?, n(2)?, n(4)?);
            // (a grey ground is rather the paper of a table or a quote)
            if r.max(g).max(b) - r.min(g).min(b) < 24 {
                return None;
            }
            Highlight::nearest(r as u8, g as u8, b as u8)
        }
    })
}

/// The ink closest to a clear colour (`C00000`); none for `auto`, black, white and the greys.
fn ink(v: &str) -> Option<Ink> {
    if v.len() != 6 || !v.is_ascii() {
        return None;
    }
    let n = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).ok();
    let (r, g, b) = (n(0)?, n(2)?, n(4)?);
    (r.max(g).max(b) - r.min(g).min(b) >= 48).then(|| Ink::nearest(r, g, b))?
}

impl<'a> Body<'a> {
    fn blocks(&mut self, kids: &'a [Node]) {
        for k in kids {
            match k.name.as_str() {
                "p" => self.paragraph(k),
                "tbl" => self.table(k),
                "sdt" => {
                    // A table of contents: Folio makes its own.
                    let part = k.child("sdtPr").and_then(|p| p.child("docPartObj")).and_then(|d| d.val("docPartGallery"));
                    if part == Some("Table of Contents") {
                        self.contents();
                    } else if let Some(c) = k.child("sdtContent") {
                        self.blocks(&c.kids);
                    }
                }
                "ins" | "moveTo" | "customXml" | "smartTag" => self.blocks(&k.kids),
                "AlternateContent" => self.blocks(&alternative(k).kids),
                "altChunk" => self.notes.add(&tr!("store-import-note-word-shapes"), None),
                _ => {}
            }
        }
    }

    fn contents(&mut self) {
        if !self.toc && !self.cell {
            self.toc = true;
            self.out.push("toc", "", 0, None, Map::new());
        }
    }

    fn add(&mut self, text: &str, marks: Marks, link: Option<&str>) {
        if text.is_empty() {
            return;
        }
        match self.line.last_mut() {
            Some(l) if l.marks == marks && l.link.as_deref() == link && !marks.math => l.text.push_str(text),
            _ => self.line.push(Span { text: text.to_string(), marks, link: link.map(str::to_string) }),
        }
    }

    fn paragraph(&mut self, p: &'a Node) {
        let ppr = p.child("pPr");
        let id = ppr.and_then(|p| p.val("pStyle")).unwrap_or("");
        let none = Style::default();
        let style = self.styles.get(id).unwrap_or(&none);
        // A paragraph whose end was erased with the changes tracked, or that only ends a section.
        let level = ppr.and_then(|p| p.val("outlineLvl")).and_then(|l| l.parse::<u32>().ok()).map(|l| l + 1).filter(|l| *l < 10).or(style.level);
        let heading = level.is_some();
        let named = |n: &str| style.name == n;
        let titled = named("title");
        let base = Marks { bold: !heading && !titled && style.bold == Some(true), italic: !heading && !titled && style.italic == Some(true) && !style.name.contains("quote"), strike: style.strike == Some(true), ..PLAIN };
        self.tick = None;
        let toc = style.name.starts_with("toc ") || self.fields.iter().any(|f| f.what.trim_start().starts_with("TOC"));
        self.runs(&p.kids, base, None);
        let mut line = std::mem::take(&mut self.line);
        let mut after = std::mem::take(&mut self.after);
        // The entries of an index: Folio makes its own.
        if toc || p.kids.iter().any(|k| k.name == "toc") {
            self.contents();
            return;
        }
        // (the spaces a line of code begins with are part of it)
        let whole: String = line.iter().map(|s| s.text.as_str()).collect();
        trim(&mut line);
        let empty = line.iter().all(|s| s.text.trim().is_empty());
        if empty && self.tick.is_none() {
            // (a line drawn under nothing)
            if ppr.and_then(|p| p.child("pBdr")).is_some_and(|b| b.child("bottom").is_some_and(|b| !matches!(b.attr("val"), None | Some("nil" | "none")))) && after.is_empty() && !self.cell {
                self.out.push("divider", "", 0, None, Map::new());
            }
            self.rest(after, 0);
            return;
        }
        let mut num = ppr.and_then(num_of).or_else(|| style.num.clone()).filter(|n| !matches!(n.0.as_str(), "" | "0"));
        let mark = num.as_ref().and_then(|(id, l)| self.lists.get(id)?.get(*l as usize).copied());
        if matches!(mark, None | Some(Mark::None)) {
            num = None;
        }
        let depth = num.as_ref().map_or(0, |n| n.1.max(style.under));
        if titled && !self.began && !self.cell {
            self.began = true;
            self.title = Some(line.iter().map(|s| s.text.as_str()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "));
            self.rest(after, 0);
            return;
        }
        self.began = true;
        // An equation alone in its paragraph.
        if let [one] = line.as_slice()
            && one.marks.math
            && !self.cell
            && num.is_none()
        {
            let tex = one.text.trim_start_matches("\\(").trim_end_matches("\\)").trim().to_string();
            self.out.push("equation", &tex, 0, None, Map::new());
            self.rest(after, 0);
            return;
        }
        let coded = !heading && num.is_none() && (style.mono || style.name.contains("code") || style.name.contains("preformatted") || line.iter().all(|s| s.marks.code || s.text.trim().is_empty()));
        if coded && !self.cell && line.iter().all(|s| s.link.is_none() && !s.marks.math) {
            let text = whole.trim_end().trim_start_matches('\n');
            // Line after line of the same piece of code.
            if after.is_empty()
                && let Some(last) = self.out.0.last_mut().filter(|b| b["type"] == "code" && self.code_open)
            {
                let t = format!("{}\n{text}", last["text"].as_str().unwrap_or(""));
                last.insert("text".into(), json!(t));
                return;
            }
            let mut extra = Map::new();
            extra.insert("codeLanguage".into(), json!("plaintext"));
            self.out.push("code", text, 0, None, extra);
            self.code_open = after.is_empty();
            self.rest(after, 0);
            return;
        }
        let (kind, checked) = match (level, self.tick, mark.filter(|_| num.is_some())) {
            (Some(1), ..) => ("h1", None),
            (Some(2), ..) => ("h2", None),
            (Some(_), ..) => ("h3", None),
            _ if titled => ("h1", None),
            (_, Some(c), _) => ("todo", Some(c)),
            (_, _, Some(Mark::Box(c))) => {
                // Google Docs strikes out what is done.
                let struck = line.iter().all(|s| s.marks.strike || s.text.trim().is_empty());
                if struck {
                    line.iter_mut().for_each(|s| s.marks.strike = false);
                }
                ("todo", Some(c || struck))
            }
            (_, _, Some(Mark::Number)) => ("numbered", None),
            (_, _, Some(_)) => ("bullet", None),
            _ if style.name.contains("quote") || named("block text") => ("quote", None),
            _ => ("paragraph", None),
        };
        if heading || kind == "h1" {
            if num.is_some() && mark == Some(Mark::Number) {
                self.notes.add(&tr!("store-import-note-word-numbered"), None);
            }
            // (a heading is bold already)
            if line.iter().all(|s| s.marks.bold || s.text.trim().is_empty()) {
                line.iter_mut().for_each(|s| s.marks.bold = false);
            }
        }
        let depth = if heading { 0 } else { depth };
        self.out.push(kind, &crate::inline::to_folio(&line), depth, checked, Map::new());
        self.code_open = false;
        self.rest(std::mem::take(&mut after), if num.is_some() { depth + 1 } else { 0 });
    }

    /// What goes after a line.
    fn rest(&mut self, after: Vec<After<'a>>, depth: u32) {
        if !after.is_empty() {
            self.began = true;
            self.code_open = false;
        }
        for a in after {
            match a {
                After::File { part, alt } => {
                    let n = match self.files.iter().position(|f| f.0 == part) {
                        Some(n) => n,
                        None => {
                            self.files.push((part.clone(), part.rsplit('/').next().unwrap_or("").to_string()));
                            self.files.len() - 1
                        }
                    };
                    let kind = if shown(&part) { "image" } else { "file" };
                    if kind == "file" && !part.contains("embeddings/") {
                        self.notes.add(&tr!("store-import-note-word-old-pictures"), None);
                    }
                    self.out.push(kind, &format!("{INLINE}{}", self.first + n), depth, None, alt_of(&alt));
                }
                After::Address { url, alt } => self.out.push("image", &url, depth, None, alt_of(&alt)),
                After::Box(b) => self.blocks(&b.kids),
                After::Rule => self.out.push("divider", "", depth, None, Map::new()),
            }
        }
    }

    fn runs(&mut self, kids: &'a [Node], base: Marks, link: Option<&str>) {
        for k in kids {
            match k.name.as_str() {
                "r" => self.run(k, base, link),
                "hyperlink" => {
                    let to = k.attr("id").and_then(|i| self.rels.get(i)).filter(|r| r.outside).map(|r| r.target.clone());
                    let to = to.map(|t| match k.attr("anchor") {
                        Some(a) if !t.contains('#') => format!("{t}#{a}"),
                        _ => t,
                    });
                    let to = to.filter(|t| web(t));
                    self.runs(&k.kids, base, to.as_deref().or(link));
                }
                "ins" | "moveTo" | "smartTag" | "customXml" | "dir" | "bdo" => self.runs(&k.kids, base, link),
                "del" | "moveFrom" => self.notes.add(&tr!("store-import-note-word-changes"), None),
                "fldSimple" => {
                    let to = address(k.attr("instr").unwrap_or(""));
                    self.runs(&k.kids, base, to.as_deref().or(link));
                }
                "sdt" => {
                    if let Some(c) = k.child("sdtPr").and_then(|p| p.child("checkbox")) {
                        // A box to tick: at the beginning, it is the paragraph's.
                        let on = c.on("checked") == Some(true);
                        if self.tick.is_none() && self.line.iter().all(|s| s.text.trim().is_empty()) && !self.cell {
                            self.line.clear();
                            self.tick = Some(on);
                        } else {
                            self.add(if on { "☑" } else { "☐" }, base, link);
                        }
                    } else if let Some(c) = k.child("sdtContent") {
                        self.runs(&c.kids, base, link);
                    }
                }
                "AlternateContent" => self.runs(&alternative(k).kids, base, link),
                "oMathPara" => self.runs(&k.kids, base, link),
                "oMath" => {
                    let tex = crate::omml::latex(k);
                    if !tex.is_empty() {
                        self.add(&format!("\\({tex}\\)"), Marks { math: true, ..PLAIN }, None);
                    }
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, r: &'a Node, base: Marks, link: Option<&str>) {
        let mut m = base;
        let none = Node::default();
        let rpr = r.child("rPr").unwrap_or(&none);
        if let Some(s) = rpr.val("rStyle").and_then(|s| self.styles.get(s)) {
            m.bold = s.bold.unwrap_or(m.bold);
            m.italic = s.italic.unwrap_or(m.italic);
            m.strike = s.strike.unwrap_or(m.strike);
            m.code |= s.mono || s.name.contains("code");
        }
        m.bold = rpr.on("b").unwrap_or(m.bold);
        m.italic = rpr.on("i").unwrap_or(m.italic);
        m.strike = rpr.on("strike").or_else(|| rpr.on("dstrike")).unwrap_or(m.strike);
        m.code |= font(rpr);
        m.highlight = rpr.val("highlight").and_then(highlight).or_else(|| rpr.child("shd").and_then(|s| s.attr("fill")).and_then(highlight));
        // A colour of its own. A link already has Folio's, and Word writes its blue on every one; a theme's
        // grey or a near black is the text's.
        if let Some(v) = rpr.val("color") {
            m.ink = if link.is_none() && self.fields.iter().all(|f| address(&f.what).is_none()) { ink(v) } else { None };
        }
        if rpr.on("vanish") == Some(true) || rpr.on("webHidden") == Some(true) {
            return;
        }
        // The address of a field around it, once its result begins.
        let field = self.fields.iter().rev().find_map(|f| address(&f.what));
        let link = field.as_deref().filter(|_| link.is_none()).or(link);
        // (a link is underlined already)
        m.underline = link.is_none() && rpr.on("u").unwrap_or(false);
        for k in &r.kids {
            // What makes a field's instruction is not text.
            if k.name == "fldChar" {
                match k.attr("fldCharType") {
                    Some("begin") => self.fields.push(Field::default()),
                    Some("separate") => {
                        if let Some(f) = self.fields.last_mut() {
                            f.shown = true;
                        }
                    }
                    Some("end") => {
                        self.fields.pop();
                    }
                    _ => {}
                }
                continue;
            }
            if k.name == "instrText" {
                if let Some(f) = self.fields.last_mut() {
                    f.what.push_str(&k.text());
                }
                continue;
            }
            if self.fields.iter().any(|f| !f.shown) {
                continue;
            }
            match k.name.as_str() {
                "t" => {
                    let t = k.text();
                    match rpr.val("vertAlign") {
                        Some(v @ ("superscript" | "subscript")) => self.add(&small(&t, v == "superscript"), m, link),
                        _ => self.add(&t, m, link),
                    }
                }
                "tab" => self.add("\t", m, link),
                "noBreakHyphen" => self.add("\u{2011}", m, link),
                "br" if matches!(k.attr("type"), None | Some("textWrapping")) => self.add("\n", m, link),
                "cr" => self.add("\n", m, link),
                "sym" => {
                    let c = k.attr("char").and_then(|c| u32::from_str_radix(c, 16).ok()).unwrap_or(0);
                    if let Some(s) = symbol(c, k.attr("font").unwrap_or("")) {
                        self.add(s.encode_utf8(&mut [0; 4]), m, link);
                    }
                }
                "footnoteReference" | "endnoteReference" => {
                    if let Some(id) = k.attr("id") {
                        self.feet.push(format!("{}{id}", &k.name[..1]));
                        let n = self.feet.len();
                        self.add(&format!("[{n}]"), PLAIN, None);
                    }
                }
                "commentReference" => self.remarks.extend(k.attr("id").map(str::to_string)),
                "drawing" | "pict" | "object" => self.drawing(k),
                "AlternateContent" => {
                    for d in &alternative(k).kids {
                        if matches!(d.name.as_str(), "drawing" | "pict" | "object") {
                            self.drawing(d);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn drawing(&mut self, d: &'a Node) {
        let alt = d.find("docPr").and_then(|p| p.attr("descr").or_else(|| p.attr("title"))).or_else(|| d.find("shape").and_then(|s| s.attr("alt"))).unwrap_or("").trim().to_string();
        let mut found = false;
        // A file inside the document (a sheet, a PDF).
        if d.name == "object"
            && let Some(r) = d.find("OLEObject").and_then(|o| o.attr("id")).and_then(|i| self.rels.get(i)).filter(|r| !r.outside && r.kind == "package")
        {
            self.after.push(After::File { part: r.target.clone(), alt: String::new() });
            return;
        }
        let mut pics = Vec::new();
        pictures(d, &mut pics);
        for (id, linked) in pics {
            let Some(r) = self.rels.get(id) else { continue };
            found = true;
            if !r.outside {
                self.after.push(After::File { part: r.target.clone(), alt: alt.clone() });
            } else if linked && (r.target.starts_with("https://") || r.target.starts_with("http://")) {
                self.after.push(After::Address { url: r.target.clone(), alt: alt.clone() });
            } else {
                self.notes.add(&tr!("store-import-note-word-shapes"), None);
            }
        }
        let mut boxes = Vec::new();
        texts(d, &mut boxes);
        found |= !boxes.is_empty();
        self.after.extend(boxes.into_iter().map(After::Box));
        if found {
            return;
        }
        if d.find("rect").is_some_and(|r| matches!(r.attr("hr"), Some("t" | "true" | "1"))) {
            self.after.push(After::Rule);
        } else {
            self.notes.add(&tr!("store-import-note-word-shapes"), None);
        }
    }

    fn table(&mut self, t: &'a Node) {
        let mut rows: Vec<Vec<&'a Node>> = Vec::new();
        rows_of(&t.kids, &mut rows);
        self.began = true;
        self.code_open = false;
        // A box around some text.
        if let [r] = rows.as_slice()
            && let [c] = r.as_slice()
        {
            self.blocks(&c.kids);
            self.code_open = false;
            return;
        }
        let mut table: Vec<Vec<String>> = Vec::new();
        let mut below = Vec::new();
        for r in rows {
            let mut line = Vec::new();
            for c in r {
                let pr = c.child("tcPr");
                let before = std::mem::take(&mut self.out);
                let was = std::mem::replace(&mut self.cell, true);
                // (the rest of a cell of several rows says nothing)
                if !pr.and_then(|p| p.child("vMerge")).is_some_and(|v| v.attr("val") != Some("restart")) {
                    self.blocks(&c.kids);
                }
                self.cell = was;
                let inner = std::mem::replace(&mut self.out, before);
                let mut texts = Vec::new();
                for b in inner.0 {
                    let text = b["text"].as_str().unwrap_or("").to_string();
                    match b["type"].as_str().unwrap_or("") {
                        "image" | "file" | "table" => below.push(b),
                        "divider" => {}
                        "todo" => texts.push(format!("{} {text}", if b["checked"] == true { "☑" } else { "☐" })),
                        "bullet" => texts.push(format!("• {text}")),
                        _ => texts.push(text),
                    }
                }
                line.push(texts.join("\n"));
                let span = pr.and_then(|p| p.val("gridSpan")).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
                for _ in 1..span.min(64) {
                    line.push(String::new());
                }
            }
            table.push(line);
        }
        if table.iter().flatten().any(|c| !c.is_empty()) {
            self.out.push("table", &crate::table::encode(&table), 0, None, Map::new());
        }
        if !below.is_empty() {
            self.notes.add(&tr!("store-import-note-word-cells"), None);
        }
        self.out.0.extend(below);
    }
}

fn trim(line: &mut Vec<Span>) {
    while let Some(s) = line.first_mut() {
        s.text = s.text.trim_start_matches([' ', '\n', '\u{a0}']).to_string();
        if !s.text.is_empty() {
            break;
        }
        line.remove(0);
    }
    while let Some(s) = line.last_mut() {
        s.text = s.text.trim_end().to_string();
        if !s.text.is_empty() {
            break;
        }
        line.pop();
    }
}

/// Of what is written twice, for new and for old programs, the one that says something.
fn alternative(k: &Node) -> &Node {
    let new = k.child("Choice");
    let says = |n: &Node| n.find("blip").is_some() || n.find("txbxContent").is_some() || n.find("t").is_some();
    new.filter(|n| says(n)).or_else(|| k.child("Fallback")).or(new).unwrap_or(k)
}

/// The pictures of a drawing: the relationship, and whether it may be an address.
fn pictures<'n>(d: &'n Node, out: &mut Vec<(&'n str, bool)>) {
    for k in &d.kids {
        match k.name.as_str() {
            // (an SVG says itself in an extension of the picture it is drawn as)
            "blip" => match (k.attr("embed"), k.attr("link")) {
                (Some(e), _) if !e.is_empty() => out.push((e, false)),
                (_, Some(l)) => out.push((l, true)),
                _ => {}
            },
            "imagedata" => out.extend(k.attr("id").map(|i| (i, true))),
            // Those of a text box go with its text.
            "txbxContent" => {}
            _ => pictures(k, out),
        }
    }
}

fn texts<'n>(d: &'n Node, out: &mut Vec<&'n Node>) {
    for k in &d.kids {
        match k.name.as_str() {
            "txbxContent" => out.push(k),
            "AlternateContent" => texts(alternative(k), out),
            _ => texts(k, out),
        }
    }
}

/// The cells of a table, by row.
fn rows_of<'n>(kids: &'n [Node], rows: &mut Vec<Vec<&'n Node>>) {
    for k in kids {
        match k.name.as_str() {
            "tr" => {
                let mut r = Vec::new();
                cells_of(&k.kids, &mut r);
                rows.push(r);
            }
            "sdt" | "sdtContent" | "ins" | "customXml" => rows_of(&k.kids, rows),
            _ => {}
        }
    }
}

fn cells_of<'n>(kids: &'n [Node], out: &mut Vec<&'n Node>) {
    for k in kids {
        match k.name.as_str() {
            "tc" => out.push(k),
            "sdt" | "sdtContent" | "ins" | "customXml" => cells_of(&k.kids, out),
            _ => {}
        }
    }
}

fn alt_of(alt: &str) -> Map<String, Value> {
    let mut extra = Map::new();
    if !alt.is_empty() {
        extra.insert("alt".into(), json!(alt));
    }
    extra
}

/// A picture Folio can show. (Word's own drawings, EMF and WMF, are not.)
fn shown(part: &str) -> bool {
    let e = part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "jfif"].contains(&e.as_str())
}

fn web(t: &str) -> bool {
    let low = t.to_ascii_lowercase();
    ["http://", "https://", "mailto:", "tel:"].iter().any(|s| low.starts_with(s))
}

/// The address of `HYPERLINK "https://…"`.
fn address(what: &str) -> Option<String> {
    let rest = what.trim_start().strip_prefix("HYPERLINK")?;
    let t = rest.split('"').nth(1)?.trim();
    web(t).then(|| t.to_string())
}

/// Digits and signs raised or lowered, when all of them have a sign of their own.
fn small(t: &str, up: bool) -> String {
    const FROM: &str = "0123456789+-=()";
    let to: Vec<char> = if up { "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾" } else { "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎" }.chars().collect();
    t.chars().map(|c| FROM.find(c).map(|i| to[i])).collect::<Option<String>>().unwrap_or_else(|| t.to_string())
}

/// A character of one of Windows' fonts of symbols, as the one everybody has.
fn symbol(c: u32, font: &str) -> Option<char> {
    let low = c & 0xff;
    if font.starts_with("Wingdings") {
        return Some(match low {
            0xfc => '✓',
            0xfb => '✗',
            0xfe | 0x52 => '☑',
            0xfd | 0x54 => '☒',
            0xa8 | 0x6f | 0x71 => '☐',
            0xe0 | 0xf0 => '→',
            0xdf | 0xef => '←',
            0x4a => '☺',
            _ => '•',
        });
    }
    if (0xf000..0xf100).contains(&c) { char::from_u32(low).filter(|c| !c.is_control()) } else { char::from_u32(c) }
}

/// The document in `file`. `first`: the number of its first picture.
pub(crate) fn read<R: Read + Seek>(file: R, first: usize, most_text: u64, most_file: u64) -> anyhow::Result<Doc> {
    let zip = zip::ZipArchive::new(file).map_err(|_| anyhow::anyhow!("{}", tr!("store-import-err-word")))?;
    let mut parts = Parts { zip, most: most_text * 4, left: most_file };
    let main = parts.links("").into_values().find(|r| r.kind == "officeDocument").map(|r| r.target).unwrap_or_else(|| "word/document.xml".into());
    let Some((doc, whole)) = parts.xml(&main) else { anyhow::bail!("{}", tr!("store-import-err-word")) };
    let mut out = Doc::default();
    if !whole {
        out.notes.add(&tr!("store-import-note-word-cut"), None);
    }
    let rels = parts.links(&main);
    let of = |kind: &str| rels.values().find(|r| r.kind == kind && !r.outside).map(|r| r.target.clone());
    let get = |parts: &mut Parts<R>, kind: &str| of(kind).and_then(|p| parts.xml(&p)).map(|x| x.0);
    let styles = styles(get(&mut parts, "styles"));
    let lists = lists(get(&mut parts, "numbering"), &styles);
    // (each of these parts has relationships of its own)
    let mut apart = |kind: &str| of(kind).map(|p| (parts.xml(&p).map(|x| x.0).unwrap_or_default(), parts.links(&p))).unwrap_or_default();
    let (feet, ends, remarks) = (apart("footnotes"), apart("endnotes"), apart("comments"));
    // Headers and footers with something to say.
    let edges: Vec<String> = rels.values().filter(|r| matches!(r.kind.as_str(), "header" | "footer") && !r.outside).map(|r| r.target.clone()).collect();
    if edges.iter().any(|p| parts.xml(p).is_some_and(|x| x.0.text().chars().any(char::is_alphabetic) && x.0.find("t").is_some_and(|t| t.text().chars().any(char::is_alphabetic)))) {
        out.notes.add(&tr!("store-import-note-word-edges"), None);
    }

    let mut b = Body {
        out: Blocks::default(),
        line: Vec::new(),
        styles: &styles,
        lists: &lists,
        rels: &rels,
        files: Vec::new(),
        first,
        fields: Vec::new(),
        notes: Tally::default(),
        feet: Vec::new(),
        remarks: Vec::new(),
        after: Vec::new(),
        tick: None,
        toc: false,
        code_open: false,
        title: None,
        began: false,
        cell: false,
    };
    if let Some(body) = doc.child("document").and_then(|d| d.child("body")) {
        b.blocks(&body.kids);
    }
    // The notes at the foot of the pages, at the end of the only one there is now.
    let named = std::mem::take(&mut b.feet);
    if !named.is_empty() {
        b.out.push("divider", "", 0, None, Map::new());
    }
    for (i, id) in named.iter().enumerate() {
        let (root, kind) = if id.starts_with('f') { (&feet, "footnote") } else { (&ends, "endnote") };
        let note = root.0.kids.iter().flat_map(|r| &r.kids).find(|n| n.name == kind && n.attr("id") == Some(&id[1..]));
        b.rels = &root.1;
        let (text, more) = note.map(|n| b.words(n)).unwrap_or_default();
        b.out.push("paragraph", &format!("[{}] {text}", i + 1), 0, None, Map::new());
        b.out.0.extend(more);
    }
    let named = std::mem::take(&mut b.remarks);
    b.rels = &remarks.1;
    let (mut said, mut shown) = (Vec::new(), Vec::new());
    for id in &named {
        let Some(c) = remarks.0.kids.iter().flat_map(|r| &r.kids).find(|n| n.name == "comment" && n.attr("id") == Some(id)) else { continue };
        let when = c.attr("date").and_then(|d| d.get(..10)).unwrap_or("").to_string();
        let who = [c.attr("author"), c.attr("initials")].into_iter().flatten().find(|w| !w.trim().is_empty()).unwrap_or("?").to_string();
        let (text, more) = b.words(c);
        said.push((who, when, text));
        shown.extend(more);
    }
    crate::notion_html::comments(&mut b.out, said.into_iter());
    b.out.0.extend(shown);

    let Body { out: blocks, files, notes, title, .. } = b;
    out.notes.merge(notes);
    out.title = title.filter(|t| !t.is_empty());
    out.body = blocks.markers();
    for (part, name) in files {
        let bytes = parts.bytes(&part, most_file).unwrap_or_default();
        if bytes.is_empty() {
            out.notes.add(&tr!("store-import-note-attachments-unreadable"), Some(&name));
        }
        out.files.push((name, bytes));
    }
    if let Some((core, _)) = parts.xml("docProps/core.xml")
        && let Some(c) = core.child("coreProperties")
    {
        let when = |k: &str| c.child(k).map(Node::text).and_then(|t| crate::evernote::when(&t)).filter(|ms| *ms > 0).map(crate::iso_from_ms);
        out.created = when("created");
        out.updated = when("modified");
    }
    Ok(out)
}

impl<'a> Body<'a> {
    /// The text of a note or a comment, in one block, and what does not fit in it.
    fn words(&mut self, n: &'a Node) -> (String, Vec<Map<String, Value>>) {
        let before = std::mem::take(&mut self.out);
        let was = std::mem::replace(&mut self.cell, true);
        self.blocks(&n.kids);
        self.cell = was;
        let inner = std::mem::replace(&mut self.out, before);
        let (more, lines): (Vec<_>, Vec<_>) = inner.0.into_iter().partition(|b| matches!(b["type"].as_str(), Some("image" | "file" | "table")));
        (lines.iter().filter_map(|b| b["text"].as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n"), more)
    }
}
