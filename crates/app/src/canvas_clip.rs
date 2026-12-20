//! Copy, cut and paste on the canvas editor (Ctrl+C / Ctrl+X / Ctrl+V, the selection bar and the
//! right-click menu), within a canvas and between canvases, also of other pages.
//!
//! The clipboard gets the clip's plain text (it reads well when pasted outside Folio) with the
//! clip itself as the entry's metadata (`folio_core::canvas::clip`, JSON with a mark of its own).
//! Not every system keeps that metadata, so Folio also remembers the last clip it wrote next to
//! that text: a paste whose clipboard text is still that text gets the clip back. Any other text
//! becomes a note; a picture becomes an image node. In debug builds `FOLIO_TEST_NO_CLIPBOARD`
//! keeps the system clipboard out of it (the clip stays inside Folio).

use folio_i18n::tr;
use folio_core::canvas::{self as cv, CanvasData, Node, NodeType, clip};
use gpui::{App, ClipboardEntry, ClipboardItem, Context, Global, Window};

use crate::canvas_view::{CanvasEvent, CanvasView, NOTE_COLOR};

/// The last clip copied in this Folio, with the text that went to the clipboard.
struct LastClip {
    text: String,
    clip: CanvasData,
}

impl Global for LastClip {}

fn no_clipboard() -> bool {
    cfg!(debug_assertions) && std::env::var_os("FOLIO_TEST_NO_CLIPBOARD").is_some()
}

fn normalise(s: &str) -> String {
    s.replace("\r\n", "\n").trim_end().to_string()
}

/// What a paste brings.
#[derive(Debug)]
pub(crate) enum Incoming {
    Clip(CanvasData),
    Text(String),
    Image(gpui::Image),
    Nothing,
}

/// Read what a paste would bring (the clip Folio wrote, other text, a picture).
pub(crate) fn read(cx: &mut App) -> Incoming {
    let last = cx.try_global::<LastClip>().map(|l| (l.text.clone(), l.clip.clone()));
    if no_clipboard() {
        return last.map(|l| Incoming::Clip(l.1)).unwrap_or(Incoming::Nothing);
    }
    let Some(item) = crate::selection::port(cx).read(cx) else {
        return Incoming::Nothing;
    };
    from_item(&item, last)
}

/// [`read`] for one clipboard item (pure, tested).
pub(crate) fn from_item(item: &ClipboardItem, last: Option<(String, CanvasData)>) -> Incoming {
    for e in item.entries() {
        if let ClipboardEntry::String(s) = e
            && let Some(c) = s.metadata.as_deref().and_then(clip::decode)
        {
            return Incoming::Clip(c);
        }
    }
    if let Some(text) = item.text() {
        if let Some((t, c)) = last
            && t == normalise(&text)
        {
            return Incoming::Clip(c);
        }
        // The clip's JSON pasted back as text (from a file, a chat…).
        if let Some(c) = clip::decode(&text) {
            return Incoming::Clip(c);
        }
        if !text.trim().is_empty() {
            return Incoming::Text(text);
        }
    }
    for e in item.entries() {
        if let ClipboardEntry::Image(img) = e {
            return Incoming::Image(img.clone());
        }
    }
    Incoming::Nothing
}

impl CanvasView {
    /// Is there something selected to copy?
    pub(crate) fn can_copy(&self) -> bool {
        !self.sel.is_empty() || !self.sel_strokes.is_empty()
    }

    /// Copy the selection (nodes, what their frames hold, connectors between them, strokes).
    pub(crate) fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.doc.copy(&self.sel, &self.sel_strokes) else { return false };
        let text = normalise(&clip::plain_text(&c));
        if !no_clipboard() {
            let item = ClipboardItem::new_string_with_metadata(text.clone(), clip::encode(&c));
            crate::selection::port(cx).write(item, cx);
        }
        let n = c.nodes.len() + c.strokes.len();
        cx.set_global(LastClip { text, clip: c });
        self.paste_count = 0;
        self.flash(tr!("views-canvas-flash-copied", count = n), cx);
        true
    }

    /// Cut: copy, then delete what was copied (one undo step).
    pub(crate) fn cut_selection(&mut self, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let locked = self.sel.iter().any(|id| self.doc.data.node(id).is_some_and(|n| n.locked));
        if !self.copy_selection(cx) {
            return;
        }
        let nodes = self.sel.clone();
        let strokes = self.sel_strokes.clone();
        if self.doc.delete_all(&nodes, &[], &strokes) {
            self.select(Vec::new(), cx);
            self.prune_selection();
            self.changed(cx);
            self.flash(if locked { folio_i18n::tr_static!("views-canvas-flash-cut-locked") } else { folio_i18n::tr_static!("views-canvas-flash-cut") }, cx);
        }
    }

    /// Paste. `at`: the canvas point to centre it on (the pointer or where the menu was opened);
    /// without it, a clip lands a step away from the last copy (when that is in view) or in the
    /// middle of the view.
    pub(crate) fn paste(&mut self, at: Option<(f64, f64)>, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        self.commit_edit(cx);
        let at = at.or_else(|| self.pointer.map(|s| self.cam.to_canvas(s)));
        match read(cx) {
            Incoming::Clip(c) => self.paste_clip(&c, at, cx),
            Incoming::Text(t) => self.paste_text(&t, at, window, cx),
            Incoming::Image(img) => {
                let p = at.unwrap_or_else(|| self.view_center());
                cx.emit(CanvasEvent::PasteImage { bytes: img.bytes().to_vec(), at: p });
            }
            Incoming::Nothing => self.flash(folio_i18n::tr_static!("views-canvas-flash-nothing-paste"), cx),
        }
    }

    pub(crate) fn view_center(&self) -> (f64, f64) {
        let b = self.bounds.get();
        self.cam.to_canvas((f32::from(b.size.width) as f64 / 2., f32::from(b.size.height) as f64 / 2.))
    }

    fn paste_clip(&mut self, c: &CanvasData, at: Option<(f64, f64)>, cx: &mut Context<Self>) {
        let Some(b) = clip::bounds(c) else { return };
        let b0 = self.bounds.get();
        let view = self.cam.visible(f32::from(b0.size.width) as f64, f32::from(b0.size.height) as f64);
        let delta = match at {
            Some(p) => {
                let d = (p.0 - b.center().0, p.1 - b.center().1);
                let moved = cv::Rect::new(b.x + d.0, b.y + d.1, b.w, b.h);
                let n = nudge_inside(&moved, &view, CONTROLS / self.cam.scale);
                (d.0 + n.0, d.1 + n.1)
            }
            None if view.intersects(&b) => {
                self.paste_count += 1;
                let k = clip::PASTE_STEP * self.paste_count as f64;
                (k, k)
            }
            None => {
                let p = self.view_center();
                (p.0 - b.center().0, p.1 - b.center().1)
            }
        };
        let (nodes, strokes) = self.doc.paste(c, delta);
        if nodes.is_empty() && strokes.is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        for id in &nodes {
            self.born.insert(id.clone(), now);
        }
        self.tool = crate::canvas_view::Tool::Select;
        self.select(nodes.clone(), cx);
        self.sel_strokes = strokes;
        self.changed(cx);
        // Pictures pasted from another page: their attachments are this block's too now.
        let urls: Vec<String> = c.nodes.iter().filter(|n| n.ty == NodeType::Image).filter_map(|n| n.image_url.clone()).filter(|u| !u.is_empty()).collect();
        if !urls.is_empty() {
            cx.emit(CanvasEvent::UsesImages(urls));
        }
        let n = nodes.len() + self.sel_strokes.len();
        self.flash(tr!("views-canvas-flash-pasted", count = n), cx);
        self.reveal_selection(cx);
    }

    /// Text from outside: a note with it (long text gets a taller note).
    fn paste_text(&mut self, text: &str, at: Option<(f64, f64)>, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.replace("\r\n", "\n");
        let text = text.trim_matches('\n').trim_end();
        let p = at.unwrap_or_else(|| self.view_center());
        let (w, h) = note_size(text);
        let mut n = Node::new(cv::new_id(), NodeType::Text);
        n.width = w;
        n.height = h;
        let b0 = self.bounds.get();
        let view = self.cam.visible(f32::from(b0.size.width) as f64, f32::from(b0.size.height) as f64);
        let r = cv::Rect::new(p.0 - w / 2., p.1 - h / 2., w, h);
        let k = nudge_inside(&r, &view, CONTROLS / self.cam.scale);
        n.x = r.x + k.0;
        n.y = r.y + k.1;
        n.text = text.to_string();
        n.color = Some(NOTE_COLOR.into());
        let id = self.doc.add_node(n);
        self.born.insert(id.clone(), std::time::Instant::now());
        self.select(vec![id], cx);
        self.changed(cx);
        self.flash(folio_i18n::tr_static!("views-canvas-flash-text-pasted"), cx);
        let _ = window;
        self.reveal_selection(cx);
    }

    /// Keep what was just pasted in view.
    fn reveal_selection(&mut self, cx: &mut Context<Self>) {
        let b0 = self.bounds.get();
        let (w, h) = (f32::from(b0.size.width) as f64, f32::from(b0.size.height) as f64);
        let mut r = self.doc.bounds_of(&self.sel);
        if let Some(s) = self.doc.stroke_bounds_of(&self.sel_strokes) {
            r = Some(r.map_or(s, |r| r.union(&s)));
        }
        if let Some(b) = r
            && !self.cam.visible(w, h).contains_rect(&b)
        {
            self.animate_to(cv::Camera::fit(&b, w, h, 80., self.cam.scale.max(0.5)), cx);
        }
    }
}

/// Room kept clear at the view's edges (tool bar, zoom bar, notices), in screen points.
const CONTROLS: f64 = 72.;

/// How far to move `r` so it sits inside `view` shrunk by `margin` (canvas units). When it
/// cannot fit, its top-left corner wins. Something pasted at the pointer near an edge would
/// otherwise land under the tool or zoom bars.
pub(crate) fn nudge_inside(r: &cv::Rect, view: &cv::Rect, margin: f64) -> (f64, f64) {
    let inner = view.inflate(-margin);
    let axis = |lo: f64, len: f64, ilo: f64, ilen: f64| {
        if ilen <= 0. {
            0.
        } else if lo + len > ilo + ilen {
            (ilo + ilen - len).max(ilo) - lo
        } else if lo < ilo {
            ilo - lo
        } else {
            0.
        }
    };
    (axis(r.x, r.w, inner.x, inner.w), axis(r.y, r.h, inner.y, inner.h))
}

/// Size of a note for pasted text: 240 wide (wider for long lines), tall enough for its lines.
pub(crate) fn note_size(text: &str) -> (f64, f64) {
    let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
    let w = (longest * cv::svg::FONT * 0.55 + 2. * cv::svg::PAD).clamp(200., 420.);
    let lines = cv::svg::wrap(text, w - 2. * cv::svg::PAD, cv::svg::FONT).len().max(1) as f64;
    let h = (lines * cv::svg::LINE + 2. * cv::svg::PAD + 6.).clamp(60., 600.);
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::ClipboardString;

    fn sample() -> CanvasData {
        let mut d = CanvasData::default();
        let mut n = Node::new("a", NodeType::Text);
        n.text = "Idea".into();
        d.nodes.push(n);
        d
    }

    #[test]
    fn metadata_wins_then_the_remembered_clip_then_text() {
        let c = sample();
        let with_meta = ClipboardItem { entries: vec![ClipboardEntry::String(ClipboardString { text: "Idea".into(), metadata: Some(clip::encode(&c)) })] };
        assert!(matches!(from_item(&with_meta, None), Incoming::Clip(d) if d == c));
        // The system dropped the metadata: the text is still what Folio wrote.
        let plain = ClipboardItem::new_string("Idea\r\n".into());
        assert!(matches!(from_item(&plain, Some(("Idea".into(), c.clone()))), Incoming::Clip(_)));
        // Someone else's text.
        assert!(matches!(from_item(&ClipboardItem::new_string("Otra cosa".into()), Some(("Idea".into(), c.clone()))), Incoming::Text(t) if t == "Otra cosa"));
        // The clip's JSON as plain text.
        assert!(matches!(from_item(&ClipboardItem::new_string(clip::encode(&c)), None), Incoming::Clip(_)));
        assert!(matches!(from_item(&ClipboardItem::new_string("  ".into()), None), Incoming::Nothing));
    }

    #[test]
    fn pastes_near_an_edge_are_pulled_in() {
        let view = cv::Rect::new(0., 0., 1000., 800.);
        assert_eq!(nudge_inside(&cv::Rect::new(400., 300., 100., 50.), &view, 72.), (0., 0.));
        assert_eq!(nudge_inside(&cv::Rect::new(900., 770., 100., 50.), &view, 72.), (-72., -92.));
        assert_eq!(nudge_inside(&cv::Rect::new(-50., 10., 100., 50.), &view, 72.), (122., 62.));
        // Too big to fit: its top-left corner goes to the inner corner.
        assert_eq!(nudge_inside(&cv::Rect::new(500., 500., 2000., 50.), &view, 72.), (-428., 0.));
    }

    #[test]
    fn pasted_text_gets_a_note_that_fits() {
        let (w, h) = note_size("hola");
        assert_eq!(w, 200.);
        assert!(h >= 60.);
        let long = "una línea bastante larga que no cabe en una nota de doscientos puntos de ancho ni de lejos";
        let (w2, h2) = note_size(&format!("{long}\n{long}\n{long}"));
        assert!(w2 > 200. && w2 <= 420.);
        assert!(h2 > h);
    }
}

impl CanvasView {
    /// The right-click menu: cut, copy, paste, duplicate, order, select all, delete.
    pub(crate) fn render_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use folio_ui::IconName;
        use folio_ui::overlays::{Menu, MenuItem, MenuSeparator};
        use gpui::{InteractiveElement, IntoElement, ParentElement, Styled, div, px};
        if self.popup != Some(crate::canvas_view::Popup::Menu) || self.read_only() {
            return None;
        }
        let (mx, my) = self.menu_at?;
        let me = cx.entity().downgrade();
        let act = move |f: fn(&mut CanvasView, &mut Window, &mut Context<CanvasView>)| {
            let me = me.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                me.update(cx, |v, cx| {
                    v.popup = None;
                    // The menu took the keyboard: give it back so Ctrl+Z and Esc reach the canvas.
                    window.focus(&v.focus, cx);
                    f(v, window, cx);
                    cx.notify();
                })
                .ok();
            }
        };
        let sc = crate::wording::shortcut;
        let some = self.can_copy();
        let nodes = !self.sel.is_empty();
        let mut menu = Menu::new().width(px(230.));
        if some {
            menu = menu
                .entry(MenuItem::new("Cortar").id("cvm-cut").shortcut(sc("Mod+X")).on_click(act(|v, _, cx| v.cut_selection(cx))))
                .entry(MenuItem::new("Copiar").id("cvm-copy").icon(IconName::Copy).shortcut(sc("Mod+C")).on_click(act(|v, _, cx| {
                    v.copy_selection(cx);
                })));
        }
        menu = menu.entry(MenuItem::new("Pegar aquí").id("cvm-paste").shortcut(sc("Mod+V")).on_click(act(|v, window, cx| {
            let at = v.menu_at.map(|s| v.cam.to_canvas(s));
            v.paste(at, window, cx);
        })));
        if some {
            menu = menu.entry(MenuItem::new("Duplicar").id("cvm-dup").shortcut(sc("Mod+D")).on_click(act(|v, _, cx| v.duplicate_selection(cx))));
        }
        if nodes {
            menu = menu
                .entry(MenuSeparator)
                .entry(MenuItem::new("Traer al frente").id("cvm-front").icon(IconName::ArrowUp).shortcut(sc("Mod+]")).on_click(act(|v, _, cx| v.reorder_selection(true, cx))))
                .entry(MenuItem::new("Enviar al fondo").id("cvm-back").icon(IconName::ArrowDown).shortcut(sc("Mod+[")).on_click(act(|v, _, cx| v.reorder_selection(false, cx))));
        }
        menu = menu.entry(MenuSeparator).entry(MenuItem::new("Seleccionar todo").id("cvm-all").shortcut(sc("Mod+A")).on_click(act(|v, _, cx| {
            let all = v.doc.data.nodes.iter().filter(|n| n.visible).map(|n| n.id.clone()).collect();
            v.select(all, cx);
            v.sel_strokes = v.doc.data.strokes.iter().map(|s| s.id.clone()).collect();
        })));
        if some || self.sel_edge.is_some() {
            menu = menu.entry(MenuItem::new("Eliminar").id("cvm-del").icon(IconName::Trash2).shortcut("Supr").danger(true).on_click(act(|v, _, cx| v.delete_selection(cx))));
        }
        // Inside the view, whatever corner it was opened in.
        let b = self.bounds.get();
        let (w, h) = (f32::from(b.size.width) as f64, f32::from(b.size.height) as f64);
        let rows = 3 + usize::from(some) * 3 + usize::from(nodes) * 2 + usize::from(some || self.sel_edge.is_some());
        let mh = rows as f64 * 32. + 24.;
        let x = mx.min(w - 240.).max(4.);
        let y = if my + mh > h { (my - mh).max(4.) } else { my };
        let el = div()
            .absolute()
            .left(px(x as f32))
            .top(px(y as f32))
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(folio_ui::motion::pop_in(div().child(menu), gpui::SharedString::from(format!("cv-menu-{}", self.popup_epoch)), folio_ui::tokens(cx)));
        Some(el.into_any_element())
    }
}
