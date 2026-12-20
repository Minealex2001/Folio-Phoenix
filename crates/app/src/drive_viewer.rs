//! The picture viewer of the `drive` block: a double click on an image opens it over the whole
//! window, with the previous and next pictures of the same listing, zoom (wheel, + and −, double
//! click) and panning by dragging. Escape, the close button or a click outside the picture close
//! it. Files that are not pictures still open with the system.
//!
//! The old app showed the picture in a dialog with pinch zoom and no previous / next.

use folio_i18n::tr;
use folio_ui::motion::{self, Presence};
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{
    AnimationExt, AnyElement, Context, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement, Pixels, Point,
    ScrollEvent, SharedString, Styled, Window, anchored, deferred, div, prelude::*, px,
};

use crate::drive_data::has_thumbnail;
use crate::drive_view::{DriveView, Thumb};

const ZOOM_MAX: f32 = 8.;
const ZOOM_STEP: f32 = 1.25;
const TOP_BAR: f32 = 56.;
const BOTTOM_BAR: f32 = 40.;

pub struct Viewer {
    /// The pictures of the listing, in the order shown.
    pub ids: Vec<String>,
    pub ix: usize,
    /// 1 = the whole picture fits.
    pub zoom: f32,
    pub pan: Point<Pixels>,
    /// While dragging: where the press was and the pan then.
    pub drag: Option<(Point<Pixels>, Point<Pixels>)>,
    pub presence: Presence,
    /// Changes with every picture shown (replays its entrance).
    pub epoch: usize,
}

/// Show `el` over the whole window (above the page and the other blocks), whatever the size and
/// place of the element that renders it.
pub fn window_layer(window: &Window, el: impl IntoElement) -> AnyElement {
    let size = window.viewport_size();
    deferred(anchored().position(Point::default()).child(div().relative().w(size.width).h(size.height).occlude().child(el))).with_priority(3).into_any_element()
}

/// Size of a picture of natural size `nat` shown in `area` at `zoom` (1 = fits, never enlarged
/// past its natural size at zoom 1).
pub fn shown_size(nat: (f32, f32), area: (f32, f32), zoom: f32) -> (f32, f32) {
    let (w, h) = (nat.0.max(1.), nat.1.max(1.));
    let fit = (area.0 / w).min(area.1 / h).min(1.);
    (w * fit * zoom, h * fit * zoom)
}

/// Keep the pan so the picture cannot be pushed out of the area.
pub fn clamp_pan(pan: (f32, f32), shown: (f32, f32), area: (f32, f32)) -> (f32, f32) {
    let mx = ((shown.0 - area.0) / 2.).max(0.);
    let my = ((shown.1 - area.1) / 2.).max(0.);
    (pan.0.clamp(-mx, mx), pan.1.clamp(-my, my))
}

impl DriveView {
    /// Open the viewer on entry `id` (a picture GPUI can draw), with the other pictures listed now.
    pub(crate) fn open_viewer(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let listing = if self.query.is_empty() { d.list(self.cwd.as_deref()) } else { d.search(&self.query) };
        let mut entries = listing.entries;
        crate::drive_extra::sort_entries(&mut entries, self.sort);
        let mut ids: Vec<String> = entries.iter().filter(|e| has_thumbnail(&e.name)).map(|e| e.id.clone()).collect();
        if !ids.iter().any(|i| i == id) {
            ids = vec![id.to_string()];
        }
        let ix = ids.iter().position(|i| i == id).unwrap_or(0);
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        self.viewer = Some(Viewer { ids, ix, zoom: 1., pan: Point::default(), drag: None, presence, epoch: 0 });
        self.menu = None;
        self.load_full(cx);
        window.focus(&self.viewer_focus, cx);
        cx.notify();
    }

    pub(crate) fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if let Some(v) = &mut self.viewer {
            v.presence.set(false, hold, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Load the picture shown (and the next one), also when it is too large for a thumbnail.
    fn load_full(&mut self, cx: &mut Context<Self>) {
        let Some(v) = &self.viewer else { return };
        let Some(d) = &self.data else { return };
        let wanted: Vec<String> = [v.ix, (v.ix + 1) % v.ids.len().max(1)]
            .iter()
            .filter_map(|i| v.ids.get(*i))
            .filter_map(|id| d.entry(id).map(|e| e.url.clone()))
            .filter(|u| !self.thumbs.contains_key(u))
            .collect();
        for url in wanted {
            let src = crate::image::classify(&url);
            let writer = self.host.writer.clone();
            self.thumbs.insert(url.clone(), Thumb::Loading);
            cx.spawn(async move |this, cx| {
                let loaded = cx.background_spawn(async move { crate::attach::fetch(&src, writer.as_ref()).ok() }).await;
                this.update(cx, |t, cx| {
                    t.thumbs.insert(url, loaded.map(|l| Thumb::Ready(l.image, l.size)).unwrap_or(Thumb::None));
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn viewer_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(v) = &mut self.viewer else { return };
        let n = v.ids.len() as isize;
        if n < 2 {
            return;
        }
        v.ix = ((v.ix as isize + delta).rem_euclid(n)) as usize;
        v.zoom = 1.;
        v.pan = Point::default();
        v.epoch += 1;
        self.load_full(cx);
        cx.notify();
    }

    fn viewer_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let Some(v) = &mut self.viewer else { return };
        v.zoom = (v.zoom * factor).clamp(1., ZOOM_MAX);
        if v.zoom <= 1.001 {
            v.zoom = 1.;
            v.pan = Point::default();
        }
        cx.notify();
    }

    fn viewer_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        match k.key.as_str() {
            "escape" => self.close_viewer(window, cx),
            "left" | "up" | "pageup" => self.viewer_step(-1, cx),
            "right" | "down" | "pagedown" | "space" => self.viewer_step(1, cx),
            "+" | "=" => self.viewer_zoom(ZOOM_STEP, cx),
            "-" => self.viewer_zoom(1. / ZOOM_STEP, cx),
            "0" => self.viewer_zoom(0., cx),
            "enter" => {
                if let Some(id) = self.viewer.as_ref().and_then(|v| v.ids.get(v.ix).cloned()) {
                    self.open_with_system(&id, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The viewer layer, while it is open or closing.
    pub(crate) fn render_viewer(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.viewer.as_ref().is_some_and(|v| !v.presence.mounted()) {
            self.viewer = None;
        }
        let v = self.viewer.as_ref()?;
        let d = self.data.as_ref()?;
        let id = v.ids.get(v.ix)?.clone();
        let Some(entry) = d.entry(&id) else {
            // The picture was deleted meanwhile.
            self.viewer = None;
            return None;
        };
        let name = entry.name.clone();
        let url = entry.url.clone();
        let (n, ix, zoom, pan, epoch, open) = (v.ids.len(), v.ix, v.zoom, v.pan, v.epoch, v.presence.is_open());
        let vp = window.viewport_size();
        let area = (f32::from(vp.width) - 48., f32::from(vp.height) - TOP_BAR - BOTTOM_BAR - 16.);
        let white: Hsla = gpui::white();
        let faint: Hsla = gpui::white().opacity(0.62);
        let hover_bg: Hsla = gpui::white().opacity(0.12);

        let btn = |id: &'static str, icon: IconName, label: Option<&str>| {
            folio_ui::tap(id)
                .h(px(32.))
                .min_w(px(32.))
                .px(if label.is_some() { t.space_3 } else { px(0.) })
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(t.space_1_5)
                .rounded(t.radius_md)
                .cursor_pointer()
                .text_size(t.text_sm)
                .text_color(white)
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Icon::new(icon).size(t.icon_md).color(white))
                .children(label.map(|l| SharedString::from(l.to_string())))
        };

        let picture: AnyElement = match self.thumbs.get(&url) {
            Some(Thumb::Ready(img, size)) => {
                let nat = size.map(|(w, h)| (w as f32, h as f32)).unwrap_or(area);
                let (w, h) = shown_size(nat, area, zoom);
                let (px_, py_) = clamp_pan((f32::from(pan.x), f32::from(pan.y)), (w, h), area);
                let left = (area.0 - w) / 2. + px_;
                let top = (area.1 - h) / 2. + py_;
                let still = t.reduce_motion;
                let pic = div()
                    .id("dv-viewer-img")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(w))
                    .h(px(h))
                    .cursor(if zoom > 1. { gpui::CursorStyle::OpenHand } else { gpui::CursorStyle::Arrow })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let Some(v) = &mut this.viewer else { return };
                            if ev.click_count >= 2 {
                                v.zoom = if v.zoom > 1. { 1. } else { 2. };
                                v.pan = Point::default();
                                v.drag = None;
                            } else {
                                v.drag = Some((ev.position, v.pan));
                            }
                            cx.notify();
                        }),
                    )
                    .child(gpui::img(img.clone()).size_full().object_fit(ObjectFit::Contain));
                pic.with_animation(motion::replay_id("dv-viewer-pic", epoch), motion::anim(t, t.motion_base, t.ease_out), move |e, v| {
                    e.opacity(if still { 1. } else { 0.4 + 0.6 * v })
                })
                .into_any_element()
            }
            Some(Thumb::None) => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(t.space_3)
                .text_color(faint)
                .child(Icon::new(IconName::CircleAlert).size(px(40.)).color(faint))
                .child(div().text_size(t.text_md).text_color(white).child(folio_i18n::tr_static!("views-drive-viewer-cant")))
                .child(div().text_size(t.text_sm).child(folio_i18n::tr_static!("views-drive-viewer-cant-desc")))
                .into_any_element(),
            _ => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::LoaderCircle).size(px(28.)).color(faint).spin(true))
                .into_any_element(),
        };

        let arrow = |id: &'static str, icon: IconName, delta: isize, left: bool| {
            let el = folio_ui::tap(id)
                .absolute()
                .top(px(area.1 / 2. - 22.))
                .size(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(gpui::black().opacity(0.45))
                .border_1()
                .border_color(gpui::white().opacity(0.18))
                .cursor_pointer()
                .hover(move |s| s.bg(gpui::black().opacity(0.7)))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| this.viewer_step(delta, cx)))
                .child(Icon::new(icon).size(t.icon_lg).color(white));
            if left { el.left(px(8.)) } else { el.right(px(8.)) }
        };

        let stage = div()
            .id("dv-viewer-stage")
            .relative()
            .mx(px(24.))
            .w(px(area.0))
            .h(px(area.1))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                let dy = f32::from(ev.delta.pixel_delta(window.line_height()).y);
                if dy > 0. {
                    this.viewer_zoom(ZOOM_STEP, cx);
                } else if dy < 0. {
                    this.viewer_zoom(1. / ZOOM_STEP, cx);
                }
                cx.stop_propagation();
            }))
            .child(picture)
            .when(n > 1, |s| s.child(arrow("dv-viewer-prev", IconName::ChevronLeft, -1, true)).child(arrow("dv-viewer-next", IconName::ChevronRight, 1, false)));

        let top = div()
            .h(px(TOP_BAR))
            .px(t.space_4)
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(Icon::new(IconName::Image).size(t.icon_md).color(faint))
            .child(div().min_w_0().max_w(px(520.)).truncate().text_size(t.text_md).text_color(white).child(SharedString::from(name)))
            .when(n > 1, |d| d.child(div().text_size(t.text_sm).text_color(faint).child(SharedString::from(tr!("views-drive-viewer-pos", n = ix + 1, total = n)))))
            .child(div().flex_1())
            .child(btn("dv-viewer-zout", IconName::Minus, None).on_click(cx.listener(|this, _, _, cx| this.viewer_zoom(1. / ZOOM_STEP, cx))))
            .child(
                div()
                    .id("dv-viewer-zoom")
                    .w(px(56.))
                    .text_center()
                    .text_size(t.text_sm)
                    .text_color(faint)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.viewer_zoom(0., cx)))
                    .child(SharedString::from(format!("{:.0} %", zoom * 100.))),
            )
            .child(btn("dv-viewer-zin", IconName::Plus, None).on_click(cx.listener(|this, _, _, cx| this.viewer_zoom(ZOOM_STEP, cx))))
            .child(div().w(t.space_3))
            .child(btn("dv-viewer-sys", IconName::ExternalLink, Some(folio_i18n::tr_static!("views-drive-open-system"))).on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.open_with_system(&id, cx)
            })))
            .child(btn("dv-viewer-save", IconName::Download, Some(folio_i18n::tr_static!("views-drive-save-copy"))).on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.save_entry(&id, cx)
            })))
            .child(btn("dv-viewer-close", IconName::X, None).on_click(cx.listener(|this, _, window, cx| this.close_viewer(window, cx))));

        let hint = div()
            .h(px(BOTTOM_BAR))
            .flex()
            .items_center()
            .justify_center()
            .text_size(t.text_xs)
            .text_color(faint)
            .child(if n > 1 { folio_i18n::tr_static!("views-drive-viewer-help-many") } else { folio_i18n::tr_static!("views-drive-viewer-help-one") });

        let layer = div()
            .id("dv-viewer")
            .track_focus(&self.viewer_focus)
            .key_context("DriveViewer")
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.viewer_key(ev, window, cx)))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::black().opacity(0.94))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // A press outside the picture and the buttons closes the viewer.
                    cx.stop_propagation();
                    this.close_viewer(window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                let Some(v) = &mut this.viewer else { return };
                if let Some((start, from)) = v.drag {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        v.drag = None;
                    } else if v.zoom > 1. {
                        v.pan = from + (ev.position - start);
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(v) = &mut this.viewer {
                        v.drag = None;
                        cx.notify();
                    }
                }),
            )
            .child(top)
            .child(stage)
            .child(hint);
        let still = t.reduce_motion;
        let layer = if open {
            layer.with_animation(motion::replay_id("dv-viewer-in", 0), motion::anim(t, t.motion_base, t.ease_out), move |e, v| e.opacity(if still { 1. } else { v })).into_any_element()
        } else {
            layer.with_animation(motion::replay_id("dv-viewer-out", 0), motion::anim(t, t.motion_base, t.ease_in), |e, v| e.opacity(1. - v)).into_any_element()
        };
        Some(window_layer(window, layer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_without_enlarging_and_zooms() {
        assert_eq!(shown_size((400., 300.), (800., 600.), 1.), (400., 300.));
        assert_eq!(shown_size((1600., 1200.), (800., 600.), 1.), (800., 600.));
        assert_eq!(shown_size((1600., 1200.), (800., 600.), 2.), (1600., 1200.));
        assert_eq!(shown_size((100., 1000.), (800., 500.), 1.), (50., 500.));
    }

    #[test]
    fn the_pan_stays_inside() {
        assert_eq!(clamp_pan((500., -500.), (1000., 700.), (800., 600.)), (100., -50.));
        assert_eq!(clamp_pan((30., 30.), (400., 300.), (800., 600.)), (0., 0.));
    }
}
