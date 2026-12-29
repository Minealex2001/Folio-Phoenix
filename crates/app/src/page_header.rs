//! The page header (the editor's first list row, `HEADER_UID`), Notion's pattern on the approved mockup:
//! breadcrumb, cover band, icon, a quiet row of «Añadir …» actions that fades in on hover, the title,
//! a one-line description and, only when the page has a property to show, the properties section as
//! Notion lays it out: one row per property (icon and name in a fixed left column, the value on the
//! right, «Vacío» when unset), hidden ones behind «N propiedades más», «Añadir propiedad» on hover,
//! and the whole section foldable into «N propiedades» (`propsCollapsed`). «Última edición» is in the
//! page's «…» menu. The popovers that edit all this are in `page_header_pop.rs`; the data in
//! `page_props.rs`.
//!
//! What the header shows besides title and icon comes from the page's `extra` (read on the writer
//! thread when the page opens: `load_header_meta`), and every change is written back through the
//! writer (`Store::set_page_field` / `set_page_icon`) and announced with `PageEvent::MetaChanged`.

use folio_i18n::tr;
use std::sync::Arc;

use folio_ui::motion::Presence;
use folio_ui::prelude::{Breadcrumb, StatusChip, Tone};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, Focusable as _, MouseButton, ObjectFit, Pixels,
    Point, SharedString, Subscription, WeakEntity, Window, canvas, div,
    linear_color_stop, linear_gradient, point, px,
};
use serde_json::Value;

use crate::editor::EditorEvent;
use crate::page::{PageEvent, PageState, PageView, RowTarget};
use crate::page_ext::ImgState;
use crate::page_props::{Cover, Drawn as _, HeaderMeta, Prop, PropType, Section, option_slot};
use crate::theme::Theme;

/// What the header's text editor is pointed at (the page's one `TextEditor`, as for the title).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum HeaderText {
    #[default]
    Title,
    Description,
}

/// A cover picture as loaded.
#[derive(Clone)]
pub(crate) enum CoverImg {
    Loading,
    Ready(Arc<gpui::Image>),
    Broken,
    /// Not here yet: it comes from another device.
    Awaited,
    /// A remote picture that is not downloaded (remote pictures are off and nobody asked).
    RemoteOff,
}

/// Which header popover is open.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HeaderPop {
    Icon,
    /// The icon of the callout with this uid.
    Callout(u64),
    Cover,
    /// Edit the value of the property with this id.
    Value(String),
    /// The menu of a property's name.
    Name(String),
    /// Renaming a property.
    Rename(String),
    /// «Añadir propiedad»: the type menu.
    AddProp,
    /// The page's «…» menu: «Ancho completo», «Plegar / Mostrar propiedades», «Última edición».
    Options,
}

/// Everything the header keeps (see the module doc).
pub(crate) struct HeaderUi {
    pub meta: HeaderMeta,
    /// The meta of the page shown has been read (until then the header shows only title and icon).
    pub loaded: bool,
    /// Last edit of the page (Unix ms), for «Última edición» in the page menu.
    pub last_edit: Option<i64>,
    pub hover: bool,
    /// The pointer is over the properties section («Añadir propiedad» shows).
    pub props_hover: bool,
    /// Pages whose hidden properties are expanded («N propiedades más»): this session only, not stored.
    pub expanded: std::collections::HashSet<String>,
    /// The properties section unfolded (`!propsCollapsed`), kept mounted while it folds.
    pub fold: Presence,
    /// The hidden properties shown, kept mounted while they leave.
    pub more: Presence,
    /// Re-measure the header once a fold / expand animation has settled.
    pub props_task: Option<gpui::Task<()>>,
    pub cover_hover: bool,
    pub target: HeaderText,
    /// The description being typed (committed on Enter / blur, dropped on Escape).
    pub desc_draft: Option<String>,
    pub pop: Option<(HeaderPop, Point<Pixels>)>,
    pub presence: Presence,
    pub field: Option<(Entity<crate::field::TextField>, Subscription)>,
    /// Focus of a popover without a field (menus, cover, date), so arrows, Enter and Escape reach it.
    pub pop_focus: Option<gpui::FocusHandle>,
    /// Highlighted row of a list popover (options, types).
    pub list_sel: usize,
    /// Month shown by the date popover.
    pub date_view: (i64, u32),
    /// The emoji picker while `HeaderPop::Icon` is open (`emoji_pop.rs`, shared with the page tree).
    pub emoji_pop: Option<(Entity<crate::emoji_pop::EmojiPop>, Subscription)>,
    /// Where the header was painted (placing the icon picker when it is opened from elsewhere).
    pub bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// `open_icon_picker` was called before the page was ready.
    pub want_icon_picker: bool,
    pub load_task: Option<gpui::Task<()>>,
    /// Counter for new property ids.
    pub seq: u64,
    /// «Ancho completo» of the page shown (`fullWidth`): known from the tree before the meta is read.
    pub full_width: bool,
    /// Changes when the width changes without animating (another page, a restored version), so the
    /// rows' width springs start at their target instead of gliding.
    pub width_epoch: usize,
    /// Re-measure every row once the width animation has settled.
    pub width_task: Option<gpui::Task<()>>,
    /// Width of the page list, measured before the list lays out (rows cannot ask the list itself).
    pub list_w: std::rc::Rc<std::cell::Cell<f32>>,
    /// The row of a database this page is, and one just read, waiting for a frame.
    pub row: Option<crate::database::around::RowHead>,
    pub row_next: Option<Option<folio_store::related::RowOf>>,
    /// The page is locked (`locked`): read-only for everything (see `Doc::locked`). Known once the meta is read.
    pub locked: bool,
    /// The notebook is read-only for this person: every page is, and there is nothing to unlock.
    pub reader: bool,
    /// The «Bloqueada» chip, kept mounted while it fades out.
    pub lock: Presence,
    /// Published in the web: for anybody (`true`) or with its link.
    pub published: Option<bool>,
    /// When «Página bloqueada» was last offered (one notice per burst of keys, not one per key).
    pub notice_at: Option<web_time::Instant>,
}

impl HeaderUi {
    pub fn new() -> Self {
        Self {
            meta: HeaderMeta::default(),
            loaded: false,
            last_edit: None,
            hover: false,
            props_hover: false,
            expanded: Default::default(),
            fold: Presence::new(true),
            more: Presence::new(false),
            props_task: None,
            cover_hover: false,
            target: HeaderText::Title,
            desc_draft: None,
            pop: None,
            presence: Presence::new(false),
            field: None,
            pop_focus: None,
            list_sel: 0,
            date_view: (2026, 1),
            emoji_pop: None,
            bounds: Default::default(),
            want_icon_picker: false,
            load_task: None,
            seq: 0,
            full_width: false,
            width_epoch: 0,
            width_task: None,
            list_w: Default::default(),
            locked: false,
            reader: false,
            lock: Presence::new(false),
            published: None,
            notice_at: None,
            row: None,
            row_next: None,
        }
    }
}

/// A locked page offers its notice at most this often.
const NOTICE_EVERY: web_time::Duration = web_time::Duration::from_secs(4);

/// The column's maximum width with «Ancho completo» (no limit in practice: the list's width wins).
pub(crate) const FULL_WIDTH_MAX: f32 = 100_000.;

/// Maximum width of a page row (column plus its side padding) for a list `list_w` wide: the reading
/// width, a board's or database's wider one, or the whole list at full width. `phase` (0..=1) is the
/// «Ancho completo» animation.
pub(crate) fn row_max_width(normal: f32, wide_block: Option<f32>, list_w: f32, phase: f32) -> f32 {
    let narrow = wide_block.unwrap_or(normal);
    let full = list_w.max(narrow);
    narrow + (full - narrow) * phase.clamp(0., 1.)
}

/// Cover presets: id (stored), Spanish name. The colours come from the tokens (`cover_fill`).
pub(crate) fn cover_presets() -> [(&'static str, &'static str); 11] {
    [
        ("musgo", folio_i18n::tr_static!("editor-header-cover-musgo")),
        ("verde", folio_i18n::tr_static!("editor-header-cover-verde")),
        ("ambar", folio_i18n::tr_static!("editor-header-cover-ambar")),
        ("cielo", folio_i18n::tr_static!("editor-header-cover-cielo")),
        ("lavanda", folio_i18n::tr_static!("editor-header-cover-lavanda")),
        ("coral", folio_i18n::tr_static!("editor-header-cover-coral")),
        ("grafito", folio_i18n::tr_static!("editor-header-cover-grafito")),
        ("aurora", folio_i18n::tr_static!("editor-header-cover-aurora")),
        ("atardecer", folio_i18n::tr_static!("editor-header-cover-atardecer")),
        ("noche", folio_i18n::tr_static!("editor-header-cover-noche")),
        ("colinas", folio_i18n::tr_static!("editor-header-cover-colinas")),
    ]
}

/// The fill of a colour cover (unknown ids, e.g. from a newer Folio, get the accent).
pub(crate) fn cover_fill(id: &str, t: &Tokens) -> gpui::Background {
    let soft = |c: gpui::Hsla| mix(c, t.bg_content, 0.42);
    let grad = |a: gpui::Hsla, b: gpui::Hsla| {
        linear_gradient(
            100.,
            linear_color_stop(mix(a, t.bg_content, 0.5), 0.),
            linear_color_stop(mix(b, t.bg_content, 0.36), 1.),
        )
    };
    match id {
        // Teal rather than plain green: with the default moss accent, green would repeat «Acento».
        "verde" => soft(mix(t.success, t.info, 0.45)).into(),
        "ambar" => soft(t.warning).into(),
        "cielo" => soft(t.info).into(),
        "lavanda" => soft(t.violet).into(),
        "coral" => soft(t.danger).into(),
        "grafito" => mix(t.text_faint, t.bg_content, 0.3).into(),
        "aurora" => grad(t.accent, t.info),
        "atardecer" => grad(t.warning, t.danger),
        "noche" => grad(t.violet, t.info),
        _ => soft(t.accent).into(),
    }
}

/// Status chips: the option's position picks the tone, like the previous Folio's cycling palette.
pub(crate) fn status_tone(options: &[String], value: &str) -> Tone {
    const TONES: [Tone; 6] = [
        Tone::Neutral,
        Tone::Info,
        Tone::Accent,
        Tone::Warning,
        Tone::Success,
        Tone::Danger,
    ];
    match options.iter().position(|o| o == value) {
        Some(i) => TONES[i % TONES.len()],
        None => Tone::Neutral,
    }
}

/// Colour of a select / multi-select option: the databases' tints, picked by a stable hash of the
/// name so an option has the same colour everywhere (Notion's coloured options).
pub(crate) fn option_color(tk: &Tokens, name: &str) -> gpui::Hsla {
    crate::database::ui::tint(tk, option_slot(name, 7))
}

/// Height of one property row (Notion's are about 34 px; Folio's rows are denser).
pub(crate) const PROP_ROW_H: f32 = 30.;
/// Width of the left column (icon and name).
pub(crate) const PROP_NAME_W: f32 = 168.;
/// Space under the section's last row, above its hairline.
const PROPS_PAD_B: f32 = 6.;

/// Height of a property's row with the value column `value_w` wide: one line, or the wrapped chips of
/// a multi-select (about 7 px a character plus the chip's padding, 24 px a line).
pub(crate) fn prop_row_height(p: &Prop, value_w: f32) -> f32 {
    if p.ty != PropType::MultiSelect {
        return PROP_ROW_H;
    }
    let avail = (value_w - 12.).max(60.);
    let (mut lines, mut x) = (1usize, 0f32);
    for v in p.values() {
        let w = (v.chars().count() as f32 * 7. + 16.).min(220.) + 4.;
        if x > 0. && x + w > avail {
            lines += 1;
            x = 0.;
        }
        x += w;
    }
    PROP_ROW_H.max(lines as f32 * 24. + 6.)
}

/// Height of the properties section (without the header gap) for the column `col_w` wide.
pub(crate) fn props_section_height(meta: &HeaderMeta, expanded: bool, col_w: f32) -> f32 {
    let value_w = col_w - PROP_NAME_W;
    match meta.section(expanded) {
        Section::None => 0.,
        Section::Folded(_) => PROP_ROW_H + PROPS_PAD_B + 1.,
        Section::Open { shown, hidden, expanded } => {
            let rows = |ix: &[usize]| ix.iter().map(|&i| prop_row_height(&meta.props[i], value_w)).sum::<f32>();
            let mut h = rows(&shown) + PROP_ROW_H; // + «Añadir propiedad»
            if expanded {
                h += rows(&hidden);
            }
            if !hidden.is_empty() {
                h += PROP_ROW_H;
            }
            h + PROPS_PAD_B + 1.
        }
    }
}

/// «1 propiedad», «3 propiedades».
pub(crate) fn props_count(n: usize) -> String {
    tr!("editor-header-props-count", count = n as i64)
}

/// Show `el` while `p` is mounted, growing from nothing when it opens and shrinking away when it
/// closes (height clipped, fading). Under «Reducir movimiento» only a short fade; the first state of
/// a page (epoch 0) shows at once. `est` is the content's expected height (the clip stops once open).
fn reveal(el: gpui::Div, id: &'static str, p: &Presence, tk: &Tokens, est: f32) -> Option<AnyElement> {
    use gpui::AnimationExt as _;
    if !p.mounted() {
        return None;
    }
    if p.is_open() && p.epoch() == 0 {
        return Some(el.into_any_element());
    }
    let open = p.is_open();
    let still = tk.reduce_motion;
    let ease = if open { folio_ui::motion::Ease::Out } else { folio_ui::motion::Ease::In };
    let a = folio_ui::motion::anim(tk, tk.motion_base, ease);
    Some(
        el.overflow_hidden()
            .with_animation(folio_ui::motion::replay_id(id, p.epoch()), a, move |e, v| {
                let ph = if open { v } else { 1. - v };
                if open && v >= 1. {
                    return e.opacity(1.);
                }
                let e = e.opacity(ph);
                if still { e } else { e.max_h(px(est * ph)) }
            })
            .into_any_element(),
    )
}

/// Stop a press from reaching the page background (which would end editing or start a selection).
fn stop_press<E: InteractiveElement>(el: E) -> E {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl PageView {
    // -- loading ----------------------------------------------------------------------------

    /// A new page is shown: forget the previous header and read this one's fields.
    pub(crate) fn reset_header(&mut self, cx: &mut Context<Self>) {
        let hold = folio_ui::tokens(cx).motion_base;
        self.hdr.presence.set(false, hold, cx);
        self.hdr.meta = HeaderMeta::default();
        self.hdr.loaded = false;
        self.hdr.last_edit = None;
        self.hdr.row = None;
        self.hdr.row_next = None;
        self.hdr.desc_draft = None;
        self.hdr.target = HeaderText::Title;
        self.hdr.hover = false;
        self.hdr.cover_hover = false;
        self.hdr.props_hover = false;
        self.hdr.props_task = None;
        self.hdr.lock = Presence::new(false);
        self.apply_locked(false, cx);
        self.load_header_meta(cx);
    }

    /// Read the page's fields and last edit time on the writer thread (after the edits queued so
    /// far, so a value just typed on another visit is there).
    pub(crate) fn load_header_meta(&mut self, cx: &mut Context<Self>) {
        let (Some(w), Some(page)) = (self.writer.clone(), self.page_id.clone()) else {
            self.hdr.load_task = None;
            return;
        };
        let rx = w.run_job("page-meta", {
            let page = page.clone();
            move |s| {
                let meta = s.page_meta(&page)?;
                let row = meta.as_ref().and_then(|m| s.row_of(&m.extra).ok().flatten());
                Ok((meta, s.page_last_edit_ms(&page)?, row))
            }
        });
        self.hdr.load_task = Some(cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(
                    async move { rx.recv_timeout(web_time::Duration::from_secs(30)) },
                )
                .await;
            this.update(cx, |p, cx| {
                if p.page_id.as_deref() != Some(page.as_str()) {
                    return;
                }
                match r {
                    Ok(Ok((Some(meta), last, row))) => {
                        p.hdr.row_next = Some(row);
                        p.hdr.meta = HeaderMeta::from_extra(&meta.extra);
                        p.hdr.last_edit = last;
                        // the page's own state at once (no fold / expand animation on opening)
                        p.hdr.fold = Presence::new(!p.hdr.meta.props_collapsed);
                        p.hdr.more = Presence::new(p.hdr.expanded.contains(&page));
                        let wide = p.hdr.meta.full_width;
                        p.set_full_width_now(wide, cx);
                        p.hdr.loaded = true;
                        let locked = meta.extra.get("locked").and_then(Value::as_bool) == Some(true);
                        p.hdr.lock = Presence::new(locked);
                        p.apply_locked(locked, cx);
                        // the icon may have changed since the tree was read (a restored version)
                        p.emoji = meta
                            .emoji
                            .filter(|e| !e.trim().is_empty())
                            .map(SharedString::from);
                        p.header_changed(cx);
                    }
                    Ok(Ok((None, ..))) => {}
                    Ok(Err(e)) => crate::trace!("page meta: {e}"),
                    Err(_) => crate::trace!("page meta: timed out"),
                }
            })
            .ok();
        }));
    }

    /// The header's content changed size: re-guess and re-measure its row.
    pub(crate) fn header_changed(&mut self, cx: &mut Context<Self>) {
        self.rows_dirty = true;
        self.list_state.remeasure_items(0..1);
        cx.notify();
    }

    /// Extra header height (beyond breadcrumb, icon and title) for the height model.
    pub(crate) fn header_extra_height(&self, m: &crate::heights::Metrics) -> f32 {
        // header_gap (14) separates every child of the header
        let gap = 14.;
        let mut h = 26. + gap; // the actions row is always there (it only fades)
        if self.hdr.meta.cover.is_some() {
            h += 130. + gap;
        }
        if self.hdr.meta.description.is_some()
            || (self.editing_title && self.hdr.target == HeaderText::Description)
        {
            h += 16. * 1.45 + 6.;
        }
        if self.hdr.loaded {
            let list_w = self.hdr.list_w.get();
            let col = if list_w > 0. {
                m.content_max_width.min(list_w - 2. * m.content_pad_x)
            } else {
                m.content_max_width
            };
            let sec = props_section_height(&self.hdr.meta, self.hidden_expanded(), col);
            if sec > 0. {
                h += sec + gap;
            }
        }
        if let Some(r) = &self.hdr.row {
            h += 26. + 28. * r.lines as f32 + 9. + gap;
        }
        h
    }

    // -- per frame --------------------------------------------------------------------------

    /// Called at every render of the page (cheap): a description left by another path is committed,
    /// and a pending «Cambiar icono» from the tree opens once the page is shown.
    pub(crate) fn header_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.hdr.row_next.take() {
            self.set_row_head(row, window, cx);
        }
        if self.hdr.desc_draft.is_some()
            && !(self.editing_title && self.hdr.target == HeaderText::Description)
        {
            self.commit_description(cx);
        }
        if self.hdr.want_icon_picker && matches!(self.state, PageState::Ready) {
            if let Some(b) = self.hdr.bounds.get() {
                self.hdr.want_icon_picker = false;
                let tk = folio_ui::tokens(cx);
                let at = point(
                    b.origin.x,
                    b.origin.y + tk.space_6 + tk.space_5 + tk.space_3_5,
                );
                cx.defer_in(window, move |this, window, cx| {
                    this.open_header_pop(HeaderPop::Icon, at, window, cx)
                });
            } else {
                cx.notify();
            }
        }
    }

    /// Open the icon picker of the page shown (the tree's «Cambiar icono…» calls it after opening the
    /// page; it waits until the page is on screen).
    pub fn open_icon_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hdr.want_icon_picker = true;
        self.header_frame(window, cx);
        cx.notify();
    }

    // -- writing ----------------------------------------------------------------------------

    pub(crate) fn now_wall_ms() -> i64 {
        crate::clock::Clock::now().now_ms
    }

    /// The page was edited now (any change: blocks or header).
    pub(crate) fn touch_edited(&mut self) {
        self.hdr.last_edit = Some(Self::now_wall_ms());
    }

    /// Write one page field and tell the app (tree, tabs) once it is stored.
    pub(crate) fn save_field(
        &mut self,
        key: &'static str,
        value: Option<Value>,
        cx: &mut Context<Self>,
    ) {
        self.touch_edited();
        self.header_changed(cx);
        let (Some(w), Some(page)) = (self.writer.clone(), self.page_id.clone()) else {
            return;
        };
        let rx = w.run_job("page-field", {
            let page = page.clone();
            move |s| s.set_page_field(&page, key, value).map(|_| ())
        });
        Self::after_meta_job(page, rx, cx);
    }

    fn after_meta_job(
        page: String,
        rx: crate::threads::Receiver<Result<(), String>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(
                    async move { rx.recv_timeout(web_time::Duration::from_secs(30)) },
                )
                .await;
            this.update(cx, |_, cx| match r {
                Ok(Ok(())) => {
                    cx.emit(PageEvent::MetaChanged { page_id: page });
                    cx.emit(PageEvent::Changed);
                }
                Ok(Err(e)) => crate::diag::warn("notebook: a page header field was not saved", &[("error", crate::diag::err(&e))]),
                Err(_) => crate::diag::warn("notebook: a page header field was not saved (the writer did not answer in time)", &[]),
            })
            .ok();
        })
        .detach();
    }

    // -- locking ----------------------------------------------------------------------------

    /// Make the page read-only (or editable again) in memory: the document (the backstop for every edit),
    /// the text editor (it still selects and copies) and the header. Nothing is stored here.
    pub(crate) fn apply_locked(&mut self, on: bool, cx: &mut Context<Self>) {
        if on && self.editing_title && self.hdr.target == HeaderText::Description {
            self.commit_description(cx);
        }
        let on = on || self.hdr.reader;
        self.hdr.locked = on;
        self.doc.locked = on;
        if let Some((editor, _)) = &self.editor {
            editor.update(cx, |e, _| e.set_read_only(on));
        }
        self.header_changed(cx);
    }

    pub fn is_locked(&self) -> bool {
        self.hdr.locked
    }

    /// «Bloquear página» / «Desbloquear página»: stored in `locked`, animated chip in the header.
    pub(crate) fn set_locked(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.hdr.reader {
            self.locked_notice(cx);
            return;
        }
        if self.hdr.locked == on || !matches!(self.state, PageState::Ready) {
            return;
        }
        if on {
            // a title being typed is stored before the page stops listening to it
            if self.editing_title && self.hdr.target == HeaderText::Title {
                self.end_title_editing(None, cx);
            }
            self.doc.history.seal();
        }
        let hold = folio_ui::tokens(cx).motion_base;
        self.hdr.lock.set(on, hold, cx);
        self.apply_locked(on, cx);
        self.save_field("locked", on.then_some(Value::Bool(true)), cx);
        crate::diag::info(if on { "page: locked" } else { "page: unlocked" }, &[]);
        cx.notify();
    }

    pub(crate) fn set_published(&mut self, how: Option<bool>, cx: &mut Context<Self>) {
        if self.hdr.published != how {
            self.hdr.published = how;
            cx.notify();
        }
    }

    /// The notebook became read-only for this person, or stopped being it.
    pub(crate) fn set_reader(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.hdr.reader != on {
            self.hdr.reader = on;
            crate::peers::set_reader(on, cx);
            // The page's own lock is what its chip says.
            self.apply_locked(self.hdr.lock.is_open(), cx);
            cx.notify();
        }
    }

    pub(crate) fn is_reader(&self) -> bool {
        self.hdr.reader
    }

    /// Something that would change the locked page was tried: the window says so (once in a few seconds).
    pub(crate) fn locked_notice(&mut self, cx: &mut Context<Self>) {
        let now = web_time::Instant::now();
        if self.hdr.notice_at.is_some_and(|t| now.duration_since(t) < NOTICE_EVERY) {
            return;
        }
        self.hdr.notice_at = Some(now);
        cx.emit(PageEvent::Locked);
    }

    /// Set or remove the page icon.
    pub(crate) fn set_page_emoji(&mut self, emoji: Option<String>, cx: &mut Context<Self>) {
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        let emoji = emoji
            .map(|e| e.trim().to_string())
            .filter(|e| !e.is_empty());
        self.emoji = emoji.clone().map(SharedString::from);
        self.touch_edited();
        self.header_changed(cx);
        let (Some(w), Some(page)) = (self.writer.clone(), self.page_id.clone()) else {
            return;
        };
        let rx = w.run_job("page-icon", {
            let page = page.clone();
            move |s| s.set_page_icon(&page, emoji.as_deref()).map(|_| ())
        });
        Self::after_meta_job(page, rx, cx);
    }

    /// The width of the page shown, without animating (it was opened, or a version was restored).
    /// Modo zen on or off: the column glides to 740 px (or back).
    pub fn set_zen(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.zen == on {
            return;
        }
        self.zen = on;
        self.rows_dirty = true;
        self.list_state.remeasure();
        cx.notify();
    }

    pub fn set_full_width_now(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.hdr.full_width == on {
            return;
        }
        self.hdr.full_width = on;
        self.hdr.meta.full_width = on;
        self.hdr.width_epoch += 1;
        self.hdr.width_task = None;
        self.rows_dirty = true;
        self.list_state.remeasure();
        cx.notify();
    }

    /// «Ancho completo»: the page uses the whole editor area (animated), stored in `fullWidth`.
    pub(crate) fn toggle_full_width(&mut self, cx: &mut Context<Self>) {
        let on = !self.hdr.full_width;
        self.hdr.full_width = on;
        self.hdr.meta.full_width = on;
        self.save_field("fullWidth", on.then_some(Value::Bool(true)), cx);
        // The rows on screen follow the spring each frame; the others are re-measured once it settles.
        let settle = folio_ui::tokens(cx).motion_slow + web_time::Duration::from_millis(120);
        self.hdr.width_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(settle).await;
            this.update(cx, |p, cx| {
                p.rows_dirty = true;
                p.list_state.remeasure();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The row-height model's layout constants for the page shown: with «Ancho completo» the column
    /// is as wide as the list (`column_geometry` and `heights` clamp it to the list's width).
    pub(crate) fn page_metrics(&self, cx: &App) -> crate::heights::Metrics {
        let mut m = cx.global::<crate::theme::Theme>().metrics();
        if self.hdr.full_width {
            m.content_max_width = FULL_WIDTH_MAX;
        }
        m
    }

    /// Store the properties. Legacy `tags` (shown as «Etiquetas») move into them now: the properties
    /// are written first and `tags` removed after (the writer runs jobs in order; if the second write
    /// failed, reading merges both again, see `page_props`).
    pub(crate) fn save_props(&mut self, cx: &mut Context<Self>) {
        let v = self.hdr.meta.props_json();
        self.save_field("properties", v, cx);
        if self.hdr.meta.legacy_tags {
            self.hdr.meta.legacy_tags = false;
            self.save_field("tags", None, cx);
        }
    }

    /// The hidden properties of the page shown are expanded (this session).
    pub(crate) fn hidden_expanded(&self) -> bool {
        self.page_id.as_ref().is_some_and(|p| self.hdr.expanded.contains(p))
    }

    /// Expand or collapse the hidden properties (animated; remembered for the session only).
    pub(crate) fn set_hidden_expanded(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(page) = self.page_id.clone() else { return };
        if on {
            self.hdr.expanded.insert(page);
        } else {
            self.hdr.expanded.remove(&page);
        }
        let hold = folio_ui::tokens(cx).motion_base;
        self.hdr.more.set(on, hold, cx);
        self.props_settle(cx);
    }

    /// Fold the properties section into «N propiedades» or unfold it (stored in `propsCollapsed`).
    pub(crate) fn set_props_collapsed(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.hdr.meta.props_collapsed == on {
            return;
        }
        self.hdr.meta.props_collapsed = on;
        let hold = folio_ui::tokens(cx).motion_base;
        self.hdr.fold.set(!on, hold, cx);
        self.save_field("propsCollapsed", on.then_some(Value::Bool(true)), cx);
        self.props_settle(cx);
    }

    /// The header row follows the animation each frame; once it has settled it is measured again.
    fn props_settle(&mut self, cx: &mut Context<Self>) {
        self.header_changed(cx);
        let settle = folio_ui::tokens(cx).motion_base + web_time::Duration::from_millis(80);
        self.hdr.props_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(settle).await;
            this.update(cx, |p, cx| p.header_changed(cx)).ok();
        }));
    }

    pub(crate) fn set_cover(&mut self, cover: Option<Cover>, cx: &mut Context<Self>) {
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        if self.hdr.meta.cover == cover {
            return;
        }
        self.hdr.meta.cover = cover.clone();
        self.save_field("cover", cover.map(|c| c.to_json()), cx);
    }

    pub(crate) fn update_prop(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Prop),
        cx: &mut Context<Self>,
    ) {
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        let Some(p) = self.hdr.meta.props.iter_mut().find(|p| p.id == id) else {
            return;
        };
        let before = p.clone();
        f(p);
        if *p != before {
            self.save_props(cx);
        }
    }

    pub(crate) fn new_prop_id(&mut self) -> String {
        self.hdr.seq += 1;
        format!("p{:x}{:x}", Self::now_wall_ms(), self.hdr.seq)
    }

    // -- the description ----------------------------------------------------------------------

    /// Point the header editor at the description (`window` gets the focus).
    pub(crate) fn start_editing_description(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.state, PageState::Ready) {
            return;
        }
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        if self.editing_title {
            self.end_title_editing(None, cx);
        }
        if let Some(prev) = self.editing.take() {
            self.finish_block(prev);
        }
        self.sel_forget();
        self.doc.history.seal();
        self.ext.editing_cell = None;
        self.close_slash(cx);
        self.editing_title = true;
        self.hdr.target = HeaderText::Description;
        let text = self.hdr.meta.description.clone().unwrap_or_default();
        self.hdr.desc_draft = Some(text.clone());
        let editor = self.ensure_editor(window, cx);
        let end = text.len();
        editor.update(cx, |e, cx| {
            e.set_code(None);
            e.set_smart_paste(false);
            e.load(text, end..end, window, cx);
            e.set_hint(Some(tr!("editor-header-add-description-hint").into()), false);
            e.focus(window, cx);
        });
        let handle = editor.focus_handle(cx);
        self.mark_focus_row(RowTarget::Title, handle);
        self.header_changed(cx);
    }

    /// Store the typed description (empty removes it).
    pub(crate) fn commit_description(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.hdr.desc_draft.take() else {
            return;
        };
        if self.hdr.locked {
            return;
        }
        let clean = draft.replace(['\n', '\r'], " ").trim().to_string();
        let new = (!clean.is_empty()).then_some(clean);
        if new != self.hdr.meta.description {
            self.hdr.meta.description = new.clone();
            self.save_field("description", new.map(Value::String), cx);
        } else {
            self.header_changed(cx);
        }
    }

    /// Editor events while the description is being typed.
    pub(crate) fn on_description_event(
        &mut self,
        ev: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            EditorEvent::Edited { .. } => {
                if let Some((text, _)) = self.editor_state(cx) {
                    self.hdr.desc_draft = Some(text.replace(['\n', '\r'], " "));
                    self.list_state.remeasure_items(0..1);
                    cx.notify();
                }
            }
            EditorEvent::Enter | EditorEvent::Nav(crate::editor::Nav::Down(_)) => {
                self.commit_description(cx);
                self.end_title_editing(Some(window), cx);
            }
            EditorEvent::Escape => {
                self.hdr.desc_draft = None;
                self.end_title_editing(Some(window), cx);
                self.header_changed(cx);
            }
            EditorEvent::Blurred => {
                self.commit_description(cx);
                self.end_title_editing(None, cx);
            }
            _ => {}
        }
    }

    // -- cover pictures ---------------------------------------------------------------------

    /// The cover picture's state. Pictures share the page's image cache with image blocks: the first
    /// time it is needed the load is queued like a block's (`ext.pending_images`, started after the frame).
    fn cover_image(&self, src: &str) -> CoverImg {
        let source = crate::image::classify(src);
        let Some(key) = crate::page_ext::image_key(&source) else {
            return CoverImg::Broken;
        };
        let wait = matches!(&source, crate::image::Source::Remote(u) if !self.remote_ok(u));
        let mut map = self.ext.images.borrow_mut();
        let st = map.entry(key.clone()).or_insert_with(|| {
            if wait {
                return ImgState::RemoteOff;
            }
            self.ext
                .pending_images
                .borrow_mut()
                .push((key.clone(), source.clone()));
            ImgState::Loading
        });
        match st {
            ImgState::Ready { image, .. } => CoverImg::Ready(image.clone()),
            ImgState::Loading => CoverImg::Loading,
            ImgState::Awaited => CoverImg::Awaited,
            ImgState::Broken(_) => CoverImg::Broken,
            ImgState::RemoteOff if wait => CoverImg::RemoteOff,
            ImgState::RemoteOff => {
                // allowed since: load it now
                *st = ImgState::Loading;
                self.ext.pending_images.borrow_mut().push((key, source));
                CoverImg::Loading
            }
        }
    }

    /// Store a picture file as an attachment (encrypted with the notebook when it is) and make it the cover.
    pub(crate) fn upload_cover(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    crate::attach::store_incoming(&w, crate::attach::Incoming::File(path))
                })
                .await;
            this.update(cx, |p, cx| match r {
                Ok((stored, loaded)) => {
                    if let Some(key) =
                        crate::page_ext::image_key(&crate::image::classify(&stored.path))
                    {
                        p.ext.images.borrow_mut().insert(
                            key,
                            ImgState::Ready {
                                image: loaded.image,
                                size: loaded.size,
                            },
                        );
                    }
                    if let (Some(w), Some(page)) = (p.writer.clone(), p.page_id.clone()) {
                        // the attachment belongs to this page (kept by the clean-up while the cover uses it)
                        crate::attach::record_ref(&w, stored.hash.clone(), page, "cover".into());
                    }
                    p.set_cover(Some(Cover::Image(stored.path)), cx);
                }
                Err(e) => crate::diag::warn("notebook: could not add the cover", &[("error", crate::diag::err(&e))]),
            })
            .ok();
        })
        .detach();
    }

    // -- rendering --------------------------------------------------------------------------------

    pub(crate) fn render_header(
        &self,
        theme: &Theme,
        weak: &WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let tk = folio_ui::tokens(cx).clone();
        let title_editing = self.editing_title && self.hdr.target == HeaderText::Title;
        let desc_editing = self.editing_title && self.hdr.target == HeaderText::Description;
        let title_box = div()
            .id("page-title")
            .font_family(theme.heading.clone())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.text_strong)
            .text_size(theme.title_size)
            .line_height(theme.title_size * theme.title_line_height);
        let title_box = match self.editor.as_ref().filter(|_| title_editing) {
            Some((editor, _)) => title_box.child(editor.clone()),
            None => {
                let weak = weak.clone();
                let empty = self.title.is_empty();
                title_box
                    .cursor_text()
                    .when(empty, |d| d.text_color(theme.text_faint))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        weak.update(cx, |p, cx| p.start_editing_title(window, cx))
                            .ok();
                    })
                    .child(if empty {
                        SharedString::from(tr!("common-untitled"))
                    } else {
                        self.title.clone()
                    })
            }
        };
        let title_text: SharedString = if self.title.is_empty() {
            tr!("common-untitled").into()
        } else {
            self.title.clone()
        };
        let path_here = crate::prefs::FormatBar::current(cx).top();
        let mut crumb = Breadcrumb::new("page-crumb");
        for (id, label) in &self.crumbs {
            let (weak, id) = (weak.clone(), id.clone());
            let label: SharedString = if label.trim().is_empty() {
                tr!("common-untitled").into()
            } else {
                label.clone()
            };
            crumb = crumb.link(label, move |_, _, cx| {
                let id = id.clone();
                weak.update(cx, |_, cx| cx.emit(PageEvent::OpenPage { page_id: id }))
                    .ok();
            });
        }
        let crumb = crumb.segment(title_text);

        let bounds = self.hdr.bounds.clone();
        let w_hover = weak.clone();
        div()
            .id("page-header")
            .relative()
            .pt(theme.header_top)
            .pb(theme.header_bottom)
            .flex()
            .flex_col()
            .gap(theme.header_gap)
            .on_hover(move |on: &bool, _, cx| {
                let on = *on;
                w_hover
                    .update(cx, |p, cx| {
                        if p.hdr.hover != on {
                            p.hdr.hover = on;
                            cx.notify();
                        }
                    })
                    .ok();
            })
            .child(
                canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            // The path is over the page (chrome.rs) unless the fixed format bar takes that place.
            .children(path_here.then(|| div().h(theme.crumb_height).flex().items_center().overflow_hidden().child(crumb)))
            .children(self.render_cover(weak, &tk))
            .children(self.emoji.clone().map(|emoji| {
                let w = weak.clone();
                stop_press(
                    folio_ui::tap("page-icon")
                        .flex_none()
                        .self_start()
                        .rounded(tk.radius_md)
                        .px(tk.space_1)
                        .cursor_pointer()
                        .hover(|s| s.bg(tk.surface_hover))
                        .text_size(theme.emoji_size * 0.9)
                        .line_height(theme.emoji_size)
                        .child(folio_ui::Glyph::new(emoji).size(theme.emoji_size)),
                )
                .on_click(move |e, window, cx| {
                    let at = e.position();
                    w.update(cx, |p, cx| {
                        p.open_header_pop(HeaderPop::Icon, at, window, cx)
                    })
                    .ok();
                })
            }))
            .child(self.render_actions(weak, &tk))
            .child(title_box)
            .children(self.render_description(desc_editing, weak, &tk))
            .children(self.render_row_head(weak, &tk))
            .children(self.render_props_section(weak, &tk))
            .into_any_element()
    }

    /// «Añadir icono / portada / descripción / propiedad»: quiet, fades in while the header is hovered.
    fn render_actions(&self, weak: &WeakEntity<Self>, tk: &Tokens) -> AnyElement {
        let busy = self.hdr.presence.is_open();
        let show = (self.hdr.hover || busy) && matches!(self.state, PageState::Ready);
        let action =
            |id: &'static str, icon: IconName, label: &'static str, pop: Option<HeaderPop>| {
                let w = weak.clone();
                stop_press(
                    folio_ui::tap(id)
                        .h(tk.control_sm)
                        .px(tk.space_2)
                        .flex()
                        .items_center()
                        .gap(tk.space_1_5)
                        .rounded(tk.radius_sm)
                        .text_size(tk.text_sm)
                        .text_color(tk.text_faint)
                        .cursor_pointer()
                        .hover(|s| s.bg(tk.surface_hover).text_color(tk.text_secondary))
                        .child(Icon::new(icon).size(if tk.phone.is_some() { tk.icon_lg } else { tk.icon_sm }).color(tk.text_faint))
                        // (the four with their words do not fit in a phone)
                        .children(tk.phone.is_none().then_some(label)),
                )
                .on_click(move |e, window, cx| {
                    let at = point(e.position().x, e.position().y + px(14.));
                    let pop = pop.clone();
                    w.update(cx, |p, cx| match pop {
                        Some(pop) => p.open_header_pop(pop, at, window, cx),
                        None => p.start_editing_description(window, cx),
                    })
                    .ok();
                })
            };
        let m = &self.hdr.meta;
        let locked = self.hdr.locked;
        let row = div()
            .h(tk.control_sm)
            .min_w_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(tk.space_1)
            .when(self.emoji.is_none() && !locked, |d| {
                d.child(action(
                    "hdr-add-icon",
                    IconName::Smile,
                    folio_i18n::tr_static!("editor-header-add-icon"),
                    Some(HeaderPop::Icon),
                ))
            })
            .when(m.cover.is_none() && self.hdr.loaded && !locked, |d| {
                d.child(action(
                    "hdr-add-cover",
                    IconName::Image,
                    folio_i18n::tr_static!("editor-header-add-cover"),
                    Some(HeaderPop::Cover),
                ))
            })
            .when(
                m.description.is_none() && self.hdr.loaded && self.hdr.desc_draft.is_none() && !locked,
                |d| {
                    d.child(action(
                        "hdr-add-desc",
                        IconName::AlignLeft,
                        folio_i18n::tr_static!("editor-header-add-description"),
                        None,
                    ))
                },
            )
            .when(self.hdr.loaded && !locked, |d| {
                d.child(action(
                    "hdr-add-prop",
                    IconName::Plus,
                    folio_i18n::tr_static!("editor-header-add-property"),
                    Some(HeaderPop::AddProp),
                ))
            })
            .children(self.hidden_only_action(weak, tk));
        // The page's options, at the right end of the row (Notion keeps them in the page's «…» menu).
        let w = weak.clone();
        let more = stop_press(
            folio_ui::tap("hdr-options")
                .size(tk.control_sm)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(tk.radius_sm)
                .cursor_pointer()
                .hover(|s| s.bg(tk.surface_hover))
                // No tooltip: it would sit on top of the menu it opens.
                .child(Icon::new(IconName::Ellipsis).size(tk.icon_sm).color(tk.text_faint)),
        )
        .on_click(move |e, window, cx| {
            let at = point(e.position().x - px(180.), e.position().y + px(14.));
            w.update(cx, |p, cx| p.open_header_pop(HeaderPop::Options, at, window, cx))
                .ok();
        });
        let row = div()
            .h(tk.control_sm)
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(row)
            .when(matches!(self.state, PageState::Ready), |d| d.child(more));
        // Only transparent when hidden: the buttons sit inside the header, so the pointer on them means
        // the header is hovered and they show (and a fade-out needs them painted).
        let row = folio_ui::motion::tween_bool(row, "hdr-actions", tk, show, tk.motion_base, 0., |d, v| {
            d.opacity(v)
        });
        // The «Bloqueada» chip is always there (it does not fade with the hover), left of the «…» button.
        div()
            .relative()
            .w_full()
            .child(row)
            .children(self.render_marks(weak, tk))
            .into_any_element()
    }

    /// Right of that row: «En la web» or «Con enlace», and «Bloqueada».
    fn render_marks(&self, weak: &WeakEntity<Self>, tk: &Tokens) -> Option<AnyElement> {
        let lock = self.render_lock_chip(weak, tk);
        let web = self.hdr.published.map(|open| {
            let w = weak.clone();
            let (icon, text) = if open { (IconName::Globe, tr!("cloud-pub-mark-open")) } else { (IconName::Link, tr!("cloud-pub-mark-link")) };
            let chip = stop_press(
                folio_ui::tap("hdr-web")
                    .h(tk.control_sm)
                    .px(tk.space_2)
                    .flex()
                    .items_center()
                    .gap(tk.space_1_5)
                    .rounded(tk.radius_sm)
                    .text_size(tk.text_sm)
                    .text_color(tk.accent_text)
                    .cursor_pointer()
                    .hover(|s| s.bg(tk.surface_hover))
                    .child(Icon::new(icon).size(tk.icon_sm).color(tk.accent_text))
                    .child(text),
            )
            .on_click(move |_, _, cx| {
                w.update(cx, |_, cx| cx.emit(PageEvent::Published)).ok();
            });
            folio_ui::motion::fade_in(chip, if open { "hdr-web-open" } else { "hdr-web-link" }, tk).into_any_element()
        });
        if lock.is_none() && web.is_none() {
            return None;
        }
        Some(div().absolute().top_0().right(tk.control_sm + tk.space_1).flex().items_center().gap(tk.space_1).children(web).children(lock).into_any_element())
    }

    /// «Bloqueada»: the lock in the header; clicking it unlocks the page.
    fn render_lock_chip(&self, weak: &WeakEntity<Self>, tk: &Tokens) -> Option<AnyElement> {
        if !self.hdr.lock.mounted() {
            return None;
        }
        let w = weak.clone();
        let chip = stop_press(
            folio_ui::tap("hdr-lock")
                .h(tk.control_sm)
                .px(tk.space_2)
                .flex()
                .items_center()
                .gap(tk.space_1_5)
                .rounded(tk.radius_sm)
                .text_size(tk.text_sm)
                .text_color(tk.text_muted)
                .cursor_pointer()
                .hover(|s| s.bg(tk.surface_hover).text_color(tk.text))
                .child(Icon::new(IconName::Lock).size(tk.icon_sm).color(tk.text_muted))
                .child(tr!("editor-header-locked")),
        )
        .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-header-click-unlock")))
        .on_click(move |_, _, cx| {
            w.update(cx, |p, cx| p.set_locked(false, cx)).ok();
        });
        let chip = folio_ui::motion::tween_bool(chip, "hdr-lock-fade", tk, self.hdr.lock.is_open(), tk.motion_base, 0., |d, v| d.opacity(v));
        Some(div().child(chip).into_any_element())
    }

    /// «N propiedades ocultas» in the hover row when every property is hidden (the section is not
    /// shown, so this is the way to them): expands them, and unfolds a folded section.
    fn hidden_only_action(&self, weak: &WeakEntity<Self>, tk: &Tokens) -> Option<AnyElement> {
        if !self.hdr.loaded || self.hdr.more.mounted() {
            return None;
        }
        let (shown, hidden) = self.hdr.meta.split();
        if !shown.is_empty() || hidden.is_empty() {
            return None;
        }
        // Short: it shares the row with the other «Añadir …» actions in the reading width.
        let n = hidden.len();
        let label = tr!("editor-header-n-hidden", count = n as i64);
        let tip = tr!("editor-header-show-hidden", count = n as i64);
        let w = weak.clone();
        Some(
            stop_press(
                folio_ui::tap("hdr-show-hidden")
                    .h(tk.control_sm)
                    .px(tk.space_2)
                    .flex()
                    .items_center()
                    .gap(tk.space_1_5)
                    .rounded(tk.radius_sm)
                    .text_size(tk.text_sm)
                    .text_color(tk.text_faint)
                    .cursor_pointer()
                    .hover(|s| s.bg(tk.surface_hover).text_color(tk.text_secondary))
                    .child(Icon::new(IconName::EyeOff).size(tk.icon_sm).color(tk.text_faint))
                    .child(SharedString::from(label)),
            )
            .tooltip(folio_ui::primitives::Tooltip::text(SharedString::from(tip)))
            .on_click(move |_, _, cx| {
                w.update(cx, |p, cx| {
                    if p.hdr.meta.props_collapsed {
                        p.set_props_collapsed(false, cx);
                    }
                    p.set_hidden_expanded(true, cx);
                })
                .ok();
            })
            .into_any_element(),
        )
    }

    fn render_cover(&self, weak: &WeakEntity<Self>, tk: &Tokens) -> Option<AnyElement> {
        let cover = self.hdr.meta.cover.as_ref()?;
        let band = div()
            .id("page-cover")
            .relative()
            .w_full()
            .h(tk.cover_height)
            .flex_none()
            .rounded(tk.radius_lg)
            .overflow_hidden();
        let band = match cover {
            Cover::Color(id) if id == "colinas" => {
                band.child(folio_ui::surfaces::CoverPlaceholder::new().size_full())
            }
            Cover::Color(id) => band.bg(cover_fill(id, tk)),
            Cover::Image(src) => match self.cover_image(src) {
                CoverImg::Awaited => band.bg(tk.surface_sunken).flex().items_center().justify_center().child(div().text_size(tk.text_sm).text_color(tk.text_faint).child(tr!("editor-blocks-awaited"))),
                // GPUI clips children to a rectangle and rounds a cropped image's whole fitted size, so
                // the corners are masked with a page-coloured ring whose inner edge is the band's outline.
                CoverImg::Ready(img) => band
                    .bg(tk.surface_sunken)
                    .child(gpui::img(img).size_full().object_fit(ObjectFit::Cover))
                    .child(
                        div()
                            .absolute()
                            .top(-tk.radius_lg)
                            .left(-tk.radius_lg)
                            .right(-tk.radius_lg)
                            .bottom(-tk.radius_lg)
                            .border(tk.radius_lg)
                            .border_color(tk.bg_content)
                            .rounded(tk.radius_lg * 2.),
                    ),
                CoverImg::Loading => band.bg(tk.surface_sunken),
                CoverImg::Broken => band
                    .bg(tk.surface_sunken)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(tk.text_sm)
                            .text_color(tk.text_faint)
                            .child(tr!("editor-header-cover-failed")),
                    ),
                CoverImg::RemoteOff => {
                    let w = weak.clone();
                    let url = src.clone();
                    band.bg(tk.surface_sunken)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            stop_press(
                                div()
                                    .id("cover-load")
                                    .px(tk.space_3)
                                    .py(tk.space_1)
                                    .rounded(tk.radius_sm)
                                    .bg(tk.chip)
                                    .cursor_pointer()
                                    .text_size(tk.text_sm)
                                    .text_color(tk.text_secondary)
                                    .child(tr!("editor-header-cover-load-remote")),
                            )
                            .on_click(move |_, _, cx| {
                                let url = url.clone();
                                w.update(cx, |p, cx| {
                                    p.ext.remote_allowed.insert(url);
                                    cx.notify();
                                })
                                .ok();
                            }),
                        )
                }
            },
        };
        // «Cambiar portada» / «Quitar portada», bottom right, while the band is hovered.
        let show = !self.hdr.locked
            && (self.hdr.cover_hover
            || matches!(self.hdr.pop, Some((HeaderPop::Cover, _))) && self.hdr.presence.is_open());
        let btn = |id: &'static str, label: &'static str, remove: bool| {
            let w = weak.clone();
            stop_press(
                folio_ui::tap(id)
                    .h(tk.control_sm)
                    .px(tk.space_2_5)
                    .flex()
                    .items_center()
                    .rounded(tk.radius_sm)
                    .bg(tk.surface_raised)
                    .border_1()
                    .border_color(tk.border)
                    .text_size(tk.text_xs)
                    .text_color(tk.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(tk.surface_raised_hover).text_color(tk.text))
                    .child(label),
            )
            .on_click(move |e, window, cx| {
                let at = point(e.position().x - px(200.), e.position().y + px(14.));
                w.update(cx, |p, cx| {
                    if remove {
                        p.set_cover(None, cx);
                    } else {
                        p.open_header_pop(HeaderPop::Cover, at, window, cx);
                    }
                })
                .ok();
            })
        };
        let buttons = div()
            .absolute()
            .right(tk.space_2_5)
            .bottom(tk.space_2_5)
            .flex()
            .gap(tk.space_1_5)
            .child(btn("cover-change", folio_i18n::tr_static!("editor-header-cover-change"), false))
            .child(btn("cover-remove", folio_i18n::tr_static!("editor-header-cover-remove"), true));
        let buttons = folio_ui::motion::tween_bool(
            buttons,
            "cover-actions",
            tk,
            show,
            tk.motion_base,
            0.,
            |d, v| d.opacity(v),
        );
        let w = weak.clone();
        Some(
            band.on_hover(move |on: &bool, _, cx| {
                let on = *on;
                w.update(cx, |p, cx| {
                    if p.hdr.cover_hover != on {
                        p.hdr.cover_hover = on;
                        cx.notify();
                    }
                })
                .ok();
            })
            .child(buttons)
            .into_any_element(),
        )
    }

    fn render_description(
        &self,
        editing: bool,
        weak: &WeakEntity<Self>,
        tk: &Tokens,
    ) -> Option<AnyElement> {
        let base = div()
            .id("page-desc")
            .mt(-tk.space_2)
            .text_size(tk.text_xl)
            .line_height(tk.text_xl * 1.45)
            .text_color(tk.text_muted);
        if editing && let Some((editor, _)) = &self.editor {
            return Some(base.child(editor.clone()).into_any_element());
        }
        let text = self.hdr.meta.description.clone()?;
        let w = weak.clone();
        Some(
            base.cursor_text()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    w.update(cx, |p, cx| p.start_editing_description(window, cx))
                        .ok();
                })
                .child(SharedString::from(text))
                .into_any_element(),
        )
    }

    /// The properties section (see the module doc); `None` when the page has nothing to show.
    fn render_props_section(&self, weak: &WeakEntity<Self>, tk: &Tokens) -> Option<AnyElement> {
        if !self.hdr.loaded {
            return None;
        }
        let m = &self.hdr.meta;
        let (shown, hidden) = m.split();
        // While the hidden ones leave, the section stays (it may hold nothing else).
        if shown.is_empty() && !self.hdr.more.mounted() {
            return None;
        }
        let w = weak.clone();
        let section = div()
            .id("page-props")
            .flex()
            .flex_col()
            .pb(px(PROPS_PAD_B))
            .border_b_1()
            .border_color(tk.border_subtle)
            .text_size(tk.text_sm)
            .on_hover(move |on: &bool, _, cx| {
                let on = *on;
                w.update(cx, |p, cx| {
                    if p.hdr.props_hover != on {
                        p.hdr.props_hover = on;
                        cx.notify();
                    }
                })
                .ok();
            });
        if !self.hdr.fold.mounted() {
            // Folded: one muted line that unfolds on click.
            let w = weak.clone();
            let line = stop_press(
                folio_ui::tap("props-folded")
                    .h(px(PROP_ROW_H))
                    .px(tk.space_1_5)
                    .mx(-tk.space_1_5)
                    .flex()
                    .items_center()
                    .gap(tk.space_1_5)
                    .rounded(tk.radius_sm)
                    .text_color(tk.text_faint)
                    .cursor_pointer()
                    .hover(|s| s.bg(tk.surface_hover).text_color(tk.text_secondary))
                    .child(Icon::new(IconName::ChevronRight).size(tk.icon_sm).color(tk.text_faint))
                    .child(SharedString::from(props_count(m.props.len()))),
            )
            .on_click(move |_, _, cx| {
                w.update(cx, |p, cx| p.set_props_collapsed(false, cx)).ok();
            });
            let line = folio_ui::motion::fade_in(
                line,
                folio_ui::motion::replay_id("props-folded-in", self.hdr.fold.epoch()),
                tk,
            );
            return Some(section.child(line).into_any_element());
        }
        let list_w = self.hdr.list_w.get();
        let value_w = 600f32.min(if list_w > 0. { list_w } else { 760. }) - PROP_NAME_W;
        let rows_h = |ix: &[usize]| ix.iter().map(|&i| prop_row_height(&m.props[i], value_w)).sum::<f32>();

        // The shown rows, the hidden ones (expanded), the «N propiedades más» toggle and «Añadir
        // propiedad»: everything that folds.
        let mut body = div().flex().flex_col();
        for &i in &shown {
            body = body.child(self.render_prop_row(i, false, weak, tk));
        }
        let mut more_rows = div().flex().flex_col();
        for &i in &hidden {
            more_rows = more_rows.child(self.render_prop_row(i, true, weak, tk));
        }
        body = body.children(reveal(more_rows, "props-more", &self.hdr.more, tk, rows_h(&hidden)));
        if !hidden.is_empty() {
            let open = self.hdr.more.is_open();
            let w = weak.clone();
            let label = if open {
                tr!("editor-header-hide-props", props = props_count(hidden.len()))
            } else {
                tr!("editor-header-more-props", count = hidden.len() as i64)
            };
            let chevron = folio_ui::motion::tween_bool(
                Icon::new(IconName::ChevronRight).size(tk.icon_sm).color(tk.text_faint),
                "props-more-chevron",
                tk,
                open,
                tk.motion_base,
                0.,
                |i, v| i.rotate(v * 0.25),
            );
            body = body.child(
                stop_press(
                    folio_ui::tap("props-more-toggle")
                        .h(px(PROP_ROW_H))
                        .px(tk.space_1_5)
                        .mx(-tk.space_1_5)
                        .flex()
                        .items_center()
                        .gap(tk.space_1_5)
                        .rounded(tk.radius_sm)
                        .text_color(tk.text_faint)
                        .cursor_pointer()
                        .hover(|s| s.bg(tk.surface_hover).text_color(tk.text_secondary))
                        .child(chevron)
                        .child(SharedString::from(label)),
                )
                .on_click(move |_, _, cx| {
                    w.update(cx, |p, cx| p.set_hidden_expanded(!open, cx)).ok();
                }),
            );
        }
        let w = weak.clone();
        let add = stop_press(
            folio_ui::tap("props-add")
                .h(px(PROP_ROW_H))
                .px(tk.space_1_5)
                .mx(-tk.space_1_5)
                .flex()
                .items_center()
                .gap(tk.space_1_5)
                .rounded(tk.radius_sm)
                .text_color(tk.text_faint)
                .cursor_pointer()
                .hover(|s| s.bg(tk.surface_hover).text_color(tk.text_secondary))
                .child(Icon::new(IconName::Plus).size(tk.icon_sm).color(tk.text_faint))
                .child(tr!("editor-header-add-property")),
        )
        .on_click(move |e, window, cx| {
            let at = point(e.position().x - px(8.), e.position().y + px(12.));
            w.update(cx, |p, cx| p.open_header_pop(HeaderPop::AddProp, at, window, cx)).ok();
        });
        // On hover only (Notion's pattern); its place is kept so nothing moves when it appears.
        let show_add = !self.hdr.locked
            && (self.hdr.props_hover
                || matches!(self.hdr.pop, Some((HeaderPop::AddProp, _))) && self.hdr.presence.is_open());
        body = body.child(folio_ui::motion::tween_bool(
            add,
            "props-add-fade",
            tk,
            show_add,
            tk.motion_fast,
            0.,
            |d, v| d.opacity(v),
        ));
        let est = rows_h(&shown)
            + if self.hdr.more.is_open() { rows_h(&hidden) } else { 0. }
            + PROP_ROW_H * (1. + f32::from(u8::from(!hidden.is_empty())));
        Some(section.children(reveal(body, "props-fold", &self.hdr.fold, tk, est)).into_any_element())
    }

    /// One property: icon and name on the left (opens its menu), the value on the right (edits it).
    /// `muted`: a hidden property shown by «N propiedades más».
    fn render_prop_row(&self, i: usize, muted: bool, weak: &WeakEntity<Self>, tk: &Tokens) -> AnyElement {
        let p = &self.hdr.meta.props[i];
        let clock = crate::clock::Clock::now();
        let (this_year, _, _) = folio_store::queries::civil_from_days(clock.today());
        let open = |pop: HeaderPop| {
            let w = weak.clone();
            move |e: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                let at = point(e.position().x - px(8.), e.position().y + px(12.));
                w.update(cx, |p, cx| p.open_header_pop(pop.clone(), at, window, cx)).ok();
            }
        };
        let name: SharedString = if p.name.trim().is_empty() { tr!("editor-header-unnamed").into() } else { p.name.clone().into() };
        let name_el = stop_press(
            div()
                .id(("prop-name", i))
                .w(px(PROP_NAME_W))
                .flex_none()
                .h(px(PROP_ROW_H))
                .px(tk.space_1_5)
                .flex()
                .items_center()
                .gap(tk.space_2)
                .rounded(tk.radius_sm)
                .text_color(tk.text_faint)
                .cursor_pointer()
                .hover(|s| s.bg(tk.surface_hover).text_color(tk.text_secondary))
                .child(Icon::new(p.ty.icon()).size(tk.icon_sm).color(tk.text_faint))
                .child(div().min_w_0().truncate().child(name)),
        )
        .on_click(open(HeaderPop::Name(p.id.clone())));
        let shown = p.display(clock.offset_ms, this_year);
        let vacio = || div().text_color(tk.text_faint).child(tr!("editor-header-empty")).into_any_element();
        let value: AnyElement = match p.ty {
            PropType::Checkbox => {
                let (w, id) = (weak.clone(), p.id.clone());
                let on = p.checked();
                let bx = div()
                    .size(tk.icon_md)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(tk.radius_xs)
                    .border_1()
                    .border_color(if on { tk.accent } else { tk.border_strong })
                    .when(on, |d| d.bg(tk.accent))
                    .children(on.then(|| Icon::new(IconName::Check).size(tk.icon_xs).color(tk.on_accent)));
                stop_press(
                    div()
                        .id(("prop-value", i))
                        .flex_1()
                        .min_w_0()
                        .min_h(px(PROP_ROW_H))
                        .px(tk.space_1_5)
                        .flex()
                        .items_center()
                        .rounded(tk.radius_sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(tk.surface_hover))
                        .child(bx),
                )
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    w.update(cx, |p, cx| {
                        p.update_prop(
                            &id,
                            |pr| pr.value = if pr.checked() { Value::Null } else { Value::Bool(true) },
                            cx,
                        )
                    })
                    .ok();
                })
                .into_any_element()
            }
            _ => {
                let inner: AnyElement = match (&shown, p.ty) {
                    (None, _) => vacio(),
                    (Some(_), PropType::MultiSelect) => div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(tk.space_1)
                        .py(px(3.))
                        .children(p.values().into_iter().map(|v| {
                            crate::database::ui::chip(tk, &v, option_color(tk, &v))
                        }))
                        .into_any_element(),
                    (Some(s), PropType::Status) => StatusChip::new(SharedString::from(s.clone()))
                        .tone(status_tone(&p.options, s))
                        .into_any_element(),
                    (Some(s), PropType::Select) => crate::database::ui::chip(tk, s, option_color(tk, s)),
                    (Some(s), PropType::Url) => div()
                        .min_w_0()
                        .truncate()
                        .text_color(tk.accent_text)
                        .underline()
                        .child(SharedString::from(s.clone()))
                        .into_any_element(),
                    (Some(s), _) => div()
                        .min_w_0()
                        .truncate()
                        .text_color(tk.text)
                        .child(SharedString::from(s.clone()))
                        .into_any_element(),
                };
                let open_link = (p.ty == PropType::Url)
                    .then(|| p.value.as_str().map(str::to_string))
                    .flatten()
                    .map(|url| {
                        stop_press(
                            folio_ui::tap(("prop-open", i))
                                .flex_none()
                                .p(tk.space_0_5)
                                .rounded(tk.radius_xs)
                                .cursor_pointer()
                                .hover(|s| s.bg(tk.surface_raised_hover))
                                .child(Icon::new(IconName::ExternalLink).size(tk.icon_xs).color(tk.text_faint)),
                        )
                        .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-header-open-link")))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            crate::kinds::open_url(cx, &url)
                        })
                    });
                stop_press(
                    div()
                        .id(("prop-value", i))
                        .flex_1()
                        .min_w_0()
                        .min_h(px(PROP_ROW_H))
                        .px(tk.space_1_5)
                        .flex()
                        .items_center()
                        .gap(tk.space_1_5)
                        .rounded(tk.radius_sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(tk.surface_hover))
                        .child(div().min_w_0().flex_1().flex().items_center().child(inner))
                        .children(open_link),
                )
                .on_click(open(HeaderPop::Value(p.id.clone())))
                .into_any_element()
            }
        };
        let group: SharedString = format!("prop-row{i}").into();
        div()
            .id(("prop-row", i))
            .group(group)
            .flex()
            .items_start()
            .gap(tk.space_1)
            .mx(-tk.space_1_5)
            .rounded(tk.radius_sm)
            .when(muted, |d| d.opacity(0.72))
            .hover(|s| s.bg(tk.surface_hover.opacity(0.5)))
            .child(name_el)
            .child(value)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn full_width_rows_grow_to_the_list() {
        // reading width, half way, the whole list
        assert_eq!(row_max_width(800., None, 1400., 0.), 800.);
        assert_eq!(row_max_width(800., None, 1400., 0.5), 1100.);
        assert_eq!(row_max_width(800., None, 1400., 1.), 1400.);
        // a board starts wider and never shrinks below its width in a narrow list
        assert_eq!(row_max_width(800., Some(1240.), 1400., 0.), 1240.);
        assert_eq!(row_max_width(800., Some(1240.), 900., 1.), 1240.);
        // the spring may overshoot: clamped
        assert_eq!(row_max_width(800., None, 1400., 1.2), 1400.);
        // the column geometry agrees at full width: the whole list minus its padding
        let mut m = crate::heights::Metrics { content_max_width: FULL_WIDTH_MAX, ..test_metrics() };
        m.content_pad_x = 40.;
        let (left, w) = crate::page_ext::column_geometry(&m, 100., 1400.);
        assert_eq!((left, w), (140., 1320.));
    }

    fn test_metrics() -> crate::heights::Metrics {
        crate::heights::Metrics {
            body_size: 15.,
            body_line_height: 24.,
            small_size: 13.,
            code_size: 13.,
            title_size: 34.,
            title_line_height: 40.,
            heading_sizes: [26., 21., 17.],
            heading_line_height: 1.3,
            heading_top: [16., 12., 8.],
            indent_per_depth: 24.,
            block_gap: 2.,
            content_max_width: 760.,
            content_pad_x: 40.,
            header_fixed: 100.,
            header_emoji: 60.,
            todo_lead: 24.,
        }
    }

    #[test]
    fn status_tones_cycle_by_option_position() {
        let o: Vec<String> = ["Sin empezar", "En curso", "Hecho"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(status_tone(&o, "Sin empezar"), Tone::Neutral);
        assert_eq!(status_tone(&o, "En curso"), Tone::Info);
        assert_eq!(status_tone(&o, "Hecho"), Tone::Accent);
        assert_eq!(status_tone(&o, "otra"), Tone::Neutral);
    }

    #[test]
    fn section_height_follows_what_is_shown() {
        use crate::page_props::{Prop, Visibility};
        let prop = |id: &str, ty: PropType, value: serde_json::Value, visibility: Visibility| Prop {
            id: id.into(),
            name: id.into(),
            ty,
            value,
            options: vec![],
            visibility,
        };
        let mut m = HeaderMeta::default();
        // a bare page: no section at all
        assert_eq!(props_section_height(&m, false, 760.), 0.);
        m.props = vec![
            prop("a", PropType::Text, json!("x"), Visibility::Always),
            prop("b", PropType::Number, json!(1), Visibility::Hidden),
        ];
        let pad = PROPS_PAD_B + 1.;
        // one row, «1 propiedad más», «Añadir propiedad»
        assert_eq!(props_section_height(&m, false, 760.), 3. * PROP_ROW_H + pad);
        assert_eq!(props_section_height(&m, true, 760.), 4. * PROP_ROW_H + pad);
        m.props_collapsed = true;
        assert_eq!(props_section_height(&m, false, 760.), PROP_ROW_H + pad);
        m.props_collapsed = false;
        // only hidden: nothing until expanded
        m.props.remove(0);
        assert_eq!(props_section_height(&m, false, 760.), 0.);
        assert_eq!(props_section_height(&m, true, 760.), 3. * PROP_ROW_H + pad);
        // a multi-select with many options wraps in a narrow column
        let many: Vec<String> = (0..12).map(|i| format!("opción {i}")).collect();
        let ms = prop("m", PropType::MultiSelect, json!(many), Visibility::Always);
        assert_eq!(prop_row_height(&ms, 1000.), PROP_ROW_H);
        assert_eq!(prop_row_height(&ms, 300.), 4. * 24. + 6.);
        assert!(prop_row_height(&ms, 300.) > prop_row_height(&ms, 1000.));
        assert_eq!(prop_row_height(&prop("x", PropType::MultiSelect, json!(["a"]), Visibility::Always), 300.), PROP_ROW_H);
        assert_eq!(props_count(1), "1 propiedad");
        assert_eq!(props_count(3), "3 propiedades");
    }

    #[test]
    fn cover_presets_have_unique_ids() {
        let mut ids: Vec<&str> = cover_presets().iter().map(|(id, _)| *id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), cover_presets().len());
    }

    /// Test hook (does nothing unless `FOLIO_SEED_DIR` and `FOLIO_SEED_HEADER=1` are set): a notebook
    /// «Cabeceras» whose page «Plan de migración a Rust» has an icon, a cover, a description, properties
    /// of every type (a multi-select, one «Ocultar siempre», one «Ocultar si está vacía» and empty) and
    /// legacy `tags` (shown as «Etiquetas»); «Solo ocultas» has only hidden properties; «Plegada» has
    /// its section folded; and a bare page «Sin nada».
    #[test]
    fn seed_header_data_dir() {
        let Ok(dir) = std::env::var("FOLIO_SEED_DIR") else {
            return;
        };
        if std::env::var("FOLIO_SEED_HEADER").as_deref() != Ok("1") {
            return;
        }
        let info = crate::opener::create_notebook(
            std::path::Path::new(&dir),
            "Cabeceras",
            "leaf",
            None,
            false,
        )
        .unwrap()
        .info;
        let mut st = folio_store::Store::open(&info.db, crate::keys::opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        st.rename_page(&pid, "Plan de migración a Rust").unwrap();
        st.set_page_icon(&pid, Some("🚀")).unwrap();
        st.set_page_field(
            &pid,
            "description",
            Some(json!(
                "Rediseño, rendimiento y una experiencia con alma propia."
            )),
        )
        .unwrap();
        st.set_page_field(
            &pid,
            "cover",
            Some(json!({"kind": "color", "value": "colinas"})),
        )
        .unwrap();
        let day = folio_store::queries::days_from_civil(2026, 12, 20);
        st.set_page_field(
            &pid,
            "properties",
            Some(json!([
                {"id": "s", "name": "Estado", "type": "status", "value": "En curso", "options": folio_store::DEFAULT_STATUS},
                {"id": "d", "name": "Entrega", "type": "date", "value": day * 86_400_000},
                {"id": "m", "name": "Plataformas", "type": "multi_select", "value": ["Windows", "macOS", "Linux"], "options": ["Windows", "macOS", "Linux", "Web"]},
                {"id": "n", "name": "Puntos", "type": "number", "value": 8},
                {"id": "u", "name": "Repositorio", "type": "url", "value": "https://github.com/ejemplo/folio"},
                {"id": "c", "name": "Revisada", "type": "checkbox", "value": true},
                {"id": "e", "name": "Área", "type": "select", "value": "Producto", "options": ["Producto", "Ingeniería"]},
                {"id": "t", "name": "Responsable", "type": "text"},
                {"id": "h", "name": "Presupuesto", "type": "number", "value": 1200, "visibility": "hidden"},
                {"id": "v", "name": "Revisor", "type": "text", "visibility": "hideEmpty"}
            ])),
        )
        .unwrap();
        st.set_page_field(&pid, "tags", Some(json!(["producto", "rust", "diseño"])))
            .unwrap();
        let first = st
            .load_blocks(&pid)
            .unwrap()
            .into_iter()
            .next()
            .map(|b| b.id);
        let mut last: Option<String> = None;
        for (i, t) in [
            "Folio se reescribe en Rust: local, privado y ligero.",
            "Objetivos",
            "Segundo párrafo de prueba.",
        ]
        .iter()
        .enumerate()
        {
            let b = folio_core::Block {
                id: String::new(),
                kind: if i == 1 {
                    "h2".into()
                } else {
                    "paragraph".into()
                },
                text: (*t).into(),
                depth: 0,
                checked: None,
                extra: Default::default(),
            };
            last = Some(st.insert_block(&pid, last.as_deref(), None, &b).unwrap().id);
        }
        if let Some(f) = first {
            st.delete_block(&pid, &f).unwrap();
        }
        let only_hidden = st.create_page(None, "Solo ocultas").unwrap().id;
        st.set_page_field(
            &only_hidden,
            "properties",
            Some(json!([
                {"id": "a", "name": "Cliente", "type": "text", "value": "ACME", "visibility": "hidden"},
                {"id": "b", "name": "Prioridad", "type": "select", "visibility": "hideEmpty"}
            ])),
        )
        .unwrap();
        let folded = st.create_page(None, "Plegada").unwrap().id;
        st.set_page_field(
            &folded,
            "properties",
            Some(json!([
                {"id": "a", "name": "Estado", "type": "status", "value": "Hecho"},
                {"id": "b", "name": "Etiquetas", "type": "multi_select", "value": ["idea"]}
            ])),
        )
        .unwrap();
        st.set_page_field(&folded, "propsCollapsed", Some(json!(true))).unwrap();
        st.create_page(None, "Sin nada").unwrap();
        st.checkpoint().unwrap();
    }
}
