//! Obsidian vaults: what the generic Markdown importer cannot know about them.
//!
//! * `.obsidian/app.json` (attachment folder), `templates.json` and `daily-notes.json` (folders to
//!   mark in the summary): [`Vault::read`].
//! * A pass over each note's text before it is parsed ([`preprocess`]): `%%comments%%` go,
//!   inline `#tags` are collected (`==highlights==` are read by the Markdown importer) and `^block-ids` become a
//!   sentinel that [`strip_anchors`] turns into "block N of this page" after parsing.
//! * `![[Note#Heading]]` / `![[Note#^id]]` split into their parts ([`split_ref`]).
//! * Front-matter values as the text the Notion property schema reads ([`fm_props`]).
//!
//! Syntax from Obsidian's help: <https://obsidian.md/help/Linking+notes+and+files/Internal+links>
//! (block ids: a space, `^` and letters, digits or dashes at the end of the block; on a line of its
//! own after a list, quote or table), <https://obsidian.md/help/Editing+and+formatting/Tags> (letters,
//! digits, `_`, `-`, `/`; at least one non-digit), <https://obsidian.md/help/Editing+and+formatting/Properties>
//! (text, list, number, checkbox, date `YYYY-MM-DD`, date and time `YYYY-MM-DDTHH:MM:SS`) and
//! <https://obsidian.md/help/Editing+and+formatting/Basic+formatting+syntax> (`==highlight==`, `%%comment%%`).

use std::path::Path;

use folio_core::Block;
use serde_json::{Map, Value};

pub(crate) const SENT_OPEN: char = '\u{E000}';
pub(crate) const SENT_CLOSE: char = '\u{E001}';

#[derive(Debug, Clone, Default)]
pub(crate) struct Vault {
    /// `attachmentFolderPath` of `app.json`: `/` (root), `./` or `./sub` (next to the note), or a vault folder.
    pub attachment_folder: Option<String>,
    pub templates: Option<String>,
    pub daily: Option<String>,
}

impl Vault {
    pub(crate) fn read(dot_obsidian: &Path, max: u64) -> Vault {
        let get = |file: &str, key: &str| -> Option<String> {
            let bytes = crate::zipx::read_limited(&dot_obsidian.join(file), max.min(1 << 20)).ok()?;
            let v: Value = serde_json::from_slice(&bytes).ok()?;
            v.get(key)?.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        };
        Vault { attachment_folder: get("app.json", "attachmentFolderPath"), templates: get("templates.json", "folder"), daily: get("daily-notes.json", "folder") }
    }

    /// Folders (vault-relative parts) where a note in `note_dir` keeps its attachments, best first.
    pub(crate) fn attachment_dirs(&self, note_dir: &[String]) -> Vec<Vec<String>> {
        let split = |p: &str| p.split(['/', '\\']).filter(|c| !c.is_empty() && *c != ".").map(str::to_string).collect::<Vec<_>>();
        match self.attachment_folder.as_deref() {
            None | Some("/") => vec![Vec::new()],
            Some(p) if p.starts_with("./") || p == "." => {
                let mut d = note_dir.to_vec();
                d.extend(split(p));
                vec![d]
            }
            Some(p) => vec![split(p)],
        }
    }
}

pub(crate) struct Pre {
    pub text: String,
    pub tags: Vec<String>,
    pub comments: usize,
}

/// Text outside and inside inline code (`a `b` c` → [(false,"a "),(true,"`b`"),(false," c")]).
fn segments(line: &str) -> Vec<(bool, String)> {
    let c: Vec<char> = line.chars().collect();
    let mut out: Vec<(bool, String)> = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '`' {
            let mut n = 0;
            while i + n < c.len() && c[i + n] == '`' {
                n += 1;
            }
            // The closing run: the same number of backticks later on the line.
            let mut j = i + n;
            let mut close = None;
            while j < c.len() {
                if c[j] == '`' {
                    let mut m = 0;
                    while j + m < c.len() && c[j + m] == '`' {
                        m += 1;
                    }
                    if m == n {
                        close = Some(j + m);
                        break;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
            match close {
                Some(end) => {
                    if !cur.is_empty() {
                        out.push((false, std::mem::take(&mut cur)));
                    }
                    out.push((true, c[i..end].iter().collect()));
                    i = end;
                }
                None => {
                    cur.extend(&c[i..i + n]);
                    i += n;
                }
            }
        } else {
            cur.push(c[i]);
            i += 1;
        }
    }
    if !cur.is_empty() {
        out.push((false, cur));
    }
    out
}

/// Removes `%%…%%` (open across lines through `comment`). Returns the line and whether it had any.
fn strip_comments(line: &str, comment: &mut bool, count: &mut usize) -> (String, bool) {
    let mut out = String::new();
    let mut touched = *comment;
    for (code, seg) in segments(line) {
        if code && !*comment {
            out.push_str(&seg);
            continue;
        }
        let mut rest = seg.as_str();
        loop {
            if *comment {
                match rest.find("%%") {
                    Some(i) => {
                        *comment = false;
                        rest = &rest[i + 2..];
                    }
                    None => break,
                }
            } else {
                match rest.find("%%") {
                    Some(i) => {
                        out.push_str(&rest[..i]);
                        *comment = true;
                        *count += 1;
                        touched = true;
                        rest = &rest[i + 2..];
                    }
                    None => {
                        out.push_str(rest);
                        break;
                    }
                }
            }
        }
    }
    (out, touched)
}

fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

fn collect_tags(line: &str, tags: &mut Vec<String>) {
    let mut prev: Option<char> = None;
    for (code, seg) in segments(line) {
        if code {
            prev = seg.chars().last();
            continue;
        }
        let c: Vec<char> = seg.chars().collect();
        for (i, ch) in c.iter().enumerate() {
            let before = if i == 0 { prev } else { Some(c[i - 1]) };
            if *ch != '#' || !before.is_none_or(char::is_whitespace) {
                continue;
            }
            let t: String = c[i + 1..].iter().take_while(|x| is_tag_char(**x)).collect();
            let t = t.trim_end_matches('/').to_string();
            if t.chars().any(|x| !x.is_ascii_digit() && x != '/') && !t.starts_with('/') && !t.contains("//") {
                tags.push(t);
            }
        }
        prev = c.last().copied();
    }
}

/// The `^id` closing a line (and the line without it), or the id of a line that is only `^id`.
fn block_id(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_end();
    let i = t.rfind('^')?;
    let id = &t[i + 1..];
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let head = &t[..i];
    (head.is_empty() || head.ends_with(' ')).then_some((head.trim_end(), id))
}

/// A Folio export (not a vault): only its `^id` marks, which it writes on the blocks a link or an embed points
/// at, become sentinels for [`strip_anchors`]; the rest of the text is left as it is.
pub(crate) fn mark_block_ids(md: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<String> = None;
    let is_fence = |l: &str| l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~");
    for raw in md.lines() {
        if let Some(f) = &fence {
            if raw.trim_start().starts_with(f.as_str()) {
                fence = None;
            }
            out.push(raw.to_string());
            continue;
        }
        if is_fence(raw) {
            fence = Some(raw.trim_start()[..3].to_string());
            out.push(raw.to_string());
            continue;
        }
        match block_id(raw) {
            Some(("", id)) => {
                if let Some(prev) = out.iter_mut().rev().find(|l| !l.trim().is_empty()).filter(|l| !is_fence(l)) {
                    prev.push(SENT_OPEN);
                    prev.push_str(id);
                    prev.push(SENT_CLOSE);
                }
            }
            Some((head, id)) => out.push(format!("{head}{SENT_OPEN}{id}{SENT_CLOSE}")),
            None => out.push(raw.to_string()),
        }
    }
    out.join("\n")
}

pub(crate) fn preprocess(md: &str) -> Pre {
    let mut pre = Pre { text: String::new(), tags: Vec::new(), comments: 0 };
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<String> = None;
    let mut comment = false;
    let mut math = false;
    for raw in md.lines() {
        if let Some(f) = &fence {
            if raw.trim_start().starts_with(f.as_str()) {
                fence = None;
            }
            out.push(raw.to_string());
            continue;
        }
        let t = raw.trim_start();
        if !comment && (t.starts_with("```") || t.starts_with("~~~")) {
            fence = Some(t[..3].to_string());
            out.push(raw.to_string());
            continue;
        }
        if math {
            math = !raw.contains("$$");
            out.push(raw.to_string());
            continue;
        }
        if !comment && t.starts_with("$$") && t.matches("$$").count() == 1 {
            math = true;
            out.push(raw.to_string());
            continue;
        }
        let (line, touched) = strip_comments(raw, &mut comment, &mut pre.comments);
        if touched && line.trim().is_empty() {
            continue;
        }
        let heading = {
            let t = line.trim_start();
            let h = t.chars().take_while(|c| *c == '#').count();
            (1..=6).contains(&h) && t[h..].starts_with(' ')
        };
        let mut line = line;
        if !heading {
            collect_tags(&line, &mut pre.tags);
        }
        if let Some((head, id)) = block_id(&line).map(|(h, i)| (h.to_string(), i.to_string())) {
            if head.is_empty() {
                // Own line: the block above (a list, quote or table; Obsidian's rule for those).
                if let Some(prev) = out.iter_mut().rev().find(|l| !l.trim().is_empty()).filter(|l| !l.trim_start().starts_with("```") && !l.trim_start().starts_with("~~~")) {
                    prev.push(SENT_OPEN);
                    prev.push_str(&id);
                    prev.push(SENT_CLOSE);
                }
                continue;
            }
            line = format!("{head}{SENT_OPEN}{id}{SENT_CLOSE}");
        }
        out.push(line);
    }
    pre.text = out.join("\n");
    pre
}

/// Takes the block-id sentinels out of the parsed blocks. Returns (lower-case id, block index)
/// and drops the blocks the sentinel left empty (the paragraph after a page embed), moving
/// `refs` (attachment hash, block index) along.
pub(crate) fn strip_anchors(blocks: &mut Vec<Block>, refs: &mut Vec<(String, usize)>) -> Vec<(String, usize)> {
    let mut found: Vec<(String, usize)> = Vec::new();
    let mut remove: Vec<usize> = Vec::new();
    for (i, b) in blocks.iter_mut().enumerate() {
        if !b.text.contains(SENT_OPEN) {
            continue;
        }
        let mut text = String::new();
        let mut rest = b.text.as_str();
        let mut ids = Vec::new();
        while let Some(o) = rest.find(SENT_OPEN) {
            text.push_str(&rest[..o]);
            let after = &rest[o + SENT_OPEN.len_utf8()..];
            let Some(c) = after.find(SENT_CLOSE) else { rest = after; continue };
            ids.push(after[..c].to_lowercase());
            rest = &after[c + SENT_CLOSE.len_utf8()..];
        }
        text.push_str(rest);
        let empty_leftover = b.kind == "paragraph" && text.trim().is_empty() && i > 0;
        b.text = text;
        let target = if empty_leftover {
            remove.push(i);
            i - 1
        } else {
            i
        };
        found.extend(ids.into_iter().map(|id| (id, target)));
    }
    if remove.is_empty() {
        return found;
    }
    let shift = |ix: usize| ix - remove.iter().filter(|r| **r < ix).count();
    let mut k = 0;
    blocks.retain(|_| {
        let keep = !remove.contains(&k);
        k += 1;
        keep
    });
    for r in refs.iter_mut() {
        r.1 = shift(r.1);
    }
    for f in found.iter_mut() {
        f.1 = shift(f.1);
    }
    found
}

/// What follows the note name in `Note#Heading`, `Note#^id` or `Note#A#B` (the deepest heading).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fragment {
    None,
    Heading(String),
    Block(String),
}

/// `Note#Heading|alias` → (`Note`, fragment).
pub(crate) fn split_ref(dest: &str) -> (String, Fragment) {
    let d = dest.split('|').next().unwrap_or("").trim();
    let (name, frag) = match d.split_once('#') {
        Some((n, f)) => (n.trim().to_string(), f.trim()),
        None => (d.to_string(), ""),
    };
    let frag = if let Some(id) = frag.strip_prefix('^') {
        Fragment::Block(id.trim().to_string())
    } else if let Some(h) = frag.rsplit('#').next().filter(|h| !h.trim().is_empty()) {
        Fragment::Heading(h.trim().to_string())
    } else {
        Fragment::None
    };
    (name, frag)
}

/// The placeholder an imported link to a page carries for the part it points at (`Note#^id` → `#@a:id`,
/// `Note#Heading` → `#@h:Heading`); the importer swaps it for the block's id once the blocks exist. Empty
/// without a part. `wiki`: `[[Note#part]]`; otherwise a Markdown link `Note.md#part` (percent-encoded).
pub(crate) fn pending_fragment(dest: &str, wiki: bool) -> String {
    let frag = if wiki {
        split_ref(dest).1
    } else {
        match dest.trim().split_once('#').map(|(_, f)| crate::names::decode_percent(f)) {
            Some(f) if f.starts_with('^') && f.len() > 1 => Fragment::Block(f[1..].trim().to_string()),
            Some(f) if !f.trim().is_empty() => Fragment::Heading(f.trim().to_string()),
            _ => Fragment::None,
        }
    };
    match frag {
        Fragment::None => String::new(),
        Fragment::Block(b) => format!("{PENDING_BLOCK}{}", crate::names::encode_path(&b.to_lowercase())),
        Fragment::Heading(h) => format!("{PENDING_HEADING}{}", crate::names::encode_path(&h)),
    }
}

pub(crate) const PENDING_BLOCK: &str = "#@a:";
pub(crate) const PENDING_HEADING: &str = "#@h:";

/// A link with a [`pending_fragment`]: (the link without it, the fragment).
pub(crate) fn split_pending(url: &str) -> Option<(&str, Fragment)> {
    for (mark, block) in [(PENDING_BLOCK, true), (PENDING_HEADING, false)] {
        if let Some(i) = url.find(mark) {
            let v = crate::names::decode_percent(&url[i + mark.len()..]);
            return Some((&url[..i], if block { Fragment::Block(v) } else { Fragment::Heading(v) }));
        }
    }
    None
}

/// Front-matter keys Folio already keeps elsewhere (page fields, tags) or that only Obsidian uses.
const NOT_PROPS: &[&str] = &["title", "id", "emoji", "created", "updated", "order", "folio", "tags", "tag", "aliases", "alias", "cssclasses", "cssclass"];

/// Text, number, checkbox, date, date and time and list values as the strings the property schema reads;
/// objects and nested lists stay only in `frontMatter`.
pub(crate) fn fm_props(fm: &Map<String, Value>) -> Vec<(String, String)> {
    let scalar = |v: &Value| -> Option<String> {
        match v {
            Value::String(s) => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(if *b { "Yes" } else { "No" }.into()),
            _ => None,
        }
    };
    fm.iter()
        .filter(|(k, _)| !NOT_PROPS.iter().any(|n| k.eq_ignore_ascii_case(n)))
        .filter_map(|(k, v)| {
            let s = match v {
                Value::Array(a) => a.iter().map(scalar).collect::<Option<Vec<_>>>()?.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
                v => scalar(v)?,
            };
            (!s.is_empty()).then(|| (k.clone(), s))
        })
        .collect()
}

/// The Tasks plugin's fields on a to-do (<https://publish.obsidian.md/tasks/Reference/Task+Formats/Tasks+Emoji+Format>):
/// `📅 YYYY-MM-DD` becomes the due date and 🔺⏫🔼🔽⏬ the priority of the Folio to-do; the rest stays in the text.
/// Returns how many to-dos took a field.
pub(crate) fn tasks_fields(blocks: &mut [Block]) -> usize {
    let mut n = 0;
    for b in blocks.iter_mut().filter(|b| b.kind == "todo") {
        let (text, due, prio) = take_task_fields(&b.text);
        if due.is_none() && prio.is_none() {
            continue;
        }
        b.text = text;
        if let Some(d) = due {
            b.extra.insert("dueDate".into(), Value::String(d));
        }
        if let Some(p) = prio {
            b.extra.insert("priority".into(), Value::String(p.into()));
        }
        n += 1;
    }
    n
}

fn take_task_fields(text: &str) -> (String, Option<String>, Option<&'static str>) {
    const PRIO: [(char, &str); 5] = [('🔺', "highest"), ('⏫', "high"), ('🔼', "medium"), ('🔽', "low"), ('⏬', "lowest")];
    let c: Vec<char> = text.chars().collect();
    let (mut out, mut due, mut prio) = (String::new(), None, None);
    let mut i = 0;
    while i < c.len() {
        let skip_vs = |j: usize| if c.get(j) == Some(&'\u{FE0F}') { j + 1 } else { j };
        if let Some((_, p)) = PRIO.iter().find(|(e, _)| *e == c[i]) {
            prio.get_or_insert(*p);
            i = skip_vs(i + 1);
            continue;
        }
        if c[i] == '📅' {
            let mut j = skip_vs(i + 1);
            while c.get(j) == Some(&' ') {
                j += 1;
            }
            let d: String = c.get(j..j + 10).map(|s| s.iter().collect()).unwrap_or_default();
            let ok = d.len() == 10 && d.char_indices().all(|(k, ch)| if k == 4 || k == 7 { ch == '-' } else { ch.is_ascii_digit() });
            if ok {
                due.get_or_insert(d);
                i = j + 10;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    let mut clean = String::new();
    for w in out.split(' ').filter(|w| !w.is_empty()) {
        if !clean.is_empty() {
            clean.push(' ');
        }
        clean.push_str(w);
    }
    (clean, due, prio)
}

/// Names Obsidian's Excalidraw plugin gives the picture it exports next to `X.excalidraw.md`
/// (`getIMGFilename`: the path up to its last dot, then the picture's extension), best first.
pub(crate) fn excalidraw_pictures(file_name: &str) -> Vec<String> {
    let Some(base) = file_name.strip_suffix(".md").or_else(|| file_name.strip_suffix(".MD")) else { return Vec::new() };
    ["png", "svg", "light.png", "light.svg", "dark.png", "dark.svg"].iter().map(|e| format!("{base}.{e}")).collect()
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn comments_highlights_tags_anchors() {
        let p = preprocess("Hola %%oculto%% ==mar== `==x== #no %%` #uno #a/b #1984 #y1984 url.com/#x\n%%\nvarias\nlíneas\n%%\n# #titulo\n```\n#codigo ^x\n```\nfin ^abc-1\n- item\n\n^lista\n");
        assert_eq!(p.comments, 2, "{}", p.text);
        assert_eq!(p.tags, ["uno", "a/b", "y1984"]);
        assert!(p.text.starts_with("Hola  ==mar== `==x== #no %%` #uno"), "{}", p.text);
        assert!(p.text.contains("#codigo ^x"));
        assert!(p.text.contains(&format!("fin{SENT_OPEN}abc-1{SENT_CLOSE}")));
        assert!(p.text.contains(&format!("- item{SENT_OPEN}lista{SENT_CLOSE}")), "{}", p.text);
        assert!(!p.text.contains("varias"));
    }

    #[test]
    fn tasks_plugin_fields() {
        assert_eq!(take_task_fields("Pagar ⏫ 📅 2026-12-20 🔁 every week"), ("Pagar 🔁 every week".into(), Some("2026-12-20".into()), Some("high")));
        assert_eq!(take_task_fields("Leer 🔽\u{FE0F} libro"), ("Leer libro".into(), None, Some("low")));
        assert_eq!(take_task_fields("Fecha rara 📅 mañana"), ("Fecha rara 📅 mañana".into(), None, None));
        let mut b = vec![Block { id: String::new(), kind: "todo".into(), text: "X 🔺 📅 2027-01-02".into(), depth: 0, checked: Some(false), extra: Map::new() }];
        assert_eq!(tasks_fields(&mut b), 1);
        assert_eq!((b[0].text.as_str(), b[0].extra["dueDate"].as_str(), b[0].extra["priority"].as_str()), ("X", Some("2027-01-02"), Some("highest")));
        assert_eq!(excalidraw_pictures("Plano.excalidraw.md")[0], "Plano.excalidraw.png");
    }

    #[test]
    fn refs_and_props() {
        assert_eq!(split_ref("Nota#^abc|alias"), ("Nota".into(), Fragment::Block("abc".into())));
        assert_eq!(split_ref("Nota#A#B"), ("Nota".into(), Fragment::Heading("B".into())));
        assert_eq!(split_ref("Nota"), ("Nota".into(), Fragment::None));
        let fm: Map<String, Value> = serde_json::from_str(r#"{"n":3,"ok":true,"l":["a","b"],"aliases":["x"],"o":{"a":1},"d":"2024-01-02"}"#).unwrap();
        let mut p = fm_props(&fm);
        p.sort();
        assert_eq!(p, [("d".into(), "2024-01-02".into()), ("l".into(), "a, b".into()), ("n".into(), "3".into()), ("ok".into(), "Yes".into())]);
    }
}

// ------------------------------------------------------------------ export

/// The `^id` an exported block carries when a page embed points at it (Obsidian ids: letters, digits, dashes).
pub(crate) fn anchor_name(block_id: &str) -> String {
    block_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
}

/// The fields of a `pageEmbed` block's text: (page id, heading, block id, missing name).
pub(crate) fn embed_fields(text: &str) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let Ok(Value::Object(m)) = serde_json::from_str::<Value>(text) else { return (None, None, None, None) };
    let g = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
    (g("pageId"), g("heading"), g("blockId"), g("missing"))
}

/// HTML and PDF have no live embeds: each `pageEmbed` is replaced by the blocks it shows (the whole page,
/// one heading's section or one block), indented to the embed's depth; a missing page or a loop becomes a line
/// with the page's title as a link.
pub(crate) fn expand_embeds(store: &folio_store::Store, blocks: Vec<Block>, stack: &mut Vec<String>) -> Vec<Block> {
    let para = |text: String, depth: u32| Block { id: String::new(), kind: "paragraph".into(), text, depth, checked: None, extra: Map::new() };
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        if b.kind != "pageEmbed" {
            out.push(b);
            continue;
        }
        let (page, heading, block, missing) = embed_fields(&b.text);
        let Some(id) = page else {
            out.push(para(format!("Página incrustada que no existe: {}", missing.unwrap_or_default()), b.depth));
            continue;
        };
        let title = store.page_meta(&id).ok().flatten().map(|m| m.title);
        let (Some(title), true) = (title, stack.len() < 4 && !stack.contains(&id)) else {
            let title = store.page_meta(&id).ok().flatten().map(|m| m.title).unwrap_or_else(|| "Página".into());
            out.push(para(format!("[{}](folio://open/{id})", title.replace(['[', ']'], "")), b.depth));
            continue;
        };
        let all = store.load_blocks(&id).unwrap_or_default();
        let part: Vec<Block> = if let Some(bid) = block {
            match all.iter().position(|x| x.id == bid) {
                Some(i) => all[i..].iter().enumerate().take_while(|(n, x)| *n == 0 || x.depth > all[i].depth).map(|(_, x)| x.clone()).collect(),
                None => all,
            }
        } else if let Some(h) = heading {
            let level = |x: &Block| x.kind.strip_prefix('h').and_then(|n| n.parse::<u32>().ok());
            match all.iter().position(|x| level(x).is_some() && crate::inline::plain(&x.text).trim().eq_ignore_ascii_case(h.trim())) {
                Some(i) => {
                    let l = level(&all[i]).unwrap();
                    all[i..].iter().enumerate().take_while(|(n, x)| *n == 0 || level(x).is_none_or(|y| y > l)).map(|(_, x)| x.clone()).collect()
                }
                None => all,
            }
        } else {
            all
        };
        let _ = title;
        stack.push(id);
        for mut x in expand_embeds(store, part, stack) {
            x.depth = (x.depth + b.depth).min(64);
            out.push(x);
        }
        stack.pop();
    }
    out
}
