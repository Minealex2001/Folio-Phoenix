//! «Página incrustada»: another page of the notebook shown inside this one, live, and edited in
//! place. Data and pure logic in `page_embed_data.rs`; the page side (one view per `pageEmbed`
//! block) in `page_embed_glue.rs`.
//!
//! # The shared view: [`PageEmbedView`]
//!
//! The page-inside-a-page, independent of being a block (the canvas's «Página» card uses the same
//! view). It knows nothing of the host but what it is given:
//!
//! ```ignore
//! let spec = EmbedSpec::for_page(&page_id, &Part::Whole).encode(); // or the block's text
//! let opts = EmbedOptions { block_menu: false, clip: false };     // a card: no block menu, no clip
//! let v = cx.new(|cx| PageEmbedView::new(&spec, opts, vec![host_page_id], writer, window, cx));
//! let sub = cx.subscribe_in(&v, window, |this, _, ev: &EmbedEvent, window, cx| { /* see EmbedEvent */ });
//! v.update(cx, |v, cx| v.set_spec(&new_text, window, cx));   // the host's copy changed (undo…)
//! v.update(cx, |v, cx| v.set_dir(page.ext.dir.clone(), cx)); // the notebook's pages: titles, picker
//! v.update(cx, |v, cx| v.set_host_locked(locked, cx));       // nothing may change from here
//! v.update(cx, |v, cx| v.sync_focus(window, cx));            // each frame: editing ends on blur
//! v.update(cx, |v, cx| v.focus_picker(window, cx));          // a new embed with no page yet
//! ```
//!
//! * `spec`: the JSON of `page_embed_data` (page, part, `show`, `expanded`, `missing`). The view keeps
//!   a copy; whatever it changes in it comes back as [`EmbedEvent::Spec`] for the host to store.
//! * `ancestors`: the pages shown around it, outermost first (the page being edited first). A target
//!   among them is a loop and is drawn as a link; past `MAX_DEPTH` too.
//! * [`EmbedOptions::block_menu`]: the «⋯» menu and the states' «Quitar bloque» (a page block).
//!
//! # How it stays live and how edits go back
//!
//! The target is read through the notebook's writer (`run_job`, after everything queued), whole,
//! and the part cut out of it. The part is edited with the page's own machinery: a
//! [`CompositeView`] in `Mode::Document` (Enter, Backspace, Markdown shortcuts, the `/` menu, its
//! own Ctrl+Z). Each change it hands back is turned into store operations on the target page
//! (`edit::diff_splice` over the whole page) and sent through the writer, so undo inside writes the
//! undone text back to the source page. Every change to a page, from here or from the page
//! editor, is announced with [`page_changed`]; views showing that page read it again.

use folio_i18n::tr;
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use web_time::{Duration, Instant};

use folio_core::Block;
use folio_ui::motion::{Edge, Presence, fade_color, glided, replay_id, slide_in};
use folio_ui::overlays::{MenuItem, MenuLabel, MenuSeparator, floating_presence};
use folio_ui::prelude::Menu;
use folio_ui::primitives::Button;
use folio_ui::{Icon, IconName, tokens};
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, EntityId, EventEmitter, Global, IntoElement, MouseButton, ParentElement, Pixels,
    Point, Render, SharedString, Styled, Subscription, Task, Window, canvas, div, prelude::*, px,
};

use crate::composite_view::{self, CompositeEvent, CompositeView, Mode};
use crate::field::{FieldEvent, TextField};
use crate::mention::Directory;
use crate::model::prepare_blocks;
use crate::page_embed_data::{self as data, EmbedSpec, Part, Stop};
use crate::theme::Theme;
use crate::writer::WriterHandle;

/// Height a long page is clipped to (with «Mostrar todo»).
pub const CLIP_H: f32 = 230.;
/// A page this little taller than the clip is shown whole.
const CLIP_SLACK: f32 = 40.;

// ------------------------------------------------------------------ live updates

/// A page's content changed (`from`: the view that changed it, which does not need to read it again).
#[derive(Clone)]
pub struct Touched {
    pub page_id: String,
    pub from: Option<EntityId>,
}

pub struct Bus;

impl EventEmitter<Touched> for Bus {}

struct BusGlobal(Entity<Bus>);

impl Global for BusGlobal {}

pub(crate) fn bus(cx: &mut App) -> Entity<Bus> {
    if let Some(b) = cx.try_global::<BusGlobal>() {
        return b.0.clone();
    }
    let b = cx.new(|_| Bus);
    cx.set_global(BusGlobal(b.clone()));
    b
}

/// Say that `page_id` changed (the page editor calls it after every edit).
pub fn page_changed(page_id: &str, from: Option<EntityId>, cx: &mut App) {
    let b = bus(cx);
    let ev = Touched { page_id: page_id.to_string(), from };
    b.update(cx, |_, cx| cx.emit(ev));
}

/// Ajustes › Editor › Páginas incrustadas: «Como enlace».
pub fn setting_as_link(cx: &App) -> bool {
    cx.try_global::<crate::prefs::PrefsGlobal>().is_some_and(|g| g.0.page_embeds_as_link)
}

// ------------------------------------------------------------------ the view

#[derive(Clone, Copy, Debug)]
pub struct EmbedOptions {
    /// The «⋯» menu of a block (part, link, convert, remove) and «Quitar bloque» in the states.
    pub block_menu: bool,
    /// Long pages are clipped to [`CLIP_H`] with «Mostrar todo» (remembered in the spec).
    pub clip: bool,
}

/// What the view asks its host to do.
pub enum EmbedEvent {
    /// The spec is now this JSON (part, «Ver como enlace», «Mostrar todo», a page chosen…): store it.
    Spec(String),
    /// Open the page; `block`: at the part shown (a section's heading or the embedded block).
    Open { page_id: String, block: Option<String>, new_tab: bool },
    /// «Quitar bloque».
    Remove,
    /// «Convertir en texto»: these blocks take the embed's place (copies, no longer live).
    ConvertToText(Vec<Block>),
    /// A page was restored or created: the tree has to be read again.
    PagesChanged,
    /// A short message for the user (toast).
    Notice(String),
    /// The height may have changed.
    Resized,
    /// Editing inside started: the host ends its own editing.
    Focused,
    /// Escape inside: back to the host.
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// No page chosen yet: the picker.
    Choose,
    Loading,
    Ready,
    Trashed,
    /// Never existed (import) or deleted for good.
    Missing,
    Stopped(Stop),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartKind {
    Section,
    Block,
}

/// The inline picker: a page, then optionally a part of it.
struct Picker {
    field: Entity<TextField>,
    /// Choosing a part of this page: (id, title, its blocks, what part).
    parts: Option<(String, String, Vec<Block>, PartKind)>,
    _sub: Subscription,
}

pub struct PageEmbedView {
    spec: EmbedSpec,
    opts: EmbedOptions,
    ancestors: Vec<String>,
    writer: Option<WriterHandle>,
    dir: Option<Arc<Directory>>,
    host_locked: bool,
    target: Target,
    /// The target's whole content as last read or written, and the part shown.
    page: Vec<Block>,
    range: Option<Range<usize>>,
    title: String,
    emoji: Option<String>,
    locked: bool,
    edited_ms: Option<i64>,
    doc: Option<(Entity<CompositeView>, Subscription)>,
    children: HashMap<String, (Entity<PageEmbedView>, Subscription)>,
    editing: bool,
    /// Put the caret in the page as soon as it is loaded ([`PageEmbedView::focus_start`]).
    focus_on_load: bool,
    picker: Option<Picker>,
    menu_at: Option<Point<Pixels>>,
    menu_presence: Presence,
    /// Measured height of the content (clipping and its animation).
    full_h: Rc<Cell<f32>>,
    last_h: f32,
    notice_at: Option<Instant>,
    epoch: usize,
    load_task: Option<Task<()>>,
    reload_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<EmbedEvent> for PageEmbedView {}

/// What a load brings back from the store.
struct Loaded {
    meta: Option<folio_core::PageMeta>,
    blocks: Vec<Block>,
    edited_ms: Option<i64>,
}

impl PageEmbedView {
    pub fn new(spec: &str, opts: EmbedOptions, ancestors: Vec<String>, writer: Option<WriterHandle>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let b = bus(cx);
        let subs = vec![
            cx.subscribe_in(&b, window, |this, _, ev: &Touched, window, cx| {
                if this.spec.page_id() == Some(ev.page_id.as_str()) && ev.from != Some(cx.entity_id()) && this.target != Target::Choose {
                    this.reload_soon(window, cx);
                }
            }),
            // The setting «Como enlace» changes the look (and the height).
            cx.observe_global_in::<crate::prefs::PrefsGlobal>(window, |_, _, cx| {
                cx.emit(EmbedEvent::Resized);
                cx.notify();
            }),
        ];
        let mut v = PageEmbedView {
            spec: EmbedSpec::default(),
            opts,
            ancestors,
            writer,
            dir: None,
            host_locked: false,
            target: Target::Choose,
            page: Vec::new(),
            range: None,
            title: String::new(),
            emoji: None,
            locked: false,
            edited_ms: None,
            doc: None,
            children: HashMap::new(),
            editing: false,
            focus_on_load: false,
            picker: None,
            menu_at: None,
            menu_presence: Presence::new(false),
            full_h: Rc::new(Cell::new(0.)),
            last_h: 0.,
            notice_at: None,
            epoch: 0,
            load_task: None,
            reload_task: None,
            _subs: subs,
        };
        v.apply_spec(EmbedSpec::parse(spec), window, cx);
        v
    }

    /// The host's copy of the JSON (after undo, or a change from elsewhere).
    pub fn set_spec(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let spec = EmbedSpec::parse(text);
        if spec != self.spec {
            self.apply_spec(spec, window, cx);
        }
    }

    /// The notebook's pages (titles follow renames; a page leaving it may have gone to the trash).
    pub fn set_dir(&mut self, dir: Option<Arc<Directory>>, window: &mut Window, cx: &mut Context<Self>) {
        let same = match (&self.dir, &dir) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let gone = self.target == Target::Ready
            && dir.as_ref().zip(self.spec.page_id()).is_some_and(|(d, id)| d.get(id).is_none());
        self.dir = dir;
        for (c, _) in self.children.values() {
            let d = self.dir.clone();
            c.update(cx, |c, cx| c.set_dir(d, window, cx));
        }
        if gone {
            self.reload(window, cx);
        }
        cx.notify();
    }

    pub fn set_host_locked(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.host_locked != on {
            self.host_locked = on;
            self.apply_lock(cx);
            cx.notify();
        }
    }

    /// Each frame: editing inside that lost its focus ends.
    pub fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((d, _)) = &self.doc else { return };
        let d = d.clone();
        if self.editing {
            d.update(cx, |d, cx| d.sync_focus(window, cx));
            if !d.read(cx).is_editing() {
                self.editing = false;
                cx.emit(EmbedEvent::Resized);
                cx.notify();
            }
        }
        for (c, _) in self.children.values().map(|(c, s)| (c.clone(), s)).collect::<Vec<_>>() {
            c.update(cx, |c, cx| c.sync_focus(window, cx));
        }
    }

    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// Start editing inside: the caret goes to the page's first block (now, or once it is loaded).
    pub fn focus_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.doc {
            Some((d, _)) if self.editable() => {
                let d = d.clone();
                d.update(cx, |d, cx| d.focus_first(window, cx));
            }
            Some(_) => self.locked_notice(cx),
            None => self.focus_on_load = true,
        }
    }

    /// Put the caret in the picker's search (a new embed made from `/`).
    pub fn focus_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_none() {
            self.open_picker(None, window, cx);
        }
        if let Some(p) = &self.picker {
            p.field.update(cx, |f, cx| f.focus(window, cx));
        }
    }

    // -- loading -------------------------------------------------------------------------------

    fn apply_spec(&mut self, spec: EmbedSpec, window: &mut Window, cx: &mut Context<Self>) {
        let page_changed = spec.page_id() != self.spec.page_id();
        let part_changed = spec.part() != self.spec.part();
        self.spec = spec;
        match (self.spec.page_id().map(str::to_string), self.spec.missing()) {
            (None, Some(_)) => self.target = Target::Missing,
            (None, None) => {
                self.target = Target::Choose;
                if self.picker.is_none() {
                    self.open_picker(None, window, cx);
                }
            }
            (Some(id), _) => {
                if let Some(stop) = data::stop(&id, &self.ancestors) {
                    self.target = Target::Stopped(stop);
                    self.reload(window, cx); // the title and the counts of the link card
                } else if page_changed || matches!(self.target, Target::Choose | Target::Missing | Target::Stopped(_)) {
                    self.target = Target::Loading;
                    self.reload(window, cx);
                } else if part_changed {
                    self.cut_part(window, cx);
                }
            }
        }
        if self.target != Target::Choose && self.picker.as_ref().is_some_and(|p| p.parts.is_none()) {
            self.picker = None;
        }
        cx.emit(EmbedEvent::Resized);
        cx.notify();
    }

    fn reload_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            this.update_in(cx, |v, window, cx| v.reload(window, cx)).ok();
        }));
    }

    /// Read the target again (after everything queued for the store).
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(w), Some(id)) = (self.writer.clone(), self.spec.page_id().map(str::to_string)) else { return };
        let rx = w.run_job("page-embed", move |s| {
            let meta = s.page_meta(&id)?;
            let blocks = if meta.is_some() { s.load_blocks(&id)? } else { Vec::new() };
            let edited_ms = if meta.is_some() { s.page_last_edit_ms(&id)? } else { None };
            Ok(Loaded { meta, blocks, edited_ms })
        });
        self.load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update_in(cx, |v, window, cx| match r {
                Ok(Ok(l)) => v.loaded(l, window, cx),
                Ok(Err(e)) => crate::diag::warn("page-embed: load failed", &[("error", crate::diag::text(e))]),
                Err(_) => crate::diag::warn("page-embed: load timed out", &[]),
            })
            .ok();
        }));
    }

    fn loaded(&mut self, l: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.target;
        self.edited_ms = l.edited_ms;
        match l.meta {
            None => {
                self.page.clear();
                self.doc = None;
                if !matches!(self.target, Target::Stopped(_)) {
                    self.target = Target::Missing;
                }
            }
            Some(m) => {
                self.title = m.title.clone();
                self.emoji = m.emoji.clone();
                self.locked = m.extra.get("locked").and_then(serde_json::Value::as_bool) == Some(true);
                self.page = l.blocks;
                if !matches!(self.target, Target::Stopped(_)) {
                    self.target = if m.trashed_at.is_some() { Target::Trashed } else { Target::Ready };
                }
                crate::diag::debug("page-embed: loaded", &[("blocks", self.page.len().into())]);
                if self.target == Target::Ready {
                    self.cut_part(window, cx);
                    if std::mem::take(&mut self.focus_on_load) {
                        self.focus_start(window, cx);
                    }
                }
            }
        }
        if before != self.target && self.target == Target::Ready {
            self.epoch += 1;
        }
        cx.emit(EmbedEvent::Resized);
        cx.notify();
    }

    /// Show the spec's part of the loaded page (in the editor, with its nested embeds).
    fn cut_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.range = data::part_range(&self.page, &self.spec.part());
        let Some(range) = self.range.clone() else {
            self.doc = None;
            self.children.clear();
            return;
        };
        let mut blocks: Vec<Block> = self.page[range].to_vec();
        if blocks.is_empty() {
            // An empty page: one empty paragraph to type in (stored only once something is typed).
            let id = crate::ids::new_block_id(&crate::ids::page_prefix(self.page.iter().map(|b| b.id.as_str())).unwrap_or_else(|| "pe".into()));
            blocks.push(serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": ""})).expect("a paragraph"));
        }
        self.sync_children(&blocks, window, cx);
        let source = composite_view::document_source(blocks);
        match &self.doc {
            Some((d, _)) => {
                let d = d.clone();
                d.update(cx, |d, cx| d.set_source(&source, window, cx));
            }
            None => {
                let d = cx.new(|cx| {
                    let mut d = CompositeView::new(Mode::Document, source, window, cx);
                    d.set_other_note(folio_i18n::tr_static!("editor-blocks-shown-on-page"));
                    // The 40 px strip a task's description keeps under it was the empty band at the foot of embeds.
                    d.set_below_height(8.);
                    d.set_pictures(self.writer.clone(), None, false, cx);
                    d
                });
                let sub = cx.subscribe_in(&d, window, |this, _, ev: &CompositeEvent, window, cx| this.on_doc(ev, window, cx));
                self.doc = Some((d, sub));
            }
        }
        let views: HashMap<String, gpui::AnyView> = self.children.iter().map(|(id, (v, _))| (id.clone(), v.clone().into())).collect();
        if let Some((d, _)) = &self.doc {
            d.update(cx, |d, cx| d.set_inner_views(views, cx));
        }
        self.apply_lock(cx);
    }

    /// One live view per embed inside the part (the page shown inside the page shown inside…).
    fn sync_children(&mut self, blocks: &[Block], window: &mut Window, cx: &mut Context<Self>) {
        let inner: Vec<(String, String)> = blocks.iter().filter(|b| b.kind == data::KIND).map(|b| (b.id.clone(), b.text.clone())).collect();
        self.children.retain(|id, _| inner.iter().any(|(i, _)| i == id));
        let Some(me) = self.spec.page_id().map(str::to_string) else { return };
        for (id, text) in inner {
            match self.children.get(&id) {
                Some((c, _)) => {
                    let c = c.clone();
                    c.update(cx, |c, cx| c.set_spec(&text, window, cx));
                }
                None => {
                    let mut up = self.ancestors.clone();
                    up.push(me.clone());
                    let (w, dir) = (self.writer.clone(), self.dir.clone());
                    let c = cx.new(|cx| {
                        let mut c = PageEmbedView::new(&text, EmbedOptions { block_menu: false, clip: false }, up, w, window, cx);
                        c.dir = dir;
                        c
                    });
                    let sub = cx.subscribe_in(&c, window, |_, _, ev: &EmbedEvent, _, cx| match ev {
                        EmbedEvent::Open { page_id, block, new_tab } => cx.emit(EmbedEvent::Open { page_id: page_id.clone(), block: block.clone(), new_tab: *new_tab }),
                        EmbedEvent::Notice(m) => cx.emit(EmbedEvent::Notice(m.clone())),
                        EmbedEvent::PagesChanged => cx.emit(EmbedEvent::PagesChanged),
                        EmbedEvent::Resized => {
                            cx.emit(EmbedEvent::Resized);
                            cx.notify();
                        }
                        EmbedEvent::Focused => cx.emit(EmbedEvent::Focused),
                        // A nested embed has no block menu here: nothing else reaches the host.
                        _ => {}
                    });
                    self.children.insert(id, (c, sub));
                }
            }
        }
    }

    fn editable(&self) -> bool {
        !self.locked && !self.host_locked && self.writer.is_some()
    }

    fn apply_lock(&mut self, cx: &mut Context<Self>) {
        let ro = !self.editable();
        if let Some((d, _)) = &self.doc {
            d.update(cx, |d, cx| d.set_locked(ro, cx));
        }
        for (c, _) in self.children.values() {
            let host = self.host_locked;
            c.update(cx, |c, cx| c.set_host_locked(host, cx));
        }
    }

    // -- edits inside --------------------------------------------------------------------------

    fn on_doc(&mut self, ev: &CompositeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            CompositeEvent::Write { json, .. } => self.write_part(json, window, cx),
            CompositeEvent::Focused => {
                if !self.editing {
                    self.editing = true;
                    self.epoch += 1;
                }
                cx.emit(EmbedEvent::Focused);
                cx.emit(EmbedEvent::Resized);
                cx.notify();
            }
            CompositeEvent::Resized => {
                cx.emit(EmbedEvent::Resized);
                cx.notify();
            }
            CompositeEvent::ReadOnly => self.locked_notice(cx),
            CompositeEvent::Follow { url, new_tab } => match crate::mention::target_of(url) {
                Some((page_id, block)) => cx.emit(EmbedEvent::Open { page_id, block, new_tab: *new_tab }),
                None => {
                    crate::follow::open_outside(url, cx);
                }
            },
            CompositeEvent::Done => {
                self.editing = false;
                cx.emit(EmbedEvent::Done);
                cx.notify();
            }
            CompositeEvent::Seal | CompositeEvent::Insert(_) | CompositeEvent::Leave { .. } | CompositeEvent::Enter { .. } | CompositeEvent::Make { .. } | CompositeEvent::Scatter(_) => {}
        }
    }

    fn locked_notice(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.notice_at.is_some_and(|t| now.duration_since(t) < Duration::from_secs(3)) {
            return;
        }
        self.notice_at = Some(now);
        let msg = if self.locked {
            tr!("editor-embed-locked-named", title = self.shown_title())
        } else {
            tr!("editor-embed-locked")
        };
        cx.emit(EmbedEvent::Notice(msg));
    }

    /// The editor's part is now `json`: write the difference into the target page.
    fn write_part(&mut self, json: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(range), Some(page_id)) = (self.range.clone(), self.spec.page_id().map(str::to_string)) else { return };
        if !self.editable() {
            // Put back what is stored.
            self.locked_notice(cx);
            self.cut_part(window, cx);
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let new_part = composite_view::document_blocks(json);
        let (page, ops) = splice_ops(&self.page, range.clone(), new_part.clone());
        crate::diag::debug("page-embed: write", &[("ops", ops.len().into()), ("blocks", new_part.len().into())]);
        w.send_ops(&page_id, ops);
        self.page = page;
        self.range = Some(range.start..range.start + new_part.len());
        // The section's heading was retitled: follow it, or the next read would not find it.
        if let (Part::Heading(old), Some(first)) = (self.spec.part(), new_part.first()) {
            let now = crate::tasks::plain_text(&first.text);
            if data::heading_level(&first.kind).is_some() && now.trim() != old && !now.trim().is_empty() {
                self.spec.set_part(&Part::Heading(now.trim().to_string()));
                cx.emit(EmbedEvent::Spec(self.spec.encode()));
            }
        }
        // Embeds typed or pasted inside get their view.
        if new_part.iter().any(|b| b.kind == data::KIND) || !self.children.is_empty() {
            self.sync_children(&new_part, window, cx);
            let views: HashMap<String, gpui::AnyView> = self.children.iter().map(|(id, (v, _))| (id.clone(), v.clone().into())).collect();
            if let Some((d, _)) = &self.doc {
                d.update(cx, |d, cx| d.set_inner_views(views, cx));
            }
        }
        self.edited_ms = Some(crate::clock::Clock::now().now_ms);
        page_changed(&page_id, Some(cx.entity_id()), cx);
        cx.emit(EmbedEvent::Resized);
    }

    // -- actions -------------------------------------------------------------------------------

    fn shown_title(&self) -> String {
        let live = self.spec.page_id().and_then(|id| self.dir.as_ref()?.get(id)).map(|e| e.display_title().to_string());
        // An imported `![[note]]` with no note keeps that note's name.
        let known = self.spec.missing().filter(|n| !n.trim().is_empty()).map(|n| n.trim().to_string());
        live.or(known).unwrap_or_else(|| if self.title.trim().is_empty() { tr!("common-untitled") } else { self.title.trim().to_string() })
    }

    fn shown_emoji(&self) -> Option<String> {
        let live = self.spec.page_id().and_then(|id| self.dir.as_ref()?.get(id)).map(|e| e.emoji.clone());
        live.unwrap_or_else(|| self.emoji.clone()).filter(|e| !e.trim().is_empty())
    }

    fn change_spec(&mut self, f: impl FnOnce(&mut EmbedSpec), window: &mut Window, cx: &mut Context<Self>) {
        let mut s = self.spec.clone();
        f(&mut s);
        if s != self.spec {
            let text = s.encode();
            self.apply_spec(s, window, cx);
            cx.emit(EmbedEvent::Spec(text));
        }
    }

    fn open(&mut self, new_tab: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.spec.page_id() {
            // A section or one block opens at that part (the whole page, at its top).
            let part = self.range.clone().filter(|_| self.spec.part() != Part::Whole);
            let block = part.and_then(|r| self.page.get(r.start)).map(|b| b.id.clone());
            cx.emit(EmbedEvent::Open { page_id: id.to_string(), block, new_tab });
        }
    }

    fn copy_link(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.spec.page_id() else { return };
        let uri = folio_store::links::folio_page_uri(id);
        crate::selection::port(cx).write(gpui::ClipboardItem::new_string(uri), cx);
        cx.emit(EmbedEvent::Notice(tr!("editor-embed-link-copied")));
    }

    fn convert_to_text(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.range.clone().filter(|_| self.target == Target::Ready) else {
            cx.emit(EmbedEvent::Notice(tr!("editor-embed-not-read-yet")));
            return;
        };
        let blocks = self.page[r].to_vec();
        if blocks.is_empty() {
            cx.emit(EmbedEvent::Remove);
        } else {
            cx.emit(EmbedEvent::ConvertToText(blocks));
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(w), Some(id)) = (self.writer.clone(), self.spec.page_id().map(str::to_string)) else { return };
        let rx = w.run_job("page-embed-restore", move |s| s.restore_trashed_page(&id).map(|_| ()));
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update_in(cx, |v, window, cx| {
                match r {
                    Ok(Ok(())) => {
                        cx.emit(EmbedEvent::PagesChanged);
                        cx.emit(EmbedEvent::Notice(tr!("editor-embed-restored")));
                    }
                    _ => {
                        crate::diag::warn("page-embed: restore failed", &[]);
                        cx.emit(EmbedEvent::Notice(tr!("editor-embed-restore-failed")));
                    }
                }
                v.reload(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// «Crear página» for a missing target: a new page with its name, and the block points at it.
    fn create_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let name = self.spec.missing().map(str::to_string).unwrap_or_default();
        let rx = w.create_page(None, &name);
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update_in(cx, |v, window, cx| match r {
                Ok(Ok(meta)) => {
                    cx.emit(EmbedEvent::PagesChanged);
                    v.change_spec(|s| s.set_page(&meta.id, &Part::Whole), window, cx);
                }
                _ => cx.emit(EmbedEvent::Notice(tr!("editor-embed-create-failed"))),
            })
            .ok();
        })
        .detach();
    }

    fn toggle_expanded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.spec.expanded();
        self.change_spec(|s| s.set_expanded(on), window, cx);
    }

    // -- picker --------------------------------------------------------------------------------

    fn open_picker(&mut self, parts: Option<PartKind>, window: &mut Window, cx: &mut Context<Self>) {
        let hint = match parts {
            Some(PartKind::Section) => tr!("editor-embed-search-section"),
            Some(PartKind::Block) => tr!("editor-embed-search-block"),
            None => tr!("editor-embed-search-page"),
        };
        let field = cx.new(|cx| TextField::plain("pe-search", &hint, cx).icon(IconName::Search).compact());
        let sub = cx.subscribe_in(&field, window, |this, f, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Changed => cx.notify(),
            FieldEvent::Submit => {
                let q = f.read(cx).value().to_string();
                if let Some(p) = this.picker.as_ref().and_then(|p| p.parts.clone()) {
                    if let Some(part) = part_choices(&p.2, p.3, &q).into_iter().next().map(|(part, _, _)| part) {
                        this.choose(&p.0, part, window, cx);
                    }
                } else if let Some(h) = this.hits(&q).into_iter().next() {
                    this.choose(&h.id, Part::Whole, window, cx);
                }
            }
            FieldEvent::Escape => {
                if this.target == Target::Choose {
                    cx.emit(EmbedEvent::Done);
                } else {
                    this.picker = None;
                    cx.emit(EmbedEvent::Resized);
                    cx.notify();
                }
            }
        });
        self.picker = Some(Picker { field, parts: None, _sub: sub });
        if let Some(kind) = parts {
            if let Some(id) = self.spec.page_id().map(str::to_string) {
                let (title, blocks) = (self.shown_title(), self.page.clone());
                if let Some(p) = &mut self.picker {
                    p.parts = Some((id, title, blocks, kind));
                }
            }
            if let Some(p) = &self.picker {
                p.field.update(cx, |f, cx| f.focus(window, cx));
            }
        }
        self.epoch += 1;
        cx.emit(EmbedEvent::Resized);
        cx.notify();
    }

    /// Pages offered by the picker: matches of `q`, never a page this embed sits in.
    fn hits(&self, q: &str) -> Vec<crate::mention::Hit> {
        let Some(dir) = &self.dir else { return Vec::new() };
        dir.search(q, 12).into_iter().filter(|h| !self.ancestors.contains(&h.id)).take(8).collect()
    }

    /// «Una parte›» of a page in the picker: read it, then list its headings.
    fn pick_parts_of(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let pid = id.clone();
        let rx = w.run_job("page-embed-parts", move |s| s.load_blocks(&pid));
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update_in(cx, |v, window, cx| {
                if let (Ok(Ok(blocks)), Some(p)) = (r, v.picker.as_mut()) {
                    p.parts = Some((id, title, blocks, PartKind::Section));
                    p.field.update(cx, |f, cx| {
                        f.set_value("", cx);
                        f.focus(window, cx);
                    });
                    cx.emit(EmbedEvent::Resized);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn choose(&mut self, page_id: &str, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        let id = page_id.to_string();
        self.change_spec(move |s| s.set_page(&id, &part), window, cx);
        cx.emit(EmbedEvent::Resized);
    }

    // -- menu ----------------------------------------------------------------------------------

    fn open_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu_at = Some(at);
        let hold = tokens(cx).motion_base;
        self.menu_presence.set(true, hold, cx);
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.menu_presence.set(false, hold, cx);
        cx.notify();
    }

    fn render_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.menu_at?;
        if !self.menu_presence.mounted() {
            self.menu_at = None;
            return None;
        }
        let me = cx.entity().downgrade();
        let item = |label: String, icon: IconName, f: fn(&mut PageEmbedView, &mut Window, &mut Context<PageEmbedView>)| {
            let me = me.clone();
            MenuItem::new(label).icon(icon).on_click(move |_, window, cx| {
                me.update(cx, |v, cx| {
                    v.close_menu(cx);
                    f(v, window, cx);
                })
                .ok();
            })
        };
        let part = self.spec.part();
        let link = self.spec.as_link(setting_as_link(cx));
        let ready = self.target == Target::Ready;
        // Wide enough for «Convertir en texto (deja de ser en vivo)» and the Mod+clic hint.
        let mut menu = Menu::new().width(px(340.)).entry(MenuLabel::new(tr!("editor-embed-show")));
        menu = menu
            .entry(item(tr!("editor-embed-whole"), IconName::FileText, |v, w, cx| v.change_spec(|s| s.set_part(&Part::Whole), w, cx)).checked(part == Part::Whole))
            .entry(item(tr!("editor-embed-a-section"), IconName::Heading2, |v, w, cx| v.open_picker(Some(PartKind::Section), w, cx)).checked(matches!(part, Part::Heading(_))))
            .entry(item(tr!("editor-embed-a-block"), IconName::AlignLeft, |v, w, cx| v.open_picker(Some(PartKind::Block), w, cx)).checked(matches!(part, Part::Block(_))))
            .entry(MenuSeparator);
        menu = menu.entry(if link {
            item(tr!("editor-embed-view-inside"), IconName::BookOpen, |v, w, cx| {
                // Back to the setting when it says «inside», else this block's own choice.
                let own = if setting_as_link(cx) { Some(false) } else { None };
                v.change_spec(|s| s.set_show_link(own), w, cx);
            })
        } else {
            item(tr!("editor-embed-view-link"), IconName::Link, |v, w, cx| {
                let own = if setting_as_link(cx) { None } else { Some(true) };
                v.change_spec(|s| s.set_show_link(own), w, cx);
                cx.emit(EmbedEvent::Notice(tr!("editor-embed-now-link")));
            })
        });
        menu = menu
            .entry(item(tr!("editor-embed-open-new-tab"), IconName::ExternalLink, |v, _, cx| v.open(true, cx)).shortcut(crate::wording::shortcut("Mod+clic")))
            .entry(item(tr!("editor-embed-copy-link"), IconName::Copy, |v, _, cx| v.copy_link(cx)))
            .entry(MenuSeparator);
        if ready {
            menu = menu.entry(item(tr!("editor-embed-to-text"), IconName::Type, |v, _, cx| v.convert_to_text(cx)));
        }
        let me2 = me.clone();
        menu = menu.entry(MenuItem::new(tr!("editor-embed-remove-block")).icon(IconName::Trash2).danger(true).on_click(move |_, _, cx| {
            me2.update(cx, |v, cx| {
                v.close_menu(cx);
                cx.emit(EmbedEvent::Remove);
            })
            .ok();
        }));
        floating_presence(at, menu, &self.menu_presence, move |_, cx| {
            me.update(cx, |v, cx| v.close_menu(cx)).ok();
        }, cx)
    }
}

/// The page after replacing `page[range]` with `new_part`, and the store operations that do it.
pub fn splice_ops(page: &[Block], range: Range<usize>, new_part: Vec<Block>) -> (Vec<Block>, Vec<crate::edit::BlockOp>) {
    let range = range.start.min(page.len())..range.end.min(page.len());
    let n = new_part.len();
    let mut full = page[..range.start].to_vec();
    full.extend(new_part);
    full.extend(page[range.end..].iter().cloned());
    let old = prepare_blocks(page[range.clone()].to_vec());
    let ops = crate::edit::diff_splice(&prepare_blocks(full.clone()), range.start, &old, n);
    (full, ops)
}

/// The parts of `blocks` the picker offers, filtered by `q`: (part, label, indent level).
fn part_choices(blocks: &[Block], kind: PartKind, q: &str) -> Vec<(Part, String, u8)> {
    let q = crate::slash::fold(q.trim());
    let keep = |s: &str| q.is_empty() || crate::slash::fold(s).contains(&q);
    match kind {
        PartKind::Section => blocks
            .iter()
            .filter_map(|b| {
                let l = data::heading_level(&b.kind)?;
                let t = crate::tasks::plain_text(&b.text).trim().to_string();
                (!t.is_empty() && keep(&t)).then(|| (Part::Heading(t.clone()), t, l))
            })
            .take(40)
            .collect(),
        PartKind::Block => blocks
            .iter()
            .filter_map(|b| {
                let t = crate::tasks::plain_text(&b.text).trim().replace('\n', " ");
                if t.is_empty() || b.text.trim_start().starts_with('{') || !keep(&t) {
                    return None;
                }
                let short: String = t.chars().take(70).collect();
                Some((Part::Block(b.id.clone()), short, (b.depth.min(3) + 1) as u8))
            })
            .take(40)
            .collect(),
    }
}

// ------------------------------------------------------------------ rendering

fn small_text(theme: &Theme) -> gpui::Div {
    div().text_size(theme.small_size).line_height(theme.small_size * 1.5)
}

impl PageEmbedView {
    fn icon_button(&self, id: &'static str, icon: IconName, theme: &Theme) -> folio_ui::Tap {
        folio_ui::tap(id)
            .h(px(24.))
            .min_w(px(24.))
            .px(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_small)
            .cursor_pointer()
            .hover(|s| s.bg(theme.divider))
            .child(Icon::new(icon).size(theme.icon_size * 0.9).color(theme.text_muted))
    }

    fn header(&self, theme: &Theme, part: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let title = self.shown_title();
        let icon: AnyElement = match self.shown_emoji() {
            Some(e) => folio_ui::Glyph::new(e).size(theme.icon_size).into_any_element(),
            None => Icon::new(IconName::FileText).size(theme.icon_size * 0.9).color(theme.text_faint).into_any_element(),
        };
        let can_open = self.spec.page_id().is_some() && !matches!(self.target, Target::Missing | Target::Trashed);
        let shown = self.editing || self.menu_presence.is_open();
        let acts = div()
            .ml_auto()
            .flex()
            .gap(px(2.))
            .when(!shown, |d| d.map(folio_ui::touch::hidden).group_hover("page-embed", |s| s.visible()))
            .when(can_open, |d| {
                d.child(self.icon_button("pe-open", IconName::ArrowUpRight, theme).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                    let new_tab = ev.modifiers().control || ev.modifiers().platform;
                    this.open(new_tab, cx);
                })))
            })
            .when(self.opts.block_menu, |d| {
                d.child(self.icon_button("pe-more", IconName::Ellipsis, theme).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| this.open_menu(ev.position(), cx))))
            });
        small_text(theme)
            .h(px(30.))
            .pl(px(12.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_color(theme.text_faint)
            .child(icon)
            .child(
                folio_ui::tap("pe-title")
                    .min_w_0()
                    .truncate()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme.text_muted)
                    .when(can_open, |d| {
                        d.cursor_pointer().hover(|s| s.text_color(theme.link)).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                            let new_tab = ev.modifiers().control || ev.modifiers().platform;
                            this.open(new_tab, cx);
                        }))
                    })
                    .child(SharedString::from(title)),
            )
            .children(part.map(|p| div().flex_none().text_color(theme.text_faint).child(SharedString::from(format!("› {p}")))))
            .when(self.locked && self.target == Target::Ready, |d| d.child(Icon::new(IconName::Lock).size(theme.icon_size * 0.8).color(theme.text_faint)))
            .child(acts)
            .into_any_element()
    }

    /// A line with an icon, a message and its buttons (trash, missing, loop…).
    fn state_row(&self, icon: IconName, title: String, detail: String, buttons: Vec<AnyElement>, theme: &Theme) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .py(px(12.))
            .child(div().size(px(30.)).flex_none().flex().items_center().justify_center().rounded(theme.radius_small).bg(theme.chip).child(Icon::new(icon).size(theme.icon_size).color(theme.text_muted)))
            .child(
                small_text(theme)
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_color(theme.text_muted)
                    .child(div().text_color(theme.text).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(title)))
                    .child(SharedString::from(detail)),
            )
            .children(buttons)
            .into_any_element()
    }

    fn quit_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.opts.block_menu.then(|| {
            let me = cx.entity().downgrade();
            Button::new("pe-quit", tr!("editor-embed-remove-block"))
                .outline()
                .sm()
                .on_click(move |_, _, cx| {
                    me.update(cx, |_, cx| cx.emit(EmbedEvent::Remove)).ok();
                })
                .into_any_element()
        })
    }

    fn render_picker(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = &self.picker else { return div().into_any_element() };
        let q = p.field.read(cx).value().to_string();
        let field = p.field.clone();
        let row = |id: (&'static str, usize), label: String, indent: u8| {
            folio_ui::tap(id)
                .h(px(28.))
                .pl(px(8. + 12. * indent.saturating_sub(1) as f32))
                .pr(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(theme.radius_small)
                .cursor_pointer()
                .text_color(theme.text_muted)
                .hover(|s| s.bg(theme.divider).text_color(theme.text))
                .child(div().min_w_0().truncate().child(SharedString::from(label)))
        };
        let mut list = div().flex().flex_col().gap(px(1.));
        let hint;
        match p.parts.clone() {
            Some((id, title, blocks, kind)) => {
                hint = match kind {
                    PartKind::Section => tr!("editor-embed-section-of", title = title.as_str()),
                    PartKind::Block => tr!("editor-embed-block-of", title = title.as_str()),
                };
                let choices = part_choices(&blocks, kind, &q);
                if choices.is_empty() {
                    list = list.child(small_text(theme).px(px(8.)).py(px(4.)).text_color(theme.text_faint).child(match kind {
                        PartKind::Section => tr!("editor-embed-no-headings"),
                        PartKind::Block => tr!("editor-embed-no-blocks"),
                    }));
                }
                for (i, (part, label, level)) in choices.into_iter().enumerate() {
                    let id = id.clone();
                    list = list.child(row(("pe-part", i), label, level).on_click(cx.listener(move |this, _, window, cx| this.choose(&id, part.clone(), window, cx))));
                }
            }
            None => {
                hint = tr!("editor-embed-pick-hint");
                let hits = self.hits(&q);
                if hits.is_empty() {
                    list = list.child(small_text(theme).px(px(8.)).py(px(4.)).text_color(theme.text_faint).child(tr!("editor-embed-no-match")));
                }
                for (i, h) in hits.into_iter().enumerate() {
                    let t = if h.title.trim().is_empty() { tr!("common-untitled") } else { h.title.trim().to_string() };
                    let label = folio_core::icon::named(h.emoji.as_deref(), &t);
                    let (id, id2) = (h.id.clone(), h.id.clone());
                    let part_btn = folio_ui::tap(("pe-hit-part", i))
                        .ml_auto()
                        .flex_none()
                        .px(px(6.))
                        .rounded(theme.radius_small)
                        .text_size(theme.small_size)
                        .text_color(theme.text_faint)
                        .map(folio_ui::touch::hidden)
                        .group_hover(SharedString::from(format!("pe-hit-{i}")), |s| s.visible())
                        .hover(|s| s.bg(theme.chip).text_color(theme.text))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.pick_parts_of(id2.clone(), t.clone(), window, cx);
                        }))
                        .child(tr!("editor-embed-a-part"));
                    list = list.child(
                        row(("pe-hit", i), label, 1)
                            .group(SharedString::from(format!("pe-hit-{i}")))
                            .on_click(cx.listener(move |this, _, window, cx| this.choose(&id, Part::Whole, window, cx)))
                            .child(part_btn),
                    );
                }
            }
        }
        let t = tokens(cx).clone();
        slide_in(
            div()
                .px(px(12.))
                .pb(px(10.))
                .pt(px(4.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(small_text(theme).text_color(theme.text_faint).child(SharedString::from(hint)))
                .child(div().max_w(px(380.)).child(field))
                .child(div().max_w(px(380.)).child(list)),
            replay_id("pe-picker", self.epoch),
            &t,
            Edge::Top,
            px(4.),
            t.motion_base,
        )
        .into_any_element()
    }

    fn render_link_card(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let sections = self.range.clone().map(|r| data::section_count(&self.page[r])).unwrap_or(0);
        let mut sub = vec![tr!("editor-embed-link-sub")];
        if sections > 0 {
            sub.push(tr!("editor-embed-sections", count = sections as i64));
        }
        if let Some(ms) = self.edited_ms {
            sub.push(tr!("editor-embed-edited", when = crate::clock::relative(&crate::clock::Clock::now(), ms).to_lowercase()));
        }
        let icon: AnyElement = match self.shown_emoji() {
            Some(e) => folio_ui::Glyph::new(e).size(theme.icon_size).into_any_element(),
            None => Icon::new(IconName::FileText).size(theme.icon_size).color(theme.text_muted).into_any_element(),
        };
        folio_ui::tap("pe-link")
            .group("page-embed")
            .w_full()
            .my(px(4.))
            .px(px(12.))
            .py(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(|s| s.bg(theme.chip))
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                let new_tab = ev.modifiers().control || ev.modifiers().platform;
                this.open(new_tab, cx);
            }))
            .child(div().size(px(30.)).flex_none().flex().items_center().justify_center().rounded(theme.radius_small).bg(theme.chip).child(icon))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(self.shown_title())))
                    .child(small_text(theme).truncate().text_color(theme.text_faint).child(SharedString::from(sub.join(" · ")))),
            )
            .when(self.opts.block_menu, |d| {
                d.child(
                    self.icon_button("pe-more", IconName::Ellipsis, theme)
                        .map(folio_ui::touch::hidden)
                        .group_hover("page-embed", |s| s.visible())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_menu(ev.position(), cx);
                        })),
                )
            })
            .child(Icon::new(IconName::ArrowUpRight).size(theme.icon_size).color(theme.text_faint))
            .into_any_element()
    }

    /// The live content, clipped when long.
    fn render_content(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx).clone();
        let Some((doc, _)) = &self.doc else { return Vec::new() };
        let full = self.full_h.get();
        let long = self.opts.clip && full > CLIP_H + CLIP_SLACK;
        let clipped = long && !self.spec.expanded() && !self.editing;
        let target = if clipped { CLIP_H } else { full.max(CLIP_H) };
        let shown = glided(("pe-h", cx.entity_id().as_u64() as usize), &t, target, t.motion_slow, 0., window, cx);
        // Free height once settled open (typing inside may grow it); a fixed one while it moves.
        let fixed = long && (clipped || (shown - full).abs() > 0.5);
        if (shown - self.last_h).abs() > 0.5 {
            self.last_h = shown;
            cx.emit(EmbedEvent::Resized);
        }
        let cell = self.full_h.clone();
        let probe = canvas(
            move |b, window, _| {
                let h = f32::from(b.size.height);
                if (h - cell.get()).abs() > 0.5 {
                    cell.set(h);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let locked = !self.editable();
        let inner = div().relative().flex_none().w_full().child(doc.clone()).child(probe);
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .pl(px(34.))
            .pr(px(16.))
            .pb(px(6.))
            .when(fixed, |d| d.h(px(shown)).overflow_hidden())
            .when(locked, |d| d.on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.locked_notice(cx))))
            .child(inner)
            .when(clipped, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(64.))
                        .bg(gpui::linear_gradient(180., gpui::linear_color_stop(theme.bg.opacity(0.), 0.), gpui::linear_color_stop(theme.bg.opacity(0.92), 1.))),
                )
            });
        let mut out = vec![body.into_any_element()];
        if long && !self.editing {
            let label = if self.spec.expanded() { tr!("editor-embed-show-less") } else { tr!("editor-embed-show-all") };
            out.push(
                div()
                    .flex()
                    .justify_center()
                    .pb(px(8.))
                    .child(
                        folio_ui::tap("pe-more-less")
                            .px(px(10.))
                            .py(px(3.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.surface)
                            .text_size(theme.small_size)
                            .text_color(theme.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.chip).text_color(theme.text))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_expanded(window, cx)))
                            .child(label),
                    )
                    .into_any_element(),
            );
        }
        out
    }
}

impl Render for PageEmbedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A locked page can be selected inside but not edited: no editing frame or «Editas…» note.
        let edit_look = self.editing && self.editable();
        let theme = cx.global::<Theme>().clone();
        let t = tokens(cx).clone();
        let menu = self.render_menu(cx);
        let as_link = self.spec.as_link(setting_as_link(cx));
        // Link look: a card, also for a loop or a page too deep (with a line saying why).
        if as_link && matches!(self.target, Target::Ready | Target::Loading) && self.picker.is_none() {
            return div()
                .w_full()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(slide_in(div().w_full().child(self.render_link_card(&theme, cx)), "pe-link-in", &t, Edge::Top, px(4.), t.motion_slow))
                .children(menu)
                .into_any_element();
        }
        let part_label = data::part_label(&self.page, &self.spec.part());
        let title = self.shown_title();
        let mut rule = theme.border;
        let mut body: Vec<AnyElement> = Vec::new();
        let mut header = true;
        match self.target {
            Target::Choose => {
                header = false;
                body.push(self.render_picker(&theme, cx));
            }
            Target::Loading => body.push(small_text(&theme).px(px(14.)).pb(px(10.)).text_color(theme.text_faint).child(tr!("editor-embed-reading")).into_any_element()),
            Target::Stopped(stop) => {
                rule = theme.warning;
                let me = cx.entity().downgrade();
                let open = Button::new("pe-loop-open", tr!("editor-embed-open")).outline().sm().on_click(move |_, _, cx| {
                    me.update(cx, |v, cx| v.open(false, cx)).ok();
                });
                let (head, detail) = match stop {
                    Stop::Loop => (tr!("editor-embed-loop-head"), tr!("editor-embed-loop-detail")),
                    Stop::TooDeep => (tr!("editor-embed-deep-head"), tr!("editor-embed-deep-detail")),
                };
                body.push(self.state_row(IconName::RefreshCw, head, detail, vec![open.into_any_element()], &theme));
            }
            Target::Trashed => {
                rule = theme.error;
                let me = cx.entity().downgrade();
                let restore = Button::new("pe-restore", tr!("editor-embed-restore")).primary().sm().on_click(move |_, window, cx| {
                    me.update(cx, |v, cx| v.restore(window, cx)).ok();
                });
                let mut b: Vec<AnyElement> = self.quit_button(cx).into_iter().collect();
                b.push(restore.into_any_element());
                body.push(self.state_row(IconName::Trash2, tr!("editor-embed-trashed", title = title.as_str()), tr!("editor-embed-trashed-detail"), b, &theme));
            }
            Target::Missing => {
                rule = theme.warning;
                let (name, detail) = match self.spec.missing() {
                    Some(n) => (n.to_string(), tr!("editor-embed-missing-import")),
                    None => (if self.title.is_empty() { tr!("editor-embed-the-page") } else { title.clone() }, tr!("editor-embed-missing-deleted")),
                };
                let me = cx.entity().downgrade();
                let create = Button::new("pe-create", tr!("editor-embed-create-page")).primary().sm().on_click(move |_, window, cx| {
                    me.update(cx, |v, cx| v.create_page(window, cx)).ok();
                });
                let mut b: Vec<AnyElement> = self.quit_button(cx).into_iter().collect();
                b.push(create.into_any_element());
                body.push(self.state_row(IconName::Plus, tr!("editor-embed-missing", name = name.as_str()), detail, b, &theme));
            }
            Target::Ready if self.range.is_none() => {
                rule = theme.warning;
                let me = cx.entity().downgrade();
                let whole = Button::new("pe-whole", tr!("editor-embed-whole-button")).outline().sm().on_click(move |_, window, cx| {
                    me.update(cx, |v, cx| v.change_spec(|s| s.set_part(&Part::Whole), window, cx)).ok();
                });
                body.push(self.state_row(IconName::CircleAlert, tr!("editor-embed-part-gone", title = title.as_str()), tr!("editor-embed-part-gone-detail"), vec![whole.into_any_element()], &theme));
            }
            Target::Ready => {
                if self.picker.is_some() {
                    body.push(self.render_picker(&theme, cx));
                }
                if edit_look {
                    body.push(
                        slide_in(
                            small_text(&theme).px(px(12.)).pb(px(6.)).flex().items_center().gap(px(6.)).text_color(theme.link).child(Icon::new(IconName::Pencil).size(theme.icon_size * 0.8).color(theme.link)).child(div().flex_1().min_w_0().child(SharedString::from(tr!("editor-embed-editing-note", title = title.as_str())))),
                            replay_id("pe-note", self.epoch),
                            &t,
                            Edge::Top,
                            px(3.),
                            t.motion_base,
                        )
                        .into_any_element(),
                    );
                }
                body.extend(self.render_content(&theme, window, cx));
            }
        }
        let id = cx.entity_id().as_u64() as usize;
        let rule = if edit_look { theme.accent } else { rule };
        let rule = fade_color(("pe-rule", id), &t, rule, window, cx);
        let ring = fade_color(("pe-ring", id), &t, if edit_look { theme.accent.opacity(0.3) } else { theme.accent.opacity(0.) }, window, cx);
        let bg = fade_color(("pe-bg", id), &t, if edit_look { theme.accent_soft.opacity(0.35) } else { theme.code_bg.opacity(0.45) }, window, cx);
        let card = div()
            .id("page-embed")
            .group("page-embed")
            .relative()
            .w_full()
            .my(px(6.))
            .flex()
            .flex_col()
            .rounded(theme.radius)
            .bg(bg)
            .border_1()
            .border_color(ring)
            .child(div().absolute().left_0().top_0().bottom_0().w(px(2.)).rounded(px(1.)).bg(rule))
            .when(header, |d| d.child(self.header(&theme, part_label, cx)))
            .children(body);
        div()
            .w_full()
            // Presses inside are the embed's: the page must not start a selection or take focus.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(slide_in(card, "pe-in", &t, Edge::Top, px(4.), t.motion_slow))
            .children(menu)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn blk(id: &str, kind: &str, text: &str) -> Block {
        serde_json::from_value(json!({"id": id, "type": kind, "text": text})).unwrap()
    }

    #[test]
    fn editing_a_section_rewrites_only_that_part_of_the_page() {
        let page = vec![blk("a", "h2", "Uno"), blk("b", "paragraph", "x"), blk("c", "h2", "Dos"), blk("d", "paragraph", "y"), blk("e", "h2", "Tres")];
        let r = data::part_range(&page, &Part::Heading("Dos".into())).unwrap();
        assert_eq!(r, 2..4);
        // typed into «y», and a new block after it
        let new_part = vec![blk("c", "h2", "Dos"), blk("d", "paragraph", "y!"), blk("n", "paragraph", "nuevo")];
        let (full, ops) = splice_ops(&page, r, new_part);
        let ids: Vec<&str> = full.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c", "d", "n", "e"]);
        use crate::edit::BlockOp;
        assert!(ops.iter().any(|o| matches!(o, BlockOp::Text { id, text, .. } if id == "d" && text == "y!")));
        assert!(ops.iter().any(|o| matches!(o, BlockOp::Insert { prev: Some(p), block, .. } if p == "d" && block.id == "n")));
        assert!(!ops.iter().any(|o| matches!(o.block_id(), "a" | "b" | "e")));
    }

    #[test]
    fn the_picker_lists_headings_and_blocks() {
        let page = vec![blk("a", "h1", "Plan"), blk("b", "paragraph", "Texto largo"), blk("c", "h2", "**Decisiones**"), blk("d", "canvas", "{\"nodes\":[]}")];
        let s = part_choices(&page, PartKind::Section, "");
        assert_eq!(s.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["Plan", "Decisiones"]);
        assert_eq!(part_choices(&page, PartKind::Section, "deci").len(), 1);
        let b = part_choices(&page, PartKind::Block, "");
        assert_eq!(b.len(), 3, "the canvas JSON is not offered");
    }
}
