//! A page as one self-contained HTML file: light paper for reading and printing, Folio's type
//! (serif titles, sans body), pictures inlined as `data:` URIs, other files linked in `adjuntos/`.
//! Remote pictures are not fetched: they stay as links.

use std::borrow::Cow;

use folio_i18n::tr;
use folio_core::{Block, parse_inline};
use serde_json::Value;

use crate::export::PageLinks;
use crate::mdout::Links;
use crate::names::encode_path;

const CSS: &str = r#"
:root{--ink:#1b1e18;--muted:#5f6459;--faint:#8b8e84;--rule:#dcdad0;--accent:#546a28;--paper:#fbfaf6;--soft:#f0eee6}
*{box-sizing:border-box}
body{margin:0;background:var(--paper);color:var(--ink);font:16px/1.65 Inter,"Segoe UI",system-ui,-apple-system,"Helvetica Neue",Arial,sans-serif;-webkit-font-smoothing:antialiased}
main{max-width:46rem;margin:0 auto;padding:3.5rem 1.5rem 5rem}
h1.title{font:600 2.4rem/1.2 "Source Serif 4","Source Serif Pro",Georgia,"Times New Roman",serif;margin:0 0 1.6rem;letter-spacing:-.01em}
h1,h2,h3{font-family:"Source Serif 4","Source Serif Pro",Georgia,serif;font-weight:600;line-height:1.3;margin:1.6em 0 .4em}
h1{font-size:1.75rem}h2{font-size:1.4rem}h3{font-size:1.15rem}
p{margin:.35em 0}
.li{display:flex;gap:.55em;margin:.2em 0}.li>.m{flex:none;min-width:1.1em;color:var(--muted);text-align:right}
.done{color:var(--faint);text-decoration:line-through}
blockquote{margin:.6em 0;padding:.1em 0 .1em 1em;border-left:3px solid var(--rule);color:var(--muted)}
.callout{display:flex;gap:.7em;margin:.7em 0;padding:.8em 1em;background:var(--soft);border-radius:8px}
pre{background:#f3f2ec;border:1px solid var(--rule);border-radius:8px;padding:.8em 1em;overflow:auto;font:13.5px/1.5 "JetBrains Mono",Consolas,"SF Mono",Menlo,monospace;white-space:pre-wrap}
code{font:.9em "JetBrains Mono",Consolas,"SF Mono",Menlo,monospace;background:#efede5;border-radius:4px;padding:.05em .3em}
pre code{background:none;padding:0}
hr{border:0;border-top:1px solid var(--rule);margin:1.4em 0}
table{border-collapse:collapse;margin:.8em 0;width:100%}td,th{border:1px solid var(--rule);padding:.4em .6em;text-align:left;vertical-align:top}th{background:var(--soft);font-weight:600}
img{max-width:100%;border-radius:6px;display:block;margin:.6em 0}
figcaption{color:var(--muted);font-size:.9em;margin-top:-.2em}
a{color:var(--accent)}a.mention{text-decoration:none;border-bottom:1px solid var(--rule)}
.card{display:block;margin:.6em 0;padding:.7em 1em;border:1px solid var(--rule);border-radius:8px;text-decoration:none;color:var(--ink)}
.card small{display:block;color:var(--faint)}
.meta{color:var(--muted);font-size:.9em}
.note{color:var(--faint);font-style:italic}
.speaker{font-weight:600}
.d1{margin-left:1.6em}.d2{margin-left:3.2em}.d3{margin-left:4.8em}.d4{margin-left:6.4em}.d5{margin-left:8em}.d6{margin-left:9.6em}.d7{margin-left:11.2em}.d8{margin-left:12.8em}
mark{color:inherit;border-radius:3px;padding:0 .1em}.hl-yellow{background:#fff3a3}.hl-green{background:#bbfabb}.hl-pink{background:#ffb8eb}.hl-blue{background:#adccff}.hl-orange{background:#ffb86c}.hl-gray{background:#cacfd9}.hl-brown{background:#d8b89a}.hl-purple{background:#d2b3ff}.hl-red{background:#ff9fb8}
.ink-gray{color:#66645f}.ink-brown{color:#87573f}.ink-orange{color:#a04d08}.ink-yellow{color:#7f5c0a}.ink-green{color:#356f4a}.ink-blue{color:#256893}.ink-purple{color:#7c4f9d}.ink-pink{color:#a83a74}.ink-red{color:#b63430}
figure{margin:0}figure.canvas{margin:.6em 0}figure.canvas svg{max-width:100%;height:auto;border:1px solid #e3e6e1;border-radius:8px}
.drawn{margin:.8em 0;text-align:center}.drawn img{max-width:100%;height:auto;display:inline;margin:0}
.cols{display:flex;gap:1.5em;align-items:flex-start}.col{flex:1;min-width:0}.w1{flex:1}.w2{flex:2}.w3{flex:3}.w4{flex:4}.w5{flex:5}.w6{flex:6}.w7{flex:7}.w8{flex:8}.w9{flex:9}.w10{flex:10}.w11{flex:11}.w12{flex:12}@media(max-width:600px){.cols{display:block}}
.cards{display:grid;grid-template-columns:repeat(auto-fill,minmax(210px,1fr));gap:12px;margin:.8em 0}.cards.small{grid-template-columns:repeat(auto-fill,minmax(150px,1fr))}.cards.large{grid-template-columns:repeat(auto-fill,minmax(300px,1fr))}.item{border:1px solid var(--rule);border-radius:8px;overflow:hidden;font-size:.9em}.item p{margin:.35em .8em}.item img{width:100%;height:130px;object-fit:cover;margin:0;border-radius:0}.small .item img{height:90px}.large .item img{height:200px}.whole .item img{object-fit:contain}
.template{border:1px dashed #b9b6a8;border-radius:8px;padding:.6em 1em;margin:.6em 0}
@media print{body{background:#fff}main{padding:0}a{color:var(--ink)}}
"#;

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub(crate) fn safe_href(u: &str) -> bool {
    let l = u.trim().to_ascii_lowercase();
    !(l.starts_with("javascript:") || l.starts_with("data:") || l.starts_with("vbscript:") || l.starts_with("file:"))
}

/// Inline text to HTML; links to exported pages become relative links, others stay or turn plain.
fn inline(text: &str, links: &mut PageLinks) -> String {
    let mut o = String::new();
    for sp in parse_inline(text) {
        let mut t = esc(&sp.text).replace('\n', "<br>");
        if sp.marks.code {
            t = format!("<code>{t}</code>");
        }
        if sp.marks.bold {
            t = format!("<strong>{t}</strong>");
        }
        if sp.marks.italic {
            t = format!("<em>{t}</em>");
        }
        if sp.marks.strike {
            t = format!("<s>{t}</s>");
        }
        if sp.marks.underline {
            t = format!("<u>{t}</u>");
        }
        if let Some(i) = sp.marks.ink {
            t = format!("<span class=\"ink-{}\">{t}</span>", i.id());
        }
        if let Some(h) = sp.marks.highlight {
            t = format!("<mark class=\"hl-{}\">{t}</mark>", h.id());
        }
        if let Some(u) = &sp.link {
            let href = if let Some(rest) = u.strip_prefix("folio://open/") {
                let (id, frag) = rest.split_once('#').unwrap_or((rest, ""));
                let frag = (!frag.is_empty()).then(|| links.block_fragment(&crate::names::decode_percent(frag))).flatten();
                links.page(&crate::names::decode_percent(id)).map(|p| (encode_path(&p) + &frag.map(|f| format!("#{}", encode_path(&f))).unwrap_or_default(), true))
            } else if u.starts_with("attachments/") {
                links.asset(u).map(|p| (encode_path(&p), false))
            } else if links.outside(u) {
                Some((u.clone(), false))
            } else {
                None
            };
            if let Some((h, mention)) = href {
                t = format!("<a href=\"{}\"{}>{t}</a>", esc(&h), if mention { " class=\"mention\"" } else { "" });
            }
        }
        o.push_str(&t);
    }
    o
}

fn mime(b: &[u8]) -> Option<&'static str> {
    Some(if b.starts_with(b"\x89PNG") {
        "image/png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.starts_with(b"GIF8") {
        "image/gif"
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "image/webp"
    } else if b.starts_with(b"BM") {
        "image/bmp"
    } else {
        return None;
    })
}

fn s<'a>(b: &'a Block, k: &str) -> &'a str {
    b.extra.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

fn picture_src(addr: &str, links: &mut PageLinks) -> Option<String> {
    let bytes = links.image_bytes(addr)?;
    Some(links.picture(Some(addr), mime(&bytes)?, bytes))
}

/// A picture of the notebook on its own, if there is one there.
pub(crate) fn picture_tag(addr: &str, links: &mut PageLinks) -> Option<String> {
    picture_src(addr, links).map(|src| format!("<img alt=\"\" src=\"{src}\">"))
}

fn image(b: &Block, links: &mut PageLinks) -> String {
    let url = s(b, "url").to_string();
    let (addr, cap) = if !url.is_empty() && !(b.text.starts_with("http") || b.text.starts_with("attachments/")) { (url, b.text.clone()) } else { (b.text.trim().to_string(), String::new()) };
    let cap_html = if cap.trim().is_empty() { String::new() } else { format!("<figcaption>{}</figcaption>", esc(&cap)) };
    if addr.starts_with("http://") || addr.starts_with("https://") {
        return format!("<p><a href=\"{}\">{}</a></p>{cap_html}", esc(&addr), esc(&tr!("store-export-image-link", address = addr.as_str())));
    }
    match picture_src(&addr, links) {
        Some(src) => {
            format!("<figure><img alt=\"{}\" src=\"{src}\">{cap_html}</figure>", esc(&cap))
        }
        None => format!("<p class=\"note\">{}</p>", esc(&tr!("store-export-image-missing", address = addr.as_str()))),
    }
}

fn task(b: &Block, links: &mut PageLinks) -> String {
    let m: serde_json::Map<String, Value> = serde_json::from_str(&b.text).ok().and_then(|v: Value| v.as_object().cloned()).unwrap_or_default();
    let g = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let done = g("status") == "done";
    let mut meta = Vec::new();
    if !g("dueDate").is_empty() {
        meta.push(tr!("store-export-task-due", date = g("dueDate")));
    }
    if !g("priority").is_empty() {
        meta.push(tr!("store-export-task-priority", level = g("priority").as_str(), other = g("priority").as_str()));
    }
    if g("status") == "in_progress" {
        meta.push(tr!("store-export-task-in-progress"));
    }
    let title = if g("title").trim().is_empty() { tr!("store-export-task-untitled") } else { g("title") };
    format!(
        "<div class=\"li\"><span class=\"m\">{}</span><span><span{}>{}</span> <span class=\"meta\">{}</span></span></div>",
        if done { "☑" } else { "☐" },
        if done { " class=\"done\"" } else { "" },
        inline(&title, links),
        esc(&meta.join(" · "))
    )
}

/// A drive block: the folders as nested lists, each file linked to its exported copy.
fn drive(b: &Block, links: &mut PageLinks) -> String {
    use crate::drive::{Node, size_label, tree};
    fn list(nodes: &[Node], links: &mut PageLinks) -> String {
        let mut h = String::from("<ul>");
        for n in nodes {
            match n {
                Node::Folder { name, children } => h.push_str(&format!("<li>📁 <strong>{}</strong>{}</li>", esc(name), list(children, links))),
                Node::File { name, url, size } => {
                    let sz = size.map(|s| format!(" <small>({})</small>", size_label(s))).unwrap_or_default();
                    match links.asset(url) {
                        Some(p) => h.push_str(&format!("<li><a href=\"{}\">{}</a>{sz}</li>", esc(&encode_path(&p)), esc(name))),
                        None if links.outside(url) => h.push_str(&format!("<li><a href=\"{}\">{}</a>{sz}</li>", esc(url), esc(name))),
                        None => h.push_str(&format!("<li>{}{sz}</li>", esc(name))),
                    }
                }
            }
        }
        h.push_str("</ul>");
        h
    }
    match tree(&b.text) {
        Some(nodes) if nodes.is_empty() => format!("<p class=\"note\">{}</p>", esc(&tr!("store-export-drive-empty"))),
        Some(nodes) => format!("<div class=\"card\"><strong>{}</strong>{}</div>", esc(&tr!("store-export-drive-title")), list(&nodes, links)),
        None => format!("<pre><code>{}</code></pre>", esc(&b.text)),
    }
}

/// The whole HTML document of one page.
pub fn page(title: &str, emoji: Option<&str>, blocks: &[Block], links: &mut PageLinks) -> String {
    let body = blocks_html(blocks, links);
    let heading = match folio_core::icon::text(emoji) {
        Some(e) if !e.is_empty() => format!("{} {}", esc(e), esc(title)),
        _ => esc(title),
    };
    let lang = folio_i18n::lang().code();
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"generator\" content=\"Folio\">\n<title>{}</title>\n<style>{CSS}</style>\n</head>\n<body>\n<main>\n<h1 class=\"title\">{heading}</h1>\n{body}</main>\n</body>\n</html>\n",
        esc(title)
    )
}

/// Columns side by side, each with its blocks; a template button as a button-like label over its
/// blocks (what pressing it inserts).
fn composite_html(b: &Block, links: &mut PageLinks) -> String {
    use crate::composite::{self, Columns, Template};
    if b.kind == composite::COLUMNS {
        let c = Columns::load(&b.text, &mut String::new);
        let mut h = String::from("<div class=\"cols\">");
        // In twelfths: a published page takes no styles of its own.
        for (col, share) in c.columns.iter().zip(c.shares()) {
            h.push_str(&format!("<div class=\"col w{}\">\n{}</div>", ((share * 12.).round() as u32).clamp(1, 12), blocks_html(&col.blocks, links)));
        }
        h.push_str("</div>");
        return h;
    }
    let t = Template::load(&b.text);
    format!(
        "<div class=\"template\"><p class=\"note\"><strong>{}</strong> · {}</p>\n{}</div>",
        esc(t.shown_label()),
        esc(&tr!("store-export-template-button")),
        blocks_html(&t.blocks, links)
    )
}

/// The HTML of a list of blocks (a page body, a column).
pub(crate) fn blocks_html(blocks: &[Block], links: &mut PageLinks) -> String {
    crate::table::meet(links.store, blocks);
    let mut body = String::new();
    let mut counters: Vec<u32> = Vec::new();
    // A database is its name and its tables; a chart or a gallery, its name and what is drawn of it.
    // What is under a callout is written inside of it.
    let mut held: Vec<(usize, String)> = Vec::new();
    let mut skip = 0;
    let mut top: Vec<(usize, &Block)> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if i < skip {
            continue;
        }
        top.push((i, b));
        let kids: Vec<Block> = if b.kind == "callout" { blocks[i + 1..].iter().take_while(|k| k.depth > b.depth).map(|k| Block { depth: k.depth - b.depth - 1, ..k.clone() }).collect() } else { Vec::new() };
        if !kids.is_empty() {
            skip = i + 1 + kids.len();
            held.push((i, blocks_html(&kids, links)));
        }
    }
    let shown = top.into_iter().flat_map(|(i, b)| -> Vec<(Cow<Block>, Option<String>)> {
        if let Some((_, h)) = held.iter().find(|(at, _)| *at == i) {
            return vec![(Cow::Borrowed(b), Some(h.clone()))];
        }
        if let Some(rows) = crate::panel::rows(b) {
            let mut h = String::new();
            for r in &rows {
                h.push_str("<div class=\"cols\">");
                for (wide, b) in r {
                    h.push_str(&format!("<div class=\"col w{wide}\">\n{}</div>", blocks_html(std::slice::from_ref(b), links)));
                }
                h.push_str("</div>\n");
            }
            let mut out: Vec<(Cow<Block>, Option<String>)> = crate::table::database_as_blocks(b, false).unwrap_or_default().into_iter().map(|b| (Cow::Owned(b), None)).collect();
            out.push((Cow::Borrowed(b), Some(h)));
            return out;
        }
        let whole = b.kind != "database" || crate::chart::is_chart(b);
        let cards = if whole { None } else { crate::cards::html(b, links) };
        let drawn = whole || cards.is_some();
        let mut out: Vec<(Cow<Block>, Option<String>)> = crate::table::database_as_blocks(b, !drawn).unwrap_or_default().into_iter().map(|b| (Cow::Owned(b), None)).collect();
        if drawn || out.is_empty() {
            out.push((Cow::Borrowed(b), cards));
        }
        out
    });
    for (b, cards) in shown.collect::<Vec<_>>() {
        let b = &*b;
        let as_chart = crate::chart::drawn(b, (680. * crate::panel::share(b).unwrap_or(1.)).max(200.));
        let d = b.depth as usize;
        counters.resize(counters.len().max(d + 1), 0);
        counters.truncate(d + 1);
        if b.kind == "numbered" {
            counters[d] += 1;
        } else {
            counters[d] = 0;
        }
        let deep = if d > 0 { format!("d{}", d.min(8)) } else { String::new() };
        // (With a class of its own already, both go in one attribute.)
        let and = |c: &str| if d > 0 { format!("{c} {deep}") } else { c.to_string() };
        let indent = if d > 0 { format!(" class=\"{deep}\"") } else { String::new() };
        let t = |links: &mut PageLinks| inline(&b.text, links);
        let drawn = if crate::formula::is_drawn(&b.kind) { crate::formula::svg(&b.kind, &b.text, 19.4) } else { None };
        let html = match b.kind.as_str() {
            "paragraph" | "text" => format!("<p{indent}>{}</p>", t(links)),
            "h1" | "h2" | "h3" => format!("<{k}{indent}>{}</{k}>", t(links), k = b.kind),
            "bullet" | "bulleted" | "toggle" => format!("<div class=\"{}\"><span class=\"m\">{}</span><span>{}</span></div>", and("li"), if b.kind == "toggle" { "▸" } else { "•" }, t(links)),
            "numbered" => format!("<div class=\"{}\"><span class=\"m\">{}.</span><span>{}</span></div>", and("li"), counters[d], t(links)),
            "todo" | "checkbox" => {
                let done = b.checked == Some(true);
                format!("<div class=\"{}\"><span class=\"m\">{}</span><span{}>{}</span></div>", and("li"), if done { "☑" } else { "☐" }, if done { " class=\"done\"" } else { "" }, t(links))
            }
            "quote" => format!("<blockquote{indent}>{}</blockquote>", t(links)),
            "callout" => format!("<div class=\"{}\"><span>{}</span><div>{}</div></div>", and("callout"), esc(folio_core::icon::text(Some(s(b, "icon"))).unwrap_or("💡")), match cards {
                Some(inside) => format!("<p>{}</p>\n{inside}", t(links)),
                None => t(links),
            }),
            "divider" => "<hr>".into(),
            "code" => format!("<pre{indent}><code>{}</code></pre>", esc(&b.text)),
            _ if cards.is_some() => cards.unwrap_or_default(),
            _ if as_chart.is_some() => {
                let Some(c) = as_chart else { continue };
                let src = links.picture(None, "image/svg+xml", c.svg.into());
                format!("<div class=\"{}\"><img width=\"{:.0}\" height=\"{:.0}\" alt=\"{}\" src=\"{src}\"></div>", and("chart drawn"), c.width, c.height, esc(&c.alt))
            }
            // Drawn as SVG in an <img> (nothing in it can run); the source is the alternative text.
            k if drawn.is_some() => {
                let (svg, w, h) = drawn.unwrap_or_default();
                let src = links.picture(None, "image/svg+xml", svg.into());
                format!("<div class=\"{}\"><img width=\"{w:.0}\" height=\"{h:.0}\" alt=\"{}\" src=\"{src}\"></div>", and(&format!("{k} drawn")), esc(&b.text))
            }
            "table" => {
                let rows = crate::table::parse(&b.text);
                let mut h = format!("<table{indent}>");
                for (i, r) in rows.iter().enumerate() {
                    h.push_str("<tr>");
                    for c in r {
                        let tag = if i == 0 { "th" } else { "td" };
                        h.push_str(&format!("<{tag}>{}</{tag}>", inline(c, links)));
                    }
                    h.push_str("</tr>");
                }
                h.push_str("</table>");
                h
            }
            "image" => image(b, links),
            "canvas" => crate::canvas::html(&b.text, links),
            "file" | "audio" | "video" => {
                let url = s(b, "url").to_string();
                let name = if b.text.trim().is_empty() { url.rsplit('/').next().unwrap_or("archivo").to_string() } else { b.text.trim().to_string() };
                match links.asset(&url) {
                    Some(p) => format!("<a class=\"card\" href=\"{}\">📎 {}</a>", esc(&encode_path(&p)), esc(&name)),
                    None => format!("<p class=\"note\">📎 {}</p>", esc(&name)),
                }
            }
            "bookmark" | "embed" => {
                let url = s(b, "url");
                let title = if b.text.trim().is_empty() { url } else { b.text.trim() };
                if links.outside(url) && !url.is_empty() {
                    format!("<a class=\"card\" href=\"{}\">{}<small>{}</small></a>", esc(url), esc(title), esc(url))
                } else {
                    format!("<p>{}</p>", esc(title))
                }
            }
            "task" => task(b, links),
            "drive" => drive(b, links),
            "kanban" => format!("<p class=\"note\">{}</p>", esc(&tr!("store-export-kanban-note"))),
            "column_list" | "template_button" => composite_html(b, links),
            "meeting_note" => {
                let mut h = format!("<h3>{}</h3>", esc(&if s(b, "meetingNoteTitle").is_empty() { tr!("store-export-meeting") } else { tr!("store-export-meeting-titled", title = s(b, "meetingNoteTitle")) }));
                if let Some(n) = b.extra.get("meetingNoteSummary").and_then(|v| v.get("narrative")).and_then(Value::as_str).filter(|n| !n.trim().is_empty()) {
                    h.push_str(&format!("<p>{}</p>", esc(n)));
                }
                // What people said is not published with the page: only what was written about it.
                let said = if links.on_web() { "" } else { b.text.as_str() };
                for line in said.lines().filter(|l| !l.trim().is_empty()) {
                    h.push_str(&match line.split_once(": ") {
                        Some((who, said)) if who.len() <= 60 => format!("<p><span class=\"speaker\">{}:</span> {}</p>", esc(who), esc(said)),
                        _ => format!("<p>{}</p>", esc(line)),
                    });
                }
                h
            }
            "toc" | "breadcrumb" => continue,
            // Inside a column; the others were replaced by what they show.
            "pageEmbed" => continue,
            other if !b.text.trim().is_empty() => format!("<pre{indent} title=\"{}\"><code>{}</code></pre>", esc(other), esc(&b.text)),
            _ => continue,
        };
        {
            // The block a link elsewhere points at: an anchor to land on (`page.html#<block id>`).
            if !b.id.is_empty() && links.embedded_block(&b.id) {
                body.push_str(&format!("<a id=\"{}\"></a>", esc(&b.id)));
            }
        }
        body.push_str(&html);
        body.push('\n');
    }
    body
}
