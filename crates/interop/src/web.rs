//! A page as it is published on the web (C8; what it is made of, in `folio_cloud_proto::page`), and the page
//! somebody published made one's own.
//!
//! What goes: the page, and its subpages if asked. What does not, because the page does not show it or shows it
//! only here: links to pages that are not published (their label stays), pages embedded from outside, the
//! transcript and the recording of a meeting, and the page's properties.

use std::collections::{HashMap, HashSet};

use anyhow::{Context as _, Result, bail};
use folio_cloud_proto::page::{FileCard, HTML, Heading, Manifest, PageCard};
use folio_core::Block;
use folio_i18n::tr;
use folio_store::{AttachmentInfo, NewPage, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use crate::export::{Assets, ExportScope, PageLinks, collect};
use crate::names::Taken;
use crate::{Tally, inline};

pub(crate) use folio_cloud_proto::page::{MAX_FILE, is_outside as outside};

/// How an attachment of these files is written in the blocks of a copy.
const FILE: &str = "attachments/file-";

pub enum Data {
    Bytes(Vec<u8>),
    /// To be read from the notebook when its turn comes.
    Attachment { hash: String, size: u64 },
}

impl Data {
    pub fn len(&self) -> u64 {
        match self {
            Data::Bytes(b) => b.len() as u64,
            Data::Attachment { size, .. } => *size,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn read(&self, store: &Store) -> Result<Vec<u8>> {
        match self {
            Data::Bytes(b) => Ok(b.clone()),
            Data::Attachment { hash, .. } => store.read_attachment(hash),
        }
    }
}

/// The files of a page while it is written.
#[derive(Default)]
pub(crate) struct Files {
    /// From number 1 on.
    list: Vec<(FileCard, Data)>,
    by_hash: HashMap<String, u32>,
    /// The published pages by id: their place in the manifest.
    pub(crate) pages: HashMap<String, u32>,
    too_big: HashSet<String>,
}

impl Files {
    pub(crate) fn add(&mut self, name: String, mime: &str, data: Data) -> Option<u32> {
        if data.len() > MAX_FILE as u64 {
            return None;
        }
        self.list.push((FileCard { name, mime: mime.into() }, data));
        Some(self.list.len() as u32)
    }

    pub(crate) fn attachment(&mut self, i: &AttachmentInfo) -> Option<u32> {
        if let Some(n) = self.by_hash.get(&i.hash) {
            return Some(*n);
        }
        let name: String = i.original_name.clone().unwrap_or_default().chars().filter(|c| !c.is_control()).take(200).collect();
        let name = if name.trim().is_empty() { format!("{}{}", tr!("common-file").to_lowercase(), i.ext) } else { name };
        let mime = if i.mime.is_ascii() && i.mime.len() <= 100 { i.mime.as_str() } else { "application/octet-stream" };
        let Some(n) = self.add(name, mime, Data::Attachment { hash: i.hash.clone(), size: i.size }) else {
            self.too_big.insert(i.hash.clone());
            return None;
        };
        self.by_hash.insert(i.hash.clone(), n);
        Some(n)
    }
}

/// The id of the anchor of a block.
pub(crate) fn anchor(block: &str) -> String {
    if block.len() <= 100 && block.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        format!("b-{block}")
    } else {
        format!("h-{}", hex(&Sha256::digest(block.as_bytes())[..12]))
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// What to publish.
pub struct Ready {
    pub manifest: Manifest,
    /// The files from number 1 on.
    pub files: Vec<Data>,
    /// The same if nothing changed.
    pub sum: [u8; 32],
    /// Attachments that do not fit.
    pub left_out: usize,
}

pub struct Asked<'a> {
    pub page: &'a str,
    pub subpages: bool,
    /// Let people make it theirs.
    pub copy: bool,
    pub author: Option<String>,
}

/// The pages under `page`, at any depth.
pub fn subpages(store: &Store, page: &str) -> Result<usize> {
    Ok(collect(store, &ExportScope::PageTree(page.into()))?.len() - 1)
}

/// Read the page for the web.
pub fn prepare(store: &Store, ask: &Asked) -> Result<Ready> {
    crate::table::forget();
    let scope = if ask.subpages { ExportScope::PageTree(ask.page.into()) } else { ExportScope::Page(ask.page.into()) };
    let picked: Vec<_> = collect(store, &scope)?.into_iter().map(|(e, _)| e.meta).collect();
    let mut files = Files { pages: picked.iter().enumerate().map(|(i, m)| (m.id.clone(), i as u32)).collect(), ..Default::default() };
    let mut assets = Assets::new(store.list_attachments()?, Taken::new(), Vec::new());
    let mut all: Vec<Vec<Block>> = Vec::with_capacity(picked.len());
    let mut anchors: HashSet<String> = HashSet::new();
    for m in &picked {
        let mut blocks = store.load_blocks(&m.id)?;
        blocks.retain(|b| b.kind != "pageEmbed" || crate::obsidian::embed_fields(&b.text).0.is_some_and(|p| files.pages.contains_key(&p)));
        for b in &blocks {
            if heading(b).is_some() {
                anchors.insert(b.id.clone());
            }
            inline::rewrite_links(&b.text, |u| {
                if let Some((_, f)) = u.trim().strip_prefix("folio://open/").and_then(|r| r.split_once('#')) {
                    anchors.insert(crate::names::decode_percent(f));
                }
                None
            });
        }
        all.push(blocks);
    }
    let (none, headings, mut notes) = (HashMap::new(), HashMap::new(), Tally::default());
    let mut pages = Vec::with_capacity(picked.len());
    for (m, blocks) in picked.iter().zip(&all) {
        let mut shown = crate::obsidian::expand_embeds(store, blocks.clone(), &mut vec![m.id.clone()]);
        shown.retain(|b| !is_blank(b));
        let shown_flat = shown;
        let shown = folio_core::columns::gather(shown_flat.clone());
        let toc = shown_flat
            .iter()
            .filter_map(|b| Some(Heading { level: heading(b)?, text: line(&inline::plain(&b.text)), id: anchor(&b.id) }))
            .filter(|h| !h.text.is_empty())
            .collect();
        let html = crate::html::blocks_html(&shown, &mut PageLinks::for_web(store, &mut files, &mut assets, &anchors, &none, &headings, &mut notes));
        let file = files.add(String::new(), HTML, Data::Bytes(html.into_bytes())).filter(|_| files.list.last().is_some_and(|f| f.1.len() <= folio_cloud_proto::page::MAX_TEXT as u64)).context("a page is too long to be published")?;
        let parent = m.parent_id.as_deref().filter(|_| !pages.is_empty()).and_then(|p| files.pages.get(p)).copied();
        pages.push(PageCard { title: title(&m.title), emoji: folio_core::icon::text(m.emoji.as_deref()).map(line).filter(|e| !e.is_empty() && e.len() <= 64), parent, file, toc });
    }
    let mut copy = None;
    if ask.copy {
        let pages: Vec<CopyPage> = picked.iter().zip(all).map(|(m, b)| copy_page(m, b, &mut files, &assets)).collect();
        copy = files.add(String::new(), "application/json", Data::Bytes(serde_json::to_vec(&Copy { pages })?));
        copy.context("the page is too long to be copied")?;
    }
    if files.list.len() + 1 > folio_cloud_proto::page::MAX_FILES {
        bail!("the page has too many files to be published");
    }
    let (cards, list): (Vec<_>, Vec<_>) = files.list.into_iter().unzip();
    let author = ask.author.as_deref().map(|a| line(a).chars().take(60).collect::<String>()).filter(|a| !a.is_empty());
    let manifest = Manifest { lang: folio_i18n::lang().code().into(), author, copy, pages, files: cards };
    let mut h = Sha256::new();
    let mut put = |b: &[u8]| {
        h.update((b.len() as u64).to_be_bytes());
        h.update(b);
    };
    // (Not the language: somebody who changes it did not change the page.)
    put(&serde_json::to_vec(&Manifest { lang: String::new(), ..manifest.clone() })?);
    for d in &list {
        match d {
            Data::Bytes(b) => put(b),
            Data::Attachment { hash, .. } => put(hash.as_bytes()),
        }
    }
    Ok(Ready { manifest, files: list, sum: h.finalize().into(), left_out: files.too_big.len() })
}

/// A file, picture or link nobody chose yet, or an empty drive: nothing to see for who reads.
fn is_blank(b: &Block) -> bool {
    match b.kind.as_str() {
        "image" | "file" | "audio" | "video" | "bookmark" | "embed" => b.text.trim().is_empty() && b.extra.get("url").and_then(Value::as_str).unwrap_or_default().trim().is_empty(),
        "drive" => crate::drive::tree(&b.text).is_some_and(|t| t.is_empty()),
        _ => false,
    }
}

fn heading(b: &Block) -> Option<u8> {
    match b.kind.as_str() {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        _ => None,
    }
}

/// A text in one line, as long as the manifest takes.
fn line(s: &str) -> String {
    s.split(|c: char| c.is_control() || c.is_whitespace()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(500).collect()
}

fn title(t: &str) -> String {
    let t = line(t);
    if t.is_empty() { tr!("common-untitled") } else { t }
}

// ------------------------------------------------------------------ to make it one's own

#[derive(Serialize, Deserialize)]
struct Copy {
    pages: Vec<CopyPage>,
}

#[derive(Serialize, Deserialize)]
struct CopyPage {
    id: String,
    #[serde(default)]
    parent: Option<String>,
    title: String,
    #[serde(default)]
    emoji: Option<String>,
    blocks: Vec<Block>,
}

/// Change every string of a JSON value.
fn strings(v: &mut Value, f: &mut dyn FnMut(&str) -> Option<String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = f(s) {
                *s = n;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| strings(v, f)),
        Value::Object(o) => o.values_mut().for_each(|v| strings(v, f)),
        _ => {}
    }
}

/// Every `attachments/…` in `s`, also inside JSON, as `f` says.
fn addresses(s: &str, f: &mut dyn FnMut(&str) -> String) -> Option<String> {
    let mut rest = s;
    let mut out = String::new();
    while let Some(i) = rest.find("attachments/") {
        let end = rest[i..].find(['"', '\\', ')', ']', '>', '<', '\n', '\r', '\t']).map_or(rest.len(), |e| i + e);
        out.push_str(&rest[..i]);
        out.push_str(&f(rest[i..end].trim_end()));
        rest = &rest[end..];
    }
    (rest.len() != s.len()).then(|| out + rest)
}

/// `[label](folio://open/<id>#<block>)`: the block goes, and the link too if `keep` does not know the page.
fn links(s: &str, keep: &dyn Fn(&str) -> bool) -> Option<String> {
    const OPEN: &str = "](folio://open/";
    let mut out = String::new();
    let mut rest = s;
    let mut any = false;
    while let Some(i) = rest.find(OPEN) {
        let after = &rest[i + OPEN.len()..];
        let Some(end) = after.find(')') else { break };
        any = true;
        let id = after[..end].split('#').next().unwrap_or_default();
        out.push_str(&rest[..i]);
        if keep(&crate::names::decode_percent(id)) {
            out.push_str(OPEN);
            out.push_str(id);
            out.push(')');
        } else if let Some(k) = out.rfind('[') {
            out.remove(k);
        }
        rest = &after[end + 1..];
    }
    any.then(|| out + rest)
}

fn each_text(b: &mut Block, f: &mut dyn FnMut(&str) -> Option<String>) {
    if let Some(t) = f(&b.text) {
        b.text = t;
    }
    b.extra.values_mut().for_each(|v| strings(v, f));
}

fn copy_page(m: &folio_core::PageMeta, blocks: Vec<Block>, files: &mut Files, assets: &Assets) -> CopyPage {
    let mut out = Vec::with_capacity(blocks.len());
    // Only what the columns point at keeps its name.
    let named: HashSet<String> = blocks.iter().filter(|b| b.kind == folio_core::columns::LIST).flat_map(|b| folio_core::columns::refs(&b.text)).collect();
    for mut b in blocks {
        if b.kind == "meeting_note" {
            // As the page shows it: its name and its summary.
            let get = |k: &str| b.extra.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let plain = |kind: &str, text: String| Block { id: String::new(), kind: kind.into(), text, depth: b.depth, checked: None, extra: Map::new() };
            let name = get("meetingNoteTitle");
            out.push(plain("h3", if name.trim().is_empty() { tr!("store-export-meeting") } else { name }));
            let said = b.extra.get("meetingNoteSummary").and_then(|v| v.get("narrative")).and_then(Value::as_str).unwrap_or_default();
            out.extend(said.lines().filter(|l| !l.trim().is_empty()).map(|l| plain("paragraph", l.to_string())));
            continue;
        }
        each_text(&mut b, &mut |s| {
            let a = addresses(s, &mut |a| assets.info_of(a).and_then(|i| files.attachment(i)).map(|n| format!("{FILE}{n}")).unwrap_or_default());
            links(a.as_deref().unwrap_or(s), &|p| files.pages.contains_key(p)).or(a)
        });
        if !named.contains(&b.id) {
            b.id = String::new();
        }
        out.push(b);
    }
    let parent = m.parent_id.clone().filter(|p| files.pages.contains_key(p) && files.pages[&m.id] > 0);
    CopyPage { id: m.id.clone(), parent, title: m.title.clone(), emoji: folio_core::icon::text(m.emoji.as_deref()).map(str::to_string), blocks: out }
}

/// The files a copy needs, of those of the manifest.
pub fn needs(copy: &[u8]) -> Result<Vec<u32>> {
    let c: Copy = serde_json::from_slice(copy).context("the copy cannot be read")?;
    let mut v = Vec::new();
    for b in c.pages.iter().flat_map(|p| &p.blocks) {
        each_text(&mut b.clone(), &mut |s| {
            addresses(s, &mut |a| {
                v.extend(a.strip_prefix(FILE).and_then(|n| n.parse::<u32>().ok()));
                String::new()
            });
            None
        });
    }
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

/// Put a copy in this notebook, under `parent`, with the files it has (name, bytes). Its first page.
/// Nothing in it is trusted: it is somebody else's.
pub fn adopt(store: &mut Store, copy: &[u8], parent: Option<&str>, files: &HashMap<u32, (String, Vec<u8>)>) -> Result<String> {
    const MOST_PAGES: usize = 5000;
    const MOST_BLOCKS: usize = 500_000;
    let c: Copy = serde_json::from_slice(copy).context("the copy cannot be read")?;
    let blocks: usize = c.pages.iter().map(|p| p.blocks.len()).sum();
    if c.pages.is_empty() || c.pages.len() > MOST_PAGES || blocks > MOST_BLOCKS {
        bail!("the copy has no pages, or too many");
    }
    let mut here: HashMap<u32, AttachmentInfo> = HashMap::new();
    for (n, (name, bytes)) in files {
        here.insert(*n, store.add_attachment_bytes(bytes, Some(name).filter(|n| !n.is_empty()).map(String::as_str), None)?);
    }
    let new: HashMap<String, String> = c.pages.iter().map(|p| (p.id.clone(), uuid::Uuid::new_v4().to_string())).collect();
    let mut made: HashSet<String> = HashSet::new();
    let mut pages = Vec::with_capacity(c.pages.len());
    for (i, p) in c.pages.into_iter().enumerate() {
        let id = new[&p.id].clone();
        if !made.insert(id.clone()) {
            bail!("the copy has a page twice");
        }
        // Parents come first; one that does not would be a loop.
        let above = p.parent.as_ref().and_then(|a| new.get(a)).filter(|a| **a != id && made.contains(*a));
        let above = if i == 0 { parent.map(str::to_string) } else { above.cloned().or_else(|| new.get(&p.id).map(|_| pages_first(&pages))) };
        let mut refs = Vec::new();
        let mut blocks = p.blocks;
        for (ix, b) in blocks.iter_mut().enumerate() {
            each_text(b, &mut |s| {
                let a = addresses(s, &mut |a| match a.strip_prefix(FILE).and_then(|n| n.parse::<u32>().ok()).and_then(|n| here.get(&n)) {
                    Some(i) => {
                        refs.push((i.hash.clone(), ix));
                        i.v1_relative_path()
                    }
                    None => String::new(),
                });
                let l = links(a.as_deref().unwrap_or(s), &|p| new.contains_key(p)).or(a);
                // The ids of its pages, also in the JSON of a board or a canvas: they are long and never by chance.
                let mut t = l.clone().unwrap_or_else(|| s.to_string());
                for (old, n) in new.iter().filter(|(o, _)| o.len() >= 16) {
                    if t.contains(old.as_str()) {
                        t = t.replace(old.as_str(), n);
                    }
                }
                (t != s).then_some(t)
            });
        }
        refs.sort();
        refs.dedup();
        pages.push(NewPage { id, parent: above, title: title(&p.title), emoji: p.emoji.filter(|e| e.len() <= 64), extra: Map::new(), blocks, attachment_refs: refs });
    }
    let first = pages_first(&pages);
    store.insert_pages(&pages, &|| false)?;
    Ok(first)
}

fn pages_first(pages: &[NewPage]) -> String {
    pages.first().map(|p| p.id.clone()).unwrap_or_default()
}

/// A page as the server gives it, for the tests.
#[cfg(test)]
pub(crate) fn shown(r: &Ready, page: usize) -> String {
    let Data::Bytes(h) = &r.files[r.manifest.pages[page].file as usize - 1] else { panic!() };
    folio_cloud_proto::page::render(std::str::from_utf8(h).unwrap(), &|t| match t {
        folio_cloud_proto::page::To::Page(n, _) => r.manifest.pages.get(n as usize).map(|p| format!("P:{}", p.title)),
        folio_cloud_proto::page::To::File(n) => r.manifest.file(n).map(|f| format!("F:{}", f.mime)),
    })
    .expect("Folio's own HTML is taken")
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_cloud_proto::page::{To, render};

    fn b(kind: &str, text: &str) -> Block {
        Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Map::new() }
    }

    #[test]
    fn a_page_goes_out_and_comes_back_as_somebody_elses() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("a.folio"), Default::default()).unwrap();
        let other = s.create_page(None, "Secreta").unwrap().id;
        let (root, kid) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
        let png = b"\x89PNG\r\n\x1a\nlo demas";
        let img = s.add_attachment_bytes(png, Some("foto.png"), Some("image/png")).unwrap();
        let mut meeting = b("meeting_note", "Ana: esto no sale");
        meeting.extra.insert("meetingNoteTitle".into(), "Reunión".into());
        meeting.extra.insert("meetingNoteSummary".into(), serde_json::json!({ "narrative": "Se decidió." }));
        meeting.extra.insert("url".into(), "attachments/audio.wav".into());
        let mut deep = b("bullet", "con ==marca== y `code` =={purple}~={red}rojo=~==");
        deep.depth = 2;
        let mut chart = folio_core::database::Database::with_chart();
        let (tag, amount) = (chart.properties[1].id.clone(), chart.properties[2].id.clone());
        chart.add_row_with(&[(&tag, "Ocio & más".into()), (&amount, 12.into())]);
        let chart = chart.encode();
        let blocks = vec![
            b("h2", "Plan & más"),
            b("paragraph", &format!("Va a [Día 1](folio://open/{kid}) y no a [Secreta](folio://open/{other}), [web](https://e.org/?a=1&b=2) [mal](folio-cosa:1)")),
            b("image", &img.v1_relative_path()),
            b("equation", "a^2"),
            b("canvas", &folio_core::canvas::template(folio_core::canvas::Template::Swot).encode()),
            b("table", "a|b\n1|2"),
            b("database", &chart),
            b("pageEmbed", &serde_json::json!({ "pageId": other }).to_string()),
            deep,
            meeting,
        ];
        let page = |id: &str, parent: Option<&str>, title: &str, blocks| NewPage { id: id.into(), parent: parent.map(Into::into), title: title.into(), emoji: None, extra: Map::new(), blocks, attachment_refs: vec![] };
        s.insert_pages(&[page(&root, None, "Viaje <b>", blocks), page(&kid, Some(&root), "Día 1", vec![b("paragraph", "x")])], &|| false).unwrap();
        let ask = Asked { page: &root, subpages: true, copy: true, author: Some(" Ana\n".into()) };
        let r = prepare(&s, &ask).unwrap();
        assert!(r.manifest.is_sound(r.files.len() + 1) && r.left_out == 0);
        assert_eq!((r.manifest.pages.len(), r.manifest.pages[1].parent, r.manifest.author.as_deref()), (2, Some(0), Some("Ana")));
        assert_eq!(r.manifest.pages[0].toc[0].text, "Plan & más");
        let h = shown(&r, 0);
        for there in ["P:Día 1", "no a Secreta", "F:image/png", "F:image/svg+xml", "hl-yellow", "<mark class=\"hl-purple\"><span class=\"ink-red\">rojo</span></mark>", "class=\"li d2\"", "Se decidió.", "class=\"chart drawn\"", "Ocio &amp; más · 12 · 100", "https://e.org/?a=1&amp;b=2", "mal"] {
            assert!(h.contains(there), "{there}: {h}");
        }
        let whole = serde_json::to_string(&r.manifest).unwrap() + &r.files.iter().filter_map(|d| if let Data::Bytes(b) = d { Some(String::from_utf8_lossy(b).into_owned()) } else { None }).collect::<String>();
        assert!(!whole.contains("esto no sale") && !whole.contains(&other) && !whole.contains("audio.wav"), "{whole}");
        // The same page, the same sum; another, another.
        assert_eq!(prepare(&s, &ask).unwrap().sum, r.sum);
        assert_ne!(prepare(&s, &Asked { subpages: false, ..ask }).unwrap().sum, r.sum);

        let copy = r.files[r.manifest.copy.unwrap() as usize - 1].read(&s).unwrap();
        let mut t = Store::create(dir.path().join("b.folio"), Default::default()).unwrap();
        let need = needs(&copy).unwrap();
        let files = need.iter().map(|n| (*n, (r.manifest.file(*n).unwrap().name.clone(), r.files[*n as usize - 1].read(&s).unwrap()))).collect();
        let id = adopt(&mut t, &copy, None, &files).unwrap();
        assert!(id != root);
        let tree = t.page_tree().unwrap();
        let day = tree.iter().find(|p| p.meta.title == "Día 1").unwrap();
        assert_eq!(day.meta.parent_id.as_deref(), Some(id.as_str()));
        let got = t.load_blocks(&id).unwrap();
        assert!(got[1].text.contains(&format!("folio://open/{}", day.meta.id)) && got[1].text.contains("no a Secreta,"), "{}", got[1].text);
        assert_eq!(got[2].text, img.v1_relative_path());
        assert_eq!(t.read_attachment(&img.hash).unwrap(), png);
        assert_eq!(t.attachment_refs(&img.hash).unwrap().len(), 1);
        assert!(got.iter().all(|b| b.kind != "meeting_note" && b.kind != "pageEmbed") && got.iter().any(|b| b.text == "Se decidió."));
    }

    #[test]
    fn a_copy_made_by_hand_does_no_harm() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("a.folio"), Default::default()).unwrap();
        let none = HashMap::new();
        for bad in ["", "{}", r#"{"pages":[]}"#, r#"{"pages":[{"id":"a","title":"x","blocks":[]},{"id":"a","title":"y","blocks":[]}]}"#] {
            assert!(adopt(&mut s, bad.as_bytes(), None, &none).is_err(), "{bad}");
        }
        // Parents in a loop end under the first one; an attachment that did not come is only missing.
        let loops = r#"{"pages":[{"id":"a","parent":"b","title":"x","blocks":[{"type":"image","text":"attachments/file-9"}]},{"id":"b","parent":"c","title":"y","blocks":[]},{"id":"c","parent":"b","title":"z","blocks":[]}]}"#;
        let first = adopt(&mut s, loops.as_bytes(), None, &none).unwrap();
        assert_eq!(s.page_tree().unwrap().iter().filter(|p| ["x", "y", "z"].contains(&p.meta.title.as_str())).count(), 3);
        assert_eq!(s.load_blocks(&first).unwrap()[0].text, "");
    }
}
