//! Smart paste of URLs (`FEATURES.md` section 19). Pure logic, no GPUI types.
//!
//! The Flutter app offers, for a pasted URL, `[hostname](url)`, an embed block, a bookmark block
//! (fetching the page title) and a vault mention (fetching the title, `▶` for YouTube). Fetching
//! titles would be a network request per paste, so the bookmark made here carries the address
//! and the host (shown as its title) and nothing is downloaded. Offered: a link, a picture block
//! when the address looks like a picture, a bookmark, and the URL as plain text.

use folio_i18n::tr;
use std::ops::Range;

/// What a paste of `clip` means in the block being edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Insert the text as it is.
    Plain,
    /// A URL over selected text: replace the selection with this Markdown link.
    WrapSelection(String),
    /// A bare URL in an empty block: ask what to make of it.
    Offer(String),
}

/// One thing the paste menu can do with a URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// `[host](url)`.
    Link,
    /// The same, with the name its web gives itself.
    Titled,
    /// The block becomes a picture block with the URL.
    Image,
    /// The block becomes a bookmark card (address and host; no page is downloaded).
    Bookmark,
    /// The block becomes a link to a new subpage with the web's article (`web_save.rs`).
    Page,
    /// The block becomes an embed card with a preview (title and picture, asked of the site only
    /// when remote content is allowed).
    Embed,
    /// The URL as typed.
    Text,
    /// A link to a page of the notebook: the block becomes a «Página incrustada» of it.
    PageEmbed,
    /// A link to a page: an `@` mention of it.
    Mention,
}

/// The page a pasted text links to, when it is only that: `folio://open/<id>` or `[label](folio://open/<id>)`.
pub fn page_link(clip: &str) -> Option<String> {
    let t = clip.trim();
    if t.contains('\n') {
        return None;
    }
    if let Some(id) = folio_store::links::parse_folio_uri(t) {
        return Some(id);
    }
    let inner = t.strip_prefix('[')?.strip_suffix(')')?;
    let (_, uri) = inner.rsplit_once("](")?;
    folio_store::links::parse_folio_uri(uri)
}

/// `Some(url)` when the clipboard text is a single http(s) URL (surrounding whitespace ignored).
pub fn as_url(clip: &str) -> Option<&str> {
    let u = clip.trim();
    if u.is_empty() || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://"))?;
    let host = host_of(u)?;
    (!host.is_empty() && !rest.starts_with('/') && host.contains(|c: char| c.is_alphanumeric())).then_some(u)
}

/// Host name of an http(s) URL, without port or credentials.
pub fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| &authority[..h.len() + 1])?
    } else {
        authority.split(':').next()?
    };
    Some(host)
}

/// The address ends in a picture extension (query and fragment ignored).
pub fn looks_like_image(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| path.ends_with(e))
}

/// `[label](url)`; a label with brackets would break the link, so they are dropped.
pub fn link_markdown(label: &str, url: &str) -> String {
    let label: String = label.chars().filter(|c| !matches!(c, '[' | ']')).collect();
    format!("[{label}]({url})")
}

/// The Markdown a pasted link to a block becomes: `[label](folio://open/<page>#<block>)`, with the label of
/// the last «Copiar enlace al bloque» (`last`: address, label) when it is that address. `None`: not a block link.
pub fn block_link_markdown(clip: &str, last: Option<(&str, &str)>) -> Option<String> {
    let t = clip.trim();
    if t.chars().any(char::is_whitespace) || folio_store::links::parse_folio_uri(t).is_none() || !t.split_once('#').is_some_and(|(_, b)| !b.is_empty()) {
        return None;
    }
    let label = last.filter(|(u, _)| *u == t).map_or_else(|| tr!("editor-blocks-link-to-block"), |(_, l)| l.to_string());
    Some(link_markdown(&label, &crate::deep_link::inside(t)))
}

/// How `Ctrl+V` of `clip` behaves: `content` is the edited text, `sel` the selection in it.
/// `code`: a code block never rewrites what is pasted.
pub fn plan(clip: &str, content: &str, sel: Range<usize>, code: bool) -> Plan {
    if !code && sel.is_empty() && content.trim().is_empty() && page_link(clip).is_some() {
        return Plan::Offer(clip.trim().to_string());
    }
    let Some(url) = as_url(clip) else { return Plan::Plain };
    if code {
        return Plan::Plain;
    }
    if !sel.is_empty() {
        let selected = &content[sel.start.min(content.len())..sel.end.min(content.len())];
        // Selected text that already is a URL (or spans lines) is simply replaced.
        if selected.contains('\n') || as_url(selected).is_some() {
            return Plan::Plain;
        }
        return Plan::WrapSelection(link_markdown(selected, url));
    }
    if content.trim().is_empty() {
        return Plan::Offer(url.to_string());
    }
    Plan::Plain
}

/// The entries of the paste menu for `url`, in order.
pub fn choices(url: &str) -> Vec<Choice> {
    if page_link(url).is_some() {
        return vec![Choice::Link, Choice::PageEmbed, Choice::Mention];
    }
    let mut v = vec![Choice::Link, Choice::Titled];
    if looks_like_image(url) {
        v.push(Choice::Image);
    }
    v.push(Choice::Bookmark);
    v.push(Choice::Embed);
    v.push(Choice::Page);
    v.push(Choice::Text);
    v
}

/// The text a choice inserts (`Image` converts the block instead and has none).
pub fn text_for(choice: Choice, url: &str) -> Option<String> {
    match choice {
        Choice::Link | Choice::Titled => Some(link_markdown(host_of(url).unwrap_or(url), url)),
        Choice::Text => Some(url.to_string()),
        Choice::Image | Choice::Bookmark | Choice::Embed | Choice::Page | Choice::PageEmbed | Choice::Mention => None,
    }
}

/// Multi-line text with Markdown block syntax (headings, lists, to-dos, quotes, fences, tables):
/// Ctrl+V makes blocks of it (`FEATURES.md` section 19), like the old app's `_pasteMarkdownAsBlocks`.
/// Plain prose over several lines stays text in the block.
pub fn looks_like_markdown(clip: &str) -> bool {
    let lines: Vec<&str> = clip.lines().map(str::trim_start).filter(|l| !l.is_empty()).collect();
    if lines.len() < 2 {
        return false;
    }
    lines.iter().any(|l| {
        let ordered = l.find(['.', ')']).is_some_and(|i| i > 0 && l[..i].bytes().all(|b| b.is_ascii_digit()) && l[i + 1..].starts_with(' '));
        ordered
            || l.starts_with("```")
            || l.starts_with("> ")
            || (l.starts_with('|') && l.ends_with('|'))
            || ["- ", "* ", "+ "].iter().any(|m| l.starts_with(m))
            || (1..=6).contains(&(l.len() - l.trim_start_matches('#').len())) && l.trim_start_matches('#').starts_with(' ')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_single_http_url_counts() {
        assert_eq!(as_url("https://example.com/a?b=1"), Some("https://example.com/a?b=1"));
        assert_eq!(as_url("  http://x.org\n"), Some("http://x.org"));
        assert_eq!(as_url("example.com"), None);
        assert_eq!(as_url("ftp://example.com"), None);
        assert_eq!(as_url("https://"), None);
        assert_eq!(as_url("https:///x"), None);
        assert_eq!(as_url("https://a.com y"), None);
        assert_eq!(as_url("https://a.com\nhttps://b.com"), None);
        assert_eq!(as_url(""), None);
    }

    #[test]
    fn markdown_is_told_from_prose() {
        assert!(looks_like_markdown("# Título\n\nUn párrafo"));
        assert!(looks_like_markdown("- uno\n- dos"));
        assert!(looks_like_markdown("Lista:\n1. uno\n2) dos"));
        assert!(looks_like_markdown("- [ ] tarea\nnota"));
        assert!(looks_like_markdown("texto\n```rust\nfn a() {}\n```"));
        assert!(looks_like_markdown("| a | b |\n|---|---|"));
        assert!(looks_like_markdown("> cita\nmás"));
        // One line, prose over several lines, hashtags and numbers without a list marker: text.
        assert!(!looks_like_markdown("# Título"));
        assert!(!looks_like_markdown("Hola,\nqué tal.\n\nAdiós"));
        assert!(!looks_like_markdown("#etiqueta\notra línea"));
        assert!(!looks_like_markdown("2026 fue\nun buen año"));
        assert!(!looks_like_markdown("####### siete\nno"));
    }

    #[test]
    fn a_page_link_offers_link_embed_and_mention() {
        assert_eq!(page_link(" folio://open/abc "), Some("abc".into()));
        assert_eq!(page_link("[Plan](folio://open/p%201)"), Some("p 1".into()));
        assert_eq!(page_link("mira [Plan](folio://open/abc)"), None);
        assert_eq!(page_link("https://e.com"), None);
        assert_eq!(plan("folio://open/abc", "", 0..0, false), Plan::Offer("folio://open/abc".into()));
        assert_eq!(plan("folio://open/abc", "texto", 5..5, false), Plan::Plain);
        assert_eq!(plan("folio://open/abc", "", 0..0, true), Plan::Plain);
        assert_eq!(choices("folio://open/abc"), vec![Choice::Link, Choice::PageEmbed, Choice::Mention]);
        // A link to a block: a link at once, with the label of the copy when it is that address.
        let uri = "folio://open/p1#b%201";
        assert_eq!(block_link_markdown(uri, Some((uri, "Plan › [hola]"))), Some(format!("[Plan › hola]({uri})")));
        assert_eq!(block_link_markdown(&format!(" {uri}\n"), None), Some(format!("[Enlace a un bloque]({uri})")));
        assert_eq!(block_link_markdown("folio://open/p1", None), None);
        assert_eq!(block_link_markdown("folio://open/p1#", None), None);
        assert_eq!(block_link_markdown("mira folio://open/p1#b", None), None);
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://www.example.com/a/b"), Some("www.example.com"));
        assert_eq!(host_of("http://user:pw@host.org:8080/x"), Some("host.org"));
        assert_eq!(host_of("http://127.0.0.1:9/i.png"), Some("127.0.0.1"));
        assert_eq!(host_of("https://a.com?x=1"), Some("a.com"));
        assert_eq!(host_of("file:///x"), None);
    }

    #[test]
    fn pictures_are_told_by_extension() {
        assert!(looks_like_image("https://a.com/x/FOTO.JPG?w=3"));
        assert!(looks_like_image("http://a.com/x.webp#f"));
        assert!(!looks_like_image("https://a.com/page"));
        assert!(!looks_like_image("https://a.com/x.png/more"));
    }

    #[test]
    fn a_url_over_selected_text_makes_a_link() {
        let p = plan("https://e.com/x", "mira esto ahora", 5..9, false);
        assert_eq!(p, Plan::WrapSelection("[esto](https://e.com/x)".into()));
        // Brackets in the selection are dropped from the label.
        assert_eq!(plan("https://e.com", "a [b] c", 0..7, false), Plan::WrapSelection("[a b c](https://e.com)".into()));
        // Selected URL, multi-line selection, code, non-URL clipboard: plain paste.
        assert_eq!(plan("https://e.com", "https://old.com", 0..15, false), Plan::Plain);
        assert_eq!(plan("https://e.com", "a\nb", 0..3, false), Plan::Plain);
        assert_eq!(plan("https://e.com", "x y", 0..1, true), Plan::Plain);
        assert_eq!(plan("hola", "x y", 0..1, false), Plan::Plain);
    }

    #[test]
    fn a_bare_url_in_an_empty_block_is_offered() {
        assert_eq!(plan("https://e.com/x", "", 0..0, false), Plan::Offer("https://e.com/x".into()));
        assert_eq!(plan("  https://e.com/x\n", "  ", 2..2, false), Plan::Offer("https://e.com/x".into()));
        // Not empty: pasted as text, like any other text.
        assert_eq!(plan("https://e.com/x", "algo", 4..4, false), Plan::Plain);
        assert_eq!(plan("https://e.com/x", "", 0..0, true), Plan::Plain);
    }

    #[test]
    fn menu_offers_only_what_can_be_shown() {
        assert_eq!(choices("https://e.com/page"), [Choice::Link, Choice::Titled, Choice::Bookmark, Choice::Embed, Choice::Page, Choice::Text]);
        assert_eq!(choices("https://e.com/a.png"), [Choice::Link, Choice::Titled, Choice::Image, Choice::Bookmark, Choice::Embed, Choice::Page, Choice::Text]);
        assert_eq!(text_for(Choice::Link, "https://www.e.com/page"), Some("[www.e.com](https://www.e.com/page)".into()));
        assert_eq!(text_for(Choice::Text, "https://e.com"), Some("https://e.com".into()));
        assert_eq!(text_for(Choice::Image, "https://e.com/a.png"), None);
    }
}
