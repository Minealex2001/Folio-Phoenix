//! A page as plain text: what its Markdown says, without the marks. Meant for reading and pasting elsewhere;
//! Markdown is the format that comes back.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// `title`, a rule under it, and the text of the Markdown `md`.
pub fn page(title: &str, md: &str) -> String {
    let title = title.trim();
    let mut out = String::new();
    if !title.is_empty() {
        out = format!("{title}\n{}\n\n", "=".repeat(title.chars().count().min(72)));
    }
    out.push_str(&plain(md));
    let end = out.trim_end().len();
    out.truncate(end);
    out.push('\n');
    out
}

/// A list being written: the number of its next item (`None`: bullets).
type Lists = Vec<Option<u64>>;

/// Text goes in after the indent of the list it is in.
fn put(out: &mut String, lists: &Lists, t: &str) {
    for (i, line) in t.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if !line.is_empty() && (out.is_empty() || out.ends_with('\n')) {
            out.push_str(&"  ".repeat(lists.len()));
        }
        out.push_str(line);
    }
}

fn gap(out: &mut String, lines: usize) {
    let end = out.trim_end_matches('\n').len();
    out.truncate(end);
    if !out.is_empty() {
        out.push_str(&"\n".repeat(lines));
    }
}

fn plain(md: &str) -> String {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_GFM | Options::ENABLE_WIKILINKS;
    let mut out = String::new();
    let mut lists: Lists = Vec::new();
    let mut links: Vec<(String, usize)> = Vec::new();
    let mut html = false;
    let md = &crate::inline::without_inks(md);
    for e in Parser::new_ext(md, opts) {
        match e {
            Event::Start(Tag::HtmlBlock) => html = true,
            Event::End(TagEnd::HtmlBlock) => html = false,
            _ if html => {}
            Event::Start(Tag::List(n)) => {
                gap(&mut out, if lists.is_empty() { 2 } else { 1 });
                lists.push(n);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                gap(&mut out, if lists.is_empty() { 2 } else { 1 });
            }
            Event::Start(Tag::Item) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                match lists.last_mut() {
                    Some(Some(n)) => {
                        out.push_str(&format!("{n}. "));
                        *n += 1;
                    }
                    _ => out.push_str("- "),
                }
            }
            Event::End(TagEnd::Item) => gap(&mut out, 1),
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::BlockQuote(_)) => gap(&mut out, if lists.is_empty() { 2 } else { 1 }),
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_) | CodeBlockKind::Indented)) => gap(&mut out, 2),
            Event::End(TagEnd::CodeBlock) => gap(&mut out, 2),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                let end = out.trim_end_matches('\t').len();
                out.truncate(end);
                out.push('\n');
            }
            Event::End(TagEnd::TableCell) => out.push('\t'),
            Event::End(TagEnd::Table) => gap(&mut out, 2),
            Event::Start(Tag::Link { dest_url, .. }) => links.push((dest_url.to_string(), out.len())),
            Event::End(TagEnd::Link) => {
                // The address of a web page is the one thing that would be lost.
                if let Some((url, from)) = links.pop()
                    && (url.starts_with("http://") || url.starts_with("https://"))
                    && out.get(from..).is_some_and(|t| t.trim() != url)
                {
                    out.push_str(&format!(" ({url})"));
                }
            }
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => put(&mut out, &lists, &t),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Rule => {
                gap(&mut out, 2);
                out.push_str("---\n\n");
            }
            Event::TaskListMarker(done) => out.push_str(if done { "[x] " } else { "[ ] " }),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_reads_as_text() {
        let md = "<!-- folio {\"a\":1} -->\n# Uno\n\nHola **negrita** y [web](https://e.org/a) y [Nota](Nota.md).\n\n- a\n  - b\n    más\n- [x] hecho\n\n3. tres\n4. cuatro\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\n---\n\nFin\n";
        assert_eq!(
            page("Título", md),
            "Título\n======\n\nUno\n\nHola negrita y web (https://e.org/a) y Nota.\n\n- a\n  - b\n    más\n- [x] hecho\n\n3. tres\n4. cuatro\n\nA\tB\n1\t2\n\nlet a = 1;\n\nlet b = 2;\n\n---\n\nFin\n"
        );
        assert_eq!(page("", ""), "\n");
    }
}
