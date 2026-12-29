//! Google Keep's notes, as Google Takeout gives them: a `.json` for each note, with its pictures and recordings next
//! to it (and the same note as a web page, which says less).
//!
//! What the download has: <https://support.google.com/keep/answer/10017039>. Google does not document the files; the
//! fields are those other importers read (<https://github.com/obsidianmd/obsidian-importer>, `formats/keep`).
//! Nothing here touches the network.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use folio_i18n::tr;
use serde_json::{Map, Value, json};

use crate::import::Limits;
use crate::notion_html::Blocks;
use crate::others::{Page, letters, plain};
use crate::{Progress, Tally};

/// Whether a `.json` is a note.
pub(crate) fn is_note(text: &str) -> bool {
    text.contains("\"userEditedTimestampUsec\"") && serde_json::from_str::<Value>(text).is_ok_and(|v| v["userEditedTimestampUsec"].is_number())
}

struct Note {
    v: Value,
    dir: PathBuf,
}

fn yes(v: &Value, k: &str) -> bool {
    v[k] == true
}

fn time(v: &Value, k: &str) -> Option<i64> {
    v[k].as_f64().map(|us| (us / 1000.0) as i64).filter(|ms| *ms > 0)
}

fn list<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().map(Vec::as_slice).unwrap_or_default().iter()
}

/// The notes of `found` in `dest`, the pinned ones first and then the last edited, as Keep shows them; the archived
/// ones in a folder of their own.
pub(crate) fn convert(found: &[(PathBuf, Vec<PathBuf>)], dest: &Path, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<usize> {
    let t0 = web_time::Instant::now();
    progress.stage(&tr!("store-import-stage-keep"), found.iter().map(|f| f.1.len()).sum());
    let mut all = Vec::new();
    for (dir, files) in found {
        for p in files {
            progress.check()?;
            let name = p.file_name().and_then(|n| n.to_str());
            let v = crate::zipx::read_limited(p, limits.max_text_bytes).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            match v {
                Some(v) if v["userEditedTimestampUsec"].is_number() => all.push(Note { v, dir: dir.clone() }),
                _ => skipped.add(&tr!("store-import-note-keep-unreadable"), name),
            }
            progress.step();
        }
    }
    all.retain(|n| {
        let gone = yes(&n.v, "isTrashed");
        if gone {
            skipped.add(&tr!("store-import-note-keep-trash"), None);
        }
        !gone
    });
    all.sort_by_key(|n| (!yes(&n.v, "isPinned"), -time(&n.v, "userEditedTimestampUsec").unwrap_or(0)));
    let archive = dest.join("archivo");
    let mut archived = 0;
    let mut files = 0;
    for (i, n) in all.iter().enumerate() {
        progress.check()?;
        let away = yes(&n.v, "isArchived");
        let dir = if away { &archive } else { dest };
        if away && archived == 0 {
            fs::create_dir_all(&archive)?;
        }
        archived += usize::from(away);
        write(n, i, dir, &mut files, limits, notes, skipped)?.save(&dir.join(format!("k{i:06}.md")))?;
    }
    if archived > 0 {
        let mut folio = Map::new();
        folio.insert("isFolder".into(), json!(true));
        Page { title: tr!("store-import-keep-archive"), order: all.len(), folio, ..Default::default() }.save(&archive.with_extension("md"))?;
    }
    folio_log::info("import: keep converted", &[("notes", all.len().into()), ("archived", archived.into()), ("files", files.into()), ("ms", folio_log::since(t0))]);
    Ok(all.len())
}

/// A note without a title is called as its first words.
fn title_of(v: &Value) -> String {
    let given = v["title"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if !given.is_empty() {
        return given;
    }
    let text = v["textContent"].as_str().unwrap_or("");
    let first = text.lines().chain(list(v, "listContent").filter_map(|i| i["text"].as_str())).map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut out = String::new();
    for w in first.split_whitespace() {
        if out.chars().count() + w.chars().count() > 60 && !out.is_empty() {
            return format!("{out}…");
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() { tr!("common-untitled") } else { out.chars().take(200).collect() }
}

fn write(n: &Note, order: usize, dir: &Path, files: &mut usize, limits: &Limits, notes: &mut Tally, skipped: &mut Tally) -> Result<Page> {
    let v = &n.v;
    let title = title_of(v);
    let mut out = Blocks::default();
    // Keep shows the pictures above the text.
    for a in list(v, "attachments") {
        let path = a["filePath"].as_str().unwrap_or("");
        let Some(from) = beside(&n.dir, path) else {
            skipped.add(&tr!("store-import-note-keep-missing"), Some(&title));
            continue;
        };
        let name = from.file_name().and_then(|x| x.to_str()).unwrap_or("").to_string();
        if fs::metadata(&from).map_or(true, |m| m.len() > limits.max_file_bytes) {
            skipped.add(&tr!("store-import-note-attachments-too-big"), Some(&name));
            continue;
        }
        *files += 1;
        let to = dir.join("_adjuntos").join(files.to_string());
        fs::create_dir_all(&to)?;
        let safe = crate::names::link_safe_name(&name);
        if fs::hard_link(&from, to.join(&safe)).is_err() {
            fs::copy(&from, to.join(&safe))?;
        }
        let kind = match a["mimetype"].as_str().unwrap_or("").split('/').next() {
            Some("image") => "image",
            Some("audio") => "audio",
            Some("video") => "video",
            _ => "file",
        };
        out.push(kind, &format!("_adjuntos/{files}/{safe}"), 0, None, Map::new());
    }
    let mut body = out.markers();
    let text = v["textContent"].as_str().unwrap_or("");
    let rich = v["textContentHtml"].as_str().map(crate::evernote::html_markers).unwrap_or_default();
    if rich.is_empty() {
        let mut t = Blocks::default();
        plain(&mut t, text);
        body.push_str(&t.markers());
    } else {
        body.push_str(&rich);
    }
    let mut end = Blocks::default();
    for i in list(v, "listContent") {
        let t = i["text"].as_str().unwrap_or("").trim();
        if !t.is_empty() {
            end.push("todo", &letters(t), 0, Some(yes(i, "isChecked")), Map::new());
        }
    }
    // The pages Keep shows a preview of, unless the text already has their address.
    let said = |u: &str| text.contains(u) || list(v, "listContent").any(|i| i["text"].as_str().is_some_and(|t| t.contains(u)));
    for a in list(v, "annotations") {
        let url = a["url"].as_str().unwrap_or("");
        if (url.starts_with("http://") || url.starts_with("https://")) && !said(url) {
            let name = a["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(url);
            let mut extra = Map::new();
            extra.insert("url".into(), json!(url));
            end.push("bookmark", name, 0, None, extra);
        }
    }
    body.push_str(&end.markers());
    if v["color"].as_str().is_some_and(|c| c != "DEFAULT") {
        notes.add(&tr!("store-import-note-keep-colors"), None);
    }
    if list(v, "tasks").next().is_some() {
        notes.add(&tr!("store-import-note-keep-reminders"), Some(&title));
    }
    if list(v, "sharees").next().is_some() {
        notes.add(&tr!("store-import-note-keep-people"), None);
    }
    Ok(Page {
        title,
        order,
        created: time(v, "createdTimestampUsec").map(crate::iso_from_ms),
        updated: time(v, "userEditedTimestampUsec").map(crate::iso_from_ms),
        tags: list(v, "labels").filter_map(|l| l["name"].as_str()).map(str::to_string).collect(),
        folio: Map::new(),
        body,
    })
}

/// The file a note names, next to it. (Takeout says `x.jpeg` of a file it saves as `x.jpg`.)
fn beside(dir: &Path, path: &str) -> Option<PathBuf> {
    let name = path.rsplit(['/', '\\']).next().filter(|n| !n.is_empty() && *n != "..")?;
    let ok = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    let exact = dir.join(crate::zipx::component(name));
    if ok(&exact) {
        return Some(exact);
    }
    let stem = crate::import::stem_of(name);
    ["jpg", "jpeg", "png", "gif", "webp", "3gp", "amr", "m4a", "mp3", "aac"].iter().map(|e| dir.join(crate::zipx::component(&format!("{stem}.{e}")))).find(|p| ok(p))
}
