//! A PDF inside the page: its pages one after another, zoom, search, text that can be selected, and the marks people
//! left on it. The file is read, drawn and searched off the interface's thread (`folio-pdf`); here only what is seen is
//! kept as pictures.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use folio_i18n::{tr, tr_static};
use folio_pdf::{Doc, Mark, MarkKind, PageText, Problem, Rect};
use folio_ui::primitives::IconButton;
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{
    AppContext, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, RenderImage,
    ScrollHandle, SharedString, Styled, Subscription, Window, canvas, div, img, point, prelude::*, px,
};

use crate::field::{FieldEvent, TextField};
use crate::media_host::SeenEvent;

/// How tall it is in the page.
pub const BLOCK_H: f32 = 520.;
const GAP: f32 = 14.;
/// Pages kept drawn.
const KEEP: usize = 10;
const ZOOMS: Range<f32> = 0.5..4.;

enum State {
    Loading,
    Ready(Arc<Doc>),
    Failed(&'static str),
}

struct Drawn {
    page: usize,
    /// Pixels a point.
    scale: f32,
    image: Arc<RenderImage>,
}

struct Find {
    field: Entity<TextField>,
    _sub: Subscription,
    /// Page and boxes of each time.
    hits: Vec<(usize, Vec<Rect>)>,
    at: usize,
    busy: bool,
}

pub struct PdfView {
    name: SharedString,
    state: State,
    zoom: f32,
    /// Where each page starts and all of them end, in pixels at the zoom of now.
    tops: Vec<f32>,
    drawn: Vec<Drawn>,
    drawing: bool,
    broken: Vec<usize>,
    text: Option<Arc<Vec<PageText>>>,
    find: Option<Find>,
    marks: Arc<Vec<Mark>>,
    /// While the mouse selects: page and place it started at. What is selected.
    from: Option<(usize, (f32, f32))>,
    picked: Option<(usize, String, Vec<Rect>)>,
    scroll: ScrollHandle,
    /// The place of the pages in the window.
    area: Rc<Cell<Bounds<Pixels>>>,
    /// The width the measures were made for.
    width: f32,
    pub full: bool,
    pub root: Rc<Cell<Bounds<Pixels>>>,
    pub focus: FocusHandle,
}

impl EventEmitter<SeenEvent> for PdfView {}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PdfView {
    pub fn new(name: String, cx: &mut Context<Self>) -> Self {
        Self {
            name: name.into(),
            state: State::Loading,
            zoom: 1.,
            tops: Vec::new(),
            drawn: Vec::new(),
            drawing: false,
            broken: Vec::new(),
            text: None,
            find: None,
            marks: Default::default(),
            from: None,
            picked: None,
            scroll: ScrollHandle::new(),
            area: Default::default(),
            width: 0.,
            full: false,
            root: Default::default(),
            focus: cx.focus_handle(),
        }
    }

    /// The file has been read (or not: it says why).
    pub fn set_bytes(&mut self, bytes: Result<Vec<u8>, &'static str>, cx: &mut Context<Self>) {
        let bytes = match bytes {
            Ok(b) => b,
            Err(why) => {
                self.state = State::Failed(why);
                return cx.notify();
            }
        };
        let size = bytes.len();
        cx.spawn(async move |this, cx| {
            let doc = cx.background_spawn(async move { Doc::open(bytes).map(Arc::new) }).await;
            let marked = doc.as_ref().ok().cloned();
            let ok = this.update(cx, |v, cx| {
                v.state = match doc {
                    Ok(d) => State::Ready(d),
                    Err(e) => {
                        crate::diag::warn("pdf: could not open a file", &[("error", crate::diag::err(&e)), ("bytes", size.into())]);
                        State::Failed(if e == Problem::Locked { tr_static!("media-pdf-locked") } else { tr_static!("media-pdf-damaged") })
                    }
                };
                v.width = 0.;
                cx.notify();
            });
            let (Ok(()), Some(doc)) = (ok, marked) else { return };
            let marks = cx.background_spawn(async move { doc.marks() }).await;
            this.update(cx, |v, cx| {
                v.marks = Arc::new(marks);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            cx.notify();
        }
    }

    fn doc(&self) -> Option<&Arc<Doc>> {
        match &self.state {
            State::Ready(d) => Some(d),
            _ => None,
        }
    }

    /// The whole text, for who writes it in the page.
    pub fn whole_text(&self, cx: &mut Context<Self>) -> gpui::Task<Vec<String>> {
        let doc = self.doc().cloned();
        cx.background_spawn(async move { doc.map(|d| (0..d.len()).flat_map(|i| d.text(i).paragraphs()).collect()).unwrap_or_default() })
    }

    // -- measures

    fn scale(&self, doc: &Doc) -> f32 {
        // Every page at the same scale: the widest one fits.
        let widest = (0..doc.len()).map(|i| doc.size(i).0).fold(1., f32::max);
        (self.width - 2. * GAP).max(80.) / widest * self.zoom
    }

    fn measure(&mut self) {
        let Some(doc) = self.doc().cloned() else { return };
        let k = self.scale(&doc);
        let mut y = GAP;
        self.tops = (0..doc.len())
            .map(|i| {
                let top = y;
                y += doc.size(i).1 * k + GAP;
                top
            })
            .collect();
        self.tops.push(y);
    }

    /// Pages seen, and the one read now.
    fn seen(&self) -> (Range<usize>, usize) {
        let pages = self.tops.len().saturating_sub(1);
        let from = -f32::from(self.scroll.offset().y);
        let tall = f32::from(self.area.get().size.height).max(1.);
        let at = |y: f32| self.tops[..pages].partition_point(|t| *t <= y).saturating_sub(1);
        if pages == 0 { (0..0, 0) } else { (at(from)..(at(from + tall) + 1).min(pages), at(from + tall / 3.)) }
    }

    fn go(&mut self, page: usize, y: f32, cx: &mut Context<Self>) {
        let Some(top) = self.tops.get(page) else { return };
        let end = self.tops.last().copied().unwrap_or(0.) - f32::from(self.area.get().size.height);
        self.scroll.set_offset(point(self.scroll.offset().x, px(-(top - GAP + y).min(end).max(0.))));
        cx.notify();
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let Some(doc) = self.doc().cloned() else { return };
        let zoom = zoom.clamp(ZOOMS.start, ZOOMS.end);
        // What was on top stays on top.
        let (_, page) = self.seen();
        let into = (-f32::from(self.scroll.offset().y) - self.tops.get(page).copied().unwrap_or(0.)) / self.scale(&doc);
        self.zoom = zoom;
        self.measure();
        self.go(page, into * self.scale(&doc) + GAP, cx);
    }

    // -- drawing

    /// Draw the next page that is seen and has no picture, one at a time.
    fn draw_next(&mut self, dpr: f32, cx: &mut Context<Self>) {
        let Some(doc) = self.doc().cloned().filter(|_| !self.drawing) else { return };
        let scale = self.scale(&doc) * dpr;
        let (seen, now) = self.seen();
        let around = seen.start.saturating_sub(1)..(seen.end + 1).min(doc.len());
        let has = |i: usize| self.broken.contains(&i) || self.drawn.iter().any(|d| d.page == i && (d.scale / scale - 1.).abs() < 0.02);
        let next = std::iter::once(now).chain(seen).chain(around).find(|&i| i < doc.len() && !has(i));
        let Some(page) = next else { return };
        self.drawing = true;
        cx.spawn(async move |this, cx| {
            let made = cx.background_spawn(async move { doc.draw(page, scale).ok().and_then(picture) }).await;
            this.update(cx, |v, cx| {
                v.drawing = false;
                match made {
                    Some(image) => {
                        let old: Vec<Drawn> = v.drawn.extract_if(.., |d| d.page == page).collect();
                        v.drawn.push(Drawn { page, scale, image });
                        let extra = v.drawn.len().saturating_sub(KEEP);
                        let far = v.drawn.drain(..extra).collect::<Vec<_>>();
                        old.into_iter().chain(far).for_each(|d| cx.drop_image(d.image, None));
                    }
                    None => v.broken.push(page),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // -- text

    /// `then` once the text of every page has been read.
    fn with_text(&mut self, then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        if self.text.is_some() {
            return then(self, cx);
        }
        let Some(doc) = self.doc().cloned() else { return };
        cx.spawn(async move |this, cx| {
            let text: Vec<PageText> = cx.background_spawn(async move { (0..doc.len()).map(|i| doc.text(i)).collect() }).await;
            this.update(cx, |v, cx| {
                v.text = Some(Arc::new(text));
                then(v, cx);
            })
            .ok();
        })
        .detach();
    }

    fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            window.focus(&self.focus, cx);
            return cx.notify();
        }
        let field = cx.new(|cx| TextField::plain("pdf-find", tr_static!("media-pdf-find"), cx).compact());
        let sub = cx.subscribe_in(&field, window, |v, _, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Changed => v.search(cx),
            FieldEvent::Submit => v.next_hit(!window.modifiers().shift, cx),
            FieldEvent::Escape => v.toggle_find(window, cx),
        });
        field.update(cx, |f, cx| f.focus(window, cx));
        self.find = Some(Find { field, _sub: sub, hits: Vec::new(), at: 0, busy: false });
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        f.busy = true;
        cx.notify();
        self.with_text(
            |v, cx| {
                let now = v.seen().1;
                let (Some(f), Some(text)) = (&mut v.find, &v.text) else { return };
                let what = f.field.read(cx).value().to_string();
                f.hits = text.iter().enumerate().flat_map(|(i, t)| t.find(&what).into_iter().map(move |r| (i, r))).collect();
                f.at = f.hits.iter().position(|h| h.0 >= now).unwrap_or(0);
                f.busy = false;
                v.show_hit(cx);
            },
            cx,
        );
    }

    fn next_hit(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(f) = self.find.as_mut().filter(|f| !f.hits.is_empty()) else { return };
        let n = f.hits.len();
        f.at = (f.at + if forward { 1 } else { n - 1 }) % n;
        self.show_hit(cx);
    }

    fn show_hit(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(k) = self.doc().map(|d| self.scale(d)) else { return };
        let Some((page, y)) = self.find.as_ref().and_then(|f| f.hits.get(f.at)).map(|(p, r)| (*p, r.first().map_or(0., |r| r.y * k))) else { return };
        // Already seen: nothing moves.
        let top = self.tops.get(page).copied().unwrap_or(0.) + y + f32::from(self.scroll.offset().y);
        let tall = f32::from(self.area.get().size.height);
        if top < 10. || top > tall - 40. {
            self.go(page, (y - tall / 3.).max(0.), cx);
        }
    }

    // -- mouse

    /// The page under the mouse and where in it, in points.
    fn under(&self, at: Point<Pixels>) -> Option<(usize, (f32, f32))> {
        let doc = self.doc()?;
        let k = self.scale(doc);
        let area = self.area.get();
        let off = self.scroll.offset();
        let y = f32::from(at.y - area.origin.y - off.y);
        let page = self.tops[..self.tops.len().checked_sub(1)?].partition_point(|t| *t <= y).saturating_sub(1);
        let w = doc.size(page).0 * k;
        let x = f32::from(at.x - area.origin.x - off.x) - self.left(w);
        Some((page, (x / k, (y - self.tops[page]) / k)))
    }

    /// The left side of a page this wide.
    fn left(&self, w: f32) -> f32 {
        ((self.width - w) / 2.).max(GAP)
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        self.picked = None;
        // With a finger it moves the pages.
        self.from = if folio_ui::touch::active() { None } else { self.under(ev.position) };
        self.with_text(|_, _| {}, cx);
        cx.notify();
    }

    fn drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((page, a)) = self.from else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.from = None;
            return;
        }
        let (Some((at, b)), Some(doc), Some(text)) = (self.under(ev.position), self.doc(), &self.text) else { return };
        // Never out of the page it started in.
        let b = match at.cmp(&page) {
            std::cmp::Ordering::Equal => b,
            std::cmp::Ordering::Less => (0., 0.),
            std::cmp::Ordering::Greater => doc.size(page),
        };
        let (what, boxes) = text.get(page).map(|t| t.between(a, b)).unwrap_or_default();
        self.picked = (!what.is_empty()).then_some((page, what, boxes));
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let tall = f32::from(self.area.get().size.height);
        let step = |v: &mut Self, by: f32, cx: &mut Context<Self>| v.go(0, -f32::from(v.scroll.offset().y) + by, cx);
        let now = self.seen().1;
        match k.key.as_str() {
            "c" if k.modifiers.secondary(cx) => match &self.picked {
                Some((_, what, _)) => cx.write_to_clipboard(ClipboardItem::new_string(what.trim().into())),
                None => return,
            },
            "f" if k.modifiers.secondary(cx) => {
                if self.find.is_none() {
                    self.toggle_find(window, cx);
                }
            }
            _ if k.modifiers.modified() => return,
            "escape" if self.find.is_some() => self.toggle_find(window, cx),
            "escape" if self.full => cx.emit(SeenEvent::Full(false)),
            "down" => step(self, 60., cx),
            "up" => step(self, -60., cx),
            "pagedown" | "space" => step(self, tall * 0.9, cx),
            "pageup" => step(self, -tall * 0.9, cx),
            "right" => self.go(now + 1, 0., cx),
            "left" => self.go(now.saturating_sub(1), 0., cx),
            "home" => self.go(0, 0., cx),
            "end" => self.go(self.tops.len().saturating_sub(2), 0., cx),
            "+" | "=" => self.set_zoom(self.zoom * 1.25, cx),
            "-" => self.set_zoom(self.zoom / 1.25, cx),
            "0" => self.set_zoom(1., cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // -- looks

    fn head(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages = self.doc().map_or(0, |d| d.len());
        let now = self.seen().1;
        let small = |s: String| div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(s));
        let narrow = self.width < 460.;
        div()
            .flex_none()
            .h(t.toolbar_height)
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_1)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(Icon::new(IconName::FileText).size(t.icon_md).color(t.text_faint))
            .child(div().id("pdf-name").flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_strong).child(self.name.clone()).tooltip(folio_ui::primitives::Tooltip::text(self.name.clone())))
            .when(pages > 0, |d| {
                d.when(!narrow, |d| d.child(IconButton::new("pdf-prev", IconName::ChevronLeft).sm().disabled(now == 0).tooltip(tr_static!("media-pdf-prev")).on_click(cx.listener(move |v, _, _, cx| v.go(now.saturating_sub(1), 0., cx)))))
                    .child(small(tr!("media-pdf-page-of", page = now + 1, pages = pages)))
                    .when(!narrow, |d| d.child(IconButton::new("pdf-next", IconName::ChevronRight).sm().disabled(now + 1 >= pages).tooltip(tr_static!("media-pdf-next")).on_click(cx.listener(move |v, _, _, cx| v.go(now + 1, 0., cx)))))
                    .child(IconButton::new("pdf-out", IconName::Minus).sm().disabled(self.zoom <= ZOOMS.start).tooltip(tr_static!("media-pdf-zoom-out")).on_click(cx.listener(|v, _, _, cx| v.set_zoom(v.zoom / 1.25, cx))))
                    .when(!narrow, |d| d.child(small(format!("{} %", (self.zoom * 100.).round()))))
                    .child(IconButton::new("pdf-in", IconName::Plus).sm().disabled(self.zoom >= ZOOMS.end).tooltip(tr_static!("media-pdf-zoom-in")).on_click(cx.listener(|v, _, _, cx| v.set_zoom(v.zoom * 1.25, cx))))
                    .child(IconButton::new("pdf-search", IconName::Search).sm().selected(self.find.is_some()).tooltip(tr_static!("media-pdf-find")).on_click(cx.listener(|v, _, window, cx| v.toggle_find(window, cx))))
                    .child(
                        IconButton::new("pdf-full", if self.full { IconName::Minimize2 } else { IconName::Maximize2 })
                            .sm()
                            .tooltip(if self.full { tr_static!("views-canvas-back-to-page") } else { tr_static!("views-canvas-fullscreen") })
                            .on_click(cx.listener(|v, _, _, cx| cx.emit(SeenEvent::Full(!v.full)))),
                    )
            })
            .when(!self.full, |d| d.child(IconButton::new("pdf-more", IconName::Ellipsis).sm().tooltip(tr_static!("common-more")).on_click(cx.listener(|_, ev: &gpui::ClickEvent, _, cx| cx.emit(SeenEvent::Menu(ev.position()))))))
    }

    fn find_bar(&self, f: &Find, t: &Tokens, cx: &mut Context<Self>) -> gpui::AnyElement {
        let typed = !f.field.read(cx).value().trim().is_empty();
        let said = match f.hits.len() {
            _ if !typed || f.busy => String::new(),
            0 => tr!("media-pdf-none"),
            n => tr!("media-pdf-hit-of", hit = f.at + 1, hits = n),
        };
        let none = f.hits.is_empty();
        folio_ui::motion::slide_in(
            div()
                .flex_none()
                .px(t.space_3)
                .py(t.space_1)
                .flex()
                .items_center()
                .gap(t.space_1)
                .border_b_1()
                .border_color(t.border_subtle)
                .child(div().flex_1().min_w_0().child(f.field.clone()))
                .child(div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(said)))
                .child(IconButton::new("pdf-hit-prev", IconName::ChevronUp).sm().disabled(none).tooltip(tr_static!("media-pdf-hit-prev")).on_click(cx.listener(|v, _, _, cx| v.next_hit(false, cx))))
                .child(IconButton::new("pdf-hit-next", IconName::ChevronDown).sm().disabled(none).tooltip(tr_static!("media-pdf-hit-next")).on_click(cx.listener(|v, _, _, cx| v.next_hit(true, cx)))),
            "pdf-find-bar",
            t,
            folio_ui::motion::Edge::Top,
            px(4.),
            t.motion_base,
        )
        .into_any_element()
    }

    fn pages(&self, doc: &Doc, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let k = self.scale(doc);
        let (seen, _) = self.seen();
        let wide = (0..doc.len()).map(|i| doc.size(i).0 * k).fold(0., f32::max) + 2. * GAP;
        let boxes = |list: &[Rect], color: gpui::Hsla| {
            list.iter().map(|r| div().absolute().left(px(r.x * k)).top(px(r.y * k)).w(px(r.w * k)).h(px(r.h * k)).rounded(px(2.)).bg(color).into_any_element()).collect::<Vec<_>>()
        };
        let sheets: Vec<_> = seen
            .map(|i| {
                let (w, h) = doc.size(i);
                let image = self.drawn.iter().find(|d| d.page == i).map(|d| d.image.clone());
                let hits = self.find.iter().flat_map(|f| f.hits.iter().enumerate().filter(|(_, h)| h.0 == i).flat_map(|(n, h)| boxes(&h.1, if n == f.at { t.accent.opacity(0.5) } else { t.warning.opacity(0.35) })).collect::<Vec<_>>());
                let picked = self.picked.iter().filter(|p| p.0 == i).flat_map(|p| boxes(&p.2, t.info.opacity(0.35)));
                div()
                    .absolute()
                    .left(px(self.left(w * k)))
                    .top(px(self.tops[i]))
                    .w(px(w * k))
                    .h(px(h * k))
                    .bg(gpui::white())
                    .shadow_sm()
                    .children(image.map(|im| img(im).size_full()))
                    .when(self.broken.contains(&i), |d| d.flex().items_center().justify_center().text_size(t.text_sm).text_color(gpui::black().opacity(0.6)).child(tr_static!("media-pdf-page-broken")))
                    .children(hits)
                    .children(picked)
            })
            .collect();
        let area = self.area.clone();
        let me = cx.entity().downgrade();
        let known = self.width;
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .bg(t.surface_sunken)
            .child(
                canvas(
                    move |b, _, cx| {
                        area.set(b);
                        if (f32::from(b.size.width) - known).abs() > 0.5 {
                            let me = me.clone();
                            cx.defer(move |cx| {
                                me.update(cx, |v, cx| {
                                    let at = v.seen().1;
                                    let first = v.width == 0.;
                                    v.width = f32::from(b.size.width);
                                    v.measure();
                                    if !first {
                                        v.go(at, 0., cx);
                                    }
                                    cx.notify();
                                })
                                .ok();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(self.width > 0., |d| {
                d.child(
                    div()
                        .id("pdf-pages")
                        .size_full()
                        .overflow_scroll()
                        .track_scroll(&self.scroll)
                        .cursor_text()
                        .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
                        .on_mouse_move(cx.listener(|v, ev, _, cx| v.drag(ev, cx)))
                        .on_mouse_up(MouseButton::Left, cx.listener(|v, _: &MouseUpEvent, _, _| v.from = None))
                        .child(div().relative().w(px(wide.max(self.width))).h(px(self.tops.last().copied().unwrap_or(0.))).children(sheets)),
                )
            })
    }

    /// «6 subrayados y 2 notas» and the button that brings them.
    fn foot(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let notes = self.marks.iter().filter(|m| m.kind == MarkKind::Note).count();
        let marks = self.marks.len() - notes;
        let said = match (marks, notes) {
            (0, 0) => return None,
            (_, 0) => tr!("media-pdf-marks", marks = marks),
            (0, _) => tr!("media-pdf-notes", notes = notes),
            _ => tr!("media-pdf-marks-notes", marks = marks, notes = notes),
        };
        Some(
            folio_ui::motion::fade_in(
            div()
                .flex_none()
                .px(t.space_3)
                .py(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_2)
                .border_t_1()
                .border_color(t.border_subtle)
                .child(Icon::new(IconName::Highlighter).size(t.icon_sm).color(t.text_faint))
                .child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_secondary).child(SharedString::from(said)))
                .child(folio_ui::primitives::Button::new("pdf-bring", tr_static!("media-pdf-bring")).sm().on_click(cx.listener(|v, _, _, cx| cx.emit(SeenEvent::Bring(v.marks.clone()))))),
            "pdf-foot",
            t,
        )
        .into_any_element())
    }
}

/// What `folio-pdf` drew, as GPUI wants it.
fn picture(p: folio_pdf::Picture) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(p.width, p.height, p.bgra)?;
    Some(Arc::new(RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1))))
}

impl Render for PdfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.width > 0. {
            self.draw_next(window.scale_factor(), cx);
        }
        let body = match &self.state {
            State::Ready(doc) => {
                let doc = doc.clone();
                self.pages(&doc, &t, cx).into_any_element()
            }
            State::Loading => div().flex_1().flex().items_center().justify_center().text_size(t.text_sm).text_color(t.text_faint).child(tr_static!("media-pdf-opening")).into_any_element(),
            State::Failed(why) => div().flex_1().flex().items_center().justify_center().text_size(t.text_sm).text_color(t.text_muted).child(*why).into_any_element(),
        };
        let root = self.root.clone();
        let full = self.full;
        div()
            .id("pdf")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.surface)
            .map(|d| if full { d.h_full() } else { d.h(px(if matches!(self.state, State::Failed(_)) { 120. } else { BLOCK_H })).my(px(4.)).rounded(t.radius_lg).border_1().border_color(t.border) })
            .child(canvas(move |b, _, _| if !full { root.set(b) }, |_, _, _, _| {}).absolute().size_full())
            .child(self.head(&t, cx))
            .children(self.find.as_ref().map(|f| self.find_bar(f, &t, cx)))
            .child(body)
            .children(self.foot(&t, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}
