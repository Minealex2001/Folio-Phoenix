//! An HTML file as the Markdown `mdin` reads: its title, its body without scripts nor styles, and its pictures
//! written inside the file (`data:`) as files. Nothing is run and nothing is fetched.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use folio_core::{Highlight, Ink};

/// Where a picture of the file goes in the Markdown, by its place in [`Page::pictures`].
pub const INLINE: &str = "folio-inline:";

/// Never something to read.
const SKIP: [&str; 13] = ["script", "style", "noscript", "iframe", "template", "head", "svg", "canvas", "object", "embed", "select", "textarea", "button"];

pub struct Page {
    pub title: Option<String>,
    pub markdown: String,
    /// Extension and bytes.
    pub pictures: Vec<(&'static str, Vec<u8>)>,
}

/// Is this file (by its name) a web page?
pub fn is_html(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with(".html") || l.ends_with(".htm")
}

/// The text of an HTML file: by its byte order mark, UTF-8 if it is valid, or else what it declares (old pages of
/// Word and the like: Windows-1252).
pub fn decode(bytes: &[u8]) -> String {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc.decode(bytes).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    let declared = head.find("charset=").map(|i| head[i + 8..].trim_start_matches(['"', '\'']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect::<String>());
    let enc = declared.and_then(|d| encoding_rs::Encoding::for_label(d.as_bytes())).filter(|e| *e != encoding_rs::UTF_8).unwrap_or(encoding_rs::WINDOWS_1252);
    enc.decode_without_bom_handling(bytes).0.into_owned()
}

/// Text between `<title>` and `</title>`.
fn title_of(html: &str) -> Option<String> {
    let low = html.to_ascii_lowercase();
    let s = low.find("<title")?;
    let s = s + low[s..].find('>')? + 1;
    let e = s + low[s..].find("</title")?;
    // (the converter reads the entities)
    let t = htmd::convert(&format!("<p>{}</p>", &html[s..e].replace('<', "&lt;"))).ok()?;
    let t = crate::inline::plain(&t).split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

/// Takes the pictures written in the file out of it: `data:image/…;base64,…` becomes `folio-inline:N`. A drawing
/// (SVG) or anything else has no address then, and its alternative text stays.
fn take_pictures(html: &str) -> (String, Vec<(&'static str, Vec<u8>)>) {
    let mut out = String::with_capacity(html.len());
    let mut pics = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("data:image/") {
        out.push_str(&rest[..i]);
        let quote = out.chars().next_back().filter(|c| matches!(c, '"' | '\''));
        let after = &rest[i..];
        let end = after.find(|c: char| quote.map_or(c.is_whitespace() || c == '>' || c == ')', |q| c == q)).unwrap_or(after.len());
        if let Some((kind, data)) = after[11..end].split_once(";base64,") {
            let ext = match kind.to_ascii_lowercase().as_str() {
                "png" => Some("png"),
                "jpeg" | "jpg" => Some("jpg"),
                "gif" => Some("gif"),
                "webp" => Some("webp"),
                _ => None,
            };
            let data: String = data.chars().filter(|c| !c.is_whitespace()).collect();
            if let (Some(ext), Ok(b)) = (ext, base64::engine::general_purpose::STANDARD.decode(data)) {
                out.push_str(&format!("{INLINE}{}", pics.len()));
                pics.push((ext, b));
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    (out, pics)
}

/// A property of an element's `style`.
fn css(e: &htmd::Element, name: &str) -> Option<String> {
    let style = e.node.attr("style")?;
    style.split(';').find_map(|p| p.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_ascii_lowercase()))
}

/// The end of a class that begins with one of `heads` (`hl-green`, `ink-red`).
fn class_of(e: &htmd::Element, heads: &[&str]) -> Option<String> {
    let class = e.node.attr("class")?;
    class.split_whitespace().find_map(|c| heads.iter().find_map(|h| c.strip_prefix(h)).map(str::to_string))
}

/// The colour of a `<mark>`: a page of Folio's says it in its class.
fn highlight_of(e: &htmd::Element) -> Highlight {
    let named = class_of(e, &["hl-", "highlight-", "hltr-"]).map(|n| Highlight::from_name(n.trim_end_matches("_background")));
    named.or_else(|| css(e, "background").or_else(|| css(e, "background-color")).and_then(|v| Highlight::from_css(&v))).unwrap_or_default()
}

/// The colour of the letters of a `<span>` or a `<font>`, when it is a clear one: a page's greys are its text.
fn ink_of(e: &htmd::Element) -> Option<Ink> {
    if let Some(i) = class_of(e, &["ink-"]).and_then(|n| Ink::from_name(&n)) {
        return Some(i);
    }
    let v = css(e, "color").or_else(|| e.node.attr("color").map(|c| c.trim().to_ascii_lowercase()))?;
    Ink::from_name(&v).or_else(|| Ink::from_css(&v)).filter(|i| *i != Ink::Gray)
}

pub fn read(html: &str) -> Page {
    let (html, pictures) = take_pictures(html);
    let title = title_of(&html);
    let painted = |marks: fn(&htmd::Element) -> (String, &'static str)| {
        move |h: &dyn htmd::element_handler::Handlers, e: &htmd::Element| {
            let t = h.walk_children_content(e.node, e.context);
            let (open, close) = marks(e);
            let inner = t.trim();
            if open.is_empty() || inner.is_empty() || inner.contains('\n') {
                return Some(t.into());
            }
            let (a, b) = (&t[..t.len() - t.trim_start().len()], &t[t.trim_end().len()..]);
            Some(format!("{a}{open}{inner}{close}{b}").into())
        }
    };
    let c = htmd::HtmlToMarkdown::builder()
        .skip_tags(SKIP.to_vec())
        .add_handler(vec!["u", "ins"], painted(|_| ("<u>".into(), "</u>")))
        .add_handler(vec!["mark"], painted(|e| (highlight_of(e).opener(), "==")))
        .add_handler(vec!["span", "font"], painted(|e| ink_of(e).map_or_else(Default::default, |i| (i.opener(), "=~"))))
        .add_handler(vec!["del", "s", "strike"], painted(|_| ("~~".into(), "~~")))
        .add_handler(vec!["input"], |_: &dyn htmd::element_handler::Handlers, e: &htmd::Element| {
            let has = |n: &str, v: Option<&str>| e.node.attr(n).is_some_and(|a| v.is_none_or(|v| a.eq_ignore_ascii_case(v)));
            Some(if !has("type", Some("checkbox")) { String::new() } else if has("checked", None) { "[x] ".into() } else { "[ ] ".to_string() }.into())
        })
        .build();
    Page { title, markdown: c.convert(&html).unwrap_or_default(), pictures }
}

/// The pictures as files in `dir`.
pub fn save(pictures: Vec<(&'static str, Vec<u8>)>, dir: &Path, first: usize) -> std::io::Result<Vec<PathBuf>> {
    pictures
        .into_iter()
        .enumerate()
        .map(|(i, (ext, b))| {
            let p = dir.join(format!("{}.{ext}", first + i));
            std::fs::write(&p, b)?;
            Ok(p)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_kept() {
        let p = read(r#"<p><span class="ink-blue">a</span> <span style="font-size:9pt; color: #C00000">b</span> <font color="green">c</font> <span style="color:#333">d</span> <mark class="hl-purple">e</mark> <mark style="background-color: rgb(187,250,187)">f</mark></p>"#);
        assert_eq!(p.markdown, "~={blue}a=~ ~={red}b=~ ~={green}c=~ d =={purple}e== =={green}f==");
    }

    #[test]
    fn a_page_becomes_markdown() {
        let p = read(
            r#"<html><head><title>Mi &amp; página</title><style>p{}</style></head><body><h1>Uno</h1><p>Hola <b>negrita</b>, <u>sub</u>, <mark>res</mark> y <del>no</del>.</p>
<ul><li><input type="checkbox" checked> hecho</li><li><input type="checkbox">falta</li></ul><script>alert(1)</script>
<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>
<img alt="x" src="data:image/png;base64,iVBORw0K"><img alt="dibujo" src='data:image/svg+xml;base64,PHN2Zz4='></body></html>"#,
        );
        assert_eq!(p.title.as_deref(), Some("Mi & página"));
        for want in ["# Uno", "**negrita**", "<u>sub</u>", "==res==", "~~no~~", "[x] hecho", "[ ] falta", "(folio-inline:0)"] {
            assert!(p.markdown.contains(want), "{want} in {}", p.markdown);
        }
        assert!(!p.markdown.contains("alert") && !p.markdown.contains("p{}") && !p.markdown.contains("data:"), "{}", p.markdown);
        assert_eq!(p.pictures.len(), 1);
    }

    #[test]
    fn old_encodings_are_read() {
        assert_eq!(decode(b"<p>a\xf1o \x93x\x94</p>"), "<p>año “x”</p>");
        assert_eq!(decode("año".as_bytes()), "año");
        assert_eq!(decode(b"\xff\xfea\0\xf1\0"), "añ");
        assert_eq!(decode(b"<meta charset=\"iso-8859-15\">\xa4"), "<meta charset=\"iso-8859-15\">€");
    }
}
