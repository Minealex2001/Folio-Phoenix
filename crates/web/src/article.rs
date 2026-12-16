//! Main content of a page as Markdown: readability (`dom_smoothie`) to find the article, `htmd` to turn it into
//! CommonMark/GFM, then a clean-up pass (absolute links, no `javascript:`, no tracking pixels). Nothing is run.

use dom_smoothie::{Config, Readability};
use url::Url;

#[derive(Clone, Debug)]
pub struct Article {
    pub url: String,
    /// Host without `www.`.
    pub site: String,
    pub title: String,
    pub byline: Option<String>,
    pub published: Option<String>,
    pub lang: Option<String>,
    pub markdown: String,
    /// Absolute URLs, in order, as referenced in `markdown`.
    pub images: Vec<String>,
    pub words: usize,
    /// Navigation, footers, sidebars and headers dropped as non-article.
    pub removed: usize,
}

/// Tags whose content is never article text.
const SKIP: [&str; 14] = ["script", "style", "noscript", "iframe", "form", "input", "button", "select", "textarea", "svg", "canvas", "object", "embed", "template"];
const CHROME: [&str; 5] = ["nav", "header", "footer", "aside", "form"];

fn convert(html: &str, extra_skip: &[&str]) -> String {
    let mut skip: Vec<&str> = SKIP.to_vec();
    skip.extend_from_slice(extra_skip);
    let c = htmd::HtmlToMarkdown::builder().skip_tags(skip).build();
    c.convert(html).unwrap_or_default()
}

/// Text of the first `<tag ...>...</tag>` (case-insensitive), without markup.
fn tag_text(html: &str, tag: &str) -> Option<String> {
    let low = html.to_ascii_lowercase();
    let s = low.find(&format!("<{tag}"))?;
    let s = s + low[s..].find('>')? + 1;
    let e = s + low[s..].find(&format!("</{tag}"))?;
    let t = html[s..e].split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

fn meta(html: &str, key: &str) -> Option<String> {
    let low = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = low[from..].find("<meta") {
        let s = from + i;
        let e = s + low[s..].find('>')?;
        let tag = &html[s..e];
        let tl = &low[s..e];
        if tl.contains(&format!("\"{key}\"")) || tl.contains(&format!("'{key}'")) {
            let j = tl.find("content=")? + 8;
            let rest = &tag[j..];
            let q = rest.chars().next()?;
            if q == '"' || q == '\'' {
                let end = rest[1..].find(q)?;
                let v = rest[1..1 + end].trim().to_string();
                return (!v.is_empty()).then_some(v);
            }
        }
        from = e;
    }
    None
}

fn body_of(html: &str) -> &str {
    let low = html.to_ascii_lowercase();
    match low.find("<body") {
        Some(s) => {
            let s = low[s..].find('>').map_or(s, |g| s + g + 1);
            let e = low.rfind("</body").filter(|e| *e > s).unwrap_or(html.len());
            &html[s..e]
        }
        None => html,
    }
}

/// Drops `<img>` tags that are 1x1 / 0x0 pixels.
fn drop_pixels(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let low = html.to_ascii_lowercase();
    let mut i = 0;
    while let Some(p) = low[i..].find("<img") {
        let s = i + p;
        let Some(e) = low[s..].find('>') else { break };
        let tl = &low[s..s + e];
        let tiny = ["width=\"1\"", "height=\"1\"", "width=1 ", "height=1 ", "width=\"0\"", "height=\"0\"", "width='1'", "height='1'"].iter().any(|k| tl.contains(k));
        out.push_str(&html[i..s]);
        if !tiny {
            out.push_str(&html[s..s + e + 1]);
        }
        i = s + e + 1;
    }
    out.push_str(&html[i..]);
    out
}

/// Absolute links and images; `javascript:` links become their text; `data:` images and empty targets go.
fn clean_markdown(md: &str, base: &Url) -> (String, Vec<String>) {
    let mut out = String::with_capacity(md.len());
    let mut images = Vec::new();
    let mut rest = md;
    while let Some(p) = rest.find("](") {
        out.push_str(&rest[..p]);
        let after = &rest[p + 2..];
        // target ends at the matching ')' (nested parens allowed) or at a space before a title
        let mut depth = 1;
        let mut end = after.len();
        for (k, c) in after.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = k;
                        break;
                    }
                }
                '\n' => {
                    end = k;
                    break;
                }
                _ => {}
            }
        }
        let inner = &after[..end];
        let (target, title) = match inner.find(" \"") {
            Some(t) => (&inner[..t], &inner[t..]),
            None => (inner, ""),
        };
        let target = target.trim().trim_start_matches('<').trim_end_matches('>');
        // the opening '[' of this link, and whether it is an image
        let open = out.rfind('[');
        let is_image = open.is_some_and(|o| o > 0 && out.as_bytes()[o - 1] == b'!');
        let low = target.to_ascii_lowercase();
        let abs = if target.is_empty() || low.starts_with("javascript:") || low.starts_with("vbscript:") || (is_image && low.starts_with("data:")) {
            None
        } else if low.starts_with("data:") || low.starts_with("mailto:") || low.starts_with("tel:") || target.starts_with('#') {
            Some(target.to_string())
        } else {
            base.join(target).ok().map(|u| u.to_string())
        };
        let consumed = (end + 1).min(after.len());
        match (abs, open) {
            (Some(u), _) => {
                if is_image {
                    images.push(u.clone());
                }
                out.push_str("](");
                out.push_str(&if u.contains(' ') || u.contains('(') || u.contains(')') { format!("<{u}>") } else { u });
                out.push_str(title);
                out.push(')');
            }
            (None, Some(o)) => {
                // keep the text of a dropped link, nothing of a dropped image
                let text = out[o + 1..].to_string();
                out.truncate(if is_image { o - 1 } else { o });
                if !is_image {
                    out.push_str(&text);
                }
            }
            (None, None) => {}
        }
        rest = &after[consumed..];
    }
    out.push_str(rest);
    (out, images)
}

fn collapse_blank(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
            out.push('\n');
        } else {
            blank = 0;
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn count_chrome(html: &str) -> usize {
    let low = html.to_ascii_lowercase();
    CHROME.iter().map(|t| low.matches(&format!("<{t}")).filter(|_| *t != "form").count()).sum()
}

pub fn extract(html: &str, url: &Url) -> Article {
    let html = drop_pixels(html);
    let removed = count_chrome(&html);
    let (mut title, mut byline, mut published, mut lang, mut md) = (String::new(), None, None, None, String::new());
    if let Ok(mut r) = Readability::new(html.as_str(), Some(url.as_str()), Some(Config { keep_classes: true, ..Config::default() }))
        && let Ok(a) = r.parse()
    {
        md = convert(&a.content, &[]);
        title = a.title;
        byline = a.byline.filter(|b| !b.trim().is_empty());
        published = a.published_time;
        lang = a.lang;
    }
    if md.split_whitespace().count() < 20 {
        // Readability found nothing worth keeping: the whole body without the page's chrome.
        let whole = convert(body_of(&html), &CHROME);
        if !whole.trim().is_empty() {
            md = whole;
        }
    }
    if title.trim().is_empty() {
        title = tag_text(&html, "title").or_else(|| meta(&html, "og:title")).unwrap_or_default();
    }
    if lang.is_none() {
        lang = html.to_ascii_lowercase().find("<html").and_then(|s| {
            let tag = &html[s..s + html[s..].find('>')?];
            let i = tag.to_ascii_lowercase().find("lang=")? + 5;
            let v: String = tag[i..].trim_start_matches(['"', '\'']).chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            (!v.is_empty()).then_some(v)
        });
    }
    let (md, images) = clean_markdown(&md, url);
    let markdown = collapse_blank(&md);
    let site = url.host_str().unwrap_or("").trim_start_matches("www.").to_string();
    Article {
        url: url.to_string(),
        site,
        title: title.split_whitespace().collect::<Vec<_>>().join(" "),
        byline,
        published,
        lang,
        words: markdown.split_whitespace().count(),
        markdown,
        images,
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    const BLOG: &str = r#"<!doctype html><html lang="es"><head><title>Mi blog | Sitio</title></head><body>
<header><nav><a href="/">Inicio</a> <a href="/contacto">MENUSUPERIOR</a></nav></header>
<div class="sidebar"><aside>BARRALATERAL anuncios <a href="javascript:void(0)">Compra ya</a></aside></div>
<article><h1>Cómo cocer un huevo</h1><p class="byline">Por Ana Pérez</p>
<p>Un huevo duro necesita unos diez minutos en agua hirviendo. Es importante contar el tiempo desde que el agua hierve de nuevo, y enfriarlo después en agua con hielo para detener la cocción.</p>
<p>Segundo párrafo con <a href="/recetas/huevo">un enlace relativo</a> y <strong>negrita</strong>. Más texto para que el algoritmo tenga suficiente contenido que analizar sin dudas.</p>
<img src="/img/huevo.jpg" alt="Un huevo"><img src="https://t.example/p.gif" width="1" height="1">
<ul><li>Agua</li><li>Huevo</li><li>Sal</li></ul>
<blockquote><p>Cita famosa sobre huevos y su cocción perfecta.</p></blockquote>
<p>Tercer párrafo largo para asegurar que readability lo considera contenido real del artículo y no ruido, con frases completas, comas, y bastante longitud total.</p>
</article>
<footer>PIEDEPAGINA derechos reservados</footer><script>var x = "SCRIPTTEXT";</script></body></html>"#;

    #[test]
    fn blog() {
        let a = extract(BLOG, &u("https://www.example.com/blog/huevo"));
        assert_eq!(a.site, "example.com");
        assert!(a.title.contains("huevo") || a.title.contains("blog"), "{}", a.title);
        for gone in ["MENUSUPERIOR", "BARRALATERAL", "PIEDEPAGINA", "SCRIPTTEXT", "javascript:", "t.example"] {
            assert!(!a.markdown.contains(gone), "{gone} in {}", a.markdown);
        }
        assert!(a.markdown.contains("diez minutos"));
        assert!(a.markdown.contains("](https://www.example.com/recetas/huevo)"), "{}", a.markdown);
        assert!(a.markdown.contains("**negrita**"));
        assert!(a.markdown.contains("*   Agua"), "{}", a.markdown);
        assert!(a.markdown.contains("> Cita"), "{}", a.markdown);
        assert_eq!(a.images, vec!["https://www.example.com/img/huevo.jpg".to_string()]);
        assert!(a.removed >= 3 && a.words > 40);
        assert!(!a.markdown.contains("\n\n\n"));
    }

    #[test]
    fn table_and_code() {
        let html = r#"<html><head><title>Docs</title></head><body><nav>NAVEGACION</nav><main><h1>Uso</h1>
<p>Esta página explica cómo usar la herramienta con ejemplos completos y una tabla de opciones disponibles para el usuario final.</p>
<pre><code class="language-rust">fn main() {
    println!("hola");
}</code></pre>
<table><thead><tr><th>Opción</th><th>Valor</th></tr></thead><tbody><tr><td>a</td><td>1</td></tr><tr><td>b</td><td>2</td></tr></tbody></table>
<p>Fin del documento con algo más de texto para tener un cuerpo suficiente que el extractor trate como contenido principal.</p></main></body></html>"#;
        let a = extract(html, &u("https://docs.example.org/x"));
        assert!(!a.markdown.contains("NAVEGACION"), "{}", a.markdown);
        assert!(a.markdown.contains("```rust"), "{}", a.markdown);
        assert!(a.markdown.contains("println!(\"hola\");"));
        assert!(a.markdown.contains("| Opción | Valor |"), "{}", a.markdown);
        assert!(a.markdown.contains("| a ") && a.markdown.contains("| 1 "), "{}", a.markdown);
    }

    #[test]
    fn fallback_and_title() {
        let a = extract("<html><head><meta property=\"og:title\" content=\"Corto\"></head><body><nav>NAV</nav><p>Poco texto.</p><footer>PIE</footer></body></html>", &u("https://a.test/"));
        assert_eq!(a.title, "Corto");
        assert!(a.markdown.contains("Poco texto") && !a.markdown.contains("NAV") && !a.markdown.contains("PIE"), "{}", a.markdown);
    }

    #[test]
    fn links_clean() {
        let (m, imgs) = clean_markdown("a [x](javascript:alert(1)) b [y](../p?q=(1)) ![i](data:image/png;base64,AAA) ![j](a.png \"t\")", &u("https://h.test/d/e/f"));
        assert_eq!(m, "a x b [y](<https://h.test/d/p?q=(1)>)  ![j](https://h.test/d/e/a.png \"t\")", "{m}");
        assert_eq!(imgs, vec!["https://h.test/d/e/a.png"]);
    }
}
