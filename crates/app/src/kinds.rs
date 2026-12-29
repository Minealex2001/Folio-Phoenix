//! The page side of the block kinds beyond plain text: state, loading, opening files and links,
//! inserting new blocks (slash menu, paste menu, drops) and the appearance menu.
//!
//! What a kind looks like is in `block_cards.rs` (cards) and `task_view.rs` (tasks); what it
//! stores is in `task_block.rs`, `bookmark.rs`, `file_block.rs` and `appearance.rs`.

use folio_i18n::tr;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use web_time::Duration;

use gpui::{AnyElement, App, Context, Pixels, PathPromptOptions, Point, Window, div, prelude::*, px};
use serde_json::{Map, Value};

use folio_ui::overlays::{MenuItem, MenuLabel, MenuSeparator, Popover, floating_presence};
use folio_ui::prelude::Menu;
use folio_ui::{IconName, tokens};

use crate::appearance::{self, Appearance};
use crate::attach::{self, FileInfo};
use crate::doc::{Doc, Edited};
use crate::history::{Caret, Class};
use crate::image::{self, Source};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::page_ext::{ImgState, MenuKind};
use crate::slash::SlashAction;
use crate::task_view::TaskPopover;
use crate::text;

/// How an attached file looks to the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Loading,
    Ready(FileInfo),
    /// The store has no such attachment (or the local file is gone).
    Missing,
}

/// State of the kinds, one field of `PageExt`.
pub struct KindsState {
    pub task_pop: Option<TaskPopover>,
    /// Attached file information by the block's `url`.
    pub files: RefCell<HashMap<String, FileState>>,
    pub pending: RefCell<Vec<(String, Source)>>,
    /// Kanban blocks: the board of each (by block uid) and what listens to it.
    pub boards: HashMap<u64, (gpui::Entity<crate::kanban_board::BoardView>, gpui::Subscription)>,
    pub boards_dirty: bool,
    /// The board shown full screen (block uid, where the block was relative to the page area).
    pub full: Option<(u64, gpui::Bounds<gpui::Pixels>)>,
    pub full_presence: folio_ui::motion::Presence,
    /// The page area (window coordinates), captured while a board exists.
    pub page_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    /// Drive blocks: a view each, and the full-screen one.
    pub drive: crate::drive_glue::DriveState,
    /// Canvas blocks (`canvas_host.rs`).
    pub cv: crate::canvas_host::CanvasState,
    /// Files seen in the page (`media_host.rs`).
    pub media: crate::media_host::MediaState,
    /// «Página incrustada» blocks (`page_embed_glue.rs`).
    pub embeds: crate::page_embed_glue::EmbedState,
}

impl KindsState {
    pub fn new() -> Self {
        Self { task_pop: None, files: RefCell::new(HashMap::new()), pending: RefCell::new(Vec::new()), boards: HashMap::new(), boards_dirty: true, full: None, full_presence: folio_ui::motion::Presence::new(false), page_bounds: Default::default(), drive: crate::drive_glue::DriveState::new(), cv: Default::default(), media: Default::default(), embeds: Default::default() }
    }
}

/// Per-row data the cards need besides the block itself (built by [`row_ui`]).
#[derive(Default)]
pub struct KindUi {
    pub file: Option<FileState>,
    pub image: Option<ImgState>,
    /// Bookmarks: the web's own icon.
    pub icon: Option<ImgState>,
    /// Breadcrumb blocks: the page's ancestors (page id, title).
    pub crumbs: Vec<(String, gpui::SharedString)>,
    /// Table of contents blocks: level 1-3, block id and text of every heading.
    pub toc: Vec<(u8, String, String)>,
    pub board: Option<gpui::Entity<crate::kanban_board::BoardView>>,
    /// The board is shown full screen: the row keeps its place with an empty frame.
    pub board_full: bool,
    /// Drive blocks: the view, and whether it is shown full screen (the row keeps an empty frame).
    pub drive: Option<gpui::Entity<crate::drive_view::DriveView>>,
    pub drive_full: bool,
    /// Columns and template buttons: the block's view (see `composite_view.rs`).
    pub composite: Option<gpui::AnyView>,
    pub database: Option<gpui::Entity<crate::database::view::DatabaseView>>,
    /// The database is shown full screen (an empty frame keeps its place).
    pub database_full: bool,
    /// Canvas blocks: the canvas and whether it is shown full screen.
    pub canvas: Option<(gpui::Entity<crate::canvas_view::CanvasView>, bool)>,
    /// A file seen in the page, and whether it is shown full screen.
    pub media: Option<(gpui::AnyView, bool)>,
    /// It has just been put in the page: how is it seen?
    pub media_ask: bool,
    /// «Página incrustada» blocks: the live page view (`page_embed.rs`).
    pub embed: Option<gpui::AnyView>,
}

/// Does this block use [`KindUi`]? Its registered type says so (`BlockCaps::host_ui`).
fn needs_ui(name: &str) -> bool {
    crate::slash::registry().block_type(name).is_some_and(|b| b.caps.host_ui)
}

/// The data row `block` needs, asking for what is missing to be loaded (see `start_kind_loads`).
pub fn row_ui(page: &PageView, block: &DocBlock) -> Option<KindUi> {
    let Kind::Other(name) = &block.kind else { return None };
    if !needs_ui(name) {
        return None;
    }
    let mut ui = KindUi::default();
    match &**name {
        "kanban" => {
            ui.board = page.ext.k.boards.get(&block.uid).map(|(e, _)| e.clone());
            ui.board_full = page.ext.k.full.as_ref().is_some_and(|f| f.0 == block.uid);
            return Some(ui);
        }
        "drive" => {
            ui.drive = page.ext.k.drive.views.get(&block.uid).map(|(e, _)| e.clone());
            ui.drive_full = page.ext.k.drive.full.as_ref().is_some_and(|f| f.0 == block.uid);
            return Some(ui);
        }
        "column_list" | "template_button" => {
            ui.composite = page.composite_view(block.uid);
            return Some(ui);
        }
        "database" => {
            ui.database = page.ext.db.views.get(&block.uid).map(|(e, _)| e.clone());
            ui.database_full = page.ext.db.full.as_ref().is_some_and(|f| f.0 == block.uid);
            return Some(ui);
        }
        "canvas" => {
            ui.canvas = crate::canvas_host::row(page, block.uid);
            return Some(ui);
        }
        crate::page_embed_data::KIND => {
            ui.embed = page.ext.k.embeds.views.get(&block.uid).map(|(v, _)| v.clone().into());
            return Some(ui);
        }
        "breadcrumb" => {
            ui.crumbs = page.crumbs.clone();
            return Some(ui);
        }
        "toc" => {
            ui.toc = page
                .doc
                .blocks
                .iter()
                .filter_map(|b| {
                    let level = match b.kind {
                        Kind::H1 => 1,
                        Kind::H2 => 2,
                        Kind::H3 => 3,
                        _ => return None,
                    };
                    let t = crate::tasks::plain_text(&b.source);
                    (!t.trim().is_empty()).then(|| (level, b.id.clone(), t))
                })
                .collect();
            return Some(ui);
        }
        _ => {}
    }
    if &**name == "bookmark" {
        let bm = crate::bookmark::read(block);
        let picture = |address: Option<String>| {
            let address = address?;
            let src = image::classify(&address);
            // From the web only when the setting allows remote pictures (or the user asked for this one).
            if matches!(src, Source::Remote(_)) && !page.remote_ok(&address) {
                return None;
            }
            let key = crate::page_ext::image_key(&src)?;
            let mut map = page.ext.images.borrow_mut();
            let st = map.entry(key.clone()).or_insert_with(|| {
                page.ext.pending_images.borrow_mut().push((key, src));
                ImgState::Loading
            });
            Some(st.clone())
        };
        ui.image = picture(bm.image);
        ui.icon = picture(bm.icon);
        return Some(ui);
    }
    ui.media = crate::media_host::row(page, block.uid);
    ui.media_ask = page.ext.k.media.asking.contains(&block.uid);
    let url = block.extra.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let src = image::classify(&url);
    if src == Source::Empty {
        return Some(ui);
    }
    let st = match &src {
        Source::Remote(u) => FileState::Ready(FileInfo { name: crate::file_block::name_of(u), size: 0, mime: String::new() }),
        _ => {
            let mut map = page.ext.k.files.borrow_mut();
            map.entry(url.clone())
                .or_insert_with(|| {
                    page.ext.k.pending.borrow_mut().push((url.clone(), src.clone()));
                    FileState::Loading
                })
                .clone()
        }
    };
    ui.file = Some(st);
    Some(ui)
}

// ------------------------------------------------------------------ external launches

/// With `FOLIO_DEBUG_EXTERNAL` set, nothing is launched: the request is logged instead.
fn debug_external() -> bool {
    std::env::var_os("FOLIO_DEBUG_EXTERNAL").is_some()
}

/// Open an http(s) address in the default browser.
pub fn open_url(cx: &App, url: &str) {
    let url = url.trim();
    if !attach::is_http_url(url) {
        crate::diag::warn("system: not opening the address (only http and https are opened)", &[("scheme", crate::diag::text(url.split_once(':').map(|(s, _)| s).unwrap_or("?").chars().take(12).collect::<String>()))]);
        return;
    }
    if debug_external() {
        eprintln!("[folio] external open_url: {url}");
        return;
    }
    crate::diag::debug("system: opening an address in the browser", &[("host", crate::cal_accounts::host_of(url))]);
    cx.open_url(url);
}

/// Open a file with the OS default application.
pub fn open_path(cx: &App, path: &Path) {
    if debug_external() {
        eprintln!("[folio] external open_with_system: {}", path.display());
        return;
    }
    crate::diag::debug("system: opening a file with the system app", &[("extension", path.extension().map(|e| crate::diag::text(e.to_string_lossy())).into())]);
    cx.open_with_system(path);
}

/// Where decrypted copies for the default application are written: outside the notebook,
/// one folder per file so equal names do not collide.
pub(crate) fn open_dir(cache: Option<&Path>) -> PathBuf {
    cache.map(|c| c.join("open")).unwrap_or_else(|| std::env::temp_dir().join("folio-open"))
}

/// Copies older than this are deleted whenever a new one is made (and all of them when a
/// notebook is opened).
pub(crate) const TEMP_MAX_AGE: Duration = Duration::from_secs(15 * 60);

impl PageView {
    // -- loading ---------------------------------------------------------------------

    /// Look up (off the UI thread) the files the rendering found no information for.
    pub(crate) fn start_kind_loads(&mut self, reqs: Vec<(String, Source)>, cx: &mut Context<Self>) {
        for (url, src) in reqs {
            let writer = self.writer.clone();
            let since = attach::Arrivals::now();
            cx.spawn(async move |this, cx| {
                let u = url.clone();
                let result = cx
                    .background_spawn(async move {
                        match &src {
                            Source::File(p) => {
                                let path = Path::new(p);
                                folio_store::fs::metadata(path)
                                    .map(|m| FileInfo { name: crate::file_block::name_of(p), size: m.len(), mime: String::new() })
                                    .map_err(|e| e.to_string())
                            }
                            _ => {
                                let writer = writer.ok_or_else(|| "no notebook".to_string())?;
                                let src = src.clone();
                                attach::on_writer(&writer, move |s| attach::file_info(s, &src)).map_err(|e| format!("{e:#}"))
                            }
                        }
                    })
                    .await;
                this.update(cx, |p, cx| {
                    let st = match result {
                        Ok(info) => FileState::Ready(info),
                        Err(e) => {
                            crate::trace!("file {u}: {e}");
                            FileState::Missing
                        }
                    };
                    p.ext.k.files.borrow_mut().insert(u.clone(), st);
                    if since.stale() {
                        p.forget_missing(Some(&u));
                    }
                    p.rows_dirty = true;
                    for i in 0..p.doc.blocks.len() {
                        if p.doc.blocks[i].extra.get("url").and_then(Value::as_str).map(str::trim) == Some(u.as_str()) {
                            p.remeasure_block(i);
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    // -- opening and saving ------------------------------------------------------------

    fn file_source(&self, uid: u64) -> Option<(Source, String)> {
        let b = &self.doc.blocks[self.doc.index_of(uid)?];
        let url = b.extra.get("url").and_then(Value::as_str)?.trim().to_string();
        let name = match self.ext.k.files.borrow().get(&url) {
            Some(FileState::Ready(i)) => i.name.clone(),
            _ => crate::file_block::name_of(&url),
        };
        Some((image::classify(&url), name))
    }

    /// "Abrir": the stored file with the OS default application. Attachments are written to a
    /// temporary copy first (decrypted when the notebook is encrypted); copies are deleted by
    /// age (see [`TEMP_MAX_AGE`]) on the next open and when a notebook is opened.
    pub fn open_file_block(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some((src, name)) = self.file_source(uid) else { return };
        match src {
            Source::Remote(u) => open_url(cx, &u),
            Source::File(p) => open_path(cx, Path::new(&p)),
            Source::Empty => {}
            src => {
                let Some(writer) = self.writer.clone() else { return };
                let dir = open_dir(self.ext.cache_dir.as_deref());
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
                            attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| dest))
                                .map_err(|e| format!("{e:#}"))
                        })
                        .await;
                    this.update(cx, |_, cx| match result {
                        Ok(path) => open_path(cx, &path),
                        Err(e) => crate::diag::warn("attachments: could not open the attached file", &[("error", crate::diag::text(&e))]),
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    /// "Guardar como…": ask where (native dialog) and copy the stored file there. With
    /// `FOLIO_DEBUG_SAVE_DIR` set the dialog is skipped and the file goes to that folder.
    pub fn save_file_block(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some((src, name)) = self.file_source(uid) else { return };
        let Some(writer) = self.writer.clone() else { return };
        let suggested = attach::safe_name(&name);
        let forced = std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(PathBuf::from);
        let ask = forced.is_none().then(|| {
            let dir = dirs_home();
            crate::picker::new_path(cx, &dir, Some(&suggested))
        });
        cx.spawn(async move |this, cx| {
            let dest = match (forced, ask) {
                (Some(dir), _) => Some(dir.join(&suggested)),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(dest) = dest else { return };
            let result = cx
                .background_spawn(async move {
                    match src {
                        Source::File(p) => folio_store::fs::copy(&p, &dest).map(|_| dest).map_err(|e| e.to_string()),
                        Source::Attachment(_) | Source::V1Path(_) => {
                            attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| dest)).map_err(|e| format!("{e:#}"))
                        }
                        _ => Err("nothing to save".to_string()),
                    }
                })
                .await;
            this.update(cx, |_, _| match result {
                Ok(p) => crate::diag::info("attachments: file saved", &[("path", p.as_path().into())]),
                Err(e) => crate::diag::warn("attachments: could not save the file", &[("error", crate::diag::text(&e))]),
            })
            .ok();
        })
        .detach();
    }

    // -- inserting ----------------------------------------------------------------------

    /// Store `path` as an attachment and show it in block `uid` (an empty file/audio/video block)
    /// or, when `uid` is `None`, in a new block of kind `name` after the caret.
    pub fn attach_file(&mut self, name: &'static str, uid: Option<u64>, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let w = writer.clone();
            let result = cx
                .background_spawn(async move { attach::on_writer(&w, move |s| attach::add_any_file(s, &path)).map_err(|e| format!("{e:#}")) })
                .await;
            this.update_in(cx, |p, window, cx| {
                if p.page_id.as_deref() != Some(page.as_str()) {
                    return;
                }
                let (stored, info) = match result {
                    Ok(v) => v,
                    Err(e) => return crate::diag::warn("attachments: could not add the file to the page", &[("error", crate::diag::text(&e))]),
                };
                p.ext.k.files.borrow_mut().insert(stored.path.clone(), FileState::Ready(info.clone()));
                let new_id = Rc::new(RefCell::new(String::new()));
                let sink = new_id.clone();
                let (url, label) = (stored.path.clone(), info.name.clone());
                let target = uid.and_then(|u| p.doc.index_of(u));
                let spec = move |extra: &mut Map<String, Value>| {
                    extra.insert("url".into(), Value::from(url.clone()));
                };
                let at = target.or(p.editing_ix()).or_else(|| p.end_of_page());
                p.structural(window, cx, |doc, now| {
                    let j = match target {
                        Some(ix) => replace_with(doc, ix, name, label.clone(), &spec, now)?,
                        None => insert_kind(doc, at, name, label.clone(), &spec, now)?,
                    };
                    *sink.borrow_mut() = doc.blocks[j].id.clone();
                    Some(trailing_paragraph(doc, j, now))
                });
                let id = new_id.borrow().clone();
                p.ask_how_seen(cx, std::slice::from_ref(&id));
                attach::record_ref(&writer, stored.hash, page, id);
            })
            .ok();
        })
        .detach();
    }

    /// Ask for a file (native dialog; `FOLIO_DEBUG_PICK_FILE` names one without a dialog) for the
    /// file/audio/video block `uid`.
    pub fn pick_file_for(&mut self, name: &'static str, uid: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = std::env::var_os("FOLIO_DEBUG_PICK_FILE") {
            self.attach_file(name, uid, PathBuf::from(p), window, cx);
            return;
        }
        let rx = crate::picker::paths(cx, PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr!("editor-blocks-choose-file").into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()) else { return };
            this.update_in(cx, |p, window, cx| p.attach_file(name, uid, path, window, cx)).ok();
        })
        .detach();
    }

    /// Choosing an entry of the slash menu for one of the new kinds: `ix` is the block the
    /// `/query` was typed in, `rest` its text without the query.
    pub(crate) fn slash_kind_spec(action: SlashAction) -> Option<KindSpec> {
        Some(match action {
            SlashAction::Board => KindSpec { name: "kanban", text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Chart => KindSpec { name: "database", text: folio_core::database::Database::with_chart().encode(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Database => KindSpec { name: "database", text: folio_core::database::Database::empty().encode(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Canvas => KindSpec { name: "canvas", text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Task => KindSpec { name: "task", text: String::new(), extra: Vec::new(), pick: false, edit_title: true },
            SlashAction::Bookmark => KindSpec { name: "bookmark", text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::File => KindSpec { name: "file", text: String::new(), extra: Vec::new(), pick: true, edit_title: false },
            SlashAction::Audio => KindSpec { name: "audio", text: String::new(), extra: Vec::new(), pick: true, edit_title: false },
            SlashAction::Video => KindSpec { name: "video", text: String::new(), extra: Vec::new(), pick: true, edit_title: false },
            SlashAction::Embed => KindSpec { name: "embed", text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Toc => KindSpec { name: "toc", text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Breadcrumb => KindSpec { name: "breadcrumb", text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::PageEmbed => KindSpec { name: crate::page_embed_data::KIND, text: String::new(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Drive => KindSpec { name: "drive", text: crate::drive_data::DriveData::default().encode(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::Columns => KindSpec { name: "column_list", text: crate::composite_view::new_columns_text(), extra: Vec::new(), pick: false, edit_title: false },
            SlashAction::TemplateButton => KindSpec { name: "template_button", text: folio_interop::composite::Template::default_new().encode(), extra: Vec::new(), pick: false, edit_title: false },
            _ => return None,
        })
    }

    /// What a `/` command that has no native action inserts: an empty block of the registered
    /// type it names (an extension's command). The block is drawn by its renderer, or with the
    /// placeholder while there is none.
    pub(crate) fn generic_kind_spec(id: &str) -> Option<KindSpec> {
        let name = crate::slash::registry().command(id)?.block_type()?;
        Some(KindSpec { name, text: String::new(), extra: Vec::new(), pick: false, edit_title: false })
    }

    /// Apply a slash entry that makes one of the new kinds (or a registered type with no native
    /// action). Returns false when the command `id` is not one.
    pub(crate) fn apply_kind_slash(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let spec = match SlashAction::of_id(id) {
            Some(action) => Self::slash_kind_spec(action),
            None => Self::generic_kind_spec(id),
        };
        let Some(spec) = spec else { return false };
        let (Some(ix), Some((text, sel)), Some(s)) = (self.editing_ix(), self.editor_state(cx), self.ext.slash.as_ref()) else {
            self.close_slash(cx);
            return true;
        };
        let start = s.start.min(text.len());
        self.close_slash(cx);
        *self.ext.slash_recent.entry(id.to_string()).or_insert(0) += 1;
        let end = sel.end.clamp(start, text.len());
        let rest = format!("{}{}", &text[..start], &text[end..]);
        let new_uid = Rc::new(Cell::new(None::<u64>));
        let sink = new_uid.clone();
        let name = spec.name;
        let payload = spec.text.clone();
        self.structural(window, cx, move |doc, now| {
            let j = if text::is_blank(&rest) {
                replace_with(doc, ix, name, payload, &|_| {}, now)?
            } else {
                doc.edit_text(ix, &rest, sel, start..start, false, now);
                insert_kind(doc, Some(ix), name, payload, &|_| {}, now)?
            };
            sink.set(Some(doc.blocks[j].uid));
            // A task is typed into straight away; the others leave the caret below.
            if spec.edit_title {
                Some(Edited { caret: Caret { uid: doc.blocks[j].uid, sel: 0..0 } })
            } else {
                Some(trailing_paragraph(doc, j, now))
            }
        });
        if let Some(uid) = new_uid.get() {
            if matches!(name, "bookmark" | "embed") {
                let at = self.ext.slash_anchor;
                self.open_address_popover(uid, at, window, cx);
            } else if spec.pick {
                self.pick_file_for(name, Some(uid), window, cx);
            } else if spec.edit_title {
                self.start_task_editing(uid, None, window, cx);
            } else if name == "column_list" {
                self.composite_focus_first(uid, window, cx);
            } else if name == crate::page_embed_data::KIND {
                self.embed_focus_picker(uid, window, cx);
            }
        }
        true
    }

    /// A song of the player (`kind`: Spotify's, or of another application), after the block being edited (in it, if it is empty) or at the end.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn add_music(&mut self, kind: &'static str, title: String, url: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.hdr.locked {
            return;
        }
        let at = self.editing_ix().or_else(|| self.end_of_page());
        self.structural(window, cx, move |doc, now| {
            let spec = move |extra: &mut Map<String, Value>| {
                if let Some(u) = &url {
                    extra.insert("url".into(), Value::from(u.clone()));
                }
            };
            let blank = at.filter(|i| doc.blocks.get(*i).is_some_and(|b| b.kind.is_text() && text::is_blank(&b.source)));
            let j = match blank {
                Some(i) => replace_with(doc, i, kind, title, &spec, now)?,
                None => insert_kind(doc, at, kind, title, &spec, now)?,
            };
            Some(trailing_paragraph(doc, j, now))
        });
    }

    /// The pasted URL becomes a bookmark (this empty block is converted).
    pub(crate) fn url_to_bookmark(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        self.close_slash(cx);
        let host = crate::paste::host_of(&url).unwrap_or(&url).to_string();
        let (uid, address) = (Rc::new(std::cell::Cell::new(None)), url.clone());
        let made = uid.clone();
        self.structural(window, cx, move |doc, now| {
            let u = url.clone();
            let j = replace_with(
                doc,
                ix,
                "bookmark",
                host,
                &move |extra: &mut Map<String, Value>| {
                    extra.insert("url".into(), Value::from(u.clone()));
                },
                now,
            )?;
            made.set(Some(doc.blocks[j].uid));
            Some(trailing_paragraph(doc, j, now))
        });
        if let Some(uid) = uid.get() {
            self.keep_web(uid, address, cx);
        }
    }

    /// A bookmark just made asks its web, once, for its title, what it is about, its icon and its picture, and keeps
    /// them in the notebook. What the user has written meanwhile stays.
    fn keep_web(&mut self, uid: u64, url: String, cx: &mut Context<Self>) {
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let (w, asked) = (writer.clone(), url.clone());
            let got = cx
                .background_spawn(async move {
                    let k = crate::embed_preview::keep(&asked).ok()?;
                    let store = |bytes: Option<Vec<u8>>| bytes.and_then(|b| attach::store_incoming(&w, attach::Incoming::Bytes { bytes: b, name: None }).ok()).map(|s| s.0);
                    let (image, icon) = (store(k.image), store(k.icon));
                    Some((k.preview, image, icon))
                })
                .await;
            let Some((preview, image, icon)) = got else { return };
            this.update(cx, |p, cx| {
                if p.page_id.as_deref() != Some(page.as_str()) || p.hdr.locked {
                    return;
                }
                let Some(ix) = p.doc.index_of(uid) else { return };
                let mut nb = p.doc.blocks[ix].clone();
                // Changed to another one meanwhile.
                if nb.extra.get("url").and_then(Value::as_str) != Some(url.as_str()) {
                    return;
                }
                let untitled = nb.source.trim().is_empty() || Some(nb.source.as_str()) == crate::paste::host_of(&url);
                if let Some(t) = preview.title.filter(|_| untitled) {
                    nb.source = t;
                }
                let mut put = |key: &str, v: Option<String>| match v {
                    Some(v) => drop(nb.extra.insert(key.into(), Value::from(v))),
                    None => drop(nb.extra.remove(key)),
                };
                put("description", preview.detail);
                put("image", image.as_ref().map(|s| s.path.clone()));
                put("icon", icon.as_ref().map(|s| s.path.clone()));
                nb.refresh();
                let id = nb.id.clone();
                let caret = Caret { uid, sel: 0..0 };
                let now = p.now_ms();
                p.doc.history.seal();
                p.doc.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now);
                p.doc.history.seal();
                p.rows_dirty = true;
                p.remeasure_block(ix);
                p.content_changed(cx);
                for s in [image, icon].into_iter().flatten() {
                    attach::record_ref(&writer, s.hash, page.clone(), id.clone());
                }
            })
            .ok();
        })
        .detach();
    }

    /// The pasted URL becomes an embed card with a preview (this empty block is converted).
    pub(crate) fn url_to_embed(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        self.close_slash(cx);
        // The address of a video or a sound is played here.
        let kind = match crate::file_block::kind_for_name(&crate::file_block::name_of(&url)) {
            "file" => "embed",
            k => k,
        };
        self.structural(window, cx, move |doc, now| {
            let u = url.clone();
            let j = replace_with(doc, ix, kind, String::new(), &move |extra: &mut Map<String, Value>| {
                extra.insert("url".into(), Value::from(u.clone()));
            }, now)?;
            Some(trailing_paragraph(doc, j, now))
        });
    }

    /// Ask for the address of bookmark / embed block `uid`.
    pub(crate) fn open_address_popover(&mut self, uid: u64, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let field = cx.new(|cx| crate::field::TextField::plain("card-url", &tr!("editor-blocks-url-placeholder"), cx));
        if let Some(u) = self.doc.blocks[ix].extra.get("url").and_then(|v| v.as_str()).filter(|u| !u.is_empty()) {
            field.update(cx, |f, cx| f.set_value(u, cx));
        }
        let sub = cx.subscribe(&field, move |this, f, ev: &crate::field::FieldEvent, cx| match ev {
            crate::field::FieldEvent::Submit => {
                let typed = f.read(cx).value().trim().to_string();
                match normalize_address(&typed) {
                    Some(u) => {
                        this.set_card_address(uid, u, cx);
                        this.close_block_menu(cx);
                    }
                    None => f.update(cx, |f, cx| f.fail(cx)),
                }
            }
            crate::field::FieldEvent::Escape => this.close_block_menu(cx),
            crate::field::FieldEvent::Changed => {}
        });
        self.ext.k.task_pop = Some(crate::task_view::TaskPopover { field: field.clone(), month: (1970, 1), scroll: gpui::ScrollHandle::new(), _sub: sub });
        self.open_block_menu(uid, MenuKind::Address, at, cx);
        // The popover layer takes the focus when it first renders; the field takes it after that.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(web_time::Duration::from_millis(60)).await;
            this.update_in(cx, |_, window, cx| {
                let handle = gpui::Focusable::focus_handle(field.read(cx), cx);
                window.focus(&handle, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Store `url` in bookmark / embed block `uid` (one undo step); a bookmark with no title gets the host.
    pub(crate) fn set_card_address(&mut self, uid: u64, url: String, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let now = self.now_ms();
        let mut nb = self.doc.blocks[ix].clone();
        let is_bookmark = matches!(&nb.kind, Kind::Other(n) if &**n == "bookmark");
        let before = nb.extra.get("url").and_then(Value::as_str).map(str::to_string);
        let old_host = nb.extra.get("url").and_then(|v| v.as_str()).and_then(|u| crate::paste::host_of(u)).map(str::to_string);
        nb.extra.insert("url".into(), Value::from(url.clone()));
        if is_bookmark && (nb.source.trim().is_empty() || Some(nb.source.as_str()) == old_host.as_deref()) {
            nb.source = crate::paste::host_of(&url).unwrap_or(&url).to_string();
        }
        nb.refresh();
        let caret = Caret { uid: nb.uid, sel: 0..0 };
        self.doc.history.seal();
        self.doc.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now);
        self.doc.history.seal();
        self.rows_dirty = true;
        self.remeasure_block(ix);
        self.content_changed(cx);
        if is_bookmark && before.as_deref() != Some(url.as_str()) {
            self.keep_web(uid, url, cx);
        }
    }

    pub(crate) fn render_address_popover(&self, uid: u64, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.doc.index_of(uid)?;
        let field = self.ext.k.task_pop.as_ref()?.field.clone();
        let tk = tokens(cx).clone();
        let pop = Popover::new()
            .width(tk.menu_width + tk.space_8)
            .child(folio_ui::primitives::SectionLabel::new(tr!("editor-blocks-address")))
            .child(div().w_full().child(field));
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
        };
        floating_presence(pos, pop, &self.ext.menu_presence, dismiss, cx)
    }

    // -- appearance -----------------------------------------------------------------------

    /// Store `ap` as block `uid`'s appearance (one undo step; all default removes the key).
    pub(crate) fn set_appearance(&mut self, uid: u64, ap: &Appearance, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let now = self.now_ms();
        if self.doc.set_extra(ix, "appearance", ap.to_value(), now) {
            self.doc.history.seal();
            self.rows_dirty = true;
            self.remeasure_block(ix);
            self.content_changed(cx);
        }
    }

    /// The "Apariencia" popover: colour swatches, background swatches, size steps and reset.
    pub(crate) fn render_appearance_menu(&self, uid: u64, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        // It stays open while colours are tried: the block itself is the preview.
        let ix = self.doc.index_of(uid)?;
        let cur = appearance::of(&self.doc.blocks[ix]);
        let tk = tokens(cx).clone();
        let theme = cx.global::<crate::theme::Theme>();
        let swatch = |id: (&'static str, usize), fill: gpui::Hsla, ring: gpui::Hsla, selected: bool, label: &str, glyph: Option<&'static str>| {
            let label = gpui::SharedString::from(label.to_string());
            folio_ui::tap(id)
                .tooltip(folio_ui::primitives::Tooltip::text(label))
                .size(tk.control_sm)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(fill)
                .border_2()
                .border_color(if selected { tk.accent } else { ring })
                .cursor_pointer()
                .text_size(tk.text_xs)
                .when_some(glyph, |d, g| d.text_color(tk.text_secondary).child(g))
        };
        let mut texts = div().flex().flex_wrap().gap(tk.space_1_5);
        let no_color = swatch(("ap-t", 99), tk.chip, tk.border, cur.text.is_none(), &tr!("editor-blocks-default"), Some("A")).on_click(cx.listener({
            let cur = cur.clone();
            move |this, _, _, cx| {
                this.set_appearance(uid, &cur.clone().with_text(None), cx);
            }
        }));
        texts = texts.child(no_color);
        for (n, (role, label)) in appearance::text_roles().into_iter().chain(appearance::colours()).enumerate() {
            let c = appearance::text_color(theme, role).unwrap_or(tk.text);
            let selected = cur.text.as_deref() == Some(role);
            let cur = cur.clone();
            texts = texts.child(
                swatch(("ap-t", n), tk.surface_raised, tk.border, selected, label, Some("A"))
                    .text_color(c)
                    .font_weight(gpui::FontWeight::BOLD)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_appearance(uid, &cur.clone().with_text(Some(role)), cx);
                    })),
            );
        }
        let mut bgs = div().flex().flex_wrap().gap(tk.space_1_5);
        let none = swatch(("ap-b", 99), tk.bg_content, tk.border, cur.bg.is_none(), &tr!("editor-blocks-no-background"), None).on_click(cx.listener({
            let cur = cur.clone();
            move |this, _, _, cx| {
                this.set_appearance(uid, &cur.clone().with_bg(None), cx);
            }
        }));
        bgs = bgs.child(none);
        for (n, (role, label)) in appearance::bg_roles().into_iter().chain(appearance::colours()).enumerate() {
            let (fill, border) = appearance::bg_colors(theme, role).unwrap_or((tk.chip, tk.border));
            let selected = cur.bg.as_deref() == Some(role);
            let cur = cur.clone();
            bgs = bgs.child(swatch(("ap-b", n), fill, border, selected, label, None).on_click(cx.listener(move |this, _, _, cx| {
                this.set_appearance(uid, &cur.clone().with_bg(Some(role)), cx);
            })));
        }
        let mut sizes = div().flex().gap(tk.space_1);
        for (n, (label, f)) in appearance::SCALES.into_iter().enumerate() {
            let selected = (cur.scale - f).abs() < 0.005;
            let cur = cur.clone();
            sizes = sizes.child(
                folio_ui::tap(("ap-s", n))
                    .h(tk.control_sm)
                    .min_w(tk.control_md)
                    .px(tk.space_2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(tk.radius_sm)
                    .cursor_pointer()
                    .text_size(tk.text_sm)
                    .when(selected, |d| d.bg(tk.accent_soft).text_color(tk.text_strong))
                    .when(!selected, |d| d.bg(tk.chip).text_color(tk.text_secondary).hover(|s| s.bg(tk.surface_raised_hover)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_appearance(uid, &cur.clone().with_scale(f), cx);
                    })),
            );
        }
        let reset = MenuItem::new(tr!("editor-blocks-reset")).id(("ap-reset", 0usize)).icon(IconName::Undo2).disabled(cur.is_default()).on_click(cx.listener(
            move |this, _, _, cx| {
                this.set_appearance(uid, &Appearance::default(), cx);
            },
        ));
        let pop = Popover::new()
            .width(nine_wide(&tk))
            .child(folio_ui::primitives::SectionLabel::new(tr!("editor-blocks-text-color")))
            .child(div().px(tk.space_2).child(texts))
            .child(folio_ui::primitives::SectionLabel::new(tr!("editor-blocks-background")))
            .child(div().px(tk.space_2).child(bgs))
            .child(folio_ui::primitives::SectionLabel::new(tr!("editor-blocks-size")))
            .child(div().px(tk.space_2).child(sizes))
            .child(Menu::new().within().width(nine_wide(&tk) - tk.space_4).entry(MenuSeparator).entry(reset));
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
        };
        // A press on an entry must not move the focus: the editor would blur and close this.
        let pop = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(pop);
        floating_presence(pos, pop, &self.ext.menu_presence, dismiss, cx)
    }

    /// The colours of the text: nine of the letters and nine of «Resaltar» (the ones of the selection
    /// ringed), each with its «Quitar». A colour changes the one the selection is in, or puts it.
    pub(crate) fn render_highlight_menu(&self, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::markup::{HighlightOp, InkOp};
        use folio_core::{Highlight, Ink};
        let tk = tokens(cx).clone();
        let marks = cx.global::<crate::theme::Theme>().marks;
        let here = self.editor.as_ref().and_then(|(e, _)| e.read(cx).highlight_here());
        let ink_here = self.editor.as_ref().and_then(|(e, _)| e.read(cx).ink_here());
        let inks = cx.global::<crate::theme::Theme>().inks;
        let swatch = |id: (&'static str, usize), fill: gpui::Hsla, letter: gpui::Hsla, selected: bool, name: &'static str| {
            folio_ui::tap(id)
                .size(tk.control_sm)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(fill)
                .border_2()
                .border_color(if selected { tk.accent } else { tk.border })
                .cursor_pointer()
                .text_size(tk.text_xs)
                .text_color(letter)
                .child("A")
                .tooltip(folio_ui::primitives::Tooltip::text(name))
        };
        let mut row = div().flex().flex_wrap().gap(tk.space_1_5);
        for (n, h) in Highlight::ALL.into_iter().enumerate() {
            row = row.child(swatch(("hl-c", n), crate::theme::mark(&marks, h), tk.text, here == Some(h), highlight_name(h)).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.close_block_menu(cx);
                    this.format(crate::page::Format::Highlight(Some(HighlightOp::Set(h))), window, cx);
                },
            )));
        }
        let mut letters = div().flex().flex_wrap().gap(tk.space_1_5);
        for (n, i) in Ink::ALL.into_iter().enumerate() {
            let look = swatch(("ink-c", n), tk.bg_content, crate::theme::ink(&inks, i), ink_here == Some(i), folio_interop::look::ink_name(i));
            letters = letters.child(look.font_weight(gpui::FontWeight::BOLD).on_click(cx.listener(move |this, _, window, cx| {
                this.close_block_menu(cx);
                this.format(crate::page::Format::Ink(InkOp::Set(i)), window, cx);
            })));
        }
        let plain = MenuItem::new(tr!("editor-blocks-remove-ink")).id(("ink-off", 0usize)).icon(IconName::X).disabled(ink_here.is_none()).on_click(cx.listener(
            move |this, _, window, cx| {
                this.close_block_menu(cx);
                this.format(crate::page::Format::Ink(InkOp::Remove), window, cx);
            },
        ));
        let remove = MenuItem::new(tr!("editor-blocks-remove-highlight")).id(("hl-off", 0usize)).icon(IconName::X).disabled(here.is_none()).on_click(cx.listener(
            move |this, _, window, cx| {
                this.close_block_menu(cx);
                this.format(crate::page::Format::Highlight(Some(HighlightOp::Remove)), window, cx);
            },
        ));
        let pop = Popover::new()
            .width(nine_wide(&tk))
            .child(folio_ui::primitives::SectionLabel::new(tr!("editor-blocks-ink")))
            .child(div().px(tk.space_2).child(letters))
            .child(folio_ui::primitives::SectionLabel::new(tr!("editor-blocks-highlight")))
            .child(div().px(tk.space_2).child(row))
            .child(Menu::new().within().width(nine_wide(&tk) - tk.space_4).entry(MenuSeparator).entry(plain).entry(remove));
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
        };
        // The focus stays in the editor (passive layer, and a press on a swatch must not move it): blurring
        // it would end the editing and lose the selection the colours act on.
        let pop = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(pop);
        if !self.ext.menu_presence.mounted() {
            return None;
        }
        folio_ui::overlays::floating_presence_passive(pos, pop, &self.ext.menu_presence, dismiss)
    }

    /// Open the highlight colours for the block being edited.
    pub(crate) fn open_highlight_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some((uid, _)) = self.editing_block() {
            self.open_block_menu(uid, MenuKind::Highlight, at, cx);
        }
    }

    /// Open the appearance popover of block `uid` where the grip menu was.
    pub(crate) fn open_appearance_menu(&mut self, uid: u64, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.open_block_menu(uid, MenuKind::Appearance, at, cx);
    }

    /// The menu of the new cards (right click): what to do with the file or link.
    pub(crate) fn render_card_menu(&self, uid: u64, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ix = self.doc.index_of(uid)?;
        let b = &self.doc.blocks[ix];
        let Kind::Other(name) = &b.kind else { return None };
        let tk = tokens(cx).clone();
        let mut menu = Menu::new().width(tk.menu_width);
        let item = |label: &str, icon: IconName, f: fn(&mut PageView, u64, &mut Context<PageView>), cx: &mut Context<Self>| {
            MenuItem::new(label).icon(icon).on_click(cx.listener(move |this, _, _, cx| {
                this.close_block_menu(cx);
                f(this, uid, cx);
            }))
        };
        match &**name {
            "bookmark" | "embed" | "spotify" => {
                menu = menu
                    .entry(MenuLabel::new(tr!("editor-blocks-link")))
                    .entry(item(&tr!("editor-blocks-open-browser"), IconName::ExternalLink, |p, u, cx| p.open_card_url(u, cx), cx))
                    .entry(item(&tr!("editor-blocks-copy-address"), IconName::Copy, |p, u, cx| p.copy_card_url(u, cx), cx))
                    .entry(
                        MenuItem::new(tr!("editor-blocks-change-address")).icon(IconName::Link).on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                            let at = ev.position();
                            this.close_block_menu(cx);
                            this.open_address_popover(uid, at, window, cx);
                        })),
                    );
            }
            "file" | "audio" | "video" => {
                menu = menu
                    .entry(MenuLabel::new(tr!("editor-blocks-file")))
                    .entry(item(&tr!("editor-blocks-open"), IconName::ExternalLink, |p, u, cx| p.open_file_block(u, cx), cx))
                    .entry(item(&tr!("editor-blocks-save-as"), IconName::Download, |p, u, cx| p.save_file_block(u, cx), cx));
                if crate::media_host::can(b) {
                    let seen = crate::media_host::in_page(b);
                    let (label, icon) = if seen { (tr!("media-as-file"), IconName::File) } else { (tr!("media-in-page"), IconName::FileText) };
                    menu = menu.entry(MenuItem::new(label).icon(icon).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_block_menu(cx);
                        this.set_in_page(uid, !seen, cx);
                    })));
                    if seen && crate::media_host::is_pdf(b) {
                        menu = menu.entry(MenuItem::new(tr!("media-pdf-bring-text")).icon(IconName::FileText).on_click(cx.listener(move |this, _, window, cx| {
                            this.close_block_menu(cx);
                            this.bring_pdf_text(uid, window, cx);
                        })));
                    }
                }
            }
            _ => return None,
        }
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
        };
        let menu = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(menu);
        floating_presence(pos, menu, &self.ext.menu_presence, dismiss, cx)
    }

    fn card_url(&self, uid: u64) -> Option<String> {
        let b = &self.doc.blocks[self.doc.index_of(uid)?];
        let u = b.extra.get("url").and_then(Value::as_str)?.trim();
        (!u.is_empty()).then(|| u.to_string())
    }

    /// Open the address of a bookmark / embed card in the browser.
    pub fn open_card_url(&mut self, uid: u64, cx: &mut Context<Self>) {
        if let Some(u) = self.card_url(uid) {
            open_url(cx, &u);
        }
    }

    fn copy_card_url(&mut self, uid: u64, cx: &mut Context<Self>) {
        if let Some(u) = self.card_url(uid) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(u));
        }
    }

    /// Forget the copies of attachments made for the default application (a notebook was opened).
    pub(crate) fn purge_open_copies(&self) {
        attach::purge_temp(&open_dir(self.ext.cache_dir.as_deref()), Duration::ZERO);
        attach::purge_temp(&open_dir(self.ext.cache_dir.as_deref()).with_file_name("play"), Duration::ZERO);
    }
}

pub(crate) fn dirs_home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// What a slash entry makes.
pub struct KindSpec {
    pub name: &'static str,
    pub text: String,
    pub extra: Vec<(String, Value)>,
    /// Ask for a file right after inserting it.
    pub pick: bool,
    /// Type into the new block at once.
    pub edit_title: bool,
}

pub use folio_web::preview::typed_address as normalize_address;

/// Replace block `ix` (kept id) by a block of kind `name` with `text` and the extras `spec` sets.
/// Returns the index of the block.
pub fn replace_with(doc: &mut Doc, ix: usize, name: &str, text: String, spec: &dyn Fn(&mut Map<String, Value>), now: u64) -> Option<usize> {
    let b = doc.blocks.get(ix)?;
    let mut nb = b.clone();
    nb.set_kind(Kind::Other(name.into()));
    nb.source = text;
    spec(&mut nb.extra);
    nb.refresh();
    let caret = Caret { uid: nb.uid, sel: 0..0 };
    doc.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now);
    Some(ix)
}

/// Insert a new block of kind `name` after `at` (at the top when `None`) at that block's depth.
pub fn insert_kind(doc: &mut Doc, at: Option<usize>, name: &str, text: String, spec: &dyn Fn(&mut Map<String, Value>), now: u64) -> Option<usize> {
    let depth = at.and_then(|i| doc.blocks.get(i)).map_or(0, |b| b.depth);
    let mut b = doc.new_block(Kind::Other(name.into()), depth, text);
    spec(&mut b.extra);
    b.refresh();
    let j = at.map_or(0, |i| i + 1);
    doc.insert_after(at, b, now)?;
    Some(j)
}

/// After inserting a non-text block at `j`: the caret goes to the block below (or to a new empty
/// paragraph when it is the last one).
pub(crate) fn trailing_paragraph(doc: &mut Doc, j: usize, now: u64) -> Edited {
    if let Some(next) = doc.blocks.get(j + 1)
        && next.kind.is_text()
        && doc.same_place(j, j + 1)
    {
        return Edited { caret: Caret { uid: next.uid, sel: 0..0 } };
    }
    let depth = doc.blocks[j].depth;
    let p = doc.new_block(Kind::Paragraph, depth, String::new());
    let uid = p.uid;
    doc.insert_after(Some(j), p, now);
    Edited { caret: Caret { uid, sel: 0..0 } }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `FOLIO_SEED_DIR=<dir>` and `FOLIO_SEED_FILE=<file>` set, makes an ENCRYPTED test notebook
    /// (password `Prueba-Alfa-2026`) with a page holding a file, an audio and a video block that
    /// share that attachment; for driving the app by hand. Does nothing otherwise.
    #[test]
    fn seed_encrypted_file_notebook() {
        let (Ok(dir), Ok(file)) = (std::env::var("FOLIO_SEED_DIR"), std::env::var("FOLIO_SEED_FILE")) else { return };
        let opts = || folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024, ..Default::default() };
        let made = crate::opener::create_notebook_with(
            Path::new(&dir),
            "Cifrada",
            "leaf",
            Some(("Prueba-Alfa-2026", folio_store::KdfParams::insecure_fast_for_tests())),
            false,
        )
        .unwrap();
        let mut st = crate::keys::open_store(&made.info.db, opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        let (stored, info) = attach::add_any_file(&mut st, Path::new(&file)).unwrap();
        for kind in ["file", "audio", "video"] {
            let mut extra = Map::new();
            extra.insert("url".into(), Value::from(stored.path.clone()));
            let b = folio_core::Block { id: String::new(), kind: kind.into(), text: info.name.clone(), depth: 0, checked: None, extra };
            st.insert_block(&pid, None, None, &b).unwrap();
        }
        st.checkpoint().unwrap();
        drop(st);
        crate::keys::forget(&made.info.db);
    }

    fn doc_of(texts: &[&str]) -> Doc {
        let blocks = texts
            .iter()
            .enumerate()
            .map(|(i, t)| DocBlock::new_text(i as u64, format!("b{i}"), Kind::Paragraph, 0, t.to_string()))
            .collect();
        Doc::new(blocks, Some("p"))
    }

    #[test]
    fn replacing_a_blank_block_keeps_its_id_and_sets_extras_in_one_undo_step() {
        let mut doc = doc_of(&["", "after"]);
        let j = replace_with(&mut doc, 0, "bookmark", "host".into(), &|e| {
            e.insert("url".into(), Value::from("https://a.org/x"));
        }, 1).unwrap();
        assert_eq!(j, 0);
        let b = &doc.blocks[0];
        assert_eq!((b.id.as_str(), b.type_name.as_str(), b.source.as_str()), ("b0", "bookmark", "host"));
        assert_eq!(b.extra.get("url").and_then(Value::as_str), Some("https://a.org/x"));
        doc.undo().unwrap();
        assert_eq!(doc.blocks[0].type_name, "paragraph");
        assert!(doc.blocks[0].extra.get("url").is_none());
        doc.redo().unwrap();
        assert_eq!(doc.blocks[0].extra.get("url").and_then(Value::as_str), Some("https://a.org/x"));
    }

    #[test]
    fn inserting_goes_after_the_block_at_its_depth() {
        let mut doc = doc_of(&["a", "b"]);
        doc.blocks[0].depth = 2;
        let j = insert_kind(&mut doc, Some(0), "file", "x.pdf".into(), &|e| {
            e.insert("url".into(), Value::from("attachments/h.pdf"));
        }, 1)
        .unwrap();
        assert_eq!(j, 1);
        assert_eq!((doc.blocks[1].depth, doc.blocks[1].type_name.as_str()), (2, "file"));
        assert_eq!(doc.blocks.len(), 3);
        let e = trailing_paragraph(&mut doc, 1, 2);
        assert_eq!(e.caret.uid, doc.blocks[2].uid);
    }

    #[test]
    fn host_data_follows_the_registry() {
        let with: Vec<&str> = ["file", "audio", "video", "bookmark", "breadcrumb", "toc", "kanban", "drive", "column_list", "template_button", "database", "canvas", "pageEmbed"].to_vec();
        for t in crate::slash::registry().block_types() {
            assert_eq!(needs_ui(&t.type_name), with.contains(&t.type_name.as_str()), "{}", t.type_name);
        }
        assert!(!needs_ui("com.ejemplo.github.issue"));
    }

    #[test]
    fn an_extension_command_inserts_its_registered_type() {
        // Folio's own commands have a native action; none falls to the generic path.
        assert!(PageView::generic_kind_spec("folio.command.paragraph").is_some_and(|s| s.name == "paragraph"));
        assert!(PageView::generic_kind_spec("folio.command.insert-date").is_none());
        assert!(PageView::generic_kind_spec("com.ejemplo.github.issues").is_none());
    }

    #[test]
    fn slash_specs_cover_the_new_entries() {
        for a in [SlashAction::Task, SlashAction::Board, SlashAction::Bookmark, SlashAction::File, SlashAction::Audio, SlashAction::Video, SlashAction::Embed, SlashAction::Canvas] {
            assert!(PageView::slash_kind_spec(a).is_some(), "{a:?}");
        }
        assert!(PageView::slash_kind_spec(SlashAction::Table).is_none());
        assert!(PageView::slash_kind_spec(SlashAction::File).unwrap().pick);
    }
}

/// How wide a popover is for nine swatches in a row.
fn nine_wide(t: &folio_ui::Tokens) -> gpui::Pixels {
    // (its border too)
    let w = t.control_sm * 9. + t.space_1_5 * 8. + (t.space_3 + t.space_2) * 2. + px(2.);
    // On a narrow phone they go in two rows.
    t.phone.map_or(w, |p| w.min(p - t.space_6))
}

/// The name of a highlight colour (menu tooltips).
pub(crate) fn highlight_name(h: folio_core::Highlight) -> &'static str {
    folio_core::Ink::from_name(h.id()).map_or("", folio_interop::look::ink_name)
}

/// «Resaltar» as a split button for the format bars: the highlighter (a strip under it in the colour it
/// will use) and a chevron that opens the colours.
pub(crate) fn highlight_button(
    id: &'static str,
    disabled: bool,
    main: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    menu: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx).clone();
    let colour = crate::theme::mark(&cx.global::<crate::theme::Theme>().marks, crate::editor::last_highlight());
    let tip = tr!("editor-blocks-highlight-with", shortcut = crate::keymap::text("highlight"));
    let part = |sub: &'static str| {
        folio_ui::tap((id, if sub == "m" { 0usize } else { 1 }))
            .h(px(28.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(t.radius_sm)
            .when(!disabled, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
            .when(disabled, |d| d.opacity(0.4))
    };
    let main_el = part("m")
        .w(px(26.))
        .gap(px(2.))
        .child(folio_ui::Icon::new(IconName::Highlighter).size(t.icon_md).color(t.text_secondary))
        .child(div().w(px(14.)).h(px(3.)).rounded(px(1.5)).bg(colour))
        .tooltip(folio_ui::primitives::Tooltip::text(tip))
        .when(!disabled, |d| d.on_click(main));
    let chevron = part("c")
        .w(px(14.))
        .child(folio_ui::Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_muted))
        .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-blocks-text-colours")))
        .when(!disabled, |d| d.on_click(menu));
    div().flex().items_center().child(main_el).child(chevron).into_any_element()
}
