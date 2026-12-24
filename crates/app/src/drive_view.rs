//! The `drive` block of a page: visual folders of attached files, as a grid or a list. One
//! `DriveView` per block, kept in step with the page by `drive_glue.rs`. It never writes the
//! page itself: every change goes out as [`DriveEvent::Changed`] with the new block text (one
//! undo step of the page) and new data comes back through [`DriveView::set_source`].
//!
//! What the block stores and the operations on it are `drive_data.rs`; the files themselves are
//! attachments of the notebook (`attach.rs`), opened, saved and added here on background threads.

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use web_time::Duration;

use folio_ui::overlays::floating;
use folio_ui::primitives::SectionLabel;
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{
    AnimationExt, AnyElement, ClickEvent, Context, CursorStyle, Entity, EventEmitter, ExternalPaths, FocusHandle, Focusable, FontWeight, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement, PathPromptOptions, Pixels, Point, Render, ScrollHandle, SharedString,
    Styled, Subscription, Window, div, prelude::*, px,
};

use crate::attach;
use crate::clock::{self, Clock};
use crate::drive_data::{DriveData, Entry, FileType, ViewType, file_type_for, has_thumbnail};
use crate::drive_extra::SortKey;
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
pub(crate) enum MoveTarget {
    Items(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Menu {
    Entry(String),
    Folder(String),
    MoveTo(MoveTarget),
    Color(String),
    Sort,
}

#[derive(Clone, Debug, PartialEq)]
enum EditTarget {
    Folder(String),
    Entry(String),
}

pub(crate) struct Edit {
    target: EditTarget,
    field: Entity<TextField>,
    _sub: Subscription,
}

pub(crate) struct Notice {
    text: String,
    /// The data before a delete, to give back with folio_i18n::tr_static!("common-undo").
    undo: Option<DriveData>,
    epoch: usize,
}

pub(crate) enum Thumb {
    Loading,
    /// The picture and its natural size.
    Ready(Arc<gpui::Image>, Option<(u32, u32)>),
    None,
}

/// A selection rectangle: where it started and where the pointer is (window coordinates), and
/// what was selected before it (kept with Ctrl/Mayús).
pub(crate) struct Lasso {
    pub start: Point<Pixels>,
    pub now: Point<Pixels>,
    pub base: Vec<String>,
    pub active: bool,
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
    /// The file is gone from the notebook (or the computer).
    missing: bool,
    /// Missing, but on its way from another device.
    awaited: bool,
}

pub struct DriveView {
    pub(crate) data: Option<DriveData>,
    /// The block text the data was read from or written as.
    pub(crate) raw: String,
    pub(crate) host: DriveHost,
    pub(crate) cwd: Option<String>,
    pub(crate) selected: Vec<String>,
    pub(crate) search: Entity<TextField>,
    pub(crate) _search_sub: Subscription,
    pub(crate) query: String,
    pub(crate) edit: Option<Edit>,
    pub(crate) menu: Option<(Menu, Point<Pixels>)>,
    pub(crate) notice: Option<Notice>,
    pub(crate) notice_epoch: usize,
    pub(crate) thumbs: HashMap<String, Thumb>,
    pub(crate) inflight: usize,
    pub(crate) busy: usize,
    /// Added in this session: they pop in.
    pub(crate) fresh: HashSet<String>,
    /// Being deleted: they fade out first.
    pub(crate) leaving: HashSet<String>,
    pub(crate) nav_epoch: usize,
    pub(crate) full: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) scroll: ScrollHandle,
    pub(crate) root: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// Order of the listing (session only; the old app always listed by name).
    pub(crate) sort: crate::drive_extra::Sort,
    /// The image viewer (double click on a picture).
    pub(crate) viewer: Option<crate::drive_viewer::Viewer>,
    pub(crate) viewer_focus: FocusHandle,
    /// Asking before a delete: the ids, and the dialog's animation.
    pub(crate) confirm: Option<Vec<String>>,
    pub(crate) confirm_presence: folio_ui::motion::Presence,
    pub(crate) dialog_focus: FocusHandle,
    /// «Desde la libreta».
    pub(crate) import: Option<crate::drive_dialogs::ImportDialog>,
    /// The properties panel: which item.
    pub(crate) props: Option<String>,
    pub(crate) props_epoch: usize,
    /// Whether each address is in the notebook (`false`: shown as missing).
    pub(crate) present: HashMap<String, bool>,
    /// The attachments that came from other devices, seen so far.
    arrivals: attach::Arrivals,
    pub(crate) checking: bool,
    /// The selection rectangle being drawn, and where each item was drawn (window coordinates).
    pub(crate) lasso: Option<Lasso>,
    pub(crate) item_bounds: std::rc::Rc<std::cell::RefCell<Vec<(String, gpui::Bounds<Pixels>)>>>,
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
    (0xFFE5_7373, "views-drive-color-red"),
    (0xFFFF_B74D, "views-drive-color-orange"),
    (0xFFFF_D54F, "views-drive-color-yellow"),
    (0xFF81_C784, "views-drive-color-green"),
    (0xFF4D_B6AC, "views-drive-color-teal"),
    (0xFF64_B5F6, "views-drive-color-blue"),
    (0xFF95_75CD, "views-drive-color-violet"),
    (0xFFF0_6292, "views-drive-color-pink"),
];

impl DriveView {
    pub fn new(host: DriveHost, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextField::plain("dv-search", &folio_i18n::tr!("views-drive-search-ph"), cx).icon(IconName::Search).max_chars(80));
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
            sort: Default::default(),
            viewer: None,
            viewer_focus: cx.focus_handle(),
            confirm: None,
            confirm_presence: folio_ui::motion::Presence::new(false),
            dialog_focus: cx.focus_handle(),
            import: None,
            props: None,
            props_epoch: 0,
            present: HashMap::new(),
            arrivals: attach::Arrivals::now(),
            checking: false,
            lasso: None,
            item_bounds: Default::default(),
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
    pub(crate) fn mutate(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut DriveData) -> bool) -> bool {
        let Some(mut d) = self.data.clone() else { return false };
        if !f(&mut d) {
            return false;
        }
        self.commit(d, cx);
        true
    }

    pub(crate) fn say(&mut self, text: impl Into<String>, undo: Option<DriveData>, cx: &mut Context<Self>) {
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

    pub(crate) fn navigate(&mut self, to: Option<String>, cx: &mut Context<Self>) {
        self.cwd = to;
        self.selected.clear();
        self.edit = None;
        self.nav_epoch += 1;
        self.fresh.clear();
        self.props = None;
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
            *sink = d.add_folder(parent.as_deref(), &folio_i18n::tr!("views-drive-new-folder"));
            true
        });
        if !id.is_empty() {
            self.fresh.insert(id.clone());
            self.selected = vec![id.clone()];
            self.start_edit(EditTarget::Folder(id), window, cx);
        }
    }

    pub(crate) fn clear_search(&mut self, cx: &mut Context<Self>) {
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
        let field = cx.new(|cx| TextField::plain(&id, folio_i18n::tr_static!("views-drive-sort-name"), cx).max_chars(120));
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

    /// Delete `ids` (entries and folders): they fade out, then go; folio_i18n::tr_static!("common-undo") brings them back.
    pub(crate) fn delete_items(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone() else { return };
        let n = ids.iter().filter(|i| d.entry(i).is_some() || d.folder(i).is_some()).count();
        if n == 0 {
            return;
        }
        let name = ids.iter().find_map(|i| d.entry(i).map(|e| e.name.clone()).or_else(|| d.folder(i).map(|f| f.name.clone()))).unwrap_or_default();
        let msg = if n == 1 { tr!("views-drive-deleted-one", name = name.as_str()) } else { tr!("views-drive-deleted-many", count = n) };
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
            self.say(folio_i18n::tr_static!("views-drive-restored"), None, cx);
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
            let place = self.data.as_ref().map(|d| d.path_label(to.as_deref())).filter(|p| !p.is_empty()).unwrap_or_else(|| folio_i18n::tr!("views-drive-all-files").into());
            let n = ids.len();
            self.say(if n == 1 { tr!("views-drive-moved-one", place = place.as_str()) } else { tr!("views-drive-moved-many", count = n, place = place.as_str()) }, None, cx);
            self.selected.clear();
        }
    }

    // ------------------------------------------------------------------ adding files

    /// folio_i18n::tr!("views-drive-add-files"): the native picker (`FOLIO_DEBUG_PICK_FILE`: paths joined like PATH, no dialog).
    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.cwd.clone();
        if let Some(p) = std::env::var_os("FOLIO_DEBUG_PICK_FILE") {
            let paths: Vec<PathBuf> = std::env::split_paths(&p).collect();
            self.add_paths(paths, folder, cx);
            return;
        }
        let rx = crate::picker::paths(cx, PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(folio_i18n::tr!("views-drive-add-files").into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = rx.await.ok().and_then(|r| r.ok()).flatten() else { return };
            this.update(cx, |t, cx| t.add_paths(paths, folder, cx)).ok();
        })
        .detach();
    }

    /// Store files (and the files of dropped folders, which become folders of the drive, empty
    /// ones included) as attachments and add them to `folder`. One change for all of them. With
    /// «Eliminar los originales al subir» on (Ajustes › Editor; old app: same setting, off by
    /// default), the files stored are then deleted from the disk.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, folder: Option<String>, cx: &mut Context<Self>) {
        let plan = plan_import(&paths);
        if plan.is_empty() {
            return;
        }
        let Some(writer) = self.host.writer.clone() else {
            self.say(folio_i18n::tr_static!("views-drive-no-notebook-save"), None, cx);
            return;
        };
        let delete_originals = cx.try_global::<crate::prefs::PrefsGlobal>().is_some_and(|g| g.0.drive_delete_originals);
        let dropped_dirs: Vec<PathBuf> = paths.iter().filter(|p| folio_store::fs::is_dir(&p)).cloned().collect();
        let (page, block) = (self.host.page_id.clone(), self.host.block_id.clone());
        let n = plan.iter().filter(|(_, p)| p.is_some()).count();
        self.busy += n;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let w = writer.clone();
            type Done = Vec<(Vec<String>, Option<(Result<(attach::Stored, attach::FileInfo), String>, String, PathBuf)>)>;
            let done: Done = cx
                .background_spawn(async move {
                    plan.into_iter()
                        .map(|(dirs, path)| {
                            let file = path.map(|path| {
                                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("archivo").to_string();
                                let p2 = path.clone();
                                let r = attach::on_writer(&w, move |s| attach::add_any_file(s, &p2)).map_err(|e| format!("{e:#}"));
                                (r, name, path)
                            });
                            (dirs, file)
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
                let mut stored_paths = Vec::new();
                let target = folder.clone();
                let ok = t.mutate(cx, |d| {
                    let mut any = false;
                    for (dirs, file) in done {
                        let mut parent = d.valid_folder(target.as_deref()).map(str::to_string);
                        let ok_file = !matches!(&file, Some((Err(_), _, _)));
                        if ok_file {
                            for dir in dirs {
                                let existing = d.list(parent.as_deref()).folders.iter().find(|f| f.name == dir).map(|f| f.id.clone());
                                parent = Some(existing.unwrap_or_else(|| {
                                    any = true;
                                    let id = d.add_folder(parent.as_deref(), &dir);
                                    added.push(id.clone());
                                    id
                                }));
                            }
                        }
                        match file {
                            Some((Ok((stored, info)), _, path)) => {
                                let mut e = Entry::new(&info.name, &stored.path, parent, Some(info.size), now);
                                e.file_type = file_type_for(&info.name);
                                added.push(e.id.clone());
                                refs.push(stored.hash);
                                stored_paths.push(path);
                                d.entries.push(e);
                                any = true;
                            }
                            Some((Err(e), name, _)) => failed.push(format!("{name}: {e}")),
                            None => {}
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
                        let msg = tr!("views-drive-added-files", count = n);
                        let msg = if delete_originals && n > 0 { tr!("views-drive-originals-deleted", msg = msg.as_str()) } else { msg };
                        t.say(msg, None, cx);
                    }
                    if delete_originals && !stored_paths.is_empty() {
                        // Only once the notebook holds them (the change above is written).
                        let dirs = dropped_dirs.clone();
                        cx.background_spawn(async move {
                            let removed = crate::drive_extra::remove_originals(&stored_paths, &dirs);
                            crate::trace!("drive: removed {removed} original file(s) after the upload");
                        })
                        .detach();
                    }
                }
                if !failed.is_empty() {
                    crate::trace!("drive: could not add: {}", failed.join("; "));
                    t.say(tr!("views-drive-err-add", error = failed[0].as_str()), None, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ctrl+V on the block: files copied in a file manager, or a picture (a screenshot). A text
    /// that lists files that exist (one path or `file://` address per line) counts as files too:
    /// on X11 GPUI only reads text and pictures from the clipboard.
    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = crate::selection::port(cx).read(cx) else {
            self.say(folio_i18n::tr_static!("views-drive-clip-empty"), None, cx);
            return;
        };
        let folder = self.cwd.clone();
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut images: Vec<gpui::Image> = Vec::new();
        for e in item.entries() {
            match e {
                gpui::ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().cloned()),
                gpui::ClipboardEntry::Image(i) => images.push(i.clone()),
                gpui::ClipboardEntry::String(s) => {
                    if let Some(p) = crate::drive_extra::paths_in_text(s.text()) {
                        paths.extend(p);
                    }
                }
            }
        }
        if !paths.is_empty() {
            self.add_paths(paths, folder, cx);
        } else if !images.is_empty() {
            self.add_images(images, folder, cx);
        } else {
            self.say(folio_i18n::tr_static!("views-drive-clip-no-files"), None, cx);
        }
    }

    /// Pasted pictures: stored as `Imagen pegada <fecha>.<ext>`.
    fn add_images(&mut self, images: Vec<gpui::Image>, folder: Option<String>, cx: &mut Context<Self>) {
        let Some(writer) = self.host.writer.clone() else { return };
        let (page, block) = (self.host.page_id.clone(), self.host.block_id.clone());
        let n = images.len();
        self.busy += n;
        cx.notify();
        let stamp = {
            let c = Clock::now();
            let secs = (c.now_ms + c.offset_ms).div_euclid(1000);
            let (h, m, s) = ((secs / 3600).rem_euclid(24), (secs / 60).rem_euclid(60), secs.rem_euclid(60));
            format!("{} {h:02}.{m:02}.{s:02}", c.today_iso())
        };
        cx.spawn(async move |this, cx| {
            let w = writer.clone();
            let done: Vec<Result<(attach::Stored, String, u64), String>> = cx
                .background_spawn(async move {
                    images
                        .into_iter()
                        .enumerate()
                        .map(|(i, img)| {
                            let ext = crate::image::extension_for(img.bytes());
                            let name = if i == 0 { tr!("views-drive-pasted-name", stamp = stamp.clone(), ext = ext) } else { tr!("views-drive-pasted-name-n", stamp = stamp.clone(), n = i + 1, ext = ext) };
                            let size = img.bytes().len() as u64;
                            let n2 = name.clone();
                            attach::on_writer(&w, move |s| attach::add_bytes(s, img.bytes(), Some(&n2))).map(|st| (st, name, size)).map_err(|e| format!("{e:#}"))
                        })
                        .collect()
                })
                .await;
            this.update(cx, |t, cx| {
                t.busy = t.busy.saturating_sub(n);
                let now = Clock::now().now_ms;
                let mut added = Vec::new();
                let mut refs = Vec::new();
                let mut failed = None;
                let target = folder.clone();
                let ok = t.mutate(cx, |d| {
                    let parent = d.valid_folder(target.as_deref()).map(str::to_string);
                    for r in done {
                        match r {
                            Ok((st, name, size)) => {
                                let e = Entry::new(&name, &st.path, parent.clone(), Some(size), now);
                                added.push(e.id.clone());
                                refs.push(st.hash);
                                d.entries.push(e);
                            }
                            Err(e) => failed = Some(e),
                        }
                    }
                    !added.is_empty()
                });
                if ok {
                    t.fresh.extend(added);
                    if let Some(page) = page.clone() {
                        for h in refs {
                            attach::record_ref(&writer, h, page.clone(), block.clone());
                        }
                    }
                    t.say(tr!("views-drive-pasted", count = n), None, cx);
                }
                if let Some(e) = failed {
                    crate::trace!("drive: could not paste a picture: {e}");
                    t.say(folio_i18n::tr_static!("views-drive-err-paste"), None, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// «Guardar copias…» / «Guardar en el equipo…»: copy files and folders (as folders) into a
    /// folder of the computer, never overwriting (`FOLIO_DEBUG_SAVE_DIR` skips the dialog).
    pub(crate) fn save_many(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let plan = crate::drive_extra::save_plan(d, &ids);
        self.menu = None;
        if plan.is_empty() {
            self.say(folio_i18n::tr_static!("views-drive-nothing-to-save"), None, cx);
            return;
        }
        let jobs: Vec<(PathBuf, Source)> = plan.iter().filter_map(|(rel, id)| d.entry(id).map(|e| (rel.clone(), image::classify(&e.url)))).collect();
        let Some(writer) = self.host.writer.clone() else { return };
        let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(PathBuf::from) } else { None };
        let ask = forced.is_none().then(|| crate::picker::paths(cx, PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(folio_i18n::tr!("views-drive-save-here").into()) }));
        cx.spawn_in(window, async move |this, cx| {
            let dir = match (forced, ask) {
                (Some(d), _) => Some(d),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = dir else { return };
            let n = jobs.len();
            let result = cx
                .background_spawn(async move {
                    let mut ok = 0;
                    let mut failed = 0;
                    for (rel, src) in jobs {
                        let mut dest = dir.join(&rel);
                        // Never overwrite what is already there.
                        let mut k = 2;
                        while folio_store::fs::exists(&dest) {
                            let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or("archivo");
                            let ext = rel.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
                            dest = dir.join(&rel).with_file_name(format!("{stem} ({k}){ext}"));
                            k += 1;
                        }
                        if let Some(parent) = dest.parent() {
                            let _ = folio_store::fs::create_dir_all(parent);
                        }
                        let r = match src {
                            Source::File(p) => folio_store::fs::copy(&p, &dest).map(|_| ()).map_err(|e| e.to_string()),
                            Source::Attachment(_) | Source::V1Path(_) => attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| ())).map_err(|e| format!("{e:#}")),
                            _ => Err(folio_i18n::tr!("views-drive-err-not-in-notebook").to_string()),
                        };
                        if let Err(e) = &r {
                            crate::diag::warn("drive: could not save a file", &[("error", crate::diag::text(e))]);
                        }
                        if r.is_ok() { ok += 1 } else { failed += 1 }
                    }
                    (ok, failed, dir)
                })
                .await;
            this.update(cx, |t, cx| {
                let (ok, failed, dir) = result;
                crate::diag::info("drive: files saved outside the notebook", &[("saved", ok.into()), ("failed", failed.into()), ("dir", dir.as_path().into())]);
                let place = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let msg = if failed == 0 {
                    if n == 1 { tr!("views-drive-saved-one", place = place.as_str()) } else { tr!("views-drive-saved-many", count = ok, place = place.as_str()) }
                } else {
                    tr!("views-drive-saved-partial", ok = ok, total = n, failed = failed)
                };
                t.say(msg, None, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Find out which addresses are missing from the notebook (or from the computer), a few at a
    /// time, so a missing file shows as «Falta» instead of an empty card.
    fn check_presence(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        let Some(d) = &self.data else { return };
        let todo: Vec<String> = d.entries.iter().map(|e| e.url.clone()).filter(|u| !self.present.contains_key(u)).take(64).collect();
        if todo.is_empty() {
            return;
        }
        let writer = self.host.writer.clone();
        self.checking = true;
        let since = attach::Arrivals::now();
        cx.spawn(async move |this, cx| {
            let found: Vec<(String, bool)> = cx
                .background_spawn(async move {
                    todo.into_iter()
                        .map(|u| {
                            let ok = match image::classify(&u) {
                                Source::Remote(_) => true,
                                Source::File(p) => Path::new(&p).exists(),
                                Source::Empty => false,
                                src => match &writer {
                                    Some(w) => attach::on_writer(w, move |s| {
                                        let h = attach::resolve_hash(s, &src)?;
                                        Ok(s.attachment_info(&h)?.is_some())
                                    })
                                    .unwrap_or(false),
                                    None => true,
                                },
                            };
                            (u, ok)
                        })
                        .collect()
                })
                .await;
            this.update(cx, |t, cx| {
                t.checking = false;
                t.present.extend(found.into_iter().filter(|(_, ok)| *ok || !since.stale()));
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

    /// Double click, Enter or «Abrir»: a folder opens, a picture shows in the viewer, any other
    /// file opens with the system.
    pub(crate) fn activate(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        if d.folder(id).is_some() {
            self.clear_search(cx);
            self.navigate(Some(id.to_string()), cx);
        } else if d.entry(id).is_some_and(|e| has_thumbnail(&e.name)) && !self.is_missing(id) {
            self.open_viewer(id, window, cx);
        } else {
            self.open_with_system(id, cx);
        }
    }

    /// Is the file of entry `id` known to be gone from the notebook (or from the computer)?
    pub(crate) fn is_missing(&self, id: &str) -> bool {
        self.data.as_ref().and_then(|d| d.entry(id)).is_some_and(|e| self.present.get(&e.url) == Some(&false))
    }

    pub(crate) fn open_with_system(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((src, name)) = self.source_of(id) else { return };
        if self.is_missing(id) {
            let awaited = matches!(src, Source::Attachment(_) | Source::V1Path(_)) && self.data.as_ref().and_then(|d| d.entry(id)).is_some_and(|e| attach::awaited(&e.url));
            self.say(if awaited { tr!("views-drive-awaited", name = name.as_str()) } else { tr!("views-drive-gone", name = name.as_str()) }, None, cx);
            return;
        }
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
                            t.say(folio_i18n::tr_static!("views-drive-err-open"), None, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    /// folio_i18n::tr_static!("views-drive-save-copy") (`FOLIO_DEBUG_SAVE_DIR` skips the dialog).
    pub(crate) fn save_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((src, name)) = self.source_of(id) else { return };
        let Some(writer) = self.host.writer.clone() else { return };
        let suggested = attach::safe_name(&name);
        let forced = std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(PathBuf::from);
        let ask = forced.is_none().then(|| {
            let home = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
            crate::picker::new_path(cx, &home, Some(&suggested))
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
                        Source::Attachment(_) | Source::V1Path(_) => attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| dest)).map_err(|e| format!("{e:#}")),
                        _ => Err(folio_i18n::tr!("views-drive-err-nothing-save").to_string()),
                    }
                })
                .await;
            this.update(cx, |t, cx| match result {
                Ok(p) => {
                    crate::diag::info("drive: file saved outside the notebook", &[("dest", p.as_path().into())]);
                    let shown = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    t.say(tr!("views-drive-copy-saved", name = shown.as_str()), None, cx);
                }
                Err(e) => {
                    crate::diag::warn("drive: could not save the file outside the notebook", &[("error", crate::diag::text(&e))]);
                    t.say(folio_i18n::tr_static!("views-drive-err-save"), None, cx);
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
                    t.thumbs.insert(u, loaded.map(|l| Thumb::Ready(l.image, l.size)).unwrap_or(Thumb::None));
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    // ------------------------------------------------------------------ input

    fn click_item(&mut self, id: &str, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        if ev.click_count() >= 2 && !m.control && !m.platform && !m.shift {
            self.activate(id, window, cx);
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
                } else if self.props.take().is_some() {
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
                self.request_delete(ids, window, cx);
                cx.stop_propagation();
            }
            "v" if (m.control || m.platform) && !m.alt => {
                self.paste(cx);
                cx.stop_propagation();
            }
            "backspace" if self.cwd.is_some() && !m.control => {
                let up = self.data.as_ref().and_then(|d| self.cwd.as_deref().and_then(|c| d.folder(c)).and_then(|f| f.parent.clone()));
                self.navigate(up, cx);
                cx.stop_propagation();
            }
            "enter" if self.selected.len() == 1 => {
                let id = self.selected[0].clone();
                self.activate(&id, window, cx);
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
/// to the dropped folder, which is the first name), and every empty folder (no file, `None`).
/// Hidden files are skipped; at most 2000 items and 12 levels.
pub fn plan_import(paths: &[PathBuf]) -> Vec<(Vec<String>, Option<PathBuf>)> {
    fn walk(dir: &Path, names: &mut Vec<String>, out: &mut Vec<(Vec<String>, Option<PathBuf>)>, depth: usize) {
        let Ok(rd) = folio_store::fs::read_dir(dir) else { return };
        let mut items: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        items.sort();
        let before = out.len();
        for p in items {
            if out.len() >= 2000 {
                return;
            }
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if n.is_empty() || n.starts_with('.') {
                continue;
            }
            if folio_store::fs::is_dir(&p) {
                if depth < 12 {
                    names.push(n);
                    walk(&p, names, out, depth + 1);
                    names.pop();
                }
            } else if folio_store::fs::is_file(&p) {
                out.push((names.clone(), Some(p)));
            }
        }
        if out.len() == before {
            // An empty folder still becomes a folder of the drive.
            out.push((names.clone(), None));
        }
    }
    let mut out = Vec::new();
    for p in paths {
        if folio_store::fs::is_file(&p) {
            out.push((Vec::new(), Some(p.clone())));
        } else if folio_store::fs::is_dir(&p) {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or(folio_i18n::tr_static!("views-drive-kind-folder")).to_string();
            let mut names = vec![n];
            walk(p, &mut names, &mut out, 0);
        }
    }
    out
}

// ====================================================================== rendering

impl DriveView {
    fn rows(&self, clock: &Clock) -> (Vec<Row>, bool) {
        let Some(d) = &self.data else { return (Vec::new(), false) };
        let searching = !self.query.is_empty();
        let mut l = if searching { d.search(&self.query) } else { d.list(self.cwd.as_deref()) };
        crate::drive_extra::sort_folders(&mut l.folders, self.sort);
        crate::drive_extra::sort_entries(&mut l.entries, self.sort);
        let mut rows = Vec::new();
        for f in l.folders {
            let (files, folders) = d.counts(Some(&f.id));
            let sub = match (files, folders) {
                (0, 0) => tr!("views-drive-sub-empty"),
                (a, 0) => tr!("views-drive-sub-files", count = a),
                (0, b) => tr!("views-drive-sub-folders", count = b),
                (a, b) => tr!("views-drive-sub-both", files = a, folders = b),
            };
            rows.push(Row {
                id: f.id.clone(),
                folder: true,
                name: if f.name.is_empty() { folio_i18n::tr!("views-drive-no-name").into() } else { f.name.clone() },
                sub: sub.clone(),
                icon: IconName::Folder,
                color: f.color,
                thumb: None,
                kind: folio_i18n::tr_static!("views-drive-kind-folder"),
                size: sub,
                when: String::new(),
                place: if searching { d.path_label(f.parent.as_deref()) } else { String::new() },
                missing: false,
                awaited: false,
            });
        }
        for e in l.entries {
            let icon = if e.file_type == FileType::Image { IconName::Image } else { file_block::icon_for(&e.name) };
            let thumb = (has_thumbnail(&e.name) && e.size.is_none_or(|s| s <= THUMB_MAX)).then(|| e.url.clone());
            let size = e.size.map(file_block::human_size).unwrap_or_default();
            let missing = self.present.get(&e.url) == Some(&false);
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
                missing,
                awaited: missing && attach::awaited(&e.url),
            });
        }
        (rows, searching)
    }

    pub(crate) fn icon_btn(&self, t: &Tokens, id: &'static str, icon: IconName, on: bool) -> folio_ui::Tap {
        let hover = t.surface_hover;
        folio_ui::tap(id)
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

    fn pill(&self, t: &Tokens, id: &'static str, icon: IconName, label: &str, primary: bool) -> folio_ui::Tap {
        let hover = t.surface_hover;
        folio_ui::tap(id)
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
            .when(!label.is_empty(), |d| d.child(SharedString::from(label.to_string())))
    }

    fn render_header(&self, t: &Tokens, files: usize, folders: usize, cx: &Context<Self>) -> AnyElement {
        let full = self.full;
        let view = self.data.as_ref().map(|d| d.view).unwrap_or(ViewType::Grid);
        let counts = tr!("views-drive-contains", files = files, folders = folders);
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
                    .child(div().font_family(t.serif.clone()).text_size(t.text_h2 * 0.9).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).truncate().child(folio_i18n::tr_static!("views-drive-title")))
                    .when(full && !self.host.page_title.is_empty(), |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).truncate().child(SharedString::from(self.host.page_title.clone())))),
            )
            .when(self.data.is_some(), |d| d.child(div().text_size(t.text_meta).text_color(t.text_faint).child(SharedString::from(counts))))
            .when(self.busy > 0, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .text_size(t.text_meta)
                        .text_color(t.text_secondary)
                        .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent).spin(true))
                        .child(SharedString::from(tr!("views-drive-adding-n", count = self.busy))),
                )
            })
            .child(div().flex_1().min_w(px(8.)))
            .when(self.data.is_some(), |d| d.child(div().w(px(190.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(self.search.clone())));
        if self.data.is_none() {
            return head.into_any_element();
        }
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
            .child(self.pill(t, "dv-newfolder", IconName::Folder, &folio_i18n::tr!("views-drive-new-folder"), false).on_click(cx.listener(|this, _, window, cx| this.new_folder(window, cx))))
            .child(self.pill(t, "dv-import", IconName::Link, folio_i18n::tr_static!("views-drive-from-notebook"), false).on_click(cx.listener(|this, _, window, cx| this.open_import(window, cx))))
            .child(self.pill(t, "dv-add", IconName::Plus, &folio_i18n::tr!("views-drive-add-files"), true).on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx))));
        let (label, icon) = if full { (folio_i18n::tr_static!("views-canvas-back-to-page"), IconName::ArrowLeft) } else { (folio_i18n::tr_static!("views-canvas-fullscreen"), IconName::Maximize2) };
        head = head.child(self.pill(t, "dv-full", icon, if t.phone.is_some() { "" } else { label }, false).on_click(cx.listener(move |_, _, _, cx| cx.emit(DriveEvent::Fullscreen(!full)))));
        head.into_any_element()
    }

    /// The path bar (or the search summary) and, with a selection, its actions.
    fn render_crumbs(&self, t: &Tokens, searching: bool, found: usize, cx: &Context<Self>) -> AnyElement {
        let mut bar = div().flex().flex_1().min_w(px(200.)).overflow_hidden().items_center().gap(t.space_1).min_h(t.control_sm);
        if searching {
            bar = bar.child(div().text_size(t.text_meta).text_color(t.text_secondary).child(SharedString::from(tr!("views-drive-results", count = found, query = self.query.as_str()))));
        } else if let Some(d) = &self.data {
            let path = d.path(self.cwd.as_deref());
            let crumb = |id: &'static str, key: usize, label: String, to: Option<String>, last: bool| {
                let drop_to = to.clone();
                let go = to.clone();
                let hover = t.surface_hover;
                let acc_soft = t.accent_soft;
                folio_ui::tap((id, key))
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
            bar = bar.child(crumb("dv-crumb", 0, folio_i18n::tr!("views-drive-all-files").into(), None, path.is_empty()));
            for (i, f) in path.iter().enumerate() {
                bar = bar.child(Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint));
                let name = if f.name.is_empty() { folio_i18n::tr!("views-drive-no-name").to_string() } else { f.name.clone() };
                bar = bar.child(crumb("dv-crumb", i + 1, name, Some(f.id.clone()), i + 1 == path.len()));
            }
        }
        let mut acts = div().flex().flex_none().items_center().gap(t.space_1).ml_auto();
        if self.selected.is_empty() {
            let s = self.sort;
            let label = format!("{} {}", s.key.label(), if s.desc { "↓" } else { "↑" });
            acts = acts.child(
                self.pill(t, "dv-sort", IconName::SlidersHorizontal, &label, false).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                    this.menu = Some((Menu::Sort, ev.position()));
                    cx.notify();
                })),
            );
        }
        if !self.selected.is_empty() {
            let n = self.selected.len();
            let ids = self.selected.clone();
            let ids2 = self.selected.clone();
            acts = acts
                .child(div().text_size(t.text_meta).text_color(t.text_secondary).child(SharedString::from(tr!("views-drive-selected", count = n))))
                .child(self.pill(t, "dv-sel-move", IconName::FolderOpen, folio_i18n::tr_static!("views-drive-move-to"), false).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.menu = Some((Menu::MoveTo(MoveTarget::Items(ids.clone())), ev.position()));
                    cx.notify();
                })))
                .child(self.pill(t, "dv-sel-save", IconName::Download, folio_i18n::tr_static!("views-drive-save-copies"), false).on_click(cx.listener({
                    let ids = self.selected.clone();
                    move |this, _, window, cx| this.save_many(ids.clone(), window, cx)
                })))
                .child(self.pill(t, "dv-sel-del", IconName::Trash2, folio_i18n::tr_static!("common-delete"), false).on_click(cx.listener(move |this, _, window, cx| this.request_delete(ids2.clone(), window, cx))))
                .child(self.icon_btn(t, "dv-sel-clear", IconName::X, false).on_click(cx.listener(|this, _, _, cx| {
                    this.selected.clear();
                    cx.notify();
                })));
        }
        div().flex().flex_wrap().items_center().gap(t.space_1).pb(t.space_2).child(bar).child(acts).into_any_element()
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
            label: if dragged.len() > 1 { SharedString::from(tr!("views-drive-drag-items", count = dragged.len())) } else { SharedString::from(row.name.clone()) },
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
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.click_item(&id1, ev, window, cx)))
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

    /// Records where an item is drawn (for the lasso).
    fn probe(&self, id: &str) -> AnyElement {
        let cell = self.item_bounds.clone();
        let id = id.to_string();
        gpui::canvas(move |b, _, _| cell.borrow_mut().push((id, b)), |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element()
    }

    fn thumb_of(&self, row: &Row) -> Option<Arc<gpui::Image>> {
        match self.thumbs.get(row.thumb.as_ref()?)? {
            Thumb::Ready(i, _) => Some(i.clone()),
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
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(t.radius_sm)
            .when(!row.folder && (!row.missing || row.awaited), |d| d.bg(t.chip))
            .when(row.missing && !row.awaited, |d| d.bg(t.danger_soft).border_1().border_dashed().border_color(t.danger))
            .child(Icon::new(icon).size(px(size)).color(if row.missing && !row.awaited { t.danger } else { color }))
            .when(row.missing && !row.awaited && size > 20., |d| {
                d.child(div().absolute().top(px(4.)).right(px(4.)).child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.danger)))
            })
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
                .child(self.probe(&row.id))
                .child(div().w_full().h(px(64.)).flex_none().child(self.glyph(t, row, 34., true)))
                .child(self.name_or_field(t, row, true))
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .h(px(16.))
                        .truncate()
                        .text_center()
                        .text_size(t.text_xs)
                        .text_color(if row.missing && !row.awaited { t.danger_text } else { t.text_faint })
                        .child(SharedString::from(if row.awaited { folio_i18n::tr!("editor-blocks-awaited").to_string() } else if row.missing { folio_i18n::tr!("views-drive-row-missing").to_string() } else if sub.is_empty() { " ".to_string() } else { sub })),
                )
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
                        .opacity(folio_ui::touch::faint())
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

    /// A column title of the list: clicking it orders by that column (again: the other way).
    fn sort_head(&self, t: &Tokens, label: &'static str, key: SortKey, w: Option<f32>, cx: &Context<Self>) -> AnyElement {
        let on = self.sort.key == key;
        let hover = t.text_strong;
        div()
            .id(SharedString::from(format!("dv-head-{label}")))
            .when_some(w, |d, w| d.w(px(w)).flex_none())
            .when(w.is_none(), |d| d.flex_1())
            .flex()
            .items_center()
            .gap(t.space_1)
            .cursor_pointer()
            .when(on, |d| d.text_color(t.text_secondary).font_weight(FontWeight::MEDIUM))
            .hover(move |s| s.text_color(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sort = this.sort.toggled(key);
                this.nav_epoch += 1;
                cx.notify();
            }))
            .child(label)
            .when(on, |d| d.child(Icon::new(if self.sort.desc { IconName::ArrowDown } else { IconName::ArrowUp }).size(t.icon_xs).color(t.text_secondary)))
            .into_any_element()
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
            .child(self.sort_head(t, folio_i18n::tr_static!("views-drive-sort-name"), SortKey::Name, None, cx))
            .child(self.sort_head(t, folio_i18n::tr_static!("views-drive-sort-kind"), SortKey::Kind, Some(80.), cx))
            .child(self.sort_head(t, folio_i18n::tr_static!("views-drive-sort-size"), SortKey::Size, Some(84.), cx))
            .child(self.sort_head(t, folio_i18n::tr_static!("views-drive-prop-added"), SortKey::Added, Some(110.), cx))
            .child(div().w(px(24.)).flex_none());
        let mut list = div().w_full().flex().flex_col().pb(t.space_3).child(head);
        for (i, row) in rows.iter().enumerate() {
            let selected = self.selected.contains(&row.id);
            let (acc_soft, hover) = (t.accent_soft, t.surface_hover);
            let menu_id = row.id.clone();
            let folder = row.folder;
            let r = div()
                .id(("dv-row", i))
                .relative()
                .child(self.probe(&row.id))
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
                .child(
                    div()
                        .w(px(80.))
                        .flex_none()
                        .truncate()
                        .text_size(t.text_xs)
                        .text_color(if row.missing && !row.awaited { t.danger_text } else { t.text_secondary })
                        .child(if row.awaited { folio_i18n::tr_static!("editor-blocks-awaited") } else if row.missing { folio_i18n::tr_static!("views-drive-row-lacks") } else { row.kind }),
                )
                .child(div().w(px(84.)).flex_none().truncate().text_size(t.text_xs).text_color(t.text_secondary).child(SharedString::from(if row.folder { row.size.clone() } else { row.size.clone() })))
                .child(div().w(px(110.)).flex_none().truncate().text_size(t.text_xs).text_color(t.text_secondary).child(SharedString::from(row.when.clone())))
                .child(
                    folio_ui::tap(("dv-row-more", i))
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
            (folio_i18n::tr_static!("views-canvas-no-results"), folio_i18n::tr!("views-drive-empty-search").to_string())
        } else if self.cwd.is_some() {
            (folio_i18n::tr_static!("views-drive-empty-folder"), tr!("views-drive-empty-folder-hint", key = crate::wording::shortcut("Mod+V")))
        } else {
            (folio_i18n::tr_static!("views-drive-empty-none"), tr!("views-drive-empty-none-hint", key = crate::wording::shortcut("Mod+V")))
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
            .child(div().text_size(t.text_xs).text_color(t.text_faint).max_w(px(380.)).text_center().child(SharedString::from(hint)))
            .when(!searching, |d| {
                d.child(self.pill(t, "dv-empty-add", IconName::Plus, &folio_i18n::tr!("views-drive-add-files"), true).mt(t.space_1_5).on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx))))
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
                    folio_ui::tap("dv-undo")
                        .h(t.control_sm)
                        .px(t.space_2)
                        .flex()
                        .items_center()
                        .rounded(t.radius_sm)
                        .text_color(t.accent)
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .child(folio_i18n::tr_static!("common-undo"))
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
            folio_ui::tap(id)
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
                    let is_pic = data.entry(&id).is_some_and(|e| has_thumbnail(&e.name));
                    rows.push(item("dv-m-open".into(), Some(if is_pic { IconName::Eye } else { IconName::ExternalLink }), if is_pic { folio_i18n::tr_static!("views-drive-view").into() } else { folio_i18n::tr_static!("common-open").into() }, false, false, 0., Box::new(move |v, window, cx| v.activate(&i, window, cx))));
                    if is_pic {
                        let i = id.clone();
                        rows.push(item("dv-m-sys".into(), Some(IconName::ExternalLink), folio_i18n::tr_static!("views-drive-open-system").into(), false, false, 0., Box::new(move |v, _, cx| v.open_with_system(&i, cx))));
                    }
                    let i = id.clone();
                    rows.push(item("dv-m-save".into(), Some(IconName::Download), folio_i18n::tr_static!("views-drive-save-copy").into(), false, false, 0., Box::new(move |v, _, cx| v.save_entry(&i, cx))));
                    let i = id.clone();
                    rows.push(item("dv-m-rename".into(), Some(IconName::Pencil), folio_i18n::tr_static!("common-rename").into(), false, false, 0., Box::new(move |v, window, cx| v.start_edit(EditTarget::Entry(i.clone()), window, cx))));
                    let i = id.clone();
                    rows.push(item("dv-m-props".into(), Some(IconName::Info), folio_i18n::tr_static!("views-drive-properties").into(), false, false, 0., Box::new(move |v, _, cx| v.show_props(&i, cx))));
                } else {
                    let m = ids.clone();
                    rows.push(item("dv-m-savemany".into(), Some(IconName::Download), folio_i18n::tr_static!("views-drive-save-copies").into(), false, false, 0., Box::new(move |v, window, cx| v.save_many(m.clone(), window, cx))));
                }
                let m = ids.clone();
                rows.push(item("dv-m-move".into(), Some(IconName::FolderOpen), folio_i18n::tr_static!("views-drive-move-to").into(), false, false, 0., Box::new(move |v, _, cx| {
                    v.menu = Some((Menu::MoveTo(MoveTarget::Items(m.clone())), at));
                    cx.notify();
                })));
                rows.push(sep());
                let m = ids.clone();
                rows.push(item("dv-m-del".into(), Some(IconName::Trash2), if n > 1 { tr!("views-drive-del-n", count = n) } else { folio_i18n::tr_static!("views-drive-delete-ellipsis").into() }, false, true, 0., Box::new(move |v, window, cx| v.request_delete(m.clone(), window, cx))));
            }
            Menu::Folder(id) => {
                let n = self.selected.len().max(1);
                let ids = if self.selected.contains(&id) { self.selected.clone() } else { vec![id.clone()] };
                if n == 1 {
                    let i = id.clone();
                    rows.push(item("dv-m-enter".into(), Some(IconName::FolderOpen), folio_i18n::tr_static!("views-drive-open-folder").into(), false, false, 0., Box::new(move |v, _, cx| {
                        v.clear_search(cx);
                        v.navigate(Some(i.clone()), cx);
                    })));
                    let i = id.clone();
                    rows.push(item("dv-m-rename".into(), Some(IconName::Pencil), folio_i18n::tr_static!("common-rename").into(), false, false, 0., Box::new(move |v, window, cx| v.start_edit(EditTarget::Folder(i.clone()), window, cx))));
                    let i = id.clone();
                    rows.push(item("dv-m-color".into(), Some(IconName::Highlighter), folio_i18n::tr_static!("views-drive-folder-color-ellipsis").into(), false, false, 0., Box::new(move |v, _, cx| {
                        v.menu = Some((Menu::Color(i.clone()), at));
                        cx.notify();
                    })));
                    let i = id.clone();
                    rows.push(item("dv-m-props".into(), Some(IconName::Info), folio_i18n::tr_static!("views-drive-properties").into(), false, false, 0., Box::new(move |v, _, cx| v.show_props(&i, cx))));
                }
                let m = ids.clone();
                rows.push(item("dv-m-savemany".into(), Some(IconName::Download), if n > 1 { folio_i18n::tr_static!("views-drive-save-copies").into() } else { folio_i18n::tr_static!("views-drive-save-to-computer").into() }, false, false, 0., Box::new(move |v, window, cx| v.save_many(m.clone(), window, cx))));
                let m = ids.clone();
                rows.push(item("dv-m-move".into(), Some(IconName::FolderOpen), folio_i18n::tr_static!("views-drive-move-to").into(), false, false, 0., Box::new(move |v, _, cx| {
                    v.menu = Some((Menu::MoveTo(MoveTarget::Items(m.clone())), at));
                    cx.notify();
                })));
                rows.push(sep());
                let m = ids.clone();
                rows.push(item("dv-m-del".into(), Some(IconName::Trash2), if n > 1 { tr!("views-drive-del-n", count = n) } else { folio_i18n::tr_static!("views-drive-delete-folder").into() }, false, true, 0., Box::new(move |v, window, cx| v.request_delete(m.clone(), window, cx))));
                if n == 1 {
                    rows.push(div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-drive-folder-del-note")).into_any_element());
                }
            }
            Menu::Color(id) => {
                let cur = data.folder(&id).and_then(|f| f.color);
                rows.push(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).child(SectionLabel::new(folio_i18n::tr_static!("views-drive-folder-color"))).into_any_element());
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
                sw = sw.child(mk(99, None, folio_i18n::tr_static!("views-drive-default")));
                for (n, (c, label)) in SWATCHES.into_iter().enumerate() {
                    sw = sw.child(mk(n, Some(c), folio_i18n::tr_static(label)));
                }
                rows.push(sw.into_any_element());
            }
            Menu::Sort => {
                rows.push(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).child(SectionLabel::new(folio_i18n::tr_static!("views-drive-sort-by"))).into_any_element());
                let cur = self.sort;
                for (i, k) in crate::drive_extra::SortKey::ALL.into_iter().enumerate() {
                    let key: SharedString = format!("dv-sort-{i}").into();
                    rows.push(item(key, None, k.label().into(), cur.key == k, false, 0., Box::new(move |v, _, cx| {
                        v.sort = crate::drive_extra::Sort { key: k, desc: if v.sort.key == k { v.sort.desc } else { cur.toggled(k).desc } };
                        v.nav_epoch += 1;
                        cx.notify();
                    })));
                }
                rows.push(sep());
                rows.push(item("dv-sort-asc".into(), Some(IconName::ArrowUp), folio_i18n::tr_static!("views-drive-asc").into(), !cur.desc, false, 0., Box::new(|v, _, cx| {
                    v.sort.desc = false;
                    v.nav_epoch += 1;
                    cx.notify();
                })));
                rows.push(item("dv-sort-desc".into(), Some(IconName::ArrowDown), folio_i18n::tr_static!("views-drive-desc").into(), cur.desc, false, 0., Box::new(|v, _, cx| {
                    v.sort.desc = true;
                    v.nav_epoch += 1;
                    cx.notify();
                })));
            }
            Menu::MoveTo(MoveTarget::Items(ids)) => {
                rows.push(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).child(SectionLabel::new(folio_i18n::tr_static!("views-drive-move-to-title"))).into_any_element());
                // Where the items are now, and the folders they cannot go into (themselves and below).
                let here = ids.first().and_then(|i| data.entry(i).map(|e| data.entry_folder(e).map(str::to_string)).or_else(|| data.folder(i).map(|f| data.valid_folder(f.parent.as_deref()).map(str::to_string))));
                let blocked = |fid: &str| ids.iter().any(|i| data.folder(i).is_some() && (i == fid || data.would_cycle(i, Some(fid))));
                let mut list: Vec<AnyElement> = Vec::new();
                let pick = |key: String, label: String, to: Option<String>, depth: usize, checked: bool, icon: IconName| {
                    let m = ids.clone();
                    item(key.into(), Some(icon), label, checked, false, depth as f32 * 14., Box::new(move |v, _, cx| v.move_items(&m, to.clone(), cx)))
                };
                list.push(pick("dv-mv-root".into(), folio_i18n::tr!("views-drive-all-files").into(), None, 0, here == Some(None), IconName::Folder));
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
                    let label = if f.name.is_empty() { folio_i18n::tr!("views-drive-no-name").to_string() } else { f.name.clone() };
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

impl DriveView {
    /// A press on the empty space of the listing: starts a selection rectangle (Ctrl/Mayús keep
    /// what was selected).
    fn lasso_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        if let Some(e) = &self.edit {
            let v = e.field.read(cx).value().to_string();
            self.finish_edit(Some(v), window, cx);
        }
        self.menu = None;
        let keep = ev.modifiers.control || ev.modifiers.platform || ev.modifiers.shift;
        if !keep {
            self.selected.clear();
            self.props = None;
        }
        self.lasso = Some(Lasso { start: ev.position, now: ev.position, base: self.selected.clone(), active: false });
        cx.notify();
    }

    fn lasso_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(l) = &mut self.lasso else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.lasso = None;
            cx.notify();
            return;
        }
        l.now = ev.position;
        let (dx, dy) = (f32::from(l.now.x - l.start.x), f32::from(l.now.y - l.start.y));
        if !l.active && dx.abs().max(dy.abs()) < crate::drive_extra::LASSO_MIN {
            return;
        }
        l.active = true;
        let r = crate::drive_extra::rect_from((f32::from(l.start.x), f32::from(l.start.y)), (f32::from(l.now.x), f32::from(l.now.y)));
        let items: Vec<(String, (f32, f32, f32, f32))> = self
            .item_bounds
            .borrow()
            .iter()
            .map(|(id, b)| (id.clone(), (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.origin.x + b.size.width), f32::from(b.origin.y + b.size.height))))
            .collect();
        let picked = crate::drive_extra::lasso_pick(r, &items, &l.base);
        if picked != self.selected {
            self.selected = picked;
        }
        cx.notify();
    }

    fn lasso_up(&mut self, cx: &mut Context<Self>) {
        if self.lasso.take().is_some() {
            cx.notify();
        }
    }

    /// The rectangle being drawn, relative to the block.
    fn render_lasso(&self, t: &Tokens) -> Option<AnyElement> {
        let l = self.lasso.as_ref().filter(|l| l.active)?;
        let root = self.root.get();
        let (x0, y0, x1, y1) = crate::drive_extra::rect_from((f32::from(l.start.x), f32::from(l.start.y)), (f32::from(l.now.x), f32::from(l.now.y)));
        Some(
            div()
                .absolute()
                .left(px(x0) - root.origin.x)
                .top(px(y0) - root.origin.y)
                .w(px(x1 - x0))
                .h(px(y1 - y0))
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.accent)
                .bg(t.accent.opacity(0.12))
                .into_any_element(),
        )
    }

    /// What a block whose text is not a drive shows: why, and the text itself (kept untouched).
    fn render_unreadable(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        let raw = self.raw.clone();
        let shown: String = raw.chars().take(1200).collect();
        let more = raw.chars().count() > 1200;
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_dashed()
            .border_color(t.danger)
            .bg(t.danger_soft)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(Icon::new(IconName::TriangleAlert).size(t.icon_md).color(t.danger))
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.danger_text).child(folio_i18n::tr_static!("views-drive-raw-title"))),
            )
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(
                folio_i18n::tr_static!("views-drive-raw-desc"),
            ))
            .child(
                div()
                    .id("dv-raw")
                    .flex_none()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .p(t.space_2)
                    .rounded(t.radius_sm)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border)
                    .font_family(t.mono.clone())
                    .text_size(t.text_xs)
                    .text_color(t.text)
                    .child(SharedString::from(if shown.trim().is_empty() { folio_i18n::tr!("views-drive-raw-empty").to_string() } else if more { format!("{shown}…") } else { shown })),
            )
            .child(
                div().flex().child(self.pill(t, "dv-raw-copy", IconName::Copy, folio_i18n::tr_static!("views-drive-raw-copy"), false).on_click(cx.listener(move |this, _, _, cx| {
                    crate::selection::port(cx).write(gpui::ClipboardItem::new_string(raw.clone()), cx);
                    this.say(folio_i18n::tr_static!("views-drive-raw-copied"), None, cx);
                }))),
            )
            .into_any_element()
    }
}

impl Render for DriveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.arrivals.news() {
            self.present.retain(|_, ok| *ok);
            self.thumbs.retain(|_, t| !matches!(t, Thumb::None));
        }
        let clock = Clock::now();
        let (rows, searching) = self.rows(&clock);
        let wanted: Vec<String> = match self.data.as_ref().map(|d| d.view) {
            Some(ViewType::Grid) | Some(ViewType::List) => rows.iter().filter(|r| !r.missing).filter_map(|r| r.thumb.clone()).collect(),
            None => Vec::new(),
        };
        self.ensure_thumbs(&wanted, cx);
        self.check_presence(cx);
        self.item_bounds.borrow_mut().clear();
        let (files, folders) = self.data.as_ref().map(|d| d.counts(if searching { None } else { self.cwd.as_deref() })).unwrap_or((0, 0));
        let (files, folders) = if searching { (rows.iter().filter(|r| !r.folder).count(), rows.iter().filter(|r| r.folder).count()) } else { (files, folders) };
        let overlays: Vec<AnyElement> = [self.render_viewer(&t, window, cx), self.render_confirm(window, cx), self.render_import(&t, window, cx)].into_iter().flatten().collect();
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
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.lasso_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.lasso_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.lasso_up(cx)));
        root = if self.full {
            root.size_full().px(t.space_6).pt(t.space_4)
        } else {
            root.h(px(BLOCK_H)).my(px(4.)).p(t.space_3).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface)
        };
        if self.data.is_none() {
            return root
                .child(self.render_header(&t, 0, 0, view_cx))
                .child(self.render_unreadable(&t, view_cx))
                .children(self.render_notice(&t, view_cx))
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
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| this.lasso_down(ev, window, cx)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(t.accent_faint))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                let to = this.cwd.clone();
                this.add_paths(paths.paths().to_vec(), to, cx);
            }))
            .child(animated);
        root.child(self.render_header(&t, files, folders, view_cx))
            .child(self.render_crumbs(&t, searching, rows.len(), view_cx))
            .child(scroll)
            .children(self.render_props(&t, view_cx))
            .children(self.render_lasso(&t))
            .children(self.render_notice(&t, view_cx))
            .children(self.render_menu(&t, view_cx))
            .children(overlays)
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
        let opts = || folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024, ..Default::default() };
        let made = crate::opener::create_notebook_with(Path::new(&dir), "Drive", "leaf", None, false).unwrap();
        let mut st = crate::keys::open_store(&made.info.db, opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        let block = |kind: &str, text: String| folio_core::Block { id: String::new(), kind: kind.into(), text, depth: 0, checked: None, extra: Default::default() };
        st.insert_block(&pid, None, None, &block("paragraph", "Antes del drive.".into())).unwrap();
        st.insert_block(&pid, None, None, &block("drive", String::new())).unwrap();
        if let Ok(files) = std::env::var("FOLIO_SEED_DRIVE_FILES") {
            let mut d = DriveData::default();
            let folder = d.add_folder(None, "Carpeta de prueba");
            let mut names: Vec<_> = folio_store::fs::read_dir(&files).unwrap().flatten().map(|e| e.path()).filter(|p| folio_store::fs::is_file(&p)).collect();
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
        folio_store::fs::create_dir_all(root.join("viaje/dia1")).unwrap();
        folio_store::fs::write(root.join("a.txt"), "a").unwrap();
        folio_store::fs::write(root.join(".oculto"), "x").unwrap();
        folio_store::fs::write(root.join("viaje/b.txt"), "b").unwrap();
        folio_store::fs::write(root.join("viaje/dia1/c.txt"), "c").unwrap();
        let single = d.path().join("suelto.md");
        folio_store::fs::write(&single, "s").unwrap();
        folio_store::fs::create_dir_all(root.join("vacía")).unwrap();
        let plan = plan_import(&[single.clone(), root.clone(), d.path().join("no-existe")]);
        let shown: Vec<(String, String)> =
            plan.iter().map(|(dirs, p)| (dirs.join("/"), p.as_ref().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).unwrap_or_default())).collect();
        assert_eq!(
            shown,
            vec![
                ("".into(), "suelto.md".into()),
                ("Fotos".into(), "a.txt".into()),
                ("Fotos/vacía".into(), "".into()),
                ("Fotos/viaje".into(), "b.txt".into()),
                ("Fotos/viaje/dia1".into(), "c.txt".into()),
            ]
        );
    }
}
