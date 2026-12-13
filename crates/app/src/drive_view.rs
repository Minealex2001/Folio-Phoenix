//! The `drive` block of a page: visual folders of attached files, as a grid or a list. One
//! `DriveView` per block, kept in step with the page by `drive_glue.rs`. It never writes the
//! page itself: every change goes out as [`DriveEvent::Changed`] with the new block text (one
//! undo step of the page) and new data comes back through [`DriveView::set_source`].
//!
//! What the block stores and the operations on it are `drive_data.rs`; the files themselves are
//! attachments of the notebook (`attach.rs`), opened, saved and added here on background threads.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use folio_ui::overlays::floating;
use folio_ui::primitives::SectionLabel;
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{
    AnimationExt, AnyElement, ClickEvent, Context, CursorStyle, Entity, EventEmitter, ExternalPaths, FocusHandle, Focusable, FontWeight, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit, ParentElement, PathPromptOptions, Pixels, Point, Render, ScrollHandle, SharedString,
    Styled, Subscription, Window, div, prelude::*, px,
};

use crate::attach;
use crate::clock::{self, Clock};
use crate::drive_data::{DriveData, Entry, FileType, ViewType, file_type_for, has_thumbnail};
use crate::field::{FieldEvent, TextField};
use crate::file_block;
use crate::image::{self, Source};
use crate::writer::WriterHandle;

/// Height of the block in a page (the content scrolls inside it).
pub const BLOCK_H: f32 = 440.;
const TILE_W: f32 = 148.;
const TILE_H: f32 = 130.;
/// Files over this size get no thumbnail (the icon is shown).
const THUMB_MAX: u64 = 12 * 1024 * 1024;
/// Thumbnails loaded at the same time.
const THUMB_PARALLEL: usize = 4;
/// Temporary copies made to open a file are deleted after this long.
const TEMP_MAX_AGE: Duration = Duration::from_secs(15 * 60);
/// How long a notice stays.
const NOTICE_SECS: u64 = 7;

/// What the host (the page) tells the view about the notebook.
#[derive(Clone, Default)]
pub struct DriveHost {
    pub writer: Option<WriterHandle>,
    pub page_id: Option<String>,
    /// Id of the block (attachment references are recorded against it).
    pub block_id: String,
    pub cache_dir: Option<PathBuf>,
    /// Title of the page, shown under the title in full screen.
    pub page_title: String,
}

/// A change the view asks its host for.
#[derive(Clone, Debug)]
pub enum DriveEvent {
    /// The block text is now this (one undo step).
    Changed(String),
    /// Expand to the whole page area (`true`) or come back.
    Fullscreen(bool),
}

/// What is being dragged inside the block: entries and folders by id.
#[derive(Clone)]
struct DragItem {
    ids: Vec<String>,
    label: SharedString,
    icon: IconName,
}

struct DragGhost(DragItem);

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let n = self.0.ids.len();
        div()
            .h(t.control_md)
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.accent_border)
            .shadow(t.shadow_raised())
            .text_size(t.text_sm)
            .text_color(t.text_strong)
            .child(Icon::new(self.0.icon).size(t.icon_md).color(t.accent))
            .child(div().max_w(px(220.)).truncate().child(self.0.label.clone()))
            .when(n > 1, |d| d.child(div().px(t.space_1_5).rounded(t.radius_full).bg(t.accent).text_color(t.on_accent).text_size(t.text_xs).child(SharedString::from(n.to_string()))))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum MoveTarget {
    Items(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
enum Menu {
    Entry(String),
    Folder(String),
    MoveTo(MoveTarget),
    Color(String),
}

#[derive(Clone, Debug, PartialEq)]
enum EditTarget {
    Folder(String),
    Entry(String),
}

struct Edit {
    target: EditTarget,
    field: Entity<TextField>,
    _sub: Subscription,
}

struct Notice {
    text: String,
    /// The data before a delete, to give back with "Deshacer".
    undo: Option<DriveData>,
    epoch: usize,
}

enum Thumb {
    Loading,
    Ready(Arc<gpui::Image>),
    None,
}

/// One folder or file as the view shows it.
#[derive(Clone)]
struct Row {
    id: String,
    folder: bool,
    name: String,
    /// Under the name: size, or the number of items of a folder.
    sub: String,
    icon: IconName,
    color: Option<i64>,
    thumb: Option<String>,
    kind: &'static str,
    size: String,
    when: String,
    /// Folder path of a search result.
    place: String,
}

pub struct DriveView {
    data: Option<DriveData>,
    /// The block text the data was read from or written as.
    raw: String,
    host: DriveHost,
    cwd: Option<String>,
    selected: Vec<String>,
    search: Entity<TextField>,
    _search_sub: Subscription,
    query: String,
    edit: Option<Edit>,
    menu: Option<(Menu, Point<Pixels>)>,
    notice: Option<Notice>,
    notice_epoch: usize,
    thumbs: HashMap<String, Thumb>,
    inflight: usize,
    busy: usize,
    /// Added in this session: they pop in.
    fresh: HashSet<String>,
    /// Being deleted: they fade out first.
    leaving: HashSet<String>,
    nav_epoch: usize,
    full: bool,
    pub(crate) focus: FocusHandle,
    scroll: ScrollHandle,
    root: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
}

impl EventEmitter<DriveEvent> for DriveView {}

impl Focusable for DriveView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// ARGB of the old app (`colorValue`) as a colour.
fn argb(c: i64) -> Hsla {
    gpui::rgb((c & 0x00FF_FFFF) as u32).into()
}

/// The folder colours offered (ARGB, material shades like the old app's picker).
const SWATCHES: [(i64, &str); 8] = [
    (0xFFE5_7373, "Rojo"),
    (0xFFFF_B74D, "Naranja"),
    (0xFFFF_D54F, "Amarillo"),
    (0xFF81_C784, "Verde"),
    (0xFF4D_B6AC, "Turquesa"),
    (0xFF64_B5F6, "Azul"),
    (0xFF95_75CD, "Violeta"),
    (0xFFF0_6292, "Rosa"),
];

impl DriveView {
    pub fn new(host: DriveHost, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextField::plain("dv-search", "Buscar archivos…", cx).icon(IconName::Search).max_chars(80));
        let sub = cx.subscribe_in(&search, window, |this, f, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Changed => {
                let q = f.read(cx).value().trim().to_string();
                if q != this.query {
                    this.query = q;
                    this.nav_epoch += 1;
                    cx.notify();
                }
            }
            FieldEvent::Escape => {
                f.update(cx, |f, cx| f.clear(cx));
                window.focus(&this.focus, cx);
            }
            FieldEvent::Submit => window.focus(&this.focus, cx),
        });
        Self {
            data: DriveData::parse(text),
            raw: text.to_string(),
            host,
            cwd: None,
            selected: Vec::new(),
            search,
            _search_sub: sub,
            query: String::new(),
            edit: None,
            menu: None,
            notice: None,
            notice_epoch: 0,
            thumbs: HashMap::new(),
            inflight: 0,
            busy: 0,
            fresh: HashSet::new(),
            leaving: HashSet::new(),
            nav_epoch: 0,
            full: false,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            root: Default::default(),
        }
    }

    pub fn set_host(&mut self, host: DriveHost) {
        self.host = host;
    }

    /// New block text from the page (nothing happens when it is what the view already has).
    pub fn set_source(&mut self, text: &str, cx: &mut Context<Self>) {
        if text == self.raw {
            return;
        }
        self.raw = text.to_string();
        self.data = DriveData::parse(text);
        self.after_external_change();
        cx.notify();
    }

    fn after_external_change(&mut self) {
        let Some(d) = &self.data else { return };
        if self.cwd.as_deref().is_some_and(|c| d.folder(c).is_none()) {
            self.cwd = None;
        }
        self.selected.retain(|s| d.folder(s).is_some() || d.entry(s).is_some());
        if self.edit.as_ref().is_some_and(|e| match &e.target {
            EditTarget::Folder(i) => d.folder(i).is_none(),
            EditTarget::Entry(i) => d.entry(i).is_none(),
        }) {
            self.edit = None;
        }
        self.leaving.clear();
        self.notice = None;
    }

    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            cx.notify();
        }
    }

    pub fn root_bounds(&self) -> gpui::Bounds<Pixels> {
        self.root.get()
    }

    // ------------------------------------------------------------------ changes

    fn commit(&mut self, data: DriveData, cx: &mut Context<Self>) {
        let text = data.encode();
        self.raw = text.clone();
        self.data = Some(data);
        cx.emit(DriveEvent::Changed(text));
        cx.notify();
    }

    /// Apply `f` to a copy of the data and write it when it changed.
    fn mutate(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut DriveData) -> bool) -> bool {
        let Some(mut d) = self.data.clone() else { return false };
        if !f(&mut d) {
            return false;
        }
        self.commit(d, cx);
        true
    }

    fn say(&mut self, text: impl Into<String>, undo: Option<DriveData>, cx: &mut Context<Self>) {
        self.notice_epoch += 1;
        let epoch = self.notice_epoch;
        self.notice = Some(Notice { text: text.into(), undo, epoch });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(NOTICE_SECS)).await;
            this.update(cx, |t, cx| {
                if t.notice.as_ref().is_some_and(|n| n.epoch == epoch) {
                    t.notice = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn navigate(&mut self, to: Option<String>, cx: &mut Context<Self>) {
        self.cwd = to;
        self.selected.clear();
        self.edit = None;
        self.nav_epoch += 1;
        self.fresh.clear();
        cx.notify();
    }

    pub(crate) fn set_view_type(&mut self, v: ViewType, cx: &mut Context<Self>) {
        if self.mutate(cx, |d| d.set_view(v)) {
            self.nav_epoch += 1;
        }
    }

    fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            self.clear_search(cx);
        }
        let parent = self.cwd.clone();
        let mut id = String::new();
        let sink = &mut id;
        self.mutate(cx, |d| {
            *sink = d.add_folder(parent.as_deref(), "Nueva carpeta");
            true
        });
        if !id.is_empty() {
            self.fresh.insert(id.clone());
            self.selected = vec![id.clone()];
            self.start_edit(EditTarget::Folder(id), window, cx);
        }
    }

    fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.search.update(cx, |f, cx| f.clear(cx));
        self.query.clear();
    }

    fn start_edit(&mut self, target: EditTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let name = match &target {
            EditTarget::Folder(i) => d.folder(i).map(|f| f.name.clone()),
            EditTarget::Entry(i) => d.entry(i).map(|e| e.name.clone()),
        };
        let Some(name) = name else { return };
        let id = format!("dv-edit-{}", self.host.block_id);
        let field = cx.new(|cx| TextField::plain(&id, "Nombre", cx).max_chars(120));
        field.update(cx, |f, cx| {
            f.set_value(&name, cx);
            f.select_all(cx);
        });
        let sub = cx.subscribe_in(&field, window, |this, f, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().to_string();
                this.finish_edit(Some(v), window, cx);
            }
            FieldEvent::Escape => this.finish_edit(None, window, cx),
            FieldEvent::Changed => {}
        });
        let handle = Focusable::focus_handle(field.read(cx), cx);
        window.focus(&handle, cx);
        self.edit = Some(Edit { target, field, _sub: sub });
        self.menu = None;
        cx.notify();
    }

    fn finish_edit(&mut self, value: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.edit.take() else { return };
        if let Some(v) = value {
            match e.target {
                EditTarget::Folder(id) => {
                    self.mutate(cx, |d| d.rename_folder(&id, &v));
                }
                EditTarget::Entry(id) => {
                    self.mutate(cx, |d| d.rename_entry(&id, &v));
                }
            }
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Delete `ids` (entries and folders): they fade out, then go; "Deshacer" brings them back.
    fn delete_items(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone() else { return };
        let n = ids.iter().filter(|i| d.entry(i).is_some() || d.folder(i).is_some()).count();
        if n == 0 {
            return;
        }
        let name = ids.iter().find_map(|i| d.entry(i).map(|e| e.name.clone()).or_else(|| d.folder(i).map(|f| f.name.clone()))).unwrap_or_default();
        let msg = if n == 1 { format!("«{name}» eliminado") } else { format!("{n} elementos eliminados") };
        self.leaving = ids.iter().cloned().collect();
        self.selected.clear();
        self.menu = None;
        cx.notify();
        let hold = if tokens(cx).reduce_motion { Duration::from_millis(1) } else { tokens(cx).motion_base };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold).await;
            this.update(cx, |t, cx| {
                let before = t.data.clone();
                let ok = t.mutate(cx, |d| {
                    let mut any = false;
                    for i in &ids {
                        if d.folder(i).is_some() {
                            any |= !d.delete_folder(i).is_empty();
                        } else {
                            any |= d.delete_entry(i);
                        }
                    }
                    any
                });
                t.leaving.clear();
                if ok {
                    t.say(msg, before, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn undo_notice(&mut self, cx: &mut Context<Self>) {
        let Some(n) = self.notice.take() else { return };
        if let Some(prev) = n.undo {
            self.commit(prev, cx);
            self.say("Restaurado", None, cx);
        }
    }

    fn move_items(&mut self, ids: &[String], to: Option<String>, cx: &mut Context<Self>) {
        let ids = ids.to_vec();
        let target = to.clone();
        let moved = self.mutate(cx, |d| {
            let mut any = false;
            for i in &ids {
                if d.folder(i).is_some() {
                    any |= d.move_folder(i, target.as_deref());
                } else {
                    any |= d.move_entry(i, target.as_deref());
                }
            }
            any
        });
        if moved {
            let place = self.data.as_ref().map(|d| d.path_label(to.as_deref())).filter(|p| !p.is_empty()).unwrap_or_else(|| "Todos los archivos".into());
            let n = ids.len();
            self.say(if n == 1 { format!("Movido a «{place}»") } else { format!("{n} elementos movidos a «{place}»") }, None, cx);
            self.selected.clear();
        }
    }

    // ------------------------------------------------------------------ adding files

    /// "Añadir archivos": the native picker (`FOLIO_DEBUG_PICK_FILE`: paths joined like PATH, no dialog).
    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.cwd.clone();
        if let Some(p) = std::env::var_os("FOLIO_DEBUG_PICK_FILE") {
            let paths: Vec<PathBuf> = std::env::split_paths(&p).collect();
            self.add_paths(paths, folder, cx);
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Añadir archivos".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = rx.await.ok().and_then(|r| r.ok()).flatten() else { return };
            this.update(cx, |t, cx| t.add_paths(paths, folder, cx)).ok();
        })
        .detach();
    }

    /// Store files (and the files of dropped folders, which become folders of the drive) as
    /// attachments and add them to `folder`. One change for all of them.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, folder: Option<String>, cx: &mut Context<Self>) {
        let plan = plan_import(&paths);
        if plan.is_empty() {
            return;
        }
        let Some(writer) = self.host.writer.clone() else {
            self.say("No hay ninguna libreta abierta para guardar los archivos", None, cx);
            return;
        };
        let (page, block) = (self.host.page_id.clone(), self.host.block_id.clone());
        let n = plan.len();
        self.busy += n;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let w = writer.clone();
            let done: Vec<(Vec<String>, Result<(attach::Stored, attach::FileInfo), String>, String)> = cx
                .background_spawn(async move {
                    plan.into_iter()
                        .map(|(dirs, path)| {
                            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("archivo").to_string();
                            let r = attach::on_writer(&w, move |s| attach::add_any_file(s, &path)).map_err(|e| format!("{e:#}"));
                            (dirs, r, name)
                        })
                        .collect()
                })
                .await;
            this.update(cx, |t, cx| {
                t.busy = t.busy.saturating_sub(n);
                let mut failed = Vec::new();
                let now = Clock::now().now_ms;
                let mut added = Vec::new();
                let mut refs = Vec::new();
                let target = folder.clone();
                let ok = t.mutate(cx, |d| {
                    let mut any = false;
                    for (dirs, r, name) in done {
                        match r {
                            Ok((stored, info)) => {
                                let mut parent = d.valid_folder(target.as_deref()).map(str::to_string);
                                for dir in dirs {
                                    let existing = d.list(parent.as_deref()).folders.iter().find(|f| f.name == dir).map(|f| f.id.clone());
                                    parent = Some(existing.unwrap_or_else(|| d.add_folder(parent.as_deref(), &dir)));
                                }
                                let mut e = Entry::new(&info.name, &stored.path, parent, Some(info.size), now);
                                e.file_type = file_type_for(&info.name);
                                added.push(e.id.clone());
                                refs.push(stored.hash);
                                d.entries.push(e);
                                any = true;
                            }
                            Err(e) => failed.push(format!("{name}: {e}")),
                        }
                    }
                    any
                });
                if ok {
                    t.fresh.extend(added);
                    if let (Some(page), w) = (page.clone(), writer.clone()) {
                        for h in refs {
                            attach::record_ref(&w, h, page.clone(), block.clone());
                        }
                    }
                    if failed.is_empty() {
                        t.say(if n == 1 { "Archivo añadido".to_string() } else { format!("{n} archivos añadidos") }, None, cx);
                    }
                }
                if !failed.is_empty() {
                    crate::trace!("drive: could not add: {}", failed.join("; "));
                    t.say(format!("No se pudo añadir: {}", failed[0]), None, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ open and save

    fn source_of(&self, id: &str) -> Option<(Source, String)> {
        let e = self.data.as_ref()?.entry(id)?;
        Some((image::classify(&e.url), e.name.clone()))
    }

    fn open_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((src, name)) = self.source_of(id) else { return };
        match src {
            Source::Remote(u) => crate::kinds::open_url(cx, &u),
            Source::File(p) => crate::kinds::open_path(cx, Path::new(&p)),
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
                    this.update(cx, |t, cx| match result {
                        Ok(path) => crate::kinds::open_path(cx, &path),
                        Err(e) => {
                            crate::trace!("drive: could not open: {e}");
                            t.say("No se pudo abrir el archivo: no está en la libreta", None, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    /// "Guardar una copia…" (`FOLIO_DEBUG_SAVE_DIR` skips the dialog).
    fn save_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((src, name)) = self.source_of(id) else { return };
        let Some(writer) = self.host.writer.clone() else { return };
        let suggested = attach::safe_name(&name);
        let forced = std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(PathBuf::from);
        let ask = forced.is_none().then(|| {
            let home = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
            cx.prompt_for_new_path(&home, Some(&suggested))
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
                        Source::File(p) => std::fs::copy(&p, &dest).map(|_| dest).map_err(|e| e.to_string()),
                        Source::Attachment(_) | Source::V1Path(_) => attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| dest)).map_err(|e| format!("{e:#}")),
                        _ => Err("nada que guardar".to_string()),
                    }
                })
                .await;
            this.update(cx, |t, cx| match result {
                Ok(p) => {
                    eprintln!("[folio] file saved to {}", p.display());
                    let shown = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    t.say(format!("Copia guardada: {shown}"), None, cx);
                }
                Err(e) => {
                    eprintln!("[folio] could not save the file: {e}");
                    t.say("No se pudo guardar la copia", None, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ thumbnails

    fn ensure_thumbs(&mut self, urls: &[String], cx: &mut Context<Self>) {
        for url in urls {
            if self.inflight >= THUMB_PARALLEL {
                break;
            }
            if self.thumbs.contains_key(url) {
                continue;
            }
            let Some(writer) = self.host.writer.clone() else { return };
            self.thumbs.insert(url.clone(), Thumb::Loading);
            self.inflight += 1;
            let (u, src) = (url.clone(), image::classify(url));
            cx.spawn(async move |this, cx| {
                let loaded = cx.background_spawn(async move { attach::fetch(&src, Some(&writer)).ok() }).await;
                this.update(cx, |t, cx| {
                    t.inflight = t.inflight.saturating_sub(1);
                    t.thumbs.insert(u, loaded.map(|l| Thumb::Ready(l.image)).unwrap_or(Thumb::None));
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    // ------------------------------------------------------------------ input

    fn click_item(&mut self, id: &str, folder: bool, ev: &ClickEvent, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        if ev.click_count() >= 2 && !m.control && !m.platform && !m.shift {
            if folder {
                self.clear_search(cx);
                self.navigate(Some(id.to_string()), cx);
            } else {
                self.open_entry(id, cx);
            }
            return;
        }
        if m.control || m.platform || m.shift {
            match self.selected.iter().position(|s| s == id) {
                Some(p) => {
                    self.selected.remove(p);
                }
                None => self.selected.push(id.to_string()),
            }
        } else {
            self.selected = vec![id.to_string()];
        }
        cx.notify();
    }

    fn open_menu_for(&mut self, id: &str, folder: bool, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.selected.iter().any(|s| s == id) {
            self.selected = vec![id.to_string()];
        }
        self.menu = Some((if folder { Menu::Folder(id.to_string()) } else { Menu::Entry(id.to_string()) }, at));
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Only when the block itself has the focus (not a field inside it).
        if !self.focus.is_focused(window) || self.data.is_none() {
            return;
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "escape" => {
                if self.menu.take().is_some() {
                } else if !self.selected.is_empty() {
                    self.selected.clear();
                } else if self.full {
                    cx.emit(DriveEvent::Fullscreen(false));
                } else {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
            }
            "delete" | "backspace" if !self.selected.is_empty() => {
                let ids = self.selected.clone();
                self.delete_items(ids, cx);
                cx.stop_propagation();
            }
            "backspace" if self.cwd.is_some() && !m.control => {
                let up = self.data.as_ref().and_then(|d| self.cwd.as_deref().and_then(|c| d.folder(c)).and_then(|f| f.parent.clone()));
                self.navigate(up, cx);
                cx.stop_propagation();
            }
            "enter" if self.selected.len() == 1 => {
                let id = self.selected[0].clone();
                if self.data.as_ref().is_some_and(|d| d.folder(&id).is_some()) {
                    self.clear_search(cx);
                    self.navigate(Some(id), cx);
                } else {
                    self.open_entry(&id, cx);
                }
                cx.stop_propagation();
            }
            "f2" if self.selected.len() == 1 => {
                let id = self.selected[0].clone();
                let t = if self.data.as_ref().is_some_and(|d| d.folder(&id).is_some()) { EditTarget::Folder(id) } else { EditTarget::Entry(id) };
                self.start_edit(t, window, cx);
                cx.stop_propagation();
            }
            "a" if m.control || m.platform => {
                let ids = self.visible_ids();
                self.selected = ids;
                cx.stop_propagation();
                cx.notify();
            }
            _ => {}
        }
    }

    fn visible_ids(&self) -> Vec<String> {
        let Some(d) = &self.data else { return Vec::new() };
        let l = if self.query.is_empty() { d.list(self.cwd.as_deref()) } else { d.search(&self.query) };
        l.folders.iter().map(|f| f.id.clone()).chain(l.entries.iter().map(|e| e.id.clone())).collect()
    }
}

/// What to import from `paths`: every file with the names of the folders it sits in (relative
/// to the dropped folder, which is the first name). Hidden files are skipped; at most
/// 2000 files and 12 levels.
pub fn plan_import(paths: &[PathBuf]) -> Vec<(Vec<String>, PathBuf)> {
    fn walk(dir: &Path, names: &mut Vec<String>, out: &mut Vec<(Vec<String>, PathBuf)>, depth: usize) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut items: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        items.sort();
        for p in items {
            if out.len() >= 2000 {
                return;
            }
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if n.is_empty() || n.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                if depth < 12 {
                    names.push(n);
                    walk(&p, names, out, depth + 1);
                    names.pop();
                }
            } else if p.is_file() {
                out.push((names.clone(), p));
            }
        }
    }
    let mut out = Vec::new();
    for p in paths {
        if p.is_file() {
            out.push((Vec::new(), p.clone()));
        } else if p.is_dir() {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("Carpeta").to_string();
            let mut names = vec![n];
            let before = out.len();
            walk(p, &mut names, &mut out, 0);
            if out.len() == before {
                // An empty folder still becomes a folder: no file to carry it, so it is skipped.
            }
        }
    }
    out
}

// ====================================================================== rendering

impl DriveView {
    fn rows(&self, clock: &Clock) -> (Vec<Row>, bool) {
        let Some(d) = &self.data else { return (Vec::new(), false) };
        let searching = !self.query.is_empty();
        let l = if searching { d.search(&self.query) } else { d.list(self.cwd.as_deref()) };
        let mut rows = Vec::new();
        for f in l.folders {
            let (files, folders) = d.counts(Some(&f.id));
            let sub = match (files, folders) {
                (0, 0) => "Vacía".to_string(),
                (a, 0) => format!("{a} {}", if a == 1 { "archivo" } else { "archivos" }),
                (0, b) => format!("{b} {}", if b == 1 { "carpeta" } else { "carpetas" }),
                (a, b) => format!("{a} arch. · {b} carp."),
            };
            rows.push(Row {
                id: f.id.clone(),
                folder: true,
                name: if f.name.is_empty() { "Sin nombre".into() } else { f.name.clone() },
                sub: sub.clone(),
                icon: IconName::Folder,
                color: f.color,
                thumb: None,
                kind: "Carpeta",
                size: sub,
                when: String::new(),
                place: if searching { d.path_label(f.parent.as_deref()) } else { String::new() },
            });
        }
        for e in l.entries {
            let icon = if e.file_type == FileType::Image { IconName::Image } else { file_block::icon_for(&e.name) };
            let thumb = (has_thumbnail(&e.name) && e.size.is_none_or(|s| s <= THUMB_MAX)).then(|| e.url.clone());
            let size = e.size.map(file_block::human_size).unwrap_or_default();
            rows.push(Row {
                id: e.id.clone(),
                folder: false,
                name: e.name.clone(),
                sub: size.clone(),
                icon,
                color: None,
                thumb,
                kind: e.file_type.label(),
                size,
                when: e.added_ms.map(|ms| clock::relative(clock, ms)).unwrap_or_default(),
                place: if searching { d.path_label(d.entry_folder(e)) } else { String::new() },
            });
        }
        (rows, searching)
    }

    fn icon_btn(&self, t: &Tokens, id: &'static str, icon: IconName, on: bool) -> gpui::Stateful<gpui::Div> {
        let hover = t.surface_hover;
        div()
            .id(id)
            .size(t.control_sm)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(t.radius_sm)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(on, |d| d.bg(t.accent_soft))
            .when(!on, move |d| d.hover(move |s| s.bg(hover)))
            .child(Icon::new(icon).size(t.icon_md).color(if on { t.accent } else { t.text_secondary }))
    }

    fn pill(&self, t: &Tokens, id: &'static str, icon: IconName, label: &str, primary: bool) -> gpui::Stateful<gpui::Div> {
        let hover = t.surface_hover;
        div()
            .id(id)
            .h(t.control_sm)
            .px(t.space_3)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .rounded(t.radius_full)
            .text_size(t.text_meta)
            .whitespace_nowrap()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(primary, |d| d.bg(t.accent).text_color(t.on_accent).font_weight(FontWeight::MEDIUM).hover(|s| s.opacity(0.9)))
            .when(!primary, move |d| d.border_1().border_color(t.border).text_color(t.text_secondary).hover(move |s| s.bg(hover).text_color(t.text_strong)))
            .child(Icon::new(icon).size(t.icon_sm).color(if primary { t.on_accent } else { t.text_faint }))
            .child(SharedString::from(label.to_string()))
    }

    fn render_header(&self, t: &Tokens, files: usize, folders: usize, cx: &Context<Self>) -> AnyElement {
        let full = self.full;
        let view = self.data.as_ref().map(|d| d.view).unwrap_or(ViewType::Grid);
        let counts = format!(
            "{files} {} · {folders} {}",
            if files == 1 { "archivo" } else { "archivos" },
            if folders == 1 { "carpeta" } else { "carpetas" }
        );
        let mut head = div().flex().flex_wrap().items_center().gap(t.space_2).pb(t.space_2).min_h(t.control_lg);
        head = head
            .child(
                div()
                    .size(t.control_snug)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_sm)
                    .bg(t.accent_soft)
                    .child(Icon::new(IconName::FolderOpen).size(t.icon_md).color(t.accent)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().font_family(t.serif.clone()).text_size(t.text_h2 * 0.9).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).truncate().child("Archivos"))
                    .when(full && !self.host.page_title.is_empty(), |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).truncate().child(SharedString::from(self.host.page_title.clone())))),
            )
            .child(div().text_size(t.text_meta).text_color(t.text_faint).child(SharedString::from(counts)))
            .when(self.busy > 0, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .text_size(t.text_meta)
                        .text_color(t.text_secondary)
                        .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent).spin(true))
                        .child(SharedString::from(format!("Añadiendo {}…", if self.busy == 1 { "archivo".to_string() } else { format!("{} archivos", self.busy) }))),
                )
            })
            .child(div().flex_1().min_w(px(8.)))
            .child(div().w(px(190.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(self.search.clone()));
        head = head
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(t.space_0_5)
                    .p(t.space_0_5)
                    .rounded(t.radius_sm)
                    .border_1()
                    .border_color(t.border)
                    .child(self.icon_btn(t, "dv-grid", IconName::LayoutGrid, view == ViewType::Grid).on_click(cx.listener(|this, _, _, cx| this.set_view_type(ViewType::Grid, cx))))
                    .child(self.icon_btn(t, "dv-list", IconName::List, view == ViewType::List).on_click(cx.listener(|this, _, _, cx| this.set_view_type(ViewType::List, cx)))),
            )
            .child(self.pill(t, "dv-newfolder", IconName::Folder, "Nueva carpeta", false).on_click(cx.listener(|this, _, window, cx| this.new_folder(window, cx))))
            .child(self.pill(t, "dv-add", IconName::Plus, "Añadir archivos", true).on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx))));
        let (label, icon) = if full { ("Volver a la página", IconName::ArrowLeft) } else { ("Pantalla completa", IconName::Maximize2) };
        head = head.child(self.pill(t, "dv-full", icon, label, false).on_click(cx.listener(move |_, _, _, cx| cx.emit(DriveEvent::Fullscreen(!full)))));
        head.into_any_element()
    }

    /// The path bar (or the search summary) and, with a selection, its actions.
    fn render_crumbs(&self, t: &Tokens, searching: bool, found: usize, cx: &Context<Self>) -> AnyElement {
        let mut bar = div().flex().items_center().gap(t.space_1).pb(t.space_2).min_h(t.control_sm);
        if searching {
            bar = bar.child(div().text_size(t.text_meta).text_color(t.text_secondary).child(SharedString::from(format!("{found} {} para «{}»", if found == 1 { "resultado" } else { "resultados" }, self.query))));
        } else if let Some(d) = &self.data {
            let path = d.path(self.cwd.as_deref());
            let crumb = |id: &'static str, key: usize, label: String, to: Option<String>, last: bool| {
                let drop_to = to.clone();
                let go = to.clone();
                let hover = t.surface_hover;
                let acc_soft = t.accent_soft;
                div()
                    .id((id, key))
                    .h(t.control_sm)
                    .px(t.space_2)
                    .flex()
                    .items_center()
                    .rounded(t.radius_sm)
                    .text_size(t.text_meta)
                    .max_w(px(220.))
                    .truncate()
                    .when(last, |d| d.text_color(t.text_strong).font_weight(FontWeight::MEDIUM))
                    .when(!last, |d| d.text_color(t.text_secondary).cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |this, _, _, cx| this.navigate(go.clone(), cx))))
                    .drag_over::<DragItem>(move |s, _, _, _| s.bg(acc_soft))
                    .on_drop(cx.listener(move |this, item: &DragItem, _, cx| this.move_items(&item.ids, drop_to.clone(), cx)))
                    .child(SharedString::from(label))
            };
            if self.cwd.is_some() {
                let up = path.len().checked_sub(2).and_then(|i| path.get(i)).map(|f| f.id.clone());
                bar = bar.child(self.icon_btn(t, "dv-up", IconName::ArrowLeft, false).on_click(cx.listener(move |this, _, _, cx| this.navigate(up.clone(), cx))));
            }
            bar = bar.child(crumb("dv-crumb", 0, "Todos los archivos".into(), None, path.is_empty()));
            for (i, f) in path.iter().enumerate() {
                bar = bar.child(Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint));
                let name = if f.name.is_empty() { "Sin nombre".to_string() } else { f.name.clone() };
                bar = bar.child(crumb("dv-crumb", i + 1, name, Some(f.id.clone()), i + 1 == path.len()));
            }
        }
        bar = bar.child(div().flex_1());
        if !self.selected.is_empty() {
            let n = self.selected.len();
            let ids = self.selected.clone();
            let ids2 = self.selected.clone();
            bar = bar
                .child(div().text_size(t.text_meta).text_color(t.text_secondary).child(SharedString::from(if n == 1 { "1 seleccionado".to_string() } else { format!("{n} seleccionados") })))
                .child(self.pill(t, "dv-sel-move", IconName::FolderOpen, "Mover a…", false).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.menu = Some((Menu::MoveTo(MoveTarget::Items(ids.clone())), ev.position()));
                    cx.notify();
                })))
                .child(self.pill(t, "dv-sel-del", IconName::Trash2, "Eliminar", false).on_click(cx.listener(move |this, _, _, cx| this.delete_items(ids2.clone(), cx))))
                .child(self.icon_btn(t, "dv-sel-clear", IconName::X, false).on_click(cx.listener(|this, _, _, cx| {
                    this.selected.clear();
                    cx.notify();
                })));
        }
        bar.into_any_element()
    }

    fn name_or_field(&self, t: &Tokens, row: &Row, center: bool) -> AnyElement {
        let editing = self.edit.as_ref().filter(|e| match &e.target {
            EditTarget::Folder(i) | EditTarget::Entry(i) => *i == row.id,
        });
        match editing {
            Some(e) => div().w_full().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(e.field.clone()).into_any_element(),
            None => div()
                .w_full()
                .flex_none()
                .truncate()
                .when(center, |d| d.text_center())
                .h(px(20.))
                .line_height(px(20.))
                .text_size(t.text_sm)
                .text_color(t.text_strong)
                .child(SharedString::from(row.name.clone()))
                .into_any_element(),
        }
    }

    /// Wiring shared by tiles and rows: selection, double click, menu, drag, drop.
    fn wire<E: InteractiveElement + StatefulInteractiveElement + 'static>(&self, el: E, t: &Tokens, row: &Row, cx: &Context<Self>) -> E {
        let id = row.id.clone();
        let folder = row.folder;
        let (id1, id2, id3, id4) = (id.clone(), id.clone(), id.clone(), id.clone());
        let dragged = if self.selected.contains(&id) && self.selected.len() > 1 { self.selected.clone() } else { vec![id.clone()] };
        let item = DragItem {
            label: if dragged.len() > 1 { SharedString::from(format!("{} elementos", dragged.len())) } else { SharedString::from(row.name.clone()) },
            icon: row.icon,
            ids: dragged,
        };
        let accent_soft = t.accent_soft;
        let el = el
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.menu = None;
                if this.edit.is_none() {
                    window.focus(&this.focus, cx);
                }
            }))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.click_item(&id1, folder, ev, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_menu_for(&id2, folder, ev.position, cx);
            }))
            .on_drag(item, |item, _, _, cx| cx.new(|_| DragGhost(item.clone())));
        if folder {
            el.drag_over::<DragItem>(move |s, _, _, _| s.bg(accent_soft))
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(accent_soft))
                .on_drop(cx.listener(move |this, item: &DragItem, _, cx| {
                    let to = id3.clone();
                    let ids: Vec<String> = item.ids.iter().filter(|i| **i != to).cloned().collect();
                    this.move_items(&ids, Some(to), cx);
                }))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.add_paths(paths.paths().to_vec(), Some(id4.clone()), cx);
                }))
        } else {
            el
        }
    }

    fn thumb_of(&self, row: &Row) -> Option<Arc<gpui::Image>> {
        match self.thumbs.get(row.thumb.as_ref()?)? {
            Thumb::Ready(i) => Some(i.clone()),
            _ => None,
        }
    }

    fn glyph(&self, t: &Tokens, row: &Row, size: f32, thumb: bool) -> AnyElement {
        let color = if row.folder { row.color.map(argb).unwrap_or(t.accent) } else { t.text_muted };
        if thumb && let Some(img) = self.thumb_of(row) {
            return div()
                .size_full()
                .rounded(t.radius_sm)
                .overflow_hidden()
                .child(gpui::img(img).size_full().object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        let icon = if row.folder { IconName::Folder } else { row.icon };
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(t.radius_sm)
            .when(!row.folder, |d| d.bg(t.chip))
            .child(Icon::new(icon).size(px(size)).color(color))
            .into_any_element()
    }

    /// Animation wrapper of one item: pops in when new, fades out when being deleted.
    fn animate_item(&self, t: &Tokens, row: &Row, el: gpui::Stateful<gpui::Div>) -> AnyElement {
        let leaving = self.leaving.contains(&row.id);
        let fresh = self.fresh.contains(&row.id);
        let tk = t.clone();
        let id = SharedString::from(format!("dv-anim-{}", row.id));
        if leaving {
            let still = t.reduce_motion;
            return el
                .with_animation(folio_ui::motion::replay_id(id, 1), folio_ui::motion::anim(t, t.motion_base, t.ease_in), move |e, v| e.opacity(if still { 0. } else { 1. - v }))
                .into_any_element();
        }
        if fresh {
            return folio_ui::motion::pop_in(el, id, &tk).into_any_element();
        }
        el.into_any_element()
    }

    fn render_grid(&self, t: &Tokens, rows: &[Row], searching: bool, cx: &Context<Self>) -> AnyElement {
        let mut grid = div().w_full().flex().flex_wrap().content_start().gap(t.space_3).pb(t.space_3);
        for (i, row) in rows.iter().enumerate() {
            let selected = self.selected.contains(&row.id);
            let (acc_soft, acc_border, hover) = (t.accent_soft, t.accent_border, t.surface_hover);
            let menu_id = row.id.clone();
            let folder = row.folder;
            let sub = if searching && !row.place.is_empty() { row.place.clone() } else { row.sub.clone() };
            let tile = div()
                .id(("dv-tile", i))
                .group("dv-tile")
                .relative()
                .w(px(TILE_W))
                .h(px(TILE_H))
                .p(t.space_2)
                .flex()
                .flex_col()
                .gap(t.space_1_5)
                .rounded(t.radius_md)
                .border_1()
                .border_color(if selected { acc_border } else { t.border_subtle })
                .when(selected, |d| d.bg(acc_soft))
                .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
                .cursor(CursorStyle::PointingHand)
                .child(div().w_full().h(px(64.)).flex_none().child(self.glyph(t, row, 34., true)))
                .child(self.name_or_field(t, row, true))
                .child(div().w_full().flex_none().h(px(16.)).truncate().text_center().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(if sub.is_empty() { " ".to_string() } else { sub })))
                .child(
                    div()
                        .id(("dv-tile-more", i))
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_sm)
                        .bg(t.surface_raised)
                        .border_1()
                        .border_color(t.border)
                        .opacity(0.)
                        .group_hover("dv-tile", |s| s.opacity(1.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_menu_for(&menu_id, folder, ev.position(), cx);
                        }))
                        .child(Icon::new(IconName::Ellipsis).size(t.icon_sm).color(t.text_secondary)),
                );
            let tile = self.wire(tile, t, row, cx);
            grid = grid.child(self.animate_item(t, row, tile));
        }
        grid.into_any_element()
    }

    fn render_list(&self, t: &Tokens, rows: &[Row], searching: bool, cx: &Context<Self>) -> AnyElement {
        let head = div()
            .h(px(26.))
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_3)
            .border_b_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .child(div().w(px(28.)).flex_none())
            .child(div().flex_1().child("Nombre"))
            .child(div().w(px(80.)).flex_none().child("Tipo"))
            .child(div().w(px(84.)).flex_none().child("Tamaño"))
            .child(div().w(px(110.)).flex_none().child("Añadido"))
            .child(div().w(px(24.)).flex_none());
        let mut list = div().w_full().flex().flex_col().pb(t.space_3).child(head);
        for (i, row) in rows.iter().enumerate() {
            let selected = self.selected.contains(&row.id);
            let (acc_soft, hover) = (t.accent_soft, t.surface_hover);
            let menu_id = row.id.clone();
            let folder = row.folder;
            let r = div()
                .id(("dv-row", i))
                .h(px(38.))
                .px(t.space_3)
                .flex()
                .items_center()
                .gap(t.space_3)
                .rounded(t.radius_sm)
                .when(selected, |d| d.bg(acc_soft))
                .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
                .cursor(CursorStyle::PointingHand)
                .child(div().size(px(28.)).flex_none().child(self.glyph(t, row, 16., true)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(self.name_or_field(t, row, false))
                        .when(searching && !row.place.is_empty(), |d| d.child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(row.place.clone())))),
                )
                .child(div().w(px(80.)).flex_none().truncate().text_size(t.text_xs).text_color(t.text_secondary).child(row.kind))
                .child(div().w(px(84.)).flex_none().truncate().text_size(t.text_xs).text_color(t.text_secondary).child(SharedString::from(if row.folder { row.size.clone() } else { row.size.clone() })))
                .child(div().w(px(110.)).flex_none().truncate().text_size(t.text_xs).text_color(t.text_secondary).child(SharedString::from(row.when.clone())))
                .child(
                    div()
                        .id(("dv-row-more", i))
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_sm)
                        .hover(move |s| s.bg(t.surface_hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_menu_for(&menu_id, folder, ev.position(), cx);
                        }))
                        .child(Icon::new(IconName::Ellipsis).size(t.icon_sm).color(t.text_secondary)),
                );
            let r = self.wire(r, t, row, cx);
            list = list.child(self.animate_item(t, row, r));
        }
        list.into_any_element()
    }

    fn render_empty(&self, t: &Tokens, searching: bool, cx: &Context<Self>) -> AnyElement {
        let (title, hint) = if searching {
            ("Sin resultados", "Ningún archivo ni carpeta se llama así.")
        } else if self.cwd.is_some() {
            ("Esta carpeta está vacía", "Arrastra archivos aquí o pulsa «Añadir archivos».")
        } else {
            ("Aún no hay archivos", "Arrastra archivos desde tu equipo o pulsa «Añadir archivos». Las carpetas son solo visuales.")
        };
        div()
            .w_full()
            .h(px(150.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.space_1_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_dashed()
            .border_color(t.border_strong)
            .child(Icon::new(if searching { IconName::Search } else { IconName::Upload }).size(t.icon_md * 1.4).color(t.text_faint))
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(title))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).max_w(px(380.)).text_center().child(hint))
            .when(!searching, |d| {
                d.child(self.pill(t, "dv-empty-add", IconName::Plus, "Añadir archivos", true).mt(t.space_1_5).on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx))))
            })
            .into_any_element()
    }

    fn render_notice(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let n = self.notice.as_ref()?;
        let has_undo = n.undo.is_some();
        let bar = div()
            .flex_none()
            .h(t.control_md)
            .pl(t.space_3)
            .pr(t.space_1_5)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .text_size(t.text_sm)
            .text_color(t.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().max_w(px(380.)).truncate().child(SharedString::from(n.text.clone())))
            .when(has_undo, |d| {
                d.child(
                    div()
                        .id("dv-undo")
                        .h(t.control_sm)
                        .px(t.space_2)
                        .flex()
                        .items_center()
                        .rounded(t.radius_sm)
                        .text_color(t.accent)
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .child("Deshacer")
                        .on_click(cx.listener(|this, _, _, cx| this.undo_notice(cx))),
                )
            })
            .child(self.icon_btn(t, "dv-notice-x", IconName::X, false).on_click(cx.listener(|this, _, _, cx| {
                this.notice = None;
                cx.notify();
            })));
        let bar = folio_ui::motion::pop_in(bar, folio_ui::motion::replay_id("dv-notice", n.epoch), t);
        Some(div().absolute().left(px(12.)).right(px(12.)).bottom(px(12.)).flex().justify_start().child(bar).into_any_element())
    }

    fn render_menu(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let (menu, at) = self.menu.clone()?;
        let data = self.data.as_ref()?;
        let weak = cx.entity().downgrade();
        let close = {
            let w = weak.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                w.update(cx, |v, cx| {
                    if v.menu.take().is_some() {
                        cx.notify();
                    }
                })
                .ok();
            }
        };
        let item = |id: SharedString, icon: Option<IconName>, text: String, checked: bool, danger: bool, indent: f32, act: Box<dyn Fn(&mut DriveView, &mut Window, &mut Context<DriveView>)>| {
            let w = weak.clone();
            let (fg, ic) = if danger { (t.danger_text, t.danger) } else { (t.text, t.text_secondary) };
            let hover = if danger { t.danger_soft } else { t.surface_raised_hover };
            div()
                .id(id)
                .h(t.tree_row)
                .pl(t.space_2 + px(indent))
                .pr(t.space_2)
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .children(icon.map(|i| Icon::new(i).size(t.icon_md).color(ic)))
                .child(div().flex_1().truncate().child(SharedString::from(text)))
                .children(checked.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                .on_click(move |_, window, cx| {
                    w.update(cx, |v, cx| {
                        v.menu = None;
                        act(v, window, cx);
                        cx.notify();
                    })
                    .ok();
                })
                .into_any_element()
        };
        let sep = || div().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle).into_any_element();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut scroll_h = None;
        match menu {
            Menu::Entry(id) => {
                let n = self.selected.len().max(1);
                let ids = if self.selected.contains(&id) { self.selected.clone() } else { vec![id.clone()] };
                if n == 1 {
                    let i = id.clone();
                    rows.push(item("dv-m-open".into(), Some(IconName::ExternalLink), "Abrir".into(), false, false, 0., Box::new(move |v, _, cx| v.open_entry(&i, cx))));
                    let i = id.clone();
                    rows.push(item("dv-m-save".into(), Some(IconName::Download), "Guardar una copia…".into(), false, false, 0., Box::new(move |v, _, cx| v.save_entry(&i, cx))));
                    let i = id.clone();
                    rows.push(item("dv-m-rename".into(), Some(IconName::Pencil), "Cambiar nombre".into(), false, false, 0., Box::new(move |v, window, cx| v.start_edit(EditTarget::Entry(i.clone()), window, cx))));
                }
                let m = ids.clone();
                rows.push(item("dv-m-move".into(), Some(IconName::FolderOpen), "Mover a…".into(), false, false, 0., Box::new(move |v, _, cx| {
                    v.menu = Some((Menu::MoveTo(MoveTarget::Items(m.clone())), at));
                    cx.notify();
                })));
                rows.push(sep());
                let m = ids.clone();
                rows.push(item("dv-m-del".into(), Some(IconName::Trash2), if n > 1 { format!("Eliminar {n} elementos") } else { "Eliminar".into() }, false, true, 0., Box::new(move |v, _, cx| v.delete_items(m.clone(), cx))));
            }
            Menu::Folder(id) => {
                let n = self.selected.len().max(1);
                let ids = if self.selected.contains(&id) { self.selected.clone() } else { vec![id.clone()] };
                if n == 1 {
                    let i = id.clone();
                    rows.push(item("dv-m-enter".into(), Some(IconName::FolderOpen), "Abrir carpeta".into(), false, false, 0., Box::new(move |v, _, cx| {
                        v.clear_search(cx);
                        v.navigate(Some(i.clone()), cx);
                    })));
                    let i = id.clone();
                    rows.push(item("dv-m-rename".into(), Some(IconName::Pencil), "Cambiar nombre".into(), false, false, 0., Box::new(move |v, window, cx| v.start_edit(EditTarget::Folder(i.clone()), window, cx))));
                    let i = id.clone();
                    rows.push(item("dv-m-color".into(), Some(IconName::Highlighter), "Color de carpeta…".into(), false, false, 0., Box::new(move |v, _, cx| {
                        v.menu = Some((Menu::Color(i.clone()), at));
                        cx.notify();
                    })));
                }
                let m = ids.clone();
                rows.push(item("dv-m-move".into(), Some(IconName::FolderOpen), "Mover a…".into(), false, false, 0., Box::new(move |v, _, cx| {
                    v.menu = Some((Menu::MoveTo(MoveTarget::Items(m.clone())), at));
                    cx.notify();
                })));
                rows.push(sep());
                let m = ids.clone();
                rows.push(item("dv-m-del".into(), Some(IconName::Trash2), if n > 1 { format!("Eliminar {n} elementos") } else { "Eliminar carpeta".into() }, false, true, 0., Box::new(move |v, _, cx| v.delete_items(m.clone(), cx))));
                if n == 1 {
                    rows.push(div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child("Sus archivos pasan a la raíz.").into_any_element());
                }
            }
            Menu::Color(id) => {
                let cur = data.folder(&id).and_then(|f| f.color);
                rows.push(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).child(SectionLabel::new("Color de carpeta")).into_any_element());
                let mut sw = div().px(t.space_2).pb(t.space_2).flex().flex_wrap().gap(t.space_1_5);
                let mk = |key: usize, color: Option<i64>, _label: &'static str| {
                    let w = weak.clone();
                    let i = id.clone();
                    let selected = cur == color;
                    div()
                        .id(("dv-swatch", key))
                        .size(t.control_sm)
                        .flex_none()
                        .rounded_full()
                        .bg(color.map(argb).unwrap_or(t.accent))
                        .border_2()
                        .border_color(if selected { t.text_strong } else { t.border })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            w.update(cx, |v, cx| {
                                v.menu = None;
                                v.mutate(cx, |d| d.set_folder_color(&i, color));
                                cx.notify();
                            })
                            .ok();
                        })
                };
                sw = sw.child(mk(99, None, "Por defecto"));
                for (n, (c, label)) in SWATCHES.into_iter().enumerate() {
                    sw = sw.child(mk(n, Some(c), label));
                }
                rows.push(sw.into_any_element());
            }
            Menu::MoveTo(MoveTarget::Items(ids)) => {
                rows.push(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).child(SectionLabel::new("Mover a")).into_any_element());
                // Where the items are now, and the folders they cannot go into (themselves and below).
                let here = ids.first().and_then(|i| data.entry(i).map(|e| data.entry_folder(e).map(str::to_string)).or_else(|| data.folder(i).map(|f| data.valid_folder(f.parent.as_deref()).map(str::to_string))));
                let blocked = |fid: &str| ids.iter().any(|i| data.folder(i).is_some() && (i == fid || data.would_cycle(i, Some(fid))));
                let mut list: Vec<AnyElement> = Vec::new();
                let pick = |key: String, label: String, to: Option<String>, depth: usize, checked: bool, icon: IconName| {
                    let m = ids.clone();
                    item(key.into(), Some(icon), label, checked, false, depth as f32 * 14., Box::new(move |v, _, cx| v.move_items(&m, to.clone(), cx)))
                };
                list.push(pick("dv-mv-root".into(), "Todos los archivos".into(), None, 0, here == Some(None), IconName::Folder));
                fn walk<'a>(d: &'a DriveData, parent: Option<&str>, depth: usize, out: &mut Vec<(&'a crate::drive_data::Folder, usize)>) {
                    if depth > 16 {
                        return;
                    }
                    for f in d.list(parent).folders {
                        out.push((f, depth));
                        walk(d, Some(&f.id), depth + 1, out);
                    }
                }
                let mut all = Vec::new();
                walk(data, None, 1, &mut all);
                for (f, depth) in all {
                    if blocked(&f.id) {
                        continue;
                    }
                    let label = if f.name.is_empty() { "Sin nombre".to_string() } else { f.name.clone() };
                    list.push(pick(format!("dv-mv-{}", f.id), label, Some(f.id.clone()), depth, here == Some(Some(f.id.clone())), IconName::Folder));
                }
                scroll_h = Some(list.len());
                rows.push(
                    div()
                        .id("dv-mv-list")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .child(div().flex().flex_col().flex_none().children(list))
                        .into_any_element(),
                );
            }
        }
        let _ = scroll_h;
        let menu = div().w(t.menu_width).p(t.space_1).rounded(t.radius_md).bg(t.surface_raised).border_1().border_color(t.border).shadow(t.shadow_raised()).flex().flex_col().children(rows);
        // Without this a real mouse press moves the focus away and closes the menu before the release.
        let menu = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(menu);
        Some(floating(at, menu, close, cx))
    }
}

impl Render for DriveView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let clock = Clock::now();
        let (rows, searching) = self.rows(&clock);
        let wanted: Vec<String> = match self.data.as_ref().map(|d| d.view) {
            Some(ViewType::Grid) | Some(ViewType::List) => rows.iter().filter_map(|r| r.thumb.clone()).collect(),
            None => Vec::new(),
        };
        self.ensure_thumbs(&wanted, cx);
        let (files, folders) = self.data.as_ref().map(|d| d.counts(if searching { None } else { self.cwd.as_deref() })).unwrap_or((0, 0));
        let (files, folders) = if searching { (rows.iter().filter(|r| !r.folder).count(), rows.iter().filter(|r| r.folder).count()) } else { (files, folders) };
        let view_cx: &Context<Self> = cx;

        let probe = {
            let cell = self.root.clone();
            gpui::canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().size_full()
        };
        let mut root = div()
            .id("drive")
            .track_focus(&self.focus)
            .key_context("DriveBlock")
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // A press on the background: nothing selected, and the page does not see it.
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    let had_edit = this.edit.is_some();
                    if had_edit {
                        // Leaving a name field keeps what was typed.
                        if let Some(e) = &this.edit {
                            let v = e.field.read(cx).value().to_string();
                            this.finish_edit(Some(v), window, cx);
                        }
                    }
                    if !this.selected.is_empty() {
                        this.selected.clear();
                    }
                    this.menu = None;
                    cx.notify();
                }),
            );
        root = if self.full {
            root.size_full().px(t.space_6).pt(t.space_4)
        } else {
            root.h(px(BLOCK_H)).my(px(4.)).p(t.space_3).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface)
        };
        if self.data.is_none() {
            return root
                .child(self.render_header(&t, 0, 0, view_cx))
                .child(
                    div()
                        .w_full()
                        .p(t.space_4)
                        .rounded(t.radius_md)
                        .border_1()
                        .border_dashed()
                        .border_color(t.danger)
                        .text_size(t.text_sm)
                        .text_color(t.danger_text)
                        .child("Los datos de este bloque no se pueden leer. Se conservan tal cual; no se cambiarán desde aquí."),
                )
                .child(probe)
                .into_any_element();
        }
        let view = self.data.as_ref().map(|d| d.view).unwrap_or(ViewType::Grid);
        let body = if rows.is_empty() {
            self.render_empty(&t, searching, view_cx)
        } else if view == ViewType::Grid {
            self.render_grid(&t, &rows, searching, view_cx)
        } else {
            self.render_list(&t, &rows, searching, view_cx)
        };
        // Entering a folder, searching or switching the view: the content slides in.
        let still = t.reduce_motion;
        let animated = div()
            .w_full()
            .flex_none()
            .child(body)
            .with_animation(folio_ui::motion::replay_id("dv-content", self.nav_epoch), folio_ui::motion::anim(&t, t.motion_base, t.ease_out), move |e, v| {
                e.relative().top(px(if still { 0. } else { 8. * (1. - v) })).opacity(if still { 1. } else { 0.35 + 0.65 * v })
            });
        let cwd = self.cwd.clone();
        let scroll = div()
            .id("dv-scroll")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(t.accent_faint))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                let to = this.cwd.clone();
                this.add_paths(paths.paths().to_vec(), to, cx);
            }))
            .child(animated);
        let _ = cwd;
        root.child(self.render_header(&t, files, folders, view_cx))
            .child(self.render_crumbs(&t, searching, rows.len(), view_cx))
            .child(scroll)
            .children(self.render_notice(&t, view_cx))
            .children(self.render_menu(&t, view_cx))
            .child(probe)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `FOLIO_SEED_DIR=<dir>` set, makes a test notebook whose first page holds an EMPTY drive
    /// block (and, with `FOLIO_SEED_DRIVE_FILES=<dir of files>`, a second one that already holds those
    /// files, the first sub-folder as a visual folder); for driving the app by hand. Does nothing otherwise.
    #[test]
    fn seed_drive_notebook() {
        let Ok(dir) = std::env::var("FOLIO_SEED_DIR") else { return };
        if std::env::var("FOLIO_SEED_DRIVE").is_err() {
            return;
        }
        let opts = || folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024 };
        let made = crate::opener::create_notebook_with(Path::new(&dir), "Drive", "leaf", None, false).unwrap();
        let mut st = crate::keys::open_store(&made.info.db, opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        let block = |kind: &str, text: String| folio_core::Block { id: String::new(), kind: kind.into(), text, depth: 0, checked: None, extra: Default::default() };
        st.insert_block(&pid, None, None, &block("paragraph", "Antes del drive.".into())).unwrap();
        st.insert_block(&pid, None, None, &block("drive", String::new())).unwrap();
        if let Ok(files) = std::env::var("FOLIO_SEED_DRIVE_FILES") {
            let mut d = DriveData::default();
            let folder = d.add_folder(None, "Carpeta de prueba");
            let mut names: Vec<_> = std::fs::read_dir(&files).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            names.sort();
            for (i, p) in names.iter().enumerate() {
                let (stored, info) = attach::add_any_file(&mut st, p).unwrap();
                let e = Entry::new(&info.name, &stored.path, (i % 2 == 1).then(|| folder.clone()), Some(info.size), 1_700_000_000_000 + i as i64 * 86_400_000);
                d.entries.push(e);
            }
            st.insert_block(&pid, None, None, &block("paragraph", "Entre dos drives.".into())).unwrap();
            st.insert_block(&pid, None, None, &block("drive", d.encode())).unwrap();
        }
        st.insert_block(&pid, None, None, &block("paragraph", "Después del drive.".into())).unwrap();
        st.checkpoint().unwrap();
        drop(st);
        crate::keys::forget(&made.info.db);
    }

    #[test]
    fn a_dropped_folder_keeps_its_structure_and_skips_hidden_files() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Fotos");
        std::fs::create_dir_all(root.join("viaje/dia1")).unwrap();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        std::fs::write(root.join(".oculto"), "x").unwrap();
        std::fs::write(root.join("viaje/b.txt"), "b").unwrap();
        std::fs::write(root.join("viaje/dia1/c.txt"), "c").unwrap();
        let single = d.path().join("suelto.md");
        std::fs::write(&single, "s").unwrap();
        let plan = plan_import(&[single.clone(), root.clone(), d.path().join("no-existe")]);
        let shown: Vec<(String, String)> = plan.iter().map(|(dirs, p)| (dirs.join("/"), p.file_name().unwrap().to_string_lossy().into_owned())).collect();
        assert_eq!(
            shown,
            vec![
                ("".into(), "suelto.md".into()),
                ("Fotos".into(), "a.txt".into()),
                ("Fotos/viaje".into(), "b.txt".into()),
                ("Fotos/viaje/dia1".into(), "c.txt".into()),
            ]
        );
    }
}
