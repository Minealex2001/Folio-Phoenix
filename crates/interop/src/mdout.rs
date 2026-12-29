//! Folio blocks to Markdown.
//!
//! Each block is written as the closest Markdown, then read back with the importer: whatever did
//! not come back the same (kind, text, checked state, extra fields, nesting) is added in a
//! `<!-- folio {…} -->` comment after the block. A block whose Markdown does not read back as one
//! block (an empty paragraph, a meeting) is written between `<!-- folio-block {…} -->` and
//! `<!-- /folio-block -->`, with a readable version in between.

use std::collections::HashMap;

use folio_core::Block;
use folio_i18n::tr;
use serde_json::{Map, Value};

use crate::inline::rewrite_links;
use crate::mdin::{self, MARK_ATTR, MARK_BLOCK, MARK_END, Resolver, Target};
use crate::names::encode_path;

/// Where links of the exported page go.
pub trait Links {
    /// Relative path (not yet encoded) of the exported file of page `id`, if it is in the export.
    fn page(&self, id: &str) -> Option<String>;
    /// Relative path (not yet encoded) of the exported copy of attachment `address`
    /// (`attachments/…`), registering it for copying.
    fn asset(&mut self, address: &str) -> Option<String>;
    /// Whether some `pageEmbed` points at this block (it then gets a `^id` line for Obsidian).
    fn embedded_block(&self, _block_id: &str) -> bool {
        false
    }
    /// What a link to this block writes after `#`: `^id`, a heading's text, or (HTML) the block's anchor.
    /// `None`: the link goes to the page.
    fn block_fragment(&self, _block_id: &str) -> Option<String> {
        None
    }
    /// A canvas block written as a JSON Canvas file next to the page: the name to embed with
    /// `![[…]]` (Obsidian's way). `None`: drawn as a picture in the Markdown.
    fn canvas(&mut self, _text: &str) -> Option<String> {
        None
    }
}

/// Rewrites made while writing one block: written destination → original address.
struct Rewrites<'a> {
    links: &'a mut dyn Links,
    back: HashMap<String, String>,
}

impl Rewrites<'_> {
    fn dest(&mut self, url: &str) -> Option<String> {
        let u = url.trim();
        let new = if let Some(rest) = u.strip_prefix("folio://open/") {
            let (id, frag) = rest.split_once('#').unwrap_or((rest, ""));
            let frag = (!frag.is_empty()).then(|| self.links.block_fragment(&crate::names::decode_percent(frag))).flatten();
            self.links.page(&crate::names::decode_percent(id)).map(|p| match frag {
                Some(f) => format!("{}#{}", encode_path(&p), encode_path(&f)),
                None => encode_path(&p),
            })
        } else if u.starts_with("attachments/") {
            self.links.asset(u).map(|p| encode_path(&p))
        } else {
            None
        }?;
        self.back.insert(new.clone(), url.to_string());
        Some(new)
    }

    /// A block text kept in Folio's syntax (the `folio` markers): only its links change.
    fn text(&mut self, text: &str) -> String {
        rewrite_links(text, |u| self.dest(u))
    }

    /// A block text written as Markdown: also the highlight colours other apps read.
    fn md(&mut self, text: &str) -> String {
        crate::inline::to_markdown(&self.text(text))
    }

    fn address(&mut self, a: &str) -> String {
        self.dest(a).unwrap_or_else(|| a.to_string())
    }
}

impl Resolver for HashMap<String, String> {
    fn resolve(&mut self, d: &str, _wiki: bool) -> Target {
        match self.get(d) {
            Some(orig) if orig.starts_with("attachments/") => Target::Asset { address: orig.clone(), hash: None },
            Some(orig) => Target::Url(orig.clone()),
            None => Target::Url(d.to_string()),
        }
    }
}

fn esc_entities(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    let b = t.as_bytes();
    for (i, c) in t.char_indices() {
        if c == '&' {
            let rest = &b[i + 1..];
            let n = rest.iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'#').count();
            if n > 0 && rest.get(n) == Some(&b';') {
                o.push('\\');
            }
        }
        o.push(c);
    }
    o
}

/// Escape what would turn the start of a line into block syntax.
fn esc_line(l: &str) -> String {
    let t = l.trim_start();
    let lead = &l[..l.len() - t.len()];
    let first = t.chars().next();
    let second = t.chars().nth(1);
    let all = |c: char| t.len() >= 3 && t.chars().all(|x| x == c || x == ' ');
    let esc = match first {
        Some('>') => true,
        Some('#') => matches!(second, None | Some(' ') | Some('#')),
        Some('-' | '+' | '*') => matches!(second, None | Some(' ')) || all(first.unwrap()),
        Some('=' | '_') => all(first.unwrap()),
        Some('`' | '~') => t.starts_with("```") || t.starts_with("~~~"),
        Some('<') => matches!(second, Some(c) if c.is_ascii_alphabetic() || c == '/' || c == '!' || c == '?'),
        Some('|') => true,
        _ => false,
    };
    if esc {
        return format!("{lead}\\{t}");
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && matches!(t.as_bytes().get(digits), Some(b'.' | b')')) && matches!(t.as_bytes().get(digits + 1), None | Some(b' ')) {
        return format!("{lead}{}\\{}", &t[..digits], &t[digits..]);
    }
    l.to_string()
}

/// Folio inline text as Markdown lines joined by hard breaks; `cont` prefixes continuation lines.
fn text_md(text: &str, cont: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(|l| esc_line(&esc_entities(l))).collect();
    lines.join(&format!("\\\n{cont}"))
}

fn table_md(rows: &[Vec<String>], rw: &mut Rewrites) -> String {
    let cell = |c: &str, rw: &mut Rewrites| rw.md(c).replace('|', "\\|").replace('\n', "<br>");
    let cols = rows.first().map(Vec::len).unwrap_or(1).max(1);
    let mut o = String::new();
    for (i, r) in rows.iter().enumerate() {
        o.push('|');
        for c in r {
            o.push(' ');
            o.push_str(&cell(c, rw));
            o.push_str(" |");
        }
        o.push('\n');
        if i == 0 {
            o.push('|');
            o.push_str(&" --- |".repeat(cols));
            o.push('\n');
        }
    }
    o.trim_end().to_string()
}

fn fence(code: &str, info: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in code.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let f = "`".repeat((longest + 1).max(3));
    format!("{f}{info}\n{code}\n{f}")
}

/// An equation as `$$` lines (what Obsidian, Notion, GitHub and most editors read), or as a
/// ```math fence when the source itself would end the `$$` block early (a `$$` or a blank line).
fn math_md(tex: &str) -> String {
    let tex = tex.trim();
    if tex.is_empty() || tex.contains("$$") || tex.lines().any(|l| l.trim().is_empty()) {
        fence(tex, "math")
    } else {
        format!("$$\n{tex}\n$$")
    }
}

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> &'a str {
    m.get(k).and_then(Value::as_str).unwrap_or("")
}

fn task_md(b: &Block) -> String {
    let m = match serde_json::from_str::<Value>(&b.text) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let status = s(&m, "status");
    let mut meta = Vec::new();
    if !s(&m, "dueDate").is_empty() {
        meta.push(tr!("store-export-task-due", date = &s(&m, "dueDate")[..s(&m, "dueDate").len().min(16)]));
    }
    match s(&m, "priority") {
        "" => {}
        p => meta.push(tr!("store-export-task-priority", level = p, other = p)),
    }
    if status == "in_progress" {
        meta.push(tr!("store-export-task-in-progress"));
    }
    let title = s(&m, "title");
    let untitled = tr!("store-export-task-untitled");
    let title = if title.trim().is_empty() { untitled.as_str() } else { title };
    let suffix = if meta.is_empty() { String::new() } else { format!(" — {}", meta.join(" · ")) };
    format!("- [{}] {}{suffix}", if status == "done" { 'x' } else { ' ' }, text_md(&title.replace('\n', " "), "  "))
}

fn meeting_md(b: &Block) -> String {
    let mut o = Vec::new();
    let title = s(&b.extra, "meetingNoteTitle");
    o.push(format!("**{}**", if title.is_empty() { tr!("store-export-meeting") } else { tr!("store-export-meeting-titled", title = text_md(title, "")) }));
    if let Some(n) = b.extra.get("meetingNoteSummary").and_then(|v| v.get("narrative")).and_then(Value::as_str).filter(|n| !n.trim().is_empty()) {
        o.push(text_md(n, ""));
    }
    for line in b.text.lines().filter(|l| !l.trim().is_empty()) {
        let l = match line.split_once(": ") {
            Some((who, said)) if who.len() <= 60 && !who.contains(['*', '[']) => format!("**{}:** {}", who, esc_entities(said)),
            _ => esc_line(&esc_entities(line)),
        };
        o.push(l);
    }
    o.join("\n\n")
}

/// The readable Markdown of one block (no indentation) and the width of its list marker, if it
/// is written as a list item. `num` is the running number of a numbered item.
fn readable(b: &Block, num: u32, rw: &mut Rewrites) -> (String, Option<usize>) {
    let text = || b.text.clone();
    match b.kind.as_str() {
        "paragraph" | "text" => (text_md(&rw.md(&text()), ""), None),
        "h1" | "h2" | "h3" => {
            let n = b.kind[1..].parse::<usize>().unwrap_or(1);
            (format!("{} {}", "#".repeat(n), rw.md(&b.text).replace('\n', " ")).trim_end().to_string(), None)
        }
        "bullet" | "bulleted" | "toggle" => (format!("- {}", text_md(&rw.md(&text()), "  ")), Some(2)),
        "todo" | "checkbox" => {
            let x = if b.checked == Some(true) { 'x' } else { ' ' };
            (format!("- [{x}] {}", text_md(&rw.md(&text()), "  ")), Some(2))
        }
        "numbered" => {
            let m = format!("{num}. ");
            let w = m.len();
            (format!("{m}{}", text_md(&rw.md(&text()), &" ".repeat(w))), Some(w))
        }
        "quote" => (format!("> {}", text_md(&rw.md(&text()), "> ")), None),
        "callout" => (format!("> [!NOTE]\n> {}", text_md(&rw.md(&text()), "> ")), None),
        "divider" => ("---".into(), None),
        "code" => (fence(&b.text, s(&b.extra, "codeLanguage")), None),
        "equation" => (math_md(&b.text), None),
        "mermaid" => (fence(&b.text, "mermaid"), None),
        "table" => (table_md(&crate::table::parse(&b.text), rw), None),
        "image" => {
            let url = s(&b.extra, "url").trim().to_string();
            let (addr, cap) = if !url.is_empty() && !(b.text.starts_with("http") || b.text.starts_with("attachments/")) { (url, b.text.clone()) } else { (b.text.trim().to_string(), String::new()) };
            let cap = cap.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]").replace('\n', " ");
            (format!("![{cap}]({})", rw.address(&addr)), None)
        }
        "file" | "audio" | "video" => {
            let url = s(&b.extra, "url").trim().to_string();
            let name = if b.text.trim().is_empty() { url.rsplit('/').next().unwrap_or("archivo").to_string() } else { b.text.trim().to_string() };
            let name = name.replace('[', "\\[").replace(']', "\\]");
            if url.is_empty() { (format!("*{name}*"), None) } else { (format!("[{name}]({})", rw.address(&url)), None) }
        }
        "bookmark" | "embed" => {
            let url = s(&b.extra, "url").trim().to_string();
            let title = if b.text.trim().is_empty() { url.clone() } else { b.text.trim().replace('\n', " ") };
            if url.is_empty() { (text_md(&title, ""), None) } else { (format!("[{}]({})", title.replace('[', "\\[").replace(']', "\\]"), url.replace(' ', "%20")), None) }
        }
        "task" => (task_md(b), Some(2)),
        "database" => match crate::table::database_rows(b) {
            Some(rows) => {
                let name = crate::table::title(b).map(|t| format!("**{}**\n\n", rw.md(t))).unwrap_or_default();
                (format!("{name}{}", table_md(&rows, rw)), None)
            }
            None => (format!("*{}*", tr!("store-export-database")), None),
        },
        "kanban" => (format!("*{}*", tr!("store-export-kanban-md")), None),
        "drive" => (drive_md(&b.text, rw), None),
        "column_list" | "template_button" => (composite_md(b, rw), None),
        "canvas" => match rw.links.canvas(&b.text) {
            Some(name) => (format!("![[{name}]]"), None),
            None => (crate::canvas::markdown(&b.text), None),
        },
        "meeting_note" => (meeting_md(b), None),
        "pageEmbed" => (page_embed_md(b, rw), None),
        "toc" => (format!("*{}*", tr!("store-export-toc")), None),
        "breadcrumb" => (format!("*{}*", tr!("store-export-breadcrumb")), None),
        other => {
            if b.text.trim().is_empty() {
                (format!("*{}*", tr!("store-export-block", kind = other)), None)
            } else {
                (fence(&b.text, other), None)
            }
        }
    }
}

/// `![[Name]]`, `![[Name#Heading]]` or `![[Name#^id]]` (Obsidian's note embed; `Name` is the exported file's name).
fn page_embed_md(b: &Block, rw: &mut Rewrites) -> String {
    let (page, heading, block, missing) = crate::obsidian::embed_fields(&b.text);
    let clean = |n: &str| n.replace(['[', ']', '|', '#', '^'], " ").trim().to_string();
    let Some(id) = page else { return format!("*{}*", tr!("store-export-embed-missing", name = clean(&missing.unwrap_or_default()))) };
    let Some(path) = rw.links.page(&id) else { return format!("*{}*", tr!("store-export-embed-outside")) };
    let file = path.rsplit('/').next().unwrap_or(&path);
    let name = clean(file.strip_suffix(".md").unwrap_or(file));
    match (heading, block) {
        (_, Some(bid)) => format!("![[{name}#^{}]]", crate::obsidian::anchor_name(&bid)),
        (Some(h), _) => format!("![[{name}#{}]]", clean(&h)),
        _ => format!("![[{name}]]"),
    }
}

/// A drive block as nested lists: a line per file (linked to its exported copy), folders as items.
fn drive_md(text: &str, rw: &mut Rewrites) -> String {
    use crate::drive::{Node, size_label, tree};
    fn esc(n: &str) -> String {
        n.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]").replace('\n', " ")
    }
    fn walk(nodes: &[Node], depth: usize, rw: &mut Rewrites, out: &mut Vec<String>) {
        let pad = "  ".repeat(depth);
        for n in nodes {
            match n {
                Node::Folder { name, children } => {
                    out.push(format!("{pad}- 📁 **{}**", esc(name)));
                    walk(children, depth + 1, rw, out);
                }
                Node::File { name, url, size } => {
                    let dest = rw.address(url);
                    let link = if dest.is_empty() { esc(name) } else { format!("[{}]({})", esc(name), dest.replace(' ', "%20")) };
                    out.push(format!("{pad}- {link}{}", size.map(|s| format!(" ({})", size_label(s))).unwrap_or_default()));
                }
            }
        }
    }
    let Some(nodes) = tree(text) else { return fence(text, "drive") };
    if nodes.is_empty() {
        return format!("*{}*", tr!("store-export-drive-empty"));
    }
    let mut lines = vec![format!("**{}**", tr!("store-export-drive-title")), String::new()];
    walk(&nodes, 0, rw, &mut lines);
    lines.join("\n")
}

/// The text a block stores, as written in a marker: media addresses and drive entries point at
/// the exported copies of their files.
fn stored_text(b: &Block, rw: &mut Rewrites) -> String {
    match b.kind.as_str() {
        "image" | "file" | "audio" | "video" => rw.address(&b.text),
        "drive" => crate::drive::rewrite_urls(&b.text, &mut |u| rw.address(u)),
        k if crate::composite::is_composite(k) => {
            let t = crate::composite::rewrite_media(&b.text, &mut |u| rw.address(u));
            let Ok(mut v) = serde_json::from_str::<Value>(&t) else { return rw.text(&t) };
            // The blocks that are in a column whole: each as it would be written in the page.
            let mut any = false;
            for b in v.get_mut("columns").and_then(Value::as_array_mut).into_iter().flatten().filter_map(|c| c.get_mut("blocks")?.as_array_mut()).flatten() {
                if b["type"].as_str().is_none_or(crate::composite::column_kind_ok) {
                    continue;
                }
                let Ok(mut whole) = serde_json::from_value::<Block>(b.clone()) else { continue };
                whole.text = stored_text(&whole, rw);
                if let Some(u) = whole.extra.get("url").and_then(Value::as_str).map(str::to_string) {
                    whole.extra.insert("url".into(), Value::String(rw.address(&u)));
                }
                *b = serde_json::to_value(&whole).unwrap_or(Value::Null);
                any = true;
            }
            if any { v.to_string() } else { rw.text(&t) }
        }
        _ => rw.text(&b.text),
    }
}

/// Columns and template buttons: their inner blocks as Markdown, in order (a column after the
/// other, under a small heading; a template's blocks quoted under its label). The block itself
/// travels whole in the `folio-block` marker around this, so importing gives it back.
fn composite_md(b: &Block, rw: &mut Rewrites) -> String {
    use crate::composite::{self, Columns, Template};
    let list = |blocks: &[Block], rw: &mut Rewrites| -> String {
        let mut num = 0;
        let mut out = Vec::new();
        for ib in blocks {
            num = if composite::canonical(&ib.kind) == "numbered" { num + 1 } else { 0 };
            let (md, _) = match ib.kind.as_str() {
                "equation" => (format!("$$\n{}\n$$", ib.text.trim()), None),
                _ => readable(ib, num, rw),
            };
            out.push(md);
        }
        out.join("\n\n")
    };
    if b.kind == composite::COLUMNS {
        let c = Columns::load(&b.text, &mut String::new);
        let n = c.columns.len();
        let parts: Vec<String> = c.columns.iter().enumerate().map(|(i, col)| format!("*{}*\n\n{}", tr!("store-export-column", index = i + 1, total = n), list(&col.blocks, rw))).collect();
        return parts.join("\n\n");
    }
    let t = Template::load(&b.text);
    let inner = list(&t.blocks, rw);
    let quoted: Vec<String> = inner.split('\n').map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect();
    format!("**[{}]** *({})*\n\n{}", t.shown_label().replace('[', "\\[").replace(']', "\\]"), tr!("store-export-template-button"), quoted.join("\n"))
}

fn same_table(a: &Block, b: &Block) -> bool {
    a.kind == "table" && b.kind == "table" && crate::table::parse(&a.text) == crate::table::parse(&b.text)
}

/// JSON for a marker comment, with `>` escaped so `-->` cannot appear inside.
fn marker_json(v: &Value) -> String {
    v.to_string().replace('>', "\\u003e")
}

fn indent(s: &str, n: usize) -> String {
    if n == 0 {
        return s.to_string();
    }
    let pad = " ".repeat(n);
    s.split('\n').map(|l| if l.is_empty() { String::new() } else { format!("{pad}{l}") }).collect::<Vec<_>>().join("\n")
}

/// `^id` for a block a page embed points at: on its last line for text, on a line of its own otherwise
/// (Obsidian: <https://obsidian.md/help/Linking+notes+and+files/Internal+links>).
fn with_anchor(md: &str, id: &str, b: &Block) -> String {
    if md.trim().is_empty() {
        return md.to_string();
    }
    match b.kind.as_str() {
        "paragraph" | "text" | "h1" | "h2" | "h3" | "bullet" | "bulleted" | "toggle" | "todo" | "checkbox" | "numbered" => format!("{md} ^{id}"),
        _ => format!("{md}\n\n^{id}"),
    }
}

/// The blocks of a page as Markdown (no front matter).
pub fn render(blocks: &[Block], links: &mut dyn Links) -> String {
    let mut out: Vec<String> = Vec::new();
    // List items whose content later blocks can sit in: (depth, content column).
    let mut stack: Vec<(u32, usize)> = Vec::new();
    let mut counters: Vec<u32> = Vec::new();
    for b in blocks {
        let d = b.depth;
        counters.resize(counters.len().max(d as usize + 1), 0);
        counters.truncate(d as usize + 1);
        let num = if b.kind == "numbered" {
            counters[d as usize] += 1;
            counters[d as usize]
        } else {
            counters[d as usize] = 0;
            0
        };
        while stack.last().is_some_and(|(sd, _)| *sd >= d) {
            stack.pop();
        }
        let col = stack.last().map(|s| s.1).unwrap_or(0);
        let md_depth = stack.len() as u32;

        let mut rw = Rewrites { links: &mut *links, back: HashMap::new() };
        let (mut md, marker) = readable(b, num, &mut rw);
        let anchor = rw.links.embedded_block(&b.id).then(|| crate::obsidian::anchor_name(&b.id)).filter(|a| !a.is_empty());
        let mut back = std::mem::take(&mut rw.back);
        let parsed = mdin::parse(&md, &mut back).blocks;
        let piece = if parsed.len() == 1 {
            let p = &parsed[0];
            let mut attrs = Map::new();
            if p.kind != b.kind {
                attrs.insert("type".into(), Value::String(b.kind.clone()));
            }
            if p.text != b.text && !same_table(p, b) {
                let t = stored_text(b, &mut rw);
                attrs.insert("text".into(), Value::String(t));
            }
            if p.checked != b.checked {
                attrs.insert("checked".into(), b.checked.map(Value::Bool).unwrap_or(Value::Null));
            }
            if p.extra != b.extra {
                let mut e = b.extra.clone();
                if let Some(u) = e.get("url").and_then(Value::as_str).map(str::to_string) {
                    e.insert("url".into(), Value::String(rw.address(&u)));
                }
                attrs.insert("extra".into(), Value::Object(e));
            }
            if md_depth != d {
                attrs.insert("depth".into(), Value::from(d));
            }
            // Inside a list item the marker is indented with the item's content, so blocks nested
            // under the item stay in it.
            let pad = " ".repeat(marker.unwrap_or(0));
            if let Some(a) = &anchor {
                md = with_anchor(&md, a, b);
            }
            if attrs.is_empty() { md } else { format!("{md}\n\n{pad}{MARK_ATTR}{} -->", marker_json(&Value::Object(attrs))) }
        } else {
            let mut o = Map::new();
            o.insert("type".into(), Value::String(b.kind.clone()));
            let t = stored_text(b, &mut rw);
            if !t.is_empty() {
                o.insert("text".into(), Value::String(t));
            }
            if b.checked.is_some() {
                o.insert("checked".into(), Value::Bool(b.checked == Some(true)));
            }
            if d != md_depth {
                o.insert("depth".into(), Value::from(d));
            }
            if !b.extra.is_empty() {
                let mut e = b.extra.clone();
                if let Some(u) = e.get("url").and_then(Value::as_str).map(str::to_string) {
                    e.insert("url".into(), Value::String(rw.address(&u)));
                }
                o.insert("extra".into(), Value::Object(e));
            }
            let j = marker_json(&Value::Object(o));
            if let Some(a) = &anchor {
                md = with_anchor(&md, a, b);
            }
            if md.trim().is_empty() || parsed.is_empty() {
                format!("{MARK_BLOCK}{j} /-->")
            } else {
                format!("{MARK_BLOCK}{j} -->\n\n{md}\n\n{MARK_END}")
            }
        };
        out.push(indent(&piece, col));
        if let (Some(w), true) = (marker, parsed.len() == 1) {
            stack.push((d, col + w));
        }
    }
    let mut s = out.join("\n\n");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoLinks;
    impl Links for NoLinks {
        fn page(&self, id: &str) -> Option<String> {
            Some(format!("{id}.md"))
        }
        fn asset(&mut self, a: &str) -> Option<String> {
            Some(format!("adjuntos/{}", &a[12..]))
        }
    }

    fn b(kind: &str, text: &str, depth: u32) -> Block {
        Block { id: String::new(), kind: kind.into(), text: text.into(), depth, checked: None, extra: Map::new() }
    }

    #[test]
    fn plain_blocks_need_no_markers() {
        let blocks = vec![b("h1", "Título", 0), b("paragraph", "Hola **mundo** [p](folio://open/x)", 0), b("bullet", "a", 0), b("bullet", "b", 1), b("numbered", "n", 0), b("numbered", "m", 0)];
        let md = render(&blocks, &mut NoLinks);
        assert_eq!(md, "# Título\n\nHola **mundo** [p](x.md)\n\n- a\n\n  - b\n\n1. n\n\n2. m\n");
    }

    #[test]
    fn what_markdown_cannot_say_goes_in_markers() {
        let mut t = b("todo", "x", 0);
        t.checked = Some(true);
        let mut c = b("callout", "c", 0);
        c.extra.insert("icon".into(), "💡".into());
        let blocks = vec![b("paragraph", "", 0), b("paragraph", "1. not a list", 0), b("paragraph", " lead", 0), b("toggle", "t", 0), t, c, b("paragraph", "deep", 3)];
        let md = render(&blocks, &mut NoLinks);
        assert!(md.contains("<!-- folio-block {\"type\":\"paragraph\"} /-->"), "{md}");
        assert!(md.contains("1\\. not a list"), "{md}");
        assert!(md.contains("\"text\":\" lead\""), "{md}");
        assert!(md.contains("{\"type\":\"toggle\"}"), "{md}");
        assert!(md.contains("- [x] x"), "{md}");
        assert!(md.contains("\"icon\":\"💡\""), "{md}");
        assert!(md.contains("{\"depth\":3}"), "{md}");
    }
}
