//! The map view: the rows that say a place, as pins over the outline of the world (`folio_core::database::map`; nothing
//! is asked of the internet). It is moved by dragging; closer and farther, with its buttons, two fingers or, in full
//! screen, the wheel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use folio_core::database::map::{Camera, Pin, project};
use folio_core::database::view_rows;
use folio_i18n::tr;
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Path, PathBuilder, Pixels, Point, ScrollWheelEvent, SharedString, Styled, Window, canvas, div,
    point, prelude::*, px,
};
use web_time::{Duration, Instant};

use super::view::DatabaseView;
use super::ui;

const PIN: f32 = 14.;
const NAME_W: f32 = 120.;

type Drawn = (Camera, Bounds<Pixels>, Vec<Path>, Vec<Path>);

#[derive(Default)]
pub(super) struct MapUi {
    /// The view it is of, and what is seen in it. Until it is moved, all its places.
    cam: Option<(String, Camera)>,
    fly: Option<(Camera, Instant)>,
    drag: Option<(Point<Pixels>, Camera)>,
    size: Rc<Cell<(f32, f32)>>,
    over: Option<usize>,
    /// The land of the last frame: it is the same in most.
    drawn: Rc<RefCell<Option<Drawn>>>,
}

impl DatabaseView {
    fn map_size(&self) -> (f64, f64) {
        let (w, h) = self.map.size.get();
        if w < 1. { (640., 360.) } else { (f64::from(w), f64::from(h)) }
    }

    /// What is seen now: on its way, while it moves by itself.
    fn map_cam(&self, pins: &[Pin]) -> Camera {
        let (w, h) = self.map_size();
        let id = &self.active().id;
        match &self.map.cam {
            Some((v, c)) if v == id => *c,
            _ => Camera::fit(&pins.iter().filter_map(|p| p.place.at).collect::<Vec<_>>(), w, h),
        }
    }

    fn look(&mut self, c: Camera, cx: &mut Context<Self>) {
        self.map.cam = Some((self.active().id.clone(), c));
        cx.notify();
    }

    fn map_step(&mut self, by: f64, from: Camera, cx: &mut Context<Self>) {
        let (w, h) = self.map_size();
        self.map.fly = Some((from, Instant::now()));
        self.look(from.zoomed(by, (w / 2., h / 2.), w, h), cx);
    }

    pub(super) fn render_map(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.active().map_by.as_deref().is_none_or(|p| self.db().property(p).is_none()) {
            return self.need_setting(t, &tr!("editor-db-ui-map-needs-a-place"), &tr!("editor-db-ui-choose-in-view"), cx);
        }
        let rows = view_rows(self.db(), self.active(), self.ctx, &self.search_text);
        let (pins, lost) = self.db().pins(self.active(), &rows, self.ctx);
        let goal = self.map_cam(&pins);
        let took = t.motion_base.max(Duration::from_millis(1));
        let cam = match &self.map.fly {
            Some((from, at)) if !t.reduce_motion && at.elapsed() < took => {
                let k = f64::from(gpui::ease_out_quint()(at.elapsed().as_secs_f32() / took.as_secs_f32()));
                window.request_animation_frame();
                let on = |a: f64, b: f64| a + (b - a) * k;
                Camera { x: on(from.x, goal.x), y: on(from.y, goal.y), zoom: on(from.zoom, goal.zoom) }
            }
            _ => {
                self.map.fly = None;
                goal
            }
        };
        let (w, h) = self.map_size();
        let sea = mix(t.info, t.surface_sunken, 0.05);
        let (land, line) = (mix(t.text_faint, t.surface_raised, 0.16), mix(t.text_faint, t.surface_raised, 0.42));

        // Pins, and the names that fit without covering one another.
        let mut layer = div().absolute().inset_0();
        let mut taken: Vec<(f32, f32)> = Vec::new();
        let one_page = self.map.over;
        for p in &pins {
            let Some(at) = p.place.at else { continue };
            let (x, y) = cam.at(project(at.0, at.1), w, h);
            if x < -20. || y < -20. || x > w + 20. || y > h + 20. {
                continue;
            }
            let (x, y) = (x as f32, y as f32);
            let row = &self.db().rows[p.row];
            let title = Some(self.db().row_title(row)).filter(|s| !s.is_empty()).unwrap_or_else(|| p.place.label());
            let over = one_page == Some(p.row);
            let free = !taken.iter().any(|(a, b)| (a - x).abs() < NAME_W && (b - y).abs() < 18.);
            if free {
                taken.push((x, y));
            }
            let (rid, ri) = (row.id.clone(), p.row);
            // (its name does not run out of the map)
            let back = x + NAME_W > w as f32 && x > NAME_W;
            let side = PIN + if over { 4. } else { 0. };
            layer = layer.child(
                div()
                    .id(SharedString::from(format!("db-pin-{}", row.id)))
                    .absolute()
                    .map(|d| if back { d.right(px(w as f32 - x - side / 2.)).flex_row_reverse() } else { d.left(px(x - side / 2.)) })
                    .top(px(y - side / 2.))
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        if *on || this.map.over == Some(ri) {
                            this.map.over = on.then_some(ri);
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_sheet(&rid, cx);
                    }))
                    .child(div().flex_none().size(px(side)).rounded_full().bg(t.accent).border_2().border_color(t.surface_raised).shadow(t.shadow_raised()))
                    .when(free || over, |d| {
                        d.child(div().max_w(px(if over { 260. } else { NAME_W - 10. })).truncate().px(t.space_1).rounded(t.radius_xs).bg(t.surface_raised.opacity(0.86)).text_size(t.text_xs).text_color(t.text_strong).child(SharedString::from(title)))
                    }),
            );
        }

        let (size, drawn) = (self.map.size.clone(), self.map.drawn.clone());
        let me = cx.entity().downgrade();
        let (full, dragging) = (self.full, self.map.drag.is_some());
        let ground = canvas(
            move |b, window, _| {
                let now = (f32::from(b.size.width), f32::from(b.size.height));
                if size.replace(now) != now {
                    let me = me.clone();
                    window.on_next_frame(move |_, cx| drop(me.update(cx, |_, cx| cx.notify())));
                }
                (window.insert_hitbox(b, HitboxBehavior::Normal), me)
            },
            move |b, (hitbox, me), window, cx| {
                let mut kept = drawn.borrow_mut();
                if kept.as_ref().is_none_or(|k| k.0 != cam || k.1 != b) {
                    let (mut fills, mut lines) = (Vec::new(), Vec::new());
                    for r in cam.outlines(f64::from(f32::from(b.size.width)), f64::from(f32::from(b.size.height))) {
                        let pts: Vec<Point<Pixels>> = r.iter().map(|p| point(b.left() + px(p.0), b.top() + px(p.1))).collect();
                        let mut f = PathBuilder::fill();
                        f.add_polygon(&pts, true);
                        fills.extend(f.build().ok());
                        let mut l = PathBuilder::stroke(px(0.7));
                        l.add_polygon(&pts, true);
                        lines.extend(l.build().ok());
                    }
                    *kept = Some((cam, b, fills, lines));
                }
                if let Some((_, _, fills, lines)) = &*kept {
                    fills.iter().for_each(|p| window.paint_path(p.clone(), land));
                    lines.iter().for_each(|p| window.paint_path(p.clone(), line));
                }
                drop(kept);
                let at = move |p: Point<Pixels>| (f64::from(f32::from(p.x - b.left())), f64::from(f32::from(p.y - b.top())));
                let near = move |me: &gpui::WeakEntity<Self>, by: f64, p: Point<Pixels>, cx: &mut gpui::App| {
                    me.update(cx, |v, cx| {
                        let (w, h) = v.map_size();
                        v.map.fly = None;
                        v.look(goal.zoomed(by, at(p), w, h), cx);
                    })
                    .ok();
                };
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &gpui::PinchEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                        near(&m, f64::from(1. + ev.delta).max(0.2).log2(), ev.position, cx);
                        cx.stop_propagation();
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &ScrollWheelEvent, phase, window, cx| {
                    // (in a page the wheel is the page's)
                    if phase == DispatchPhase::Bubble && (full || ev.modifiers.control || ev.modifiers.platform) && hb.is_hovered(window) {
                        near(&m, f64::from(f32::from(ev.delta.pixel_delta(px(20.)).y)) / 160., ev.position, cx);
                        cx.stop_propagation();
                    }
                });
                if dragging {
                    let m = me.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            m.update(cx, |v, cx| {
                                let Some((from, c)) = v.map.drag else { return };
                                let d = ev.position - from;
                                v.look(c.moved(f64::from(f32::from(d.x)), f64::from(f32::from(d.y))), cx);
                            })
                            .ok();
                        }
                    });
                    let m = me.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            m.update(cx, |v, cx| {
                                v.map.drag = None;
                                cx.notify();
                            })
                            .ok();
                        }
                    });
                }
            },
        )
        .absolute()
        .size_full();

        let button = |id: &'static str, icon: IconName| folio_ui::tap(id).size(t.control_sm).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(t.surface_hover)).child(Icon::new(icon).size(t.icon_sm).color(t.text_secondary));
        let buttons = div()
            .absolute()
            .right(t.space_2)
            .top(t.space_2)
            .occlude()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.surface_raised)
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(button("db-map-in", IconName::Plus).on_click(cx.listener(move |this, _, _, cx| this.map_step(1., goal, cx))))
            .child(button("db-map-out", IconName::Minus).on_click(cx.listener(move |this, _, _, cx| this.map_step(-1., goal, cx))))
            .child(button("db-map-all", IconName::Maximize2).on_click(cx.listener(move |this, _, _, cx| {
                this.map.fly = Some((goal, Instant::now()));
                this.map.cam = None;
                cx.notify();
            })));
        let map = div()
            .id("db-map")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(sea)
            .map(|d| if dragging { d.cursor_grabbing() } else { d.cursor_grab() })
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if ev.click_count == 2 {
                    this.map_step(1., goal, cx);
                    return;
                }
                this.map.fly = None;
                this.map.drag = Some((ev.position, goal));
                cx.notify();
            }))
            .child(ground)
            .child(layer)
            .when(pins.is_empty(), |d| d.child(div().absolute().left_0().right_0().bottom(t.space_3).flex().justify_center().child(div().px(t.space_3).py(t.space_1).rounded(t.radius_md).bg(t.surface_raised).text_size(t.text_sm).text_color(t.text_secondary).child(tr!("editor-db-ui-map-empty")))))
            .child(buttons);
        // Those that say a place of which it is not known where it is.
        let lost = (!lost.is_empty()).then(|| {
            div()
                .id("db-map-lost")
                .flex_none()
                .flex()
                .items_center()
                .gap(t.space_1)
                .p(t.space_1_5)
                .border_t_1()
                .border_color(t.border_subtle)
                .map(folio_ui::touch::sideways)
                .child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).pr(t.space_1).child(tr!("editor-db-ui-map-lost")))
                .children(lost.iter().take(60).map(|p| {
                    let row = &self.db().rows[p.row];
                    let (rid, title) = (row.id.clone(), self.db().row_title(row));
                    let says = if title.is_empty() { p.place.label() } else { format!("{title} · {}", p.place.label()) };
                    folio_ui::tap(SharedString::from(format!("db-lost-{rid}"))).flex_none().cursor_pointer().child(ui::chip(t, &says, t.text_faint)).on_click(cx.listener(move |this, _, _, cx| this.open_sheet(&rid, cx)))
                }))
        });
        div().size_full().flex().flex_col().child(map).children(lost).into_any_element()
    }
}
