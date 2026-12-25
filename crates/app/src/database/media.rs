//! What the database reaches outside its block: the notebook's attachments (the files of a
//! "Archivos" cell, stored in the notebook like the drive's), the pictures of the gallery
//! (attachments, local files, and remote pictures only when the app's setting allows them), and
//! the links of the cells (web, mail, phone, page mentions), opened the way the rest of the app
//! opens them (`kinds::open_url` / `open_path`, the page for `folio://open/…`).

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use web_time::Duration;

use folio_core::database::{PropType, Property, Row, value};
use gpui::{AppContext, Context};
use serde_json::Value;

use super::view::{DatabaseView, DbEvent};
use crate::attach;
use crate::image::{self, Source};
use crate::page_ext::ImgState;
use crate::writer::WriterHandle;

/// What the page lends the database (refreshed with every refresh of the page).
#[derive(Clone, Default)]
pub struct DbHost {
    pub writer: Option<WriterHandle>,
    pub page_id: Option<String>,
    /// Id of the block (attachment references are recorded against it).
    pub block_id: String,
    pub cache_dir: Option<PathBuf>,
    /// "Cargar imágenes remotas" in Ajustes.
    pub remote_auto: bool,
}

/// Pictures of the gallery, by address.
#[derive(Default)]
pub struct Media {
    pub images: HashMap<String, ImgState>,
    /// The attachments that came from other devices, seen so far.
    pub arrivals: attach::Arrivals,
    /// Remote pictures the user asked for in this session (&tr!("editor-db-ui-load-image")).
    pub remote_allowed: HashSet<String>,
    /// Files being stored (the "Archivos" chooser shows it).
    pub busy: usize,
    /// The last thing that went wrong with a file, shown in the chooser.
    pub note: Option<String>,
    /// The (page, block) the attachments of the cells were last recorded for.
    refs_for: Option<(Option<String>, String)>,
}

/// Decrypted copies made to open an attachment older than this are deleted.
const TEMP_MAX_AGE: Duration = Duration::from_secs(15 * 60);

/// One entry of a files cell: what it shows and the address it opens. Entries added in this app
/// are `[name](attachments/<hash>.<ext>)`; older ones are a bare path or address.
pub fn file_entry(s: &str) -> (String, String) {
    let spans = folio_core::parse_inline(s);
    if let [one] = spans.as_slice()
        && let Some(link) = &one.link
    {
        let name = if one.text.trim().is_empty() { super::cells::file_name(link) } else { one.text.clone() };
        return (name, link.clone());
    }
    (super::cells::file_name(s), s.trim().to_string())
}

/// The stored form of an attachment entry.
pub fn attachment_entry(name: &str, path: &str) -> String {
    let span = folio_core::Span { text: name.to_string(), marks: Default::default(), link: Some(path.to_string()) };
    folio_interop::inline_to_folio(&[span])
}

const PICTURE_EXT: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// Whether an address names a picture (by its extension; attachments keep theirs).
pub fn is_picture(addr: &str) -> bool {
    let clean = addr.split(['?', '#']).next().unwrap_or(addr);
    let ext = Path::new(clean).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    PICTURE_EXT.contains(&ext.as_str())
}

/// A file path of this computer (`/…`, `C:\…`, `file://…`).
fn is_local_path(s: &str) -> bool {
    s.starts_with("file://") || Path::new(s).is_absolute()
}

/// The link a cell opens: a web address, `mailto:`, `tel:` or a page (`folio://open/…`).
/// Text cells open their first link; the title opens the page it links to.
pub fn cell_link(p: &Property, raw: &Value) -> Option<String> {
    let s = value::display(raw);
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    match p.ty {
        // A path of this computer opens with its program; a bare address is a web page.
        PropType::Url if is_local_path(s) => Some(s.to_string()),
        PropType::Url => Some(if s.contains("://") || s.starts_with("mailto:") { s.to_string() } else { format!("https://{s}") }),
        PropType::Email => Some(format!("mailto:{s}")),
        PropType::Phone => {
            let digits: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
            (!digits.is_empty()).then(|| format!("tel:{digits}"))
        }
        PropType::Text | PropType::AiGenerated => folio_core::parse_inline(s).into_iter().find_map(|sp| sp.link),
        _ => None,
    }
}

impl DatabaseView {
    pub fn set_host(&mut self, host: DbHost, cx: &mut Context<Self>) {
        if self.host.remote_auto != host.remote_auto {
            self.media.images.retain(|_, s| !matches!(s, ImgState::RemoteOff));
            cx.notify();
        }
        self.host = host;
        // The attachments of the cells belong to this block (a pasted or duplicated database
        // too), so the notebook's clean-up never takes them away. Recording is idempotent.
        let key = (self.host.page_id.clone(), self.host.block_id.clone());
        if self.media.refs_for.as_ref() != Some(&key) && self.host.writer.is_some() && self.host.page_id.is_some() {
            self.media.refs_for = Some(key);
            self.record_refs();
        }
    }

    fn record_refs(&self) {
        let (Some(writer), Some(page), Some(db)) = (self.host.writer.as_ref(), self.host.page_id.as_ref(), self.db.as_ref()) else { return };
        for p in db.properties.iter().filter(|p| p.ty == PropType::Files) {
            for r in &db.rows {
                for e in value::list_of(&value::sanitize(p, r.values.get(&p.id))) {
                    if let Source::Attachment(hash) = image::classify(&file_entry(&e).1) {
                        attach::record_ref(writer, hash, page.clone(), self.host.block_id.clone());
                    }
                }
            }
        }
    }

    fn remote_ok(&self, url: &str) -> bool {
        self.host.remote_auto || self.media.remote_allowed.contains(url)
    }

    /// The picture at `addr` as it stands, asking for it to be loaded the first time.
    pub(super) fn picture(&mut self, addr: &str, cx: &mut Context<Self>) -> Option<ImgState> {
        let src = image::classify(addr);
        if src == Source::Empty {
            return None;
        }
        if self.media.arrivals.news() {
            self.media.images.retain(|k, s| attach::is_http_url(k) || !matches!(s, ImgState::Broken(_) | ImgState::Awaited));
        }
        if let Some(st) = self.media.images.get(addr) {
            return Some(st.clone());
        }
        if let Source::Remote(u) = &src
            && !self.remote_ok(u)
        {
            return Some(ImgState::RemoteOff);
        }
        self.media.images.insert(addr.to_string(), ImgState::Loading);
        let since = attach::Arrivals::now();
        let (writer, cache, key) = (self.host.writer.clone(), self.host.cache_dir.clone(), addr.to_string());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    match &src {
                        Source::Remote(url) => attach::fetch_remote(url, cache.as_deref()),
                        _ => attach::fetch(&src, writer.as_ref()),
                    }
                })
                .await;
            this.update(cx, |v, cx| {
                let st = match result {
                    Ok(l) => ImgState::Ready { image: l.image, size: l.size },
                    Err(e) if e.is::<attach::Absent>() && attach::awaited(&key) => ImgState::Awaited,
                    Err(e) => {
                        crate::trace!("database picture: {e:#}");
                        ImgState::Broken(folio_i18n::tr_static!("editor-db-ui-couldnt-load-the-image").into())
                    }
                };
                if matches!(st, ImgState::Broken(_) | ImgState::Awaited) && !attach::is_http_url(&key) && since.stale() {
                    v.media.images.remove(&key);
                } else {
                    v.media.images.insert(key, st);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        Some(ImgState::Loading)
    }

    /// &tr!("editor-db-ui-load-image"): this remote picture loads (this session).
    pub(super) fn allow_remote(&mut self, url: &str, cx: &mut Context<Self>) {
        self.media.remote_allowed.insert(url.to_string());
        self.media.images.remove(url);
        cx.notify();
    }

    /// The address of the picture a gallery card shows: the first picture of its image property
    /// (a files cell, or a URL / text cell holding an address).
    pub(super) fn card_picture(&self, row: &Row, p: &Property) -> Option<String> {
        let v = folio_core::database::resolve(self.db(), row, p, self.ctx).ok()?;
        let items: Vec<String> = match &v {
            Value::Array(_) => value::list_of(&v),
            other => vec![value::display(other)],
        };
        items.into_iter().map(|s| file_entry(&s).1).find(|a| {
            let a = a.strip_prefix("file://").unwrap_or(a);
            !a.is_empty() && (is_picture(a) || attach::is_http_url(a) && p.ty != PropType::Files)
        })
    }

    // ------------------------------------------------------------------ files cells

    /// &tr!("editor-db-ui-choose-a-file"): the native chooser (`FOLIO_DEBUG_PICK_FILE`: paths joined like
    /// PATH, no dialog). The files are stored in the notebook.
    pub(super) fn pick_files(&mut self, row: &str, prop: &str, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let (row, prop) = (row.to_string(), prop.to_string());
        if let Some(p) = std::env::var_os("FOLIO_DEBUG_PICK_FILE") {
            let paths: Vec<PathBuf> = std::env::split_paths(&p).collect();
            self.attach_paths(&row, &prop, paths, cx);
            return;
        }
        let rx = crate::picker::paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(tr!("editor-db-ui-add").into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = rx.await.ok().and_then(|r| r.ok()).flatten() else { return };
            this.update(cx, |v, cx| v.attach_paths(&row, &prop, paths, cx)).ok();
        })
        .detach();
    }

    /// Store `paths` as attachments of the notebook and add them to the cell (one change).
    pub(super) fn attach_paths(&mut self, row: &str, prop: &str, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| folio_store::fs::is_file(&p)).collect();
        if paths.is_empty() {
            return;
        }
        let Some(writer) = self.host.writer.clone() else {
            self.media.note = Some(tr!("editor-db-ui-no-notebook-is-open-to-save-the-file").into());
            cx.notify();
            return;
        };
        let (row, prop) = (row.to_string(), prop.to_string());
        let (page, block) = (self.host.page_id.clone(), self.host.block_id.clone());
        let n = paths.len();
        self.media.busy += n;
        self.media.note = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let w = writer.clone();
            let done: Vec<Result<(attach::Stored, attach::FileInfo), String>> = cx
                .background_spawn(async move {
                    paths
                        .into_iter()
                        .map(|path| {
                            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("archivo").to_string();
                            attach::on_writer(&w, move |s| attach::add_any_file(s, &path)).map_err(|e| format!("{name}: {e:#}"))
                        })
                        .collect()
                })
                .await;
            this.update(cx, |v, cx| {
                v.media.busy = v.media.busy.saturating_sub(n);
                let mut entries = Vec::new();
                let mut failed = Vec::new();
                for r in done {
                    match r {
                        Ok((stored, info)) => {
                            if let Some(page) = page.clone() {
                                attach::record_ref(&writer, stored.hash.clone(), page, block.clone());
                            }
                            entries.push(attachment_entry(&info.name, &stored.path));
                        }
                        Err(e) => failed.push(e),
                    }
                }
                if !entries.is_empty() {
                    v.change(cx, |db| {
                        let Some(p) = db.property(&prop) else { return false };
                        let mut list = value::list_of(&value::sanitize(p, db.row(&row).and_then(|r| r.values.get(&prop))));
                        list.extend(entries);
                        db.set_value(&row, &prop, Value::from(list))
                    });
                }
                if let Some(e) = failed.first() {
                    crate::trace!("database: could not add a file");
                    v.media.note = Some(tr!("editor-db-ui-add-failed", detail = e.to_string()));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Open an entry of a files cell: a web address in the browser, a file with its program,
    /// an attachment through a copy outside the notebook (it may be encrypted inside).
    pub(super) fn open_file(&mut self, entry: &str, cx: &mut Context<Self>) {
        let (name, addr) = file_entry(entry);
        match image::classify(addr.strip_prefix("file://").unwrap_or(&addr)) {
            Source::Remote(u) => crate::kinds::open_url(cx, &u),
            Source::File(p) => {
                if Path::new(&p).is_absolute() {
                    crate::kinds::open_path(cx, Path::new(&p));
                } else {
                    self.media.note = Some(tr!("editor-db-ui-a-relative-path-cant-be-opened").into());
                    cx.notify();
                }
            }
            Source::Empty => {}
            src => {
                let Some(writer) = self.host.writer.clone() else { return };
                let dir = self.host.cache_dir.as_ref().map(|c| c.join("open")).unwrap_or_else(|| std::env::temp_dir().join("folio-open"));
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_spawn(async move {
                            attach::purge_temp(&dir, TEMP_MAX_AGE);
                            let hash = attach::on_writer(&writer, {
                                let src = src.clone();
                                move |s| attach::resolve_hash(s, &src)
                            })
                            .map_err(|e| format!("{e:#}"))?;
                            let dest = dir.join(&hash[..16.min(hash.len())]).join(attach::safe_name(&name));
                            attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| dest)).map_err(|e| format!("{e:#}"))
                        })
                        .await;
                    this.update(cx, |v, cx| match result {
                        Ok(path) => crate::kinds::open_path(cx, &path),
                        Err(e) => {
                            crate::trace!("database: could not open a file: {e}");
                            v.media.note = Some(tr!("editor-db-ui-couldnt-open-the-file-it-isnt-in-the").into());
                            cx.notify();
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    // ------------------------------------------------------------------------ links

    /// Open the link of a cell, if it has one. `true` when something was opened.
    pub(super) fn open_link(&mut self, row: &str, prop: &str, new_tab: bool, cx: &mut Context<Self>) -> bool {
        let Some(db) = &self.db else { return false };
        let (Some(r), Some(p)) = (db.row(row), db.property(prop)) else { return false };
        let raw = r.values.get(prop).cloned().unwrap_or(Value::Null);
        let Some(link) = cell_link(p, &raw) else { return false };
        self.open_address(&link, new_tab, cx);
        true
    }

    pub(super) fn open_address(&mut self, link: &str, new_tab: bool, cx: &mut Context<Self>) {
        if let Some(id) = folio_core::database::page_of_uri(link) {
            // A link to a block of that page lands on it.
            let block = crate::mention::target_of(link).and_then(|(_, b)| b);
            cx.emit(DbEvent::OpenPage { page_id: id, block, new_tab });
            return;
        }
        let low = link.to_ascii_lowercase();
        if is_local_path(link) {
            crate::kinds::open_path(cx, Path::new(link.strip_prefix("file://").unwrap_or(link)));
        } else if low.starts_with("http://") || low.starts_with("https://") {
            crate::kinds::open_url(cx, link);
        } else if low.starts_with("mailto:") || low.starts_with("tel:") {
            open_scheme(cx, link);
        }
    }
}

/// `mailto:` and `tel:` go to the system's handler (`kinds::open_url` only opens web pages).
fn open_scheme(cx: &gpui::App, url: &str) {
    if std::env::var_os("FOLIO_DEBUG_EXTERNAL").is_some() {
        eprintln!("[folio] external open_url: {url}");
        return;
    }
    cx.open_url(url);
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::database::Property;

    #[test]
    fn file_entries_read_their_name_and_address() {
        let e = attachment_entry("informe [v2].pdf", "attachments/abc.pdf");
        assert_eq!(file_entry(&e), ("informe [v2].pdf".to_string(), "attachments/abc.pdf".to_string()));
        assert_eq!(file_entry("/tmp/a b/foto.png"), ("foto.png".to_string(), "/tmp/a b/foto.png".to_string()));
        assert!(is_picture("attachments/abc.PNG") && is_picture("https://x/y.jpg?s=1") && !is_picture("nota.txt"));
    }

    #[test]
    fn cells_open_the_right_address() {
        let link = |ty, s: &str| cell_link(&Property::new("p", "P", ty), &Value::String(s.into()));
        assert_eq!(link(PropType::Url, "example.com").as_deref(), Some("https://example.com"));
        assert_eq!(link(PropType::Url, "https://a.b/c").as_deref(), Some("https://a.b/c"));
        let abs = if cfg!(windows) { r"C:\fotos\a.png" } else { "/fotos/a.png" };
        assert_eq!(link(PropType::Url, abs).as_deref(), Some(abs));
        assert_eq!(link(PropType::Email, "ana@example.com").as_deref(), Some("mailto:ana@example.com"));
        assert_eq!(link(PropType::Phone, "+34 600 00 00").as_deref(), Some("tel:+346000000"));
        assert_eq!(link(PropType::Text, "ver [guía](https://g.es) y más").as_deref(), Some("https://g.es"));
        assert_eq!(link(PropType::Text, "[Plan](folio://open/p1)").as_deref(), Some("folio://open/p1"));
        assert_eq!(link(PropType::Text, "sin enlaces"), None);
        assert_eq!(link(PropType::Number, "3"), None);
    }
}
