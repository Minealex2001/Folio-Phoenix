//! The Markdown of text cards, line by line (JSON Canvas text nodes hold "plain text with Markdown
//! syntax", <https://jsoncanvas.org/spec/1.0/>), and the same lines for the blocks of a page shown
//! in a page card. Inline formatting is left to `crate::parse_inline` (the app's grammar); here
//! `[[page]]` / `[[page|alias]]` (Obsidian links) become `[alias](wiki:page)` so that parser reads
//! them as links.

/// What a line is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Para,
    /// `#`, `##`, `###` (deeper headings are drawn as level 3).
    Heading(u8),
    Bullet,
    /// The number as written (`"1."`).
    Number(String),
    Task(bool),
    Quote,
    Code,
    Rule,
    /// An empty line (a gap).
    Blank,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    /// Indent level (two spaces or a tab per level).
    pub depth: u32,
    /// Inline source, wikilinks already turned into Markdown links (code lines: as written).
    pub text: String,
}

/// Scheme of the links `[[…]]` turn into.
pub const WIKI: &str = "wiki:";

/// `[[a|b]]` → `[b](wiki:a)`, `[[a]]` → `[a](wiki:a)`, `[[a#h]]` keeps the heading in the target.
pub fn wikilinks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("[[") {
        let Some(j) = rest[i + 2..].find("]]") else { break };
        let inner = &rest[i + 2..i + 2 + j];
        if inner.is_empty() || inner.contains('\n') {
            out.push_str(&rest[..i + 2]);
            rest = &rest[i + 2..];
            continue;
        }
        // `![[…]]` (an embed) reads as a link too.
        let start = if i > 0 && rest[..i].ends_with('!') { i - 1 } else { i };
        out.push_str(&rest[..start]);
        let (target, label) = match inner.split_once('|') {
            Some((t, l)) => (t.trim(), l.trim()),
            None => (inner.trim(), inner.trim()),
        };
        out.push_str(&format!("[{}]({WIKI}{})", label.replace(']', ""), target.replace(' ', "%20").replace(')', "%29")));
        rest = &rest[i + 4 + j..];
    }
    out.push_str(rest);
    out
}

/// The page title a `wiki:` link points at (heading and spaces decoded).
pub fn wiki_target(url: &str) -> Option<String> {
    let t = url.strip_prefix(WIKI)?.replace("%20", " ").replace("%29", ")");
    Some(t.split('#').next().unwrap_or("").trim().to_string())
}

fn indent(l: &str) -> (u32, &str) {
    let mut cols = 0;
    let mut i = 0;
    for c in l.chars() {
        match c {
            ' ' => cols += 1,
            '\t' => cols += 2,
            _ => break,
        }
        i += c.len_utf8();
    }
    (cols / 2, &l[i..])
}

/// Split a text card's Markdown into lines.
pub fn lines(src: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut code = false;
    for raw in src.lines() {
        let (depth, l) = indent(raw);
        if l.starts_with("```") {
            code = !code;
            continue;
        }
        if code {
            out.push(Line { kind: Kind::Code, depth: 0, text: raw.to_string() });
            continue;
        }
        let line = |kind, text: &str| Line { kind, depth, text: wikilinks(text) };
        let t = l.trim_end();
        if t.is_empty() {
            out.push(Line { kind: Kind::Blank, depth: 0, text: String::new() });
        } else if matches!(t, "---" | "***" | "___") {
            out.push(line(Kind::Rule, ""));
        } else if let Some(h) = heading(t) {
            out.push(line(Kind::Heading(h.0), h.1));
        } else if let Some(r) = t.strip_prefix("- [ ] ").or_else(|| t.strip_prefix("* [ ] ")) {
            out.push(line(Kind::Task(false), r));
        } else if let Some(r) = ["- [x] ", "- [X] ", "* [x] ", "* [X] "].iter().find_map(|p| t.strip_prefix(p)) {
            out.push(line(Kind::Task(true), r));
        } else if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")) {
            out.push(line(Kind::Bullet, r));
        } else if let Some((n, r)) = number(t) {
            out.push(line(Kind::Number(n), r));
        } else if let Some(r) = t.strip_prefix("> ").or_else(|| (t == ">").then_some("")) {
            out.push(line(Kind::Quote, r));
        } else {
            out.push(line(Kind::Para, t));
        }
    }
    // Trailing gaps add nothing.
    while out.last().is_some_and(|l| l.kind == Kind::Blank) {
        out.pop();
    }
    out
}

fn heading(t: &str) -> Option<(u8, &str)> {
    let n = t.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&n) && t[n..].starts_with(' ') { Some(((n as u8).min(3), t[n + 1..].trim())) } else { None }
}

fn number(t: &str) -> Option<(String, &str)> {
    let d = t.bytes().take_while(u8::is_ascii_digit).count();
    if d == 0 || d > 4 {
        return None;
    }
    let rest = &t[d..];
    let r = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))?;
    Some((format!("{}.", &t[..d]), r))
}

/// The lines of a page's blocks (a page card): paragraphs, headings, lists, tasks, quotes, code;
/// blocks that are not text (pictures, tables, canvases…) are left out.
pub fn from_blocks(blocks: &[crate::Block]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut num = 0u32;
    for b in blocks {
        let text = b.text.as_str();
        let kind = match b.kind.as_str() {
            "h1" => Kind::Heading(1),
            "h2" => Kind::Heading(2),
            "h3" => Kind::Heading(3),
            "bullet" | "toggle" => Kind::Bullet,
            "numbered" => {
                num += 1;
                Kind::Number(format!("{num}."))
            }
            "todo" | "task" => Kind::Task(b.checked == Some(true)),
            "quote" | "callout" => Kind::Quote,
            "divider" => Kind::Rule,
            "code" => {
                for l in text.lines() {
                    out.push(Line { kind: Kind::Code, depth: 0, text: l.to_string() });
                }
                num = 0;
                continue;
            }
            "paragraph" | "text" | "" => Kind::Para,
            // Pictures, tables, canvases… are not text: their JSON or address is not shown.
            _ => continue,
        };
        if !matches!(kind, Kind::Number(_)) {
            num = 0;
        }
        if kind == Kind::Para && text.trim().is_empty() {
            continue;
        }
        out.push(Line { kind, depth: b.depth, text: wikilinks(text) });
    }
    out
}

/// Text without Markdown (search, SVG export, the old app's view).
pub fn plain(src: &str) -> String {
    lines(src)
        .iter()
        .map(|l| {
            let t: String = if l.kind == Kind::Code { l.text.clone() } else { crate::parse_inline(&l.text).into_iter().map(|s| s.text).collect() };
            match &l.kind {
                Kind::Bullet => format!("• {t}"),
                Kind::Number(n) => format!("{n} {t}"),
                Kind::Task(true) => format!("☑ {t}"),
                Kind::Task(false) => format!("☐ {t}"),
                Kind::Rule => "—".into(),
                _ => t,
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_a_card() {
        let l = lines("## Objetivo\nUn panel que **no tape**.\n\n- [x] Iconos\n- [ ] Ancho\n  - sub\n1. uno\n> cita\n---\n```\ncode **x**\n```\nVer [[Reunión semanal]].\n\n");
        let k: Vec<&Kind> = l.iter().map(|l| &l.kind).collect();
        assert_eq!(
            k,
            [&Kind::Heading(2), &Kind::Para, &Kind::Blank, &Kind::Task(true), &Kind::Task(false), &Kind::Bullet, &Kind::Number("1.".into()), &Kind::Quote, &Kind::Rule, &Kind::Code, &Kind::Para]
        );
        assert_eq!(l[5].depth, 1);
        assert_eq!(l[9].text, "code **x**");
        assert_eq!(l[10].text, "Ver [Reunión semanal](wiki:Reunión%20semanal).");
        assert_eq!(plain("**Duda**: ¿y?\n- [x] a\nVer [[Nota|la nota]]"), "Duda: ¿y?\n☑ a\nVer la nota");
        assert_eq!(plain("texto llano"), "texto llano", "plain notes stay as they are");
    }

    #[test]
    fn wikilinks_and_targets() {
        assert_eq!(wikilinks("a [[b|c]] d ![[e#h]] [[]] [["), "a [c](wiki:b) d [e#h](wiki:e#h) [[]] [[");
        assert_eq!(wiki_target("wiki:Reunión%20semanal#Notas").as_deref(), Some("Reunión semanal"));
        assert_eq!(wiki_target("https://x"), None);
    }

    #[test]
    fn page_blocks_become_lines() {
        let b = |k: &str, t: &str, c: Option<bool>| crate::Block { id: String::new(), kind: k.into(), text: t.into(), depth: 0, checked: c, extra: Default::default() };
        let l = from_blocks(&[b("h1", "Título", None), b("paragraph", "", None), b("todo", "hecho", Some(true)), b("numbered", "a", None), b("numbered", "b", None), b("paragraph", "p", None), b("canvas", "{}", None)]);
        let k: Vec<&Kind> = l.iter().map(|l| &l.kind).collect();
        assert_eq!(k, [&Kind::Heading(1), &Kind::Task(true), &Kind::Number("1.".into()), &Kind::Number("2.".into()), &Kind::Para]);
    }
}
