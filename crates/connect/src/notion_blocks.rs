//! What a page's Markdown does not say (`<unknown …/>`, files without an address, blocks made to measure), asked for
//! block by block and written as the Markdown of Notion that `folio_interop::notion_text` reads.
//! <https://developers.notion.com/reference/block>
//!
//! Nothing here can fail a page: what Notion does not give stays as it came, saying what it is.

use std::collections::HashSet;

use folio_interop::notion_api::{title_of, words};
use folio_interop::notion_text::{Tag, id_of, kept, mentions, name_in};
use serde_json::Value;

use super::{Copy, Got, dashed, hex, put_in};

/// Blocks looked into in one page, at most.
const MOST: usize = 300;
/// One inside another.
const DEEPEST: usize = 8;
const MEDIA: [&str; 5] = ["image", "file", "pdf", "video", "audio"];

/// Text as Markdown that says just that.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push_str("<br />"),
            c if c.is_ascii_punctuation() => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out
}

fn attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', " ")
}

/// ` name="value"`, or nothing.
fn with(name: &str, value: &str) -> String {
    if value.is_empty() { String::new() } else { format!(" {name}=\"{}\"", attr(value)) }
}

fn color(o: &Value) -> String {
    match o["color"].as_str().unwrap_or("default") {
        "default" => String::new(),
        c => with("color", &c.replace("_background", "_bg")),
    }
}

fn address(id: &str) -> String {
    format!("https://www.notion.so/{id}")
}

/// The letters of a block.
fn rich(v: &Value) -> String {
    let mut out = String::new();
    for t in v.as_array().into_iter().flatten() {
        let text = t["plain_text"].as_str().unwrap_or("");
        let a = &t["annotations"];
        let on = |k: &str| a[k] == true;
        let m = &t["mention"];
        let mut s = match (t["type"].as_str().unwrap_or(""), m["type"].as_str().unwrap_or("")) {
            ("equation", _) => format!("${}$", t["equation"]["expression"].as_str().unwrap_or(text)),
            ("mention", "user") if hex(&m["user"]["id"]).is_some() => format!("<mention url=\"user://{}\">{}</mention>", hex(&m["user"]["id"]).unwrap_or_default(), plain(text)),
            ("mention", k @ ("page" | "database")) if hex(&m[k]["id"]).is_some() => format!("<mention url=\"{}\">{}</mention>", address(&hex(&m[k]["id"]).unwrap_or_default()), plain(text)),
            _ if text.is_empty() => continue,
            _ if on("code") => {
                let run = text.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1;
                let (fence, pad) = ("`".repeat(run), if run > 1 { " " } else { "" });
                format!("{fence}{pad}{}{pad}{fence}", text.replace('\n', " "))
            }
            _ => plain(text),
        };
        if let Some(u) = t["href"].as_str().filter(|u| t["type"] != "mention" && u.contains("://") && !u.contains(['<', '>', '\n'])) {
            s = format!("[{s}](<{u}>)");
        }
        for (k, tag) in [("bold", "b"), ("italic", "i"), ("strikethrough", "s"), ("underline", "u")] {
            if on(k) {
                s = format!("<{tag}>{s}</{tag}>");
            }
        }
        let c = color(a);
        out.push_str(&if c.is_empty() { s } else { format!("<span{c}>{s}</span>") });
    }
    out
}

/// A block with its text and, after a blank line, what is in it.
fn holds(name: &str, attrs: &str, text: &str, kids: &str) -> String {
    match (text.is_empty(), kids.is_empty()) {
        (true, true) => format!("<{name}{attrs} />"),
        (_, true) => format!("<{name}{attrs}>\n{text}\n</{name}>"),
        _ => format!("<{name}{attrs}>\n{text}\n\n{kids}\n</{name}>"),
    }
}

/// The address of a file object, of any of its kinds.
fn source(o: &Value) -> &str {
    ["file", "external"].iter().find_map(|k| o[*k]["url"].as_str()).or_else(|| o["url"].as_str()).unwrap_or("")
}

/// An address said anywhere in what Notion gives of a block it does not read.
fn any_address(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if s.starts_with("https://") && !s.contains(char::is_whitespace) => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(any_address),
        Value::Object(o) => o.values().find_map(any_address),
        _ => None,
    }
}

/// `tag` with another value for `name`.
fn put(tag: &Tag, name: &str, value: &str) -> String {
    let attrs: String = tag.attrs.iter().filter(|a| a.0 != name).map(|(k, v)| format!(" {k}=\"{}\"", attr(v))).collect();
    format!("<{}{}{attrs}{}>", tag.name, with(name, value), if tag.alone { " /" } else { "" })
}

impl Copy<'_> {
    /// The text of a page with all that can be had of what it leaves out.
    pub(super) fn resolved(&mut self, page: &str, mut text: String) -> Got<String> {
        let mut left = MOST;
        let mut media: Option<Vec<(String, String)>> = None;
        for (tag, whole) in mentions(&text).short {
            if left == 0 {
                break;
            }
            let url = tag.attr("url").unwrap_or("").to_string();
            // (the block, after `#`)
            let block = url.rsplit_once('#').and_then(|(_, b)| id_of(b)).or_else(|| id_of(&url));
            let new = match tag.name.as_str() {
                "unknown" => match block {
                    Some(b) => {
                        left -= 1;
                        let got = self.may(self.notion.get(self.run, &format!("/v1/blocks/{}", dashed(&b)), &[]))?;
                        let kind = tag.attr("alt").unwrap_or("");
                        match got {
                            Some(v) if v["type"].is_string() && v["type"] != "unsupported" => Some(self.block(&v, page, &mut left, 0)?),
                            got => {
                                let got = got.unwrap_or_default();
                                let kind = got["unsupported"]["block_type"].as_str().unwrap_or(kind);
                                Some(self.unread(kind, &b, &url, &got["unsupported"])?)
                            }
                        }
                    }
                    None => None,
                },
                "custom-block" => match block {
                    Some(b) => {
                        left -= 1;
                        let got = self.may(self.notion.get(self.run, &format!("/v1/blocks/{}", dashed(&b)), &[]))?;
                        got.and_then(|v| v["custom_block"]["title"].as_str().filter(|t| !t.is_empty()).map(|t| put(&tag, "title", t)))
                    }
                    None => None,
                },
                "synced-block" | "synced-block-reference" => match block {
                    Some(b) => {
                        left -= 1;
                        let inside = self.markdown(&format!("/v1/pages/{}", dashed(&b)))?.filter(|t| !t.trim().is_empty() && !t.contains(&whole));
                        inside.map(|t| if tag.alone { t } else { format!("{whole}\n\n{t}\n\n") })
                    }
                    None => None,
                },
                // A file without an address: the one its own page says, or the one of the block it is.
                _ => {
                    let mut found = None;
                    if let Some(b) = block {
                        left -= 1;
                        let got = self.may(self.notion.get(self.run, &format!("/v1/blocks/{}", dashed(&b)), &[]))?;
                        found = got.map(|v| source(&v[v["type"].as_str().unwrap_or("")]).to_string()).filter(|u| u.starts_with("http"));
                        if found.is_none() {
                            let own = self.markdown(&format!("/v1/pages/{}", dashed(&b)))?.unwrap_or_default();
                            found = mentions(&own).files.into_iter().find(|u| kept(u));
                        }
                    }
                    if found.is_none() {
                        if media.is_none() {
                            let mut all = Vec::new();
                            self.media(page, &mut left, 0, &mut all)?;
                            media = Some(all);
                        }
                        let all = media.as_deref().unwrap_or_default();
                        let said = tag.attr("source").unwrap_or("");
                        let name = name_in(said);
                        let id = said.split([':', '/', '?']).find_map(|p| Some(p.to_string()).filter(|p| p.len() >= 32 && id_of(p).is_some()));
                        let mut same = all.iter().filter(|m| m.0 == tag.name);
                        found = all
                            .iter()
                            .find(|m| id.as_ref().is_some_and(|i| m.1.contains(i.as_str())))
                            .or_else(|| all.iter().find(|m| !name.is_empty() && name_in(&m.1) == name))
                            // (the only one there is of that kind)
                            .or_else(|| same.next().filter(|_| same.next().is_none()))
                            .map(|m| m.1.clone());
                    }
                    found.map(|u| put(&tag, "source", &u))
                }
            };
            if let Some(new) = new {
                text = put_in(&text, &whole, &new);
            }
        }
        Ok(text)
    }

    /// A block that not even as a block is given: what is known of it.
    fn unread(&mut self, kind: &str, id: &str, url: &str, said: &Value) -> Got<String> {
        // A form is a way of seeing a table.
        if kind == "form" || kind.contains("view") || kind.contains("database") {
            let mut of = None;
            let db = self.may(self.notion.get(self.run, &format!("/v1/databases/{}", dashed(id)), &[]))?;
            if let Some(db) = db.filter(|d| hex(&d["id"]).is_some()) {
                of = Some((hex(&db["id"]).unwrap_or_default(), hex(&db["data_sources"][0]["id"]), title_of(&db)));
            } else if let Some(v) = self.may(self.notion.get(self.run, &format!("/v1/views/{}", dashed(id)), &[]))?
                && let Some(db) = hex(&v["parent"]["database_id"])
            {
                of = Some((db, hex(&v["data_source_id"]), v["name"].as_str().unwrap_or("").to_string()));
            }
            if let Some((db, ds, title)) = of {
                let ds = ds.map(|d| format!(" data-source-url=\"collection://{d}\"")).unwrap_or_default();
                return Ok(format!("<database url=\"{}\"{ds} inline=\"true\">{}</database>", address(&db), plain(&title)));
            }
        }
        // Something of another application: its address, if it says one.
        if let Some(u) = any_address(said) {
            return Ok(format!("<embed source=\"{}\"></embed>", attr(&u)));
        }
        Ok(format!("<unknown url=\"{}\"{} />", attr(url), with("alt", kind)))
    }

    /// What is right inside a block.
    fn kids(&mut self, id: &str, left: &mut usize) -> Got<Vec<Value>> {
        let mut all = Vec::new();
        if *left == 0 {
            return Ok(all);
        }
        *left -= 1;
        let got = self.notion.whole(self.run, "GET", &format!("/v1/blocks/{}/children", dashed(id)), &[], None, |v| {
            all.extend(v);
            Ok(())
        });
        self.may(got)?;
        Ok(all)
    }

    fn inner(&mut self, id: &str, page: &str, left: &mut usize, deep: usize) -> Got<String> {
        let mut out = Vec::new();
        for k in self.kids(id, left)? {
            out.push(self.block(&k, page, left, deep + 1)?);
        }
        out.retain(|t| !t.is_empty());
        Ok(out.join("\n\n"))
    }

    /// A block, with what it holds.
    fn block(&mut self, v: &Value, page: &str, left: &mut usize, deep: usize) -> Got<String> {
        let ty = v["type"].as_str().unwrap_or("");
        let o = &v[ty];
        let id = hex(&v["id"]).unwrap_or_default();
        let link = format!("{}#{id}", address(page));
        let text = rich(&o["rich_text"]);
        // (what these hold is asked for in its own way)
        let whole = matches!(ty, "column_list" | "tab" | "table" | "meeting_notes" | "transcription" | "child_page" | "child_database" | "unsupported");
        let kids = if v["has_children"] == true && !whole && deep < DEEPEST { self.inner(&id, page, left, deep)? } else { String::new() };
        let c = color(o);
        Ok(match ty {
            "paragraph" => holds("p", &c, &text, &kids),
            "heading_1" | "heading_2" | "heading_3" | "heading_4" => {
                let h = format!("h{}", &ty[8..]);
                match o["is_toggleable"] == true {
                    true => holds("toggle", &format!(" heading=\"{h}\"{c}"), &text, &kids),
                    false => holds(&h, &c, &text, ""),
                }
            }
            "bulleted_list_item" => format!("<ul>\n{}\n</ul>", holds("li", &c, &text, &kids)),
            "numbered_list_item" => format!("<ol>\n{}\n</ol>", holds("li", &c, &text, &kids)),
            "to_do" => holds("todo", &format!(" checked=\"{}\"{c}", o["checked"] == true), &text, &kids),
            "toggle" => holds("toggle", &c, &text, &kids),
            "quote" => holds("quote", &c, &text, &kids),
            "callout" => holds("callout", &format!("{}{c}", with("icon", o["icon"]["emoji"].as_str().unwrap_or(""))), &text, &kids),
            "template" => holds("template-button", "", &text, &kids),
            "code" => {
                let code = words(&o["rich_text"]);
                let fence = "`".repeat(code.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
                format!("{fence}{}\n{code}\n{fence}", o["language"].as_str().filter(|l| *l != "plain text").unwrap_or(""))
            }
            "equation" => format!("$$\n{}\n$$", o["expression"].as_str().unwrap_or("").trim()),
            "divider" => "---".into(),
            // The way to this page: Folio always shows it.
            "breadcrumb" => String::new(),
            "table_of_contents" => "<table-of-contents />".into(),
            "column_list" => {
                let mut columns = String::new();
                for k in self.kids(&id, left)? {
                    let ratio = k["column"]["width_ratio"].as_f64().map(|r| format!(" ratio=\"{}\"", (r * 1000.).round() / 10.)).unwrap_or_default();
                    let inside = if deep < DEEPEST { self.inner(&hex(&k["id"]).unwrap_or_default(), page, left, deep + 1)? } else { String::new() };
                    columns.push_str(&format!("<column{ratio}>\n{inside}\n</column>\n"));
                }
                format!("<columns>\n{columns}</columns>")
            }
            "tab" => {
                let mut tabs = String::new();
                for k in self.kids(&id, left)? {
                    let p = &k["paragraph"];
                    let inside = if deep < DEEPEST { self.inner(&hex(&k["id"]).unwrap_or_default(), page, left, deep + 1)? } else { String::new() };
                    tabs.push_str(&holds("tab", &with("icon", p["icon"]["emoji"].as_str().unwrap_or("")), &rich(&p["rich_text"]), &inside));
                    tabs.push('\n');
                }
                format!("<tabs>\n{tabs}</tabs>")
            }
            "table" => {
                let rows: String = self
                    .kids(&id, left)?
                    .iter()
                    .map(|r| format!("<tr>{}</tr>\n", r["table_row"]["cells"].as_array().into_iter().flatten().map(|c| format!("<td>{}</td>", rich(c))).collect::<String>()))
                    .collect();
                format!("<table>\n{rows}</table>")
            }
            "meeting_notes" | "transcription" => {
                let mut parts = String::new();
                for (k, part) in [("notes", "notes"), ("summary", "summary"), ("transcript", "transcript")] {
                    if let Some(b) = hex(&o["children"][format!("{k}_block_id")]).filter(|_| deep < DEEPEST) {
                        parts.push_str(&format!("<meeting-notes-section-{part}>\n\n{}\n</meeting-notes-section-{part}>\n", self.inner(&b, page, left, deep + 1)?));
                    }
                }
                format!("<meeting-notes>\n{}\n\n{parts}</meeting-notes>", rich(&o["title"]))
            }
            // (one that shows another brings its blocks as its own)
            "synced_block" if kids.is_empty() => format!("<synced-block url=\"{link}\"></synced-block>"),
            "synced_block" | "column" => kids,
            "child_page" => format!("<page url=\"{}\">{}</page>", address(&id), plain(o["title"].as_str().unwrap_or(""))),
            "child_database" => format!("<database url=\"{}\" inline=\"true\">{}</database>", address(&id), plain(o["title"].as_str().unwrap_or(""))),
            "link_to_page" => match hex(&o["page_id"]).or_else(|| hex(&o["database_id"])) {
                Some(to) => format!("<p>\n<mention url=\"{}\" />\n</p>", address(&to)),
                None => format!("<unknown url=\"{link}\" alt=\"{ty}\" />"),
            },
            "bookmark" | "embed" | "link_preview" if o["url"].is_string() => {
                let tag = if ty == "embed" { "embed" } else { "bookmark" };
                format!("<{tag}{}>{}</{tag}>", with("source", o["url"].as_str().unwrap_or("")), rich(&o["caption"]))
            }
            t if MEDIA.contains(&t) => {
                let caption = rich(&o["caption"]);
                let name = if caption.is_empty() && t != "image" { plain(o["name"].as_str().unwrap_or("")) } else { caption };
                format!("<{t}{}>{name}</{t}>", with("source", source(o)))
            }
            "custom_block" | "custom_page" => format!("<custom-block url=\"{link}\"{} />", with("title", o["title"].as_str().unwrap_or(""))),
            "unsupported" => self.unread(o["block_type"].as_str().unwrap_or(""), &id, &link, o)?,
            // One added later: its words, if it has them as the others do.
            _ if !text.is_empty() || !kids.is_empty() => holds("p", "", &text, &kids),
            _ => format!("<unknown url=\"{link}\"{} />", with("alt", ty)),
        })
    }

    /// The files of a page, as its blocks say them: their kind and their address.
    fn media(&mut self, id: &str, left: &mut usize, deep: usize, out: &mut Vec<(String, String)>) -> Got<()> {
        let mut seen: HashSet<String> = HashSet::new();
        for k in self.kids(id, left)? {
            let ty = k["type"].as_str().unwrap_or("");
            let url = source(&k[ty]);
            if MEDIA.contains(&ty) && url.starts_with("http") {
                out.push((ty.to_string(), url.to_string()));
            }
            if let Some(i) = hex(&k["id"]).filter(|i| k["has_children"] == true && deep < DEEPEST && !matches!(ty, "child_page" | "child_database") && seen.insert(i.clone())) {
                self.media(&i, left, deep + 1, out)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn letters_say_just_what_they_said() {
        let t = json!([
            {"type": "text", "plain_text": "1. *no* <p>\n", "annotations": {}},
            {"type": "text", "plain_text": "web", "href": "https://a.es/(x)", "annotations": {"bold": true, "color": "red_background"}},
            {"type": "text", "plain_text": "a`b", "annotations": {"code": true}},
            {"type": "mention", "plain_text": "@Ana", "annotations": {}, "mention": {"type": "user", "user": {"id": "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeee1"}}},
        ]);
        assert_eq!(rich(&t), "1\\. \\*no\\* \\<p\\><br /><span color=\"red_bg\"><b>[web](<https://a.es/(x)>)</b></span>`` a`b ``<mention url=\"user://eeeeeeeeeeeeeeeeeeeeeeeeeeeeeee1\">\\@Ana</mention>");
        assert_eq!(any_address(&json!({"block_type": "figma", "x": [{"url": "https://figma.com/f"}]})).as_deref(), Some("https://figma.com/f"));
        assert_eq!(any_address(&json!({"block_type": "figma"})), None);
    }
}
