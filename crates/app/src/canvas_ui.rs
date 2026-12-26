//! What the canvas looks like around the drawing: the block card in the page (preview and
//! folio_i18n::tr_static!("views-canvas-fullscreen")) and, full screen, the top bar, the tool palette, the bar for the
//! selection, zoom, undo, search, popovers and the text editor placed over a node.

use folio_i18n::tr;
use folio_core::canvas::{self as cv, ColorChoice, EdgeStyle, NodeType, ShapeType, Template};
use folio_ui::motion::{Edge, anim, pop_in, replay_id, slide_in};
use folio_ui::primitives::{IconButton, Tooltip};
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{
    AnimationExt, AnyElement, Context, ElementId, Hsla, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, ParentElement, PathBuilder,
    Pixels, Render, SharedString, Styled, Window, canvas, div, point, prelude::*, px,
};

use crate::canvas_paint::{self as paint, Pal};
use crate::canvas_view::{BLOCK_H, CONTEXT, CanvasCopy, CanvasCut, CanvasEvent, CanvasPaste, CanvasRedo, CanvasUndo, CanvasView, PEN_WIDTHS, Popup, Tool};

/// Small drawings for the tools the icon set lacks.
#[derive(Clone, Copy, PartialEq)]
enum Glyph {
    Pointer,
    Hand,
    Eraser,
    Frame,
    Shape(u8),
    Edge(u8),
}

fn glyph(g: Glyph, c: Hsla, s: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let o = b.origin;
            let p = |x: f32, y: f32| point(o.x + px(x * s), o.y + px(y * s));
            let line = |window: &mut gpui::Window, pts: &[gpui::Point<Pixels>], closed: bool, w: f32| {
                let mut pb = PathBuilder::stroke(px(w));
                pb.add_polygon(pts, closed);
                if let Ok(path) = pb.build() {
                    window.paint_path(path, c);
                }
            };
            match g {
                Glyph::Pointer => {
                    let pts = [p(0.28, 0.16), p(0.28, 0.84), p(0.45, 0.66), p(0.58, 0.9), p(0.68, 0.85), p(0.56, 0.62), p(0.78, 0.62)];
                    line(window, &pts, true, 1.4);
                }
                Glyph::Hand => {
                    line(window, &[p(0.5, 0.12), p(0.5, 0.88)], false, 1.4);
                    line(window, &[p(0.12, 0.5), p(0.88, 0.5)], false, 1.4);
                    for (a, b, c2) in [((0.38, 0.24), (0.5, 0.12), (0.62, 0.24)), ((0.38, 0.76), (0.5, 0.88), (0.62, 0.76)), ((0.24, 0.38), (0.12, 0.5), (0.24, 0.62)), ((0.76, 0.38), (0.88, 0.5), (0.76, 0.62))] {
                        line(window, &[p(a.0, a.1), p(b.0, b.1), p(c2.0, c2.1)], false, 1.4);
                    }
                }
                Glyph::Eraser => {
                    line(window, &[p(0.18, 0.62), p(0.52, 0.22), p(0.84, 0.5), p(0.5, 0.86), p(0.36, 0.86)], true, 1.4);
                    line(window, &[p(0.34, 0.42), p(0.66, 0.72)], false, 1.4);
                    line(window, &[p(0.5, 0.86), p(0.86, 0.86)], false, 1.4);
                }
                Glyph::Frame => {
                    let mut pb = PathBuilder::stroke(px(1.4)).dash_array(&[px(2.5), px(2.)]);
                    pb.add_polygon(&[p(0.16, 0.28), p(0.84, 0.28), p(0.84, 0.84), p(0.16, 0.84)], true);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, c);
                    }
                    line(window, &[p(0.16, 0.14), p(0.5, 0.14)], false, 1.6);
                }
                Glyph::Shape(k) => {
                    let pts: Vec<gpui::Point<Pixels>> = match k {
                        1 => (0..32).map(|i| {
                            let t = i as f32 / 32. * std::f32::consts::TAU;
                            p(0.5 + 0.36 * t.cos(), 0.5 + 0.28 * t.sin())
                        }).collect(),
                        2 => vec![p(0.5, 0.14), p(0.88, 0.5), p(0.5, 0.86), p(0.12, 0.5)],
                        3 => vec![p(0.5, 0.16), p(0.88, 0.84), p(0.12, 0.84)],
                        _ => vec![p(0.14, 0.24), p(0.86, 0.24), p(0.86, 0.76), p(0.14, 0.76)],
                    };
                    line(window, &pts, true, 1.4);
                }
                Glyph::Edge(k) => {
                    let mut pb = PathBuilder::stroke(px(1.4));
                    pb.move_to(p(0.14, 0.74));
                    match k {
                        1 => pb.curve_to(p(0.86, 0.3), p(0.4, 0.1)),
                        3 => pb.cubic_bezier_to(p(0.86, 0.3), p(0.2, 0.1), p(0.8, 0.9)),
                        _ => pb.line_to(p(0.86, 0.3)),
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, c);
                    }
                    if k != 0 {
                        line(window, &[p(0.66, 0.28), p(0.86, 0.3), p(0.76, 0.48)], false, 1.4);
                    }
                }
            }
        },
    )
    .size(px(s))
    .flex_none()
    .into_any_element()
}

fn shape_glyph(s: &ShapeType) -> Glyph {
    Glyph::Shape(match s {
        ShapeType::Ellipse => 1,
        ShapeType::Diamond => 2,
        ShapeType::Triangle => 3,
        _ => 0,
    })
}

fn edge_glyph(s: &EdgeStyle) -> Glyph {
    Glyph::Edge(match s {
        EdgeStyle::Curve => 1,
        EdgeStyle::Straight => 0,
        EdgeStyle::Bezier => 3,
        _ => 2,
    })
}

/// A square tool button (icon or glyph); the active one is tinted, and the tint fades in.
fn tool_button(t: &Tokens, id: impl Into<ElementId>, icon: Result<IconName, Glyph>, tip: &'static str, active: bool, epoch: usize) -> folio_ui::Tap {
    let fg = if active { t.accent } else { t.text_secondary };
    let face = match icon {
        Ok(i) => Icon::new(i).size(t.icon_md).color(fg).into_any_element(),
        Err(g) => glyph(g, fg, 18.),
    };
    let id: ElementId = id.into();
    let mark = active.then(|| {
        div()
            .absolute()
            .inset_0()
            .rounded(t.radius_sm)
            .bg(t.accent_soft)
            .with_animation(replay_id(format!("tool-on-{id:?}"), epoch), anim(t, t.motion_base, t.ease_out), |e, v| e.opacity(v))
    });
    folio_ui::tap(id)
        .relative()
        .size(px(34.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(t.radius_sm)
        .cursor_pointer()
        .when(!active, |d| d.hover(|s| s.bg(t.surface_hover)))
        .children(mark)
        .child(div().relative().child(face))
        .tooltip(Tooltip::text(tip))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn bar(t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(4.))
        .rounded(t.radius_lg)
        .bg(t.surface_raised)
        .border_1()
        .border_color(t.border)
        .shadow(t.shadow_raised())
        .occlude()
}

fn sep(t: &Tokens) -> gpui::Div {
    div().w(px(1.)).h(px(20.)).mx(px(3.)).bg(t.border)
}

fn text_button(t: &Tokens, id: impl Into<ElementId>, icon: Option<IconName>, label: impl Into<SharedString>, on: bool) -> folio_ui::Tap {
    folio_ui::tap(id)
        .h(px(30.))
        .px(px(9.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(t.radius_sm)
        .cursor_pointer()
        .text_size(t.text_sm)
        .whitespace_nowrap()
        .text_color(if on { t.accent } else { t.text_secondary })
        .when(on, |d| d.bg(t.accent_soft))
        .when(!on, |d| d.hover(|s| s.bg(t.surface_hover).text_color(t.text)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(icon.map(|i| Icon::new(i).size(t.icon_sm).color(if on { t.accent } else { t.text_faint })))
        .children(Some(label.into()).filter(|l: &SharedString| !l.is_empty()))
}

/// The words of a button of the top bar: none on a phone, where the icon has to do.
fn word(t: &Tokens, s: &'static str) -> &'static str {
    if t.phone.is_some() { "" } else { s }
}

/// Fill colours offered: the theme's own (stored as their colour now) and the old app's pastels.
pub fn fill_swatches(t: &Tokens) -> Vec<(Option<String>, &'static str)> {
    vec![
        (None, folio_i18n::tr_static!("views-canvas-sw-auto")),
        (Some(paint::to_hex(t.accent)), folio_i18n::tr_static!("views-canvas-sw-accent")),
        (Some(paint::to_hex(t.info)), folio_i18n::tr_static!("views-canvas-sw-blue")),
        (Some(paint::to_hex(t.success)), folio_i18n::tr_static!("views-canvas-sw-green")),
        (Some(paint::to_hex(t.warning)), folio_i18n::tr_static!("views-canvas-sw-amber")),
        (Some(paint::to_hex(t.danger)), folio_i18n::tr_static!("views-canvas-sw-red")),
        (Some(paint::to_hex(t.violet)), folio_i18n::tr_static!("views-canvas-sw-violet")),
        (Some("#FFF9C4".into()), folio_i18n::tr_static!("views-canvas-sw-light-yellow")),
        (Some("#C8E6C9".into()), folio_i18n::tr_static!("views-canvas-sw-light-green")),
        (Some("#BBDEFB".into()), folio_i18n::tr_static!("views-canvas-sw-light-blue")),
        (Some("#E1BEE7".into()), folio_i18n::tr_static!("views-canvas-sw-lilac")),
        (Some("#FFCCBC".into()), folio_i18n::tr_static!("views-canvas-sw-peach")),
        (Some("#FFFFFF".into()), folio_i18n::tr_static!("views-canvas-sw-white")),
    ]
}

/// Ink colours for the pen and the highlighter.
pub fn ink_swatches(t: &Tokens, marker: bool) -> Vec<(String, &'static str)> {
    if marker {
        vec![("#FFEB3B".into(), folio_i18n::tr_static!("views-canvas-sw-yellow")), ("#A5D6A7".into(), folio_i18n::tr_static!("views-canvas-sw-green")), ("#90CAF9".into(), folio_i18n::tr_static!("views-canvas-sw-blue")), ("#F48FB1".into(), folio_i18n::tr_static!("views-canvas-sw-pink")), ("#FFCC80".into(), folio_i18n::tr_static!("views-canvas-sw-orange"))]
    } else {
        vec![
            ("#000000".into(), folio_i18n::tr_static!("views-canvas-sw-ink")),
            (paint::to_hex(t.accent), folio_i18n::tr_static!("views-canvas-sw-accent")),
            (paint::to_hex(t.danger), folio_i18n::tr_static!("views-canvas-sw-red")),
            (paint::to_hex(t.info), folio_i18n::tr_static!("views-canvas-sw-blue")),
            (paint::to_hex(t.success), folio_i18n::tr_static!("views-canvas-sw-green")),
            (paint::to_hex(t.warning), folio_i18n::tr_static!("views-canvas-sw-amber")),
            (paint::to_hex(t.violet), folio_i18n::tr_static!("views-canvas-sw-violet")),
        ]
    }
}

/// A colour to pick: `ink` colours (pen, connectors) show as they are drawn, adapted to the theme.
fn swatch(t: &Tokens, pal: &Pal, id: impl Into<ElementId>, color: Option<&str>, tip: &'static str, on: bool, ink: bool) -> folio_ui::Tap {
    let fill = match color {
        Some(c) if ink => paint::ink(c, pal),
        Some(c) => paint::hex(c).unwrap_or(pal.node_fill),
        None => pal.node_fill,
    };
    folio_ui::tap(id)
        .size(px(24.))
        .flex_none()
        .rounded(t.radius_full)
        .border_2()
        .border_color(if on { t.accent } else { t.border })
        .p(px(2.))
        .cursor_pointer()
        .hover(|s| s.border_color(t.text_faint))
        .tooltip(Tooltip::text(tip))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .size_full()
                .rounded(t.radius_full)
                .bg(fill)
                .when(color.is_none(), |d| d.border_1().border_color(t.border_strong).child(div().size_full().flex().items_center().justify_center().text_size(px(9.)).text_color(t.text_faint).child("A"))),
        )
}

/// The small green dot of what is new in the palette (the mockup's).
fn new_dot(t: &Tokens) -> gpui::Div {
    div().absolute().top(px(3.)).right(px(3.)).size(px(6.)).rounded(px(3.)).bg(t.accent)
}

/// One colour of the selection bar: none, a JSON Canvas preset, or «Otro color…».
fn color_dot(t: &Tokens, id: impl Into<ElementId>, fill: Option<Hsla>, tip: &'static str, on: bool) -> folio_ui::Tap {
    folio_ui::tap(id)
        .size(px(22.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius_full)
        .border_2()
        .border_color(if on { t.text_strong } else { gpui::transparent_black() })
        .cursor_pointer()
        .hover(|s| s.border_color(t.text_faint))
        .tooltip(Tooltip::text(tip))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(match fill {
            Some(c) => div().size(px(16.)).rounded(t.radius_full).bg(c),
            None => div().size(px(16.)).rounded(t.radius_full).bg(t.surface).border_1().border_dashed().border_color(t.text_faint),
        })
}

impl CanvasView {
    /// The colour row of the selection bar (cards, groups and connectors alike).
    fn color_row(&self, t: &Tokens, pal: &Pal, cur: (Option<String>, Option<String>), cx: &mut Context<Self>) -> gpui::Div {
        let (hex, preset) = cur;
        let mut row = div().flex().items_center().gap(px(2.)).px(px(2.));
        row = row.child(color_dot(t, "cv-c-none", None, folio_i18n::tr_static!("views-canvas-dot-none"), hex.is_none() && preset.is_none()).on_click(cx.listener(|v, _, _, cx| v.set_color_choice(ColorChoice::None, cx))));
        for p in cv::PRESETS.iter() {
            let on = preset.as_deref() == Some(p.id);
            row = row.child(color_dot(t, SharedString::from(format!("cv-c-{}", p.id)), Some(paint::preset_color(p, pal)), p.name, on).on_click(cx.listener(move |v, _, _, cx| v.set_color_choice(ColorChoice::Preset(p.id), cx))));
        }
        let custom = preset.is_none() && hex.is_some();
        let cc = hex.as_deref().and_then(paint::hex);
        row.child(
            color_dot(t, "cv-c-custom", cc.or(Some(t.surface_hover)), folio_i18n::tr_static!("views-canvas-dot-custom"), custom)
                .child(div().absolute().child(Icon::new(IconName::Plus).size(px(11.)).color(if cc.is_some() { t.text_strong } else { t.text_secondary })))
                .relative()
                .on_click(cx.listener(|v, _, _, cx| v.toggle_popup(Popup::Fill, cx))),
        )
    }

    fn render_block(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let d = &self.doc.data;
        let summary = if self.error.is_some() { folio_i18n::tr_static!("views-canvas-cannot-read").to_string() } else { d.summary() };
        let empty = d.is_empty() && self.error.is_none();
        let root = self.root.clone();
        let mut body = div().relative().flex_1().min_h_0().overflow_hidden().bg(t.bg_content);
        if let Some(e) = &self.error {
            body = body.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .px(px(24.))
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::TriangleAlert).size(t.icon_lg).color(t.warning))
                    .child(folio_i18n::tr_static!("views-canvas-unreadable-block"))
                    .child(div().text_color(t.text_faint).text_size(t.text_xs).child(SharedString::from(e.clone()))),
            );
        } else {
            body = body.child(self.surface(cx));
            if empty {
                body = body.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .text_color(t.text_faint)
                        .text_size(t.text_sm)
                        .child(Icon::new(IconName::Pencil).size(t.icon_xl).color(t.text_faint))
                        .child(folio_i18n::tr_static!("views-canvas-empty-block")),
                );
            }
        }
        div()
            .id("canvas-block")
            .relative()
            .w_full()
            .h(px(BLOCK_H))
            .my(px(4.))
            .flex()
            .flex_col()
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .overflow_hidden()
            .child(canvas(move |b, _, _| root.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(
                div()
                    .h(px(crate::canvas_view::HEADER_H))
                    .flex_none()
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(glyph(Glyph::Shape(2), t.text_faint, 16.))
                    .child(div().text_size(t.text_lg).text_color(t.text_strong).child(folio_i18n::tr_static!("views-canvas-title")))
                    .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(summary)))
                    .child(
                        text_button(t, "cv-open", Some(IconName::Maximize2), word(t, folio_i18n::tr_static!("views-canvas-fullscreen")), false)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(CanvasEvent::Fullscreen(true)))),
                    ),
            )
            .child(body)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .into_any_element()
    }

    fn render_top(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let d = &self.doc.data;
        let searching = self.search.is_some();
        div()
            .h(px(52.))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(t.border_subtle)
            .bg(t.bg_content)
            .child(
                text_button(t, "cv-back", Some(IconName::ArrowLeft), word(t, folio_i18n::tr_static!("views-canvas-back-to-page")), false)
                    .tooltip(Tooltip::with_kbd(folio_i18n::tr_static!("views-canvas-back-to-page"), "Esc"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CanvasEvent::Fullscreen(false)))),
            )
            .child(sep(t))
            .child(div().text_size(t.text_lg).text_color(t.text_strong).child(folio_i18n::tr_static!("views-canvas-title")))
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(if self.error.is_some() { folio_i18n::tr!("views-canvas-readonly-cannot-read") } else { d.summary() })))
            .when(!self.read_only(), |row| {
                row.child(
                    text_button(t, "cv-tpl", Some(IconName::Sparkles), word(t, folio_i18n::tr_static!("views-canvas-templates")), self.popup == Some(Popup::Templates))
                        .on_click(cx.listener(|v, _, _, cx| v.toggle_popup(Popup::Templates, cx))),
                )
            })
            .child(
                text_button(t, "cv-search", Some(IconName::Search), word(t, folio_i18n::tr_static!("common-search")), searching)
                    .tooltip(Tooltip::with_kbd(folio_i18n::tr_static!("views-canvas-search-tip"), crate::wording::shortcut("Mod+F")))
                    .on_click(cx.listener(|v, _, window, cx| if v.search.is_some() { v.close_search(window, cx) } else { v.open_search(window, cx) })),
            )
            .child(
                text_button(t, "cv-export", Some(IconName::Download), word(t, folio_i18n::tr_static!("views-canvas-export")), self.popup == Some(Popup::Export))
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_popup(Popup::Export, cx))),
            )
            .into_any_element()
    }

    fn render_tools(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = bar(t).flex_col();
        let ep = self.tool_epoch;
        // The mockup's order; the dot marks what is new.
        let tools: [(Tool, Result<IconName, Glyph>, bool); 12] = [
            (Tool::Select, Err(Glyph::Pointer), false),
            (Tool::Hand, Err(Glyph::Hand), false),
            (Tool::Text, Ok(IconName::Type), true),
            (Tool::Page, Ok(IconName::FileText), true),
            (Tool::Link, Ok(IconName::Link), true),
            (Tool::File, Ok(IconName::Paperclip), true),
            (Tool::Shape, Err(shape_glyph(&self.shape)), false),
            (Tool::Connector, Err(edge_glyph(&self.edge_style)), false),
            (Tool::Frame, Err(Glyph::Frame), true),
            (Tool::Pen, Ok(IconName::Pencil), false),
            (Tool::Marker, Ok(IconName::Highlighter), false),
            (Tool::Eraser, Err(Glyph::Eraser), false),
        ];
        for (i, (tool, icon, new)) in tools.into_iter().enumerate() {
            if i == 2 || i == 6 || i == 9 {
                col = col.child(div().h(px(1.)).w(px(22.)).my(px(3.)).bg(t.border));
            }
            let asking = matches!((tool, self.popup), (Tool::Page, Some(Popup::PagePick)) | (Tool::Link, Some(Popup::LinkUrl)));
            col = col.child(tool_button(t, ("cv-tool", i), icon, tool.label(), self.tool == tool || asking, ep).when(new, |b| b.child(new_dot(t))).on_click(cx.listener(move |v, _, window, cx| {
                if tool == Tool::Page {
                    v.ask(Popup::PagePick, window, cx);
                } else if tool == Tool::Link {
                    v.ask(Popup::LinkUrl, window, cx);
                } else if tool == Tool::Shape && v.tool == Tool::Shape {
                    v.toggle_popup(Popup::Shapes, cx);
                } else if tool == Tool::Connector && v.tool == Tool::Connector {
                    v.toggle_popup(Popup::EdgeStyle, cx);
                } else {
                    v.set_tool(tool, cx);
                }
            })));
        }
        div().absolute().left(px(14.)).top(px(14.)).child(slide_in(col, "cv-tools-in", t, Edge::Left, px(8.), t.motion_slow)).into_any_element()
    }

    /// The bar for the selection, or the pen's options.
    fn render_context(&self, t: &Tokens, pal: &Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.read_only() {
            return None;
        }
        let mut row = bar(t);
        let key: &str;
        if matches!(self.tool, Tool::Pen | Tool::Marker) {
            key = "pen";
            let marker = self.tool == Tool::Marker;
            let cur = if marker { self.marker_color.clone() } else { self.pen_color.clone() };
            for (i, (c, tip)) in ink_swatches(t, marker).into_iter().enumerate() {
                let on = c.eq_ignore_ascii_case(&cur);
                let c2 = c.clone();
                row = row.child(swatch(t, pal, ("cv-ink", i), Some(&c), tip, on, true).on_click(cx.listener(move |v, _, _, cx| {
                    if v.tool == Tool::Marker {
                        v.marker_color = c2.clone();
                    } else {
                        v.pen_color = c2.clone();
                    }
                    cx.notify();
                })));
            }
            if !marker {
                row = row.child(sep(t));
                for (i, (w, label)) in PEN_WIDTHS.iter().zip([folio_i18n::tr_static!("views-canvas-pen-thin"), folio_i18n::tr_static!("views-canvas-pen-medium"), folio_i18n::tr_static!("views-canvas-pen-thick")]).enumerate() {
                    let w = *w;
                    row = row.child(text_button(t, ("cv-w", i), None, label, (self.pen_width - w).abs() < 1e-6).on_click(cx.listener(move |v, _, _, cx| {
                        v.pen_width = w;
                        cx.notify();
                    })));
                }
            }
        } else if let Some(eid) = self.sel_edge.clone() {
            key = "edge";
            let e = self.doc.data.edges.iter().find(|e| e.id == eid);
            let style = e.map(|e| e.style.clone()).unwrap_or_default();
            let cur = e.map(|e| (e.color.clone(), e.preset().map(|p| p.id.to_string()))).unwrap_or_default();
            let ends = e.map(|e| e.arrows()).unwrap_or((false, true));
            row = row.child(self.color_row(t, pal, cur, cx)).child(sep(t)).child(div().px(px(4.)).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-canvas-arrowhead")));
            for (i, (label, tip, a)) in [("—", folio_i18n::tr_static!("views-canvas-head-none"), (false, false)), ("→", folio_i18n::tr_static!("views-canvas-head-end"), (false, true)), ("↔", folio_i18n::tr_static!("views-canvas-head-both"), (true, true))].into_iter().enumerate() {
                row = row.child(text_button(t, ("cv-end", i), None, label, ends == a).tooltip(Tooltip::text(tip)).on_click(cx.listener(move |v, _, _, cx| v.set_ends(a, cx))));
            }
            row = row.child(sep(t));
            for (i, s) in [EdgeStyle::Straight, EdgeStyle::Arrow, EdgeStyle::Curve, EdgeStyle::Bezier].into_iter().enumerate() {
                let on = s == style;
                let s2 = s.clone();
                row = row.child(tool_button(t, ("cv-es", i), Err(edge_glyph(&s)), s.label(), on, 0).on_click(cx.listener(move |v, _, _, cx| v.set_edge_kind(s2.clone(), cx))));
            }
            row = row
                .child(sep(t))
                .child(text_button(t, "cv-elabel", Some(IconName::Type), folio_i18n::tr_static!("views-canvas-edge-label"), false).on_click(cx.listener(move |v, _, window, cx| v.start_edit(&eid, true, false, window, cx))))
                .child(sep(t))
                .child(IconButton::new("cv-edel", IconName::Trash2).tooltip(folio_i18n::tr_static!("views-canvas-edge-delete")).on_click(cx.listener(|v, _, _, cx| v.delete_selection(cx))));
        } else if !self.sel.is_empty() || !self.sel_strokes.is_empty() {
            key = "sel";
            let d = &self.doc.data;
            let nodes: Vec<&cv::Node> = d.nodes.iter().filter(|n| self.sel.contains(&n.id)).collect();
            let shapes = nodes.iter().any(|n| n.ty == NodeType::Shape);
            let locked = self.selection_locked();
            let grouped = self.selection_grouped();
            let cur = nodes.first().and_then(|n| n.color.clone());
            let ns = self.sel_strokes.len();
            row = row.child(div().px(px(6.)).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(if nodes.is_empty() {
                folio_i18n::tr!("views-canvas-sel-strokes", count = ns)
            } else if ns > 0 {
                folio_i18n::tr!("views-canvas-sel-items", count = nodes.len() + ns)
            } else if nodes.len() == 1 {
                match nodes[0].ty {
                    NodeType::Shape => nodes[0].shape.label().to_string(),
                    NodeType::Text => folio_i18n::tr_static!("views-canvas-kind-note").into(),
                    NodeType::Image => folio_i18n::tr_static!("views-canvas-kind-image").into(),
                    NodeType::Frame => folio_i18n::tr_static!("views-canvas-kind-group").into(),
                    NodeType::Page => folio_i18n::tr_static!("views-canvas-kind-page").into(),
                    NodeType::Link => folio_i18n::tr_static!("views-canvas-kind-link").into(),
                    NodeType::File => folio_i18n::tr_static!("views-canvas-kind-file").into(),
                    NodeType::FolioBlock => folio_i18n::tr_static!("views-canvas-kind-block").into(),
                    NodeType::Other(_) => folio_i18n::tr_static!("views-canvas-kind-item").into(),
                }
            } else {
                folio_i18n::tr!("views-canvas-sel-items", count = nodes.len())
            })));
            if !locked && !nodes.is_empty() {
                // Pictures have no fill.
                let fillable = nodes.iter().any(|n| n.ty != NodeType::Image);
                let preset = nodes.first().and_then(|n| n.preset()).map(|p| p.id.to_string());
                if fillable {
                    row = row.child(self.color_row(t, pal, (cur.clone(), preset), cx)).child(sep(t));
                }
                if nodes.len() == 1 {
                    let id = nodes[0].id.clone();
                    match nodes[0].ty {
                        NodeType::Page | NodeType::File => {
                            row = row.child(text_button(t, "cv-open-card", Some(IconName::ExternalLink), folio_i18n::tr_static!("common-open"), false).on_click(cx.listener(move |v, _, _, cx| {
                                v.open_card(&id, cx);
                            })));
                        }
                        NodeType::Link => {
                            let id2 = id.clone();
                            row = row
                                .child(text_button(t, "cv-open-card", Some(IconName::ExternalLink), folio_i18n::tr_static!("views-canvas-open-browser"), false).on_click(cx.listener(move |v, _, _, cx| {
                                    v.open_card(&id, cx);
                                })))
                                .child(IconButton::new("cv-relink", IconName::Download).tooltip(folio_i18n::tr_static!("views-canvas-refresh-preview")).on_click(cx.listener(move |v, _, _, cx| v.fetch_link(&id2, cx))));
                        }
                        _ => {}
                    }
                }
                if shapes {
                    let s = nodes.iter().find(|n| n.ty == NodeType::Shape).map(|n| n.shape.clone()).unwrap_or_default();
                    row = row.child(tool_button(t, "cv-shape", Err(shape_glyph(&s)), folio_i18n::tr_static!("views-canvas-change-shape"), self.popup == Some(Popup::Shapes), 0).on_click(cx.listener(|v, _, _, cx| v.toggle_popup(Popup::Shapes, cx))));
                }
                if nodes.len() == 1 && !matches!(nodes[0].ty, NodeType::Image | NodeType::Page | NodeType::Link | NodeType::File) {
                    let id = nodes[0].id.clone();
                    let tip = match nodes[0].ty {
                        NodeType::Frame => folio_i18n::tr_static!("views-canvas-edit-group"),
                        NodeType::Text => folio_i18n::tr_static!("views-canvas-edit-md"),
                        _ => folio_i18n::tr_static!("views-canvas-edit-text"),
                    };
                    row = row.child(IconButton::new("cv-edit", IconName::Type).tooltip(tip).on_click(cx.listener(move |v, _, window, cx| v.start_edit(&id, false, false, window, cx))));
                }
                row = row
                    .child(IconButton::new("cv-rot", IconName::RefreshCw).tooltip(folio_i18n::tr_static!("views-canvas-rotate")).on_click(cx.listener(|v, _, _, cx| v.rotate_selection(cx))))
                    .child(sep(t))
                    .child(IconButton::new("cv-front", IconName::ArrowUp).tooltip(folio_i18n::tr_static!("views-canvas-to-front")).on_click(cx.listener(|v, _, _, cx| v.reorder_selection(true, cx))))
                    .child(IconButton::new("cv-back2", IconName::ArrowDown).tooltip(folio_i18n::tr_static!("views-canvas-to-back")).on_click(cx.listener(|v, _, _, cx| v.reorder_selection(false, cx))));
            }
            if nodes.len() > 1 || grouped {
                row = row.child(IconButton::new("cv-group", IconName::Layers).selected(grouped).tooltip(if grouped { folio_i18n::tr_static!("views-canvas-ungroup") } else { folio_i18n::tr_static!("views-canvas-group") }).on_click(cx.listener(|v, _, _, cx| v.toggle_group(cx))));
            }
            if !nodes.is_empty() {
                row = row.child(IconButton::new("cv-lock", IconName::Lock).selected(locked).tooltip(if locked { folio_i18n::tr_static!("views-canvas-unlock") } else { folio_i18n::tr_static!("views-canvas-lock") }).on_click(cx.listener(|v, _, _, cx| v.toggle_lock(cx)))).child(sep(t));
            }
            row = row
                .child(text_button(t, "cv-cut", None, folio_i18n::tr_static!("common-cut"), false).tooltip(Tooltip::with_kbd(folio_i18n::tr_static!("common-cut"), crate::wording::shortcut("Mod+X"))).on_click(cx.listener(|v, _, _, cx| v.cut_selection(cx))))
                .child(text_button(t, "cv-copy", None, folio_i18n::tr_static!("common-copy"), false).tooltip(Tooltip::with_kbd(folio_i18n::tr_static!("common-copy"), crate::wording::shortcut("Mod+C"))).on_click(cx.listener(|v, _, _, cx| {
                    v.copy_selection(cx);
                })))
                .child(IconButton::new("cv-dup", IconName::Copy).tooltip(folio_i18n::tr_static!("common-duplicate")).on_click(cx.listener(|v, _, _, cx| v.duplicate_selection(cx))))
                .when(!locked, |r| r.child(IconButton::new("cv-del", IconName::Trash2).tooltip(folio_i18n::tr_static!("views-canvas-delete")).on_click(cx.listener(|v, _, _, cx| v.delete_selection(cx)))));
        } else {
            return None;
        }
        // Between the tool palette and the visible right edge, so a wide bar never covers the palette.
        let el = div().absolute().top(px(14.)).left(px(68.)).right(px(12. + self.hidden_edges().0)).flex().justify_center().child(pop_in(row, SharedString::from(format!("cv-ctx-{key}")), t));
        Some(el.into_any_element())
    }

    fn render_popup(&self, t: &Tokens, pal: &Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.popup?;
        if p == Popup::Menu {
            return self.render_menu(cx);
        }
        if matches!(p, Popup::PagePick | Popup::LinkUrl) {
            return self.render_ask(t, cx);
        }
        let card = |w: f32| div().w(px(w)).p(px(8.)).rounded(t.radius_lg).bg(t.surface_raised).border_1().border_color(t.border).shadow(t.shadow_raised()).occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let (el, top, right): (AnyElement, f32, bool) = match p {
            Popup::Fill => {
                let cur = self.sel_edge.as_ref().and_then(|e| self.doc.data.edges.iter().find(|x| &x.id == e)).map(|e| e.color.clone()).unwrap_or_else(|| self.sel.first().and_then(|id| self.doc.data.node(id)).and_then(|n| n.color.clone()));
                let mut grid = div().flex().flex_wrap().gap(px(6.));
                let edge = self.sel_edge.is_some();
                let list: Vec<(Option<String>, &'static str)> = if edge {
                    std::iter::once((None, folio_i18n::tr_static!("views-canvas-sw-auto"))).chain(ink_swatches(t, false).into_iter().skip(1).map(|(c, n)| (Some(c), n))).collect()
                } else {
                    fill_swatches(t)
                };
                for (i, (c, tip)) in list.into_iter().enumerate() {
                    let on = match (&c, &cur) {
                        (None, None) => true,
                        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                        _ => false,
                    };
                    let c2 = c.clone();
                    grid = grid.child(swatch(t, pal, ("cv-sw", i), c.as_deref(), tip, on, edge).on_click(cx.listener(move |v, _, _, cx| v.set_fill(c2.clone(), cx))));
                }
                (card(200.).child(div().pb(px(6.)).text_size(t.text_xs).text_color(t.text_faint).child(if self.sel_edge.is_some() { folio_i18n::tr_static!("views-canvas-other-edge-color") } else { folio_i18n::tr_static!("views-canvas-other-color") })).child(grid).into_any_element(), 62., false)
            }
            Popup::Shapes => {
                let mut col = card(180.).flex().flex_col().gap(px(2.));
                // The selected shape's kind (or the tool's, when nothing is selected).
                let cur = self.sel.iter().filter_map(|id| self.doc.data.node(id)).find(|n| n.ty == NodeType::Shape).map(|n| n.shape.clone()).unwrap_or_else(|| self.shape.clone());
                for (i, s) in [ShapeType::Rectangle, ShapeType::Ellipse, ShapeType::Diamond, ShapeType::Triangle].into_iter().enumerate() {
                    let on = s == cur;
                    let s2 = s.clone();
                    col = col.child(
                        folio_ui::tap(("cv-sh", i))
                            .h(px(32.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .text_size(t.text_sm)
                            .text_color(if on { t.accent } else { t.text })
                            .hover(|d| d.bg(t.surface_hover))
                            .child(glyph(shape_glyph(&s), if on { t.accent } else { t.text_secondary }, 18.))
                            .child(s.label())
                            .on_click(cx.listener(move |v, _, _, cx| v.set_shape_kind(s2.clone(), cx))),
                    );
                }
                (col.into_any_element(), if self.sel.is_empty() { 120. } else { 62. }, false)
            }
            Popup::EdgeStyle => {
                let mut col = card(180.).flex().flex_col().gap(px(2.));
                for (i, s) in [EdgeStyle::Arrow, EdgeStyle::Straight, EdgeStyle::Curve, EdgeStyle::Bezier].into_iter().enumerate() {
                    let on = s == self.edge_style;
                    let s2 = s.clone();
                    col = col.child(
                        folio_ui::tap(("cv-esp", i))
                            .h(px(32.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .text_size(t.text_sm)
                            .text_color(if on { t.accent } else { t.text })
                            .hover(|d| d.bg(t.surface_hover))
                            .child(glyph(edge_glyph(&s), if on { t.accent } else { t.text_secondary }, 18.))
                            .child(s.label())
                            .on_click(cx.listener(move |v, _, _, cx| v.set_edge_kind(s2.clone(), cx))),
                    );
                }
                (col.into_any_element(), 160., false)
            }
            Popup::Templates => {
                let mut col = card(240.).flex().flex_col().gap(px(2.));
                col = col.child(div().px(px(6.)).pb(px(4.)).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-canvas-tpl-note")));
                for (i, tpl) in Template::ALL.into_iter().enumerate() {
                    col = col.child(
                        folio_ui::tap(("cv-tp", i))
                            .h(px(34.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .text_size(t.text_sm)
                            .text_color(t.text)
                            .hover(|d| d.bg(t.surface_hover))
                            .child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.text_faint))
                            .child(tpl.label())
                            .on_click(cx.listener(move |v, _, _, cx| v.insert_template(tpl, cx))),
                    );
                }
                (col.into_any_element(), 4., true)
            }
            Popup::Export => {
                let mut col = card(240.).flex().flex_col().gap(px(2.));
                for (i, (label, svg)) in [(folio_i18n::tr_static!("views-canvas-export-png"), false), (folio_i18n::tr_static!("views-canvas-export-svg"), true)].into_iter().enumerate() {
                    col = col.child(
                        folio_ui::tap(("cv-ex", i))
                            .h(px(34.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .text_size(t.text_sm)
                            .text_color(t.text)
                            .hover(|d| d.bg(t.surface_hover))
                            .child(Icon::new(IconName::Download).size(t.icon_sm).color(t.text_faint))
                            .child(label)
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.popup = None;
                                v.export(svg, cx);
                            })),
                    );
                }
                col = col.child(div().px(px(8.)).pt(px(4.)).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-canvas-export-note")));
                (col.into_any_element(), 4., true)
            }
            Popup::Menu | Popup::PagePick | Popup::LinkUrl => return None,
        };
        let wrap = div().absolute().top(px(top + if right { 0. } else { 0. }));
        let wrap = if right { wrap.right(px(14.)) } else { wrap.left_0().right_0().flex().justify_center() };
        Some(wrap.child(pop_in(div().child(el), replay_id("cv-pop", self.popup_epoch), t)).into_any_element())
    }

    /// The page picker or the address field, under the top bar.
    fn render_ask(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.asking.as_ref()?;
        let pick = self.popup == Some(Popup::PagePick);
        let mut col = div()
            .w(px(360.))
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().px(px(4.)).text_size(t.text_xs).text_color(t.text_faint).child(if pick { folio_i18n::tr_static!("views-canvas-ask-page") } else { folio_i18n::tr_static!("views-canvas-ask-link") }))
            .child(
                div()
                    .h(px(32.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(t.radius_md)
                    .bg(t.bg_content)
                    .border_1()
                    .border_color(t.accent)
                    .child(Icon::new(if pick { IconName::Search } else { IconName::Link }).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().min_w_0().text_size(t.text_sm).child(a.editor.clone())),
            );
        if pick {
            if a.hits.is_empty() {
                col = col.child(div().px(px(8.)).py(px(6.)).text_size(t.text_sm).text_color(t.text_faint).child(if self.dir.is_none() { folio_i18n::tr_static!("views-canvas-loading-pages") } else { folio_i18n::tr_static!("views-canvas-no-page-named") }));
            }
            for (i, h) in a.hits.iter().enumerate() {
                let id = h.id.clone();
                let title = if h.title.trim().is_empty() { folio_i18n::tr_static!("common-untitled").to_string() } else { h.title.trim().to_string() };
                col = col.child(
                    folio_ui::tap(("cv-pick", i))
                        .h(px(32.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .text_size(t.text_sm)
                        .text_color(t.text)
                        .when(i == 0, |d| d.bg(t.surface_hover))
                        .hover(|d| d.bg(t.surface_hover))
                        .child(match &h.emoji {
                            Some(e) => div().w(px(16.)).child(folio_ui::Glyph::new(e.clone()).size(px(16.))).into_any_element(),
                            None => Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint).into_any_element(),
                        })
                        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(title)))
                        .on_click(cx.listener(move |v, _, window, cx| v.answer(Some(id.clone()), window, cx))),
                );
            }
            col = col.child(div().px(px(8.)).pt(px(2.)).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-canvas-pick-hint")));
        } else {
            col = col.child(div().px(px(8.)).pt(px(2.)).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-canvas-link-hint")));
        }
        let wrap = div().absolute().top(px(14.)).left_0().right_0().flex().justify_center();
        Some(wrap.child(pop_in(col, replay_id("cv-ask", self.popup_epoch), t)).into_any_element())
    }

    fn render_corner(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let pct = format!("{:.0} %", self.cam.scale * 100.);
        let zoom = bar(t)
            .child(IconButton::new("cv-zout", IconName::Minus).tooltip(folio_i18n::tr_static!("views-canvas-zoom-out")).on_click(cx.listener(|v, _, _, cx| v.zoom_by(0.8, cx))))
            .child(
                folio_ui::tap("cv-zpct")
                    .w(px(56.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .hover(|s| s.bg(t.surface_hover))
                    .tooltip(Tooltip::text(folio_i18n::tr_static!("views-canvas-zoom-100")))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(SharedString::from(pct))
                    .on_click(cx.listener(|v, _, _, cx| v.zoom_reset(cx))),
            )
            .child(IconButton::new("cv-zin", IconName::Plus).tooltip(folio_i18n::tr_static!("views-canvas-zoom-in")).on_click(cx.listener(|v, _, _, cx| v.zoom_by(1.25, cx))))
            .child(sep(t))
            .child(IconButton::new("cv-fit", IconName::Maximize2).tooltip(folio_i18n::tr_static!("views-canvas-fit")).on_click(cx.listener(|v, _, _, cx| v.fit(cx))))
            .child(IconButton::new("cv-grid", IconName::LayoutGrid).selected(self.grid).tooltip(folio_i18n::tr_static!("views-canvas-grid")).on_click(cx.listener(|v, _, _, cx| {
                v.grid = !v.grid;
                cx.notify();
            })));
        let history = bar(t)
            .child(IconButton::new("cv-undo", IconName::Undo2).disabled(!self.doc.can_undo() || self.read_only()).tooltip(folio_i18n::tr_static!("common-undo")).on_click(cx.listener(|v, _, _, cx| v.undo(cx))))
            .child(IconButton::new("cv-redo", IconName::Redo2).disabled(!self.doc.can_redo() || self.read_only()).tooltip(folio_i18n::tr_static!("common-redo")).on_click(cx.listener(|v, _, _, cx| v.redo(cx))));
        // Quill's button floats over this corner: the bar stays at its left.
        let quill = crate::quill::inline_view::hub(cx).map_or(0., |h| h.read(cx).look.button_width());
        div()
            .absolute()
            .left(px(14.))
            .right(px(14. + quill))
            .bottom(px(14.))
            .flex()
            .items_end()
            .justify_between()
            .child(history)
            .child(zoom)
            .into_any_element()
    }

    fn render_search(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.search.as_ref()?;
        let count = if s.editor.read(cx).text().trim().is_empty() {
            String::new()
        } else if s.hits.is_empty() {
            folio_i18n::tr_static!("views-canvas-no-results").into()
        } else {
            folio_i18n::tr!("views-canvas-search-count", n = s.ix + 1, total = s.hits.len())
        };
        let el = bar(t)
            .w(px(320.))
            .px(px(10.))
            .gap(px(8.))
            .child(Icon::new(IconName::Search).size(t.icon_sm).color(t.text_faint))
            .child(div().flex_1().min_w_0().text_size(t.text_sm).child(s.editor.clone()))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).whitespace_nowrap().child(SharedString::from(count)))
            .child(IconButton::new("cv-snext", IconName::ChevronDown).tooltip(folio_i18n::tr_static!("views-canvas-next-hit")).on_click(cx.listener(|v, _, _, cx| v.next_hit(cx))))
            .child(IconButton::new("cv-sclose", IconName::X).tooltip(folio_i18n::tr_static!("views-canvas-close-esc")).on_click(cx.listener(|v, _, window, cx| v.close_search(window, cx))));
        Some(div().absolute().top(px(14.)).right(px(14.)).child(pop_in(el, "cv-search-in", t)).into_any_element())
    }

    fn render_editor(&self, t: &Tokens, pal: &Pal) -> Option<AnyElement> {
        let e = self.editing.as_ref()?;
        let (b, _, shape) = self.editing_box()?;
        let k = self.cam.scale as f32;
        let (fill, text_c) = if e.edge {
            (t.surface_raised, t.text)
        } else {
            match self.doc.data.node(&e.id) {
                Some(n) => paint::node_colors(n, pal),
                None => return None,
            }
        };
        let fill = if fill.a < 0.5 { t.surface_raised } else { fill };
        let pad = if e.edge { 6. } else { paint::PAD * k.clamp(0.5, 2.) };
        let min_w = 160.;
        let (w, h) = (f32::from(b.size.width).max(min_w), f32::from(b.size.height).max(40.));
        let el = div()
            .absolute()
            .left(b.origin.x)
            .top(b.origin.y)
            .w(px(w))
            .min_h(px(h))
            .p(px(pad))
            .rounded(t.radius_md)
            .bg(fill)
            .border_2()
            .border_color(t.accent)
            .shadow(t.shadow_raised())
            .occlude()
            .text_color(text_c)
            .text_size(px((paint::FONT * k).clamp(11., 28.)))
            .when(shape, |d| d.flex().flex_col().justify_center())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(e.editor.clone())
            .child(div().pt(px(4.)).text_size(px(10.5)).text_color(paint::alpha(text_c, 0.55)).child(folio_i18n::tr_static!("views-canvas-editor-hint")));
        Some(el.into_any_element())
    }

    /// How much of the view's right and bottom is off screen (covered by the right panel or scrolled away).
    fn hidden_edges(&self) -> (f32, f32) {
        let (b, v) = (self.bounds.get(), self.visible.get());
        if v.size.width <= px(0.) {
            return (0., 0.);
        }
        ((f32::from(b.right()) - f32::from(v.right())).max(0.), (f32::from(b.bottom()) - f32::from(v.bottom())).max(0.))
    }

    /// A page card being edited in place: the page's live view over the card, scrolling inside it.
    fn render_page_edit(&self, t: &Tokens) -> Option<AnyElement> {
        let e = self.page_edit.as_ref()?;
        let n = self.doc.data.node(&e.id)?;
        let b = paint::screen_rect(&self.cam, point(px(0.), px(0.)), &cv::geom::node_aabb(n));
        let (w, h) = (f32::from(b.size.width).max(320.), f32::from(b.size.height).max(220.));
        // Inside the view, even when the card is partly off screen or smaller than the editor.
        let view = self.bounds.get().size;
        let (hid_r, hid_b) = self.hidden_edges();
        let x = f32::from(b.origin.x).min(f32::from(view.width) - hid_r - w - 12.).max(8.);
        let y = f32::from(b.origin.y).min(f32::from(view.height) - hid_b - h - 12.).max(8.);
        let el = div()
            .id("cv-page-edit")
            .size_full()
            .p(px(6.))
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .overflow_y_scroll()
            .child(div().flex().flex_col().flex_none().child(e.view.clone()));
        // The animation moves its own element: the place is the outer one's.
        let place = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(pop_in(el, "cv-page-edit-in", t));
        Some(place.into_any_element())
    }

    /// A `[[link]]` to no page was clicked: offer to make it.
    fn render_missing_link(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (title, (x, y)) = self.missing_link.as_ref()?;
        let el = bar(t)
            .px(px(12.))
            .gap(px(8.))
            .text_size(t.text_sm)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().text_color(t.text_muted).child(SharedString::from(folio_i18n::tr!("views-canvas-no-page-titled", title = title.as_str()))))
            .child(folio_ui::primitives::Button::new("cv-mk-page", folio_i18n::tr_static!("views-canvas-create-page")).primary().sm().on_click(cx.listener(|v, _, _, cx| v.create_linked_page(cx))))
            .child(IconButton::new("cv-mk-x", IconName::X).tooltip(folio_i18n::tr_static!("common-close")).on_click(cx.listener(|v, _, _, cx| {
                v.missing_link = None;
                cx.notify();
            })));
        Some(div().absolute().left(px(*x as f32)).top(px(*y as f32 + 12.)).child(pop_in(el, "cv-mk-in", t)).into_any_element())
    }

    fn render_status(&self, t: &Tokens) -> Option<AnyElement> {
        let (msg, at) = self.status.as_ref()?;
        let el = div()
            .absolute()
            .bottom(px(70.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(pop_in(div().px(px(12.)).py(px(6.)).rounded(t.radius_full).bg(t.surface_raised).border_1().border_color(t.border).shadow(t.shadow_raised()).text_size(t.text_xs).text_color(t.text).child(SharedString::from(msg.clone())), replay_id("cv-status", self.status_n), t));
        let _ = at;
        Some(el.into_any_element())
    }

    fn render_full(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = Pal::of(t);
        let _ = window;
        let mut body = div().relative().flex_1().min_h_0().overflow_hidden().child(self.surface(cx)).child(folio_ui::touch::direct());
        if self.read_only() {
            body = body.child(
                div().absolute().top(px(14.)).left_0().right_0().flex().justify_center().child(
                    bar(t).px(px(12.)).gap(px(8.)).text_size(t.text_sm).text_color(t.text_muted).child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.warning)).child(SharedString::from(folio_i18n::tr!("views-canvas-unreadable-overlay", error = self.error.clone().unwrap_or_default()))),
                ),
            );
        } else {
            body = body.child(self.render_tools(t, cx));
            if let Some(c) = self.render_context(t, &pal, cx) {
                body = body.child(c);
            }
            if self.doc.data.is_empty() && self.gesture.is_none() && self.editing.is_none() {
                body = body.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .text_color(t.text_faint)
                        .text_size(t.text_sm)
                        .child(folio_i18n::tr_static!("views-canvas-empty-hint"))
                        .child(div().text_size(t.text_xs).child(SharedString::from(folio_i18n::tr!("views-canvas-pan-hint", key = crate::wording::shortcut("Mod"))))),
                );
            }
        }
        body = body.child(self.render_corner(t, cx)).children(self.render_editor(t, &pal)).children(self.render_page_edit(t)).children(self.render_missing_link(t, cx)).children(self.render_search(t, cx)).children(self.render_popup(t, &pal, cx)).children(self.render_status(t));
        div()
            .id("canvas-full")
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_key_down(cx.listener(|v, ev: &KeyDownEvent, window, cx| v.on_key_down(ev, window, cx)))
            .on_key_up(cx.listener(|v, ev: &KeyUpEvent, _, cx| v.on_key_up(ev, cx)))
            .on_action(cx.listener(|v, _: &CanvasUndo, _, cx| v.undo(cx)))
            .on_action(cx.listener(|v, _: &CanvasRedo, _, cx| v.redo(cx)))
            .on_action(cx.listener(|v, _: &CanvasCopy, _, cx| {
                if !v.typing() {
                    v.copy_selection(cx);
                }
            }))
            .on_action(cx.listener(|v, _: &CanvasCut, _, cx| {
                if !v.typing() {
                    v.cut_selection(cx);
                }
            }))
            .on_action(cx.listener(|v, _: &CanvasPaste, window, cx| {
                if !v.typing() {
                    v.paste(None, window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .child(self.render_top(t, cx))
            .child(body)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .into_any_element()
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.full { self.render_full(&t, window, cx) } else { self.render_block(&t, cx) }
    }
}
