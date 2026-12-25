//! «Crear una imagen» in the page (mockup `crates/ui/mockup/quill-voz/`), on the empty line itself: what to draw, whether the
//! page is told, and the picture with «Quedármela», «Otra» and «Quitar». Until it is kept, the page is as it was.

use std::sync::Arc;

use folio_cloud_proto::ink::DrawShape;
use folio_i18n::{tr, tr_static};
use folio_llm::{CancelToken, ErrorKind};
use folio_quill::pictures::{self, Made};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, MouseButton, ObjectFit, SharedString, Subscription, WeakEntity, Window, div, px};
use serde_json::Value;

use crate::attach::{self, Incoming};
use crate::field::{FieldEvent, TextField};
use crate::model::Kind;
use crate::page::PageView;
use crate::page_quill::{MARK, MARK_AT, MARK_MODEL, page_text, wall_ms};
use crate::quill::draw::{self, DrawThen};
use crate::quill::inline_view as iv;

enum State {
    Asking,
    Drawing,
    Done { made: Arc<Made>, image: Arc<gpui::Image>, ratio: f32 },
    Failed(ErrorKind, String),
}

/// The line where a picture is being asked for.
pub struct PageDraw {
    uid: u64,
    field: Entity<TextField>,
    use_page: bool,
    what: String,
    state: State,
    stop: CancelToken,
    epoch: usize,
    _sub: Subscription,
    /// Waiting for the permission.
    waiting: Option<Subscription>,
}

impl PageDraw {
    pub fn uid(&self) -> u64 {
        self.uid
    }
}

impl PageView {
    pub(crate) fn draw_open(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.draw_close(false, window, cx);
        let ph = tr!("quillui-draw-what");
        let field = cx.new(|cx| TextField::plain("page-draw", &ph, cx).icon(IconName::Image).max_chars(2000));
        let sub = cx.subscribe_in(&field, window, |this, _, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Changed => cx.notify(),
            FieldEvent::Submit => this.draw_start(window, cx),
            FieldEvent::Escape => this.draw_close(true, window, cx),
        });
        self.close_slash(cx);
        if self.editing.is_some() {
            self.end_editing(None, cx);
        }
        field.update(cx, |f, cx| f.focus(window, cx));
        self.quill.draw = Some(PageDraw { uid, field, use_page: false, what: String::new(), state: State::Asking, stop: CancelToken::new(), epoch: 0, _sub: sub, waiting: None });
        self.remeasure_uid(uid);
        cx.notify();
    }

    /// The line is as it was. `back`: and written in again.
    pub(crate) fn draw_close(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.draw_drop() else { return };
        if back && self.doc.index_of(uid).is_some() {
            self.start_editing(uid, 0..0, false, false, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn draw_drop(&mut self) -> Option<u64> {
        let d = self.quill.draw.take()?;
        d.stop.cancel();
        self.remeasure_uid(d.uid);
        Some(d.uid)
    }

    fn draw_set(&mut self, state: State, cx: &mut Context<Self>) {
        let Some(d) = self.quill.draw.as_mut() else { return };
        d.state = state;
        d.epoch += 1;
        let uid = d.uid;
        self.remeasure_uid(uid);
        cx.notify();
    }

    /// «Crear», «Otra» and «Reintentar».
    fn draw_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.quill.draw.as_mut() else { return };
        if matches!(d.state, State::Drawing) {
            return;
        }
        let typed = d.field.read(cx).value().trim().to_string();
        if !typed.is_empty() {
            d.what = typed;
        }
        if d.what.is_empty() {
            return;
        }
        d.waiting = None;
        let (what, use_page, uid) = (d.what.clone(), d.use_page, d.uid);
        let Some(hub) = iv::hub(cx) else { return };
        let Some(by) = hub.read(cx).painter() else {
            return self.draw_set(State::Failed(ErrorKind::ModelNotFound, tr!("quillui-draw-nobody")), cx);
        };
        if !hub.update(cx, |h, cx| h.may_draw(&by, DrawThen::Page, cx)) {
            // It goes on by itself once it is allowed; if it is not, the line waits with what was written.
            let sub = cx.observe_in(&hub, window, |this, hub, window, cx| {
                if hub.read(cx).consent_open() || this.quill.draw.as_ref().is_none_or(|d| d.waiting.is_none()) {
                    return;
                }
                if let Some(d) = this.quill.draw.as_mut() {
                    d.waiting = None;
                }
                if hub.read(cx).drawing_allowed() {
                    this.draw_start(window, cx);
                }
            });
            if let Some(d) = self.quill.draw.as_mut() {
                d.waiting = Some(sub);
            }
            return;
        }
        let asked = match use_page {
            true => pictures::with_page(&what, &format!("{}\n{}", self.title, page_text(&self.doc.blocks, self.doc.index_of(uid), None, 4000))),
            false => what,
        };
        let stop = CancelToken::new();
        if let Some(d) = self.quill.draw.as_mut() {
            d.stop = stop.clone();
        }
        crate::diag::info("quill: editor: picture", &[("provider", by.kind().id().into()), ("chars", asked.chars().count().into()), ("with_page", use_page.into())]);
        self.draw_set(State::Drawing, cx);
        let mine = stop.clone();
        cx.spawn(async move |this, cx| {
            let got = by.draw(asked, DrawShape::Wide, stop).await;
            hub.update(cx, |h, cx| h.cloud_fresh(true, cx));
            this.update(cx, |this, cx| {
                if mine.is_cancelled() {
                    return;
                }
                let next = match got {
                    Ok(m) => match draw::shown(&m) {
                        Some((image, (w, h))) => State::Done { made: Arc::new(m), image, ratio: w.max(1) as f32 / h.max(1) as f32 },
                        None => State::Failed(ErrorKind::Server, tr!("quillui-draw-unreadable")),
                    },
                    Err(e) => State::Failed(e.kind, e.message),
                };
                this.draw_set(next, cx);
            })
            .ok();
        })
        .detach();
    }

    fn draw_stop(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = &self.quill.draw {
            d.stop.cancel();
        }
        self.draw_set(State::Asking, cx);
    }

    /// «Quedármela»: the line becomes the picture, marked as Quill's.
    fn draw_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.quill.draw else { return };
        let State::Done { made, .. } = &d.state else { return };
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        let (made, uid) = (made.clone(), d.uid);
        let by = made.by.clone();
        cx.spawn_in(window, async move |this, cx| {
            let w = writer.clone();
            let result = cx.background_spawn(async move { attach::store_incoming(&w, Incoming::Bytes { bytes: made.data.clone(), name: Some(draw::file_name(&made.mime)) }) }).await;
            this.update_in(cx, |p, window, cx| {
                let (stored, loaded) = match result {
                    Ok(r) => r,
                    Err(e) => {
                        crate::diag::warn("quill: editor: could not keep the picture", &[("error", crate::diag::err(&e))]);
                        return;
                    }
                };
                if p.page_id.as_deref() != Some(page.as_str()) || p.quill.draw.as_ref().is_none_or(|d| d.uid != uid) {
                    return;
                }
                p.draw_drop();
                p.ext.images.borrow_mut().insert(stored.hash.clone(), crate::page_ext::ImgState::Ready { image: loaded.image, size: loaded.size });
                let mut id = String::new();
                p.structural(window, cx, |doc, now| {
                    let i = doc.index_of(uid)?;
                    let depth = doc.blocks[i].depth;
                    let mut b = doc.new_block(Kind::Image, depth, stored.path.clone());
                    for (k, v) in [(MARK, Value::Bool(true)), (MARK_MODEL, by.clone().into()), (MARK_AT, wall_ms().into())] {
                        b.extra.insert(k.into(), v);
                    }
                    b.refresh();
                    id = b.id.clone();
                    let empty = doc.blocks[i].kind.is_text() && doc.blocks[i].source.trim().is_empty();
                    let caret = crate::history::Caret { uid: b.uid, sel: 0..0 };
                    let before = crate::history::Caret { uid, sel: 0..0 };
                    let at = if empty { i } else { i + 1 };
                    doc.splice(at, usize::from(empty), vec![b], before, caret, crate::history::Class::Discrete, now);
                    Some(crate::kinds::trailing_paragraph(doc, at, now))
                });
                attach::record_ref(&writer, stored.hash, page, id);
            })
            .ok();
        })
        .detach();
    }

    // -- drawing it ------------------------------------------------------------------------------

    pub(crate) fn draw_el(&self, d: &PageDraw, weak: &WeakEntity<Self>, cx: &App) -> AnyElement {
        let t = tokens(cx).clone();
        let on = |f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let w = weak.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                w.update(cx, |p, cx| f(p, window, cx)).ok();
            }
        };
        let cost = || iv::hub(cx).and_then(|h| h.read(cx).painter()).map(|p| p.cost()).unwrap_or_else(|| tr!("quillui-draw-nobody"));
        let small = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s);
        let key = replay_id(SharedString::from("page-draw"), d.epoch);
        let body = match &d.state {
            State::Asking => {
                let empty = d.field.read(cx).value().trim().is_empty();
                let used = d.use_page;
                let line = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().flex_1().min_w(px(200.)).child(d.field.clone()))
                    .child(
                        Button::new("page-draw-ctx", tr_static!("quillui-draw-use-page"))
                            .sm()
                            .map(|b| if used { b.icon(IconName::Check) } else { b.outline() })
                            .on_click(on(|p, _, cx| {
                                if let Some(d) = p.quill.draw.as_mut() {
                                    d.use_page = !d.use_page;
                                }
                                cx.notify();
                            })),
                    )
                    .child(Button::new("page-draw-go", tr_static!("quillui-draw-create")).primary().sm().disabled(empty).on_click(on(|p, window, cx| p.draw_start(window, cx))));
                slide_in(div().flex().flex_col().gap(t.space_1_5).child(line).child(small(tr!("quillui-draw-esc", cost = cost().as_str()))), key, &t, Edge::Top, px(6.), t.motion_slow).into_any_element()
            }
            State::Drawing => {
                let line = div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(small(tr!("quillui-draw-drawing")).min_w_0().children(iv::hub(cx).and_then(|h| h.read(cx).painter()).and_then(|p| p.stopping()).map(|s| div().text_size(t.text_xs).text_color(t.text_faint).child(s))))
                    .child(Button::new("page-draw-stop", tr_static!("quillui-draw-stop")).ghost().sm().on_click(on(|p, _, cx| p.draw_stop(cx))));
                fade_in(div().flex().flex_col().gap(t.space_2).child(draw::blank(DrawShape::Wide, "page-draw-blank".into(), &t)).child(line), key, &t).into_any_element()
            }
            State::Done { made, image, ratio } => {
                let picture = div()
                    .relative()
                    .w_full()
                    .max_w(px(430.))
                    .aspect_ratio(*ratio)
                    .child(gpui::img(image.clone()).absolute().inset_0().size_full().rounded(t.radius_lg).object_fit(ObjectFit::Contain))
                    .child(draw::badge(&t));
                let row = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_2)
                    .child(Button::new("page-draw-keep", tr_static!("quillui-draw-keep")).primary().sm().on_click(on(|p, window, cx| p.draw_keep(window, cx))))
                    .child(Button::new("page-draw-more", tr_static!("quillui-draw-more")).outline().sm().tooltip(cost()).on_click(on(|p, window, cx| p.draw_start(window, cx))))
                    .child(Button::new("page-draw-out", tr_static!("quillui-draw-remove")).outline().sm().on_click(on(|p, window, cx| p.draw_close(true, window, cx))))
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-draw-left", who = pictures::made_by(&made.by, made.drops).as_str())));
                fade_in(div().flex().flex_col().gap(t.space_2_5).child(picture).child(row), key, &t).into_any_element()
            }
            State::Failed(kind, message) => {
                let page = (*kind == ErrorKind::Ink).then(|| folio_quill::cloud::now().and_then(|i| i.ink).and_then(|i| i.page)).flatten();
                let go = match page {
                    Some(page) => Button::new("page-draw-buy", tr_static!("quillset-cloud-buy")).outline().sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, &page)),
                    None => Button::new("page-draw-again", tr_static!("common-retry")).outline().sm().icon(IconName::RefreshCw).on_click(on(|p, window, cx| p.draw_start(window, cx))),
                };
                let line = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_2)
                    .child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.warning))
                    .child(div().flex_1().min_w(px(160.)).text_size(t.text_sm).text_color(t.text).child(message.clone()))
                    .child(go)
                    .child(Button::new("page-draw-out", tr_static!("quillui-draw-remove")).ghost().sm().on_click(on(|p, window, cx| p.draw_close(true, window, cx))));
                fade_in(line, key, &t).into_any_element()
            }
        };
        div()
            .w_full()
            .px(cx.global::<crate::theme::Theme>().content_pad_x)
            .py(t.space_1_5)
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(body)
            .into_any_element()
    }
}
