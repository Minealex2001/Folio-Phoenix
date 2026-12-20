//! How a `canvas` and a `database` block look in the page history (`history_view.rs`): instead
//! of their JSON or a bare "Bloque «canvas»", the canvas is drawn in miniature (the editor's own
//! drawing, turned nodes included) with its summary and texts, and the database shows its active
//! view as a compact table.

use folio_i18n::tr;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use folio_core::canvas::{Camera, CanvasData, NodeType};
use folio_ui::{Icon, IconName};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, SharedString, Styled, canvas, div, prelude::*, px};

use crate::canvas_paint::{self as paint, Pal, Scene};
use crate::canvas_raster::RasterCache;
use crate::theme::Theme;

/// Height of the miniature.
const MINI_H: f32 = 180.;
/// Texts listed under it, and rows / columns of a database table.
const MAX_TEXTS: usize = 6;
const MAX_ROWS: usize = 8;
const MAX_COLS: usize = 5;

thread_local! {
    /// Pictures of turned nodes for the history's miniatures.
    static RASTER: RefCell<RasterCache> = RefCell::new(RasterCache::default());
}

/// The texts of a canvas worth listing (nodes in reading order, then connector labels), cut.
pub fn canvas_texts(d: &CanvasData) -> Vec<String> {
    let mut nodes: Vec<&folio_core::canvas::Node> = d.nodes.iter().filter(|n| n.visible).collect();
    nodes.sort_by(|a, b| (a.ty != NodeType::Frame).cmp(&(b.ty != NodeType::Frame)).then(a.y.total_cmp(&b.y)).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<String> = Vec::new();
    for n in nodes {
        let t = n.shown_text().split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            continue;
        }
        let t = if folio_core::canvas::geom::is_todo(n) { format!("{} {t}", if n.folio_block_checked == Some(true) { "☑" } else { "☐" }) } else { t };
        out.push(cut(&t, 90));
    }
    out.extend(d.edges.iter().map(|e| e.label.trim()).filter(|l| !l.is_empty()).map(|l| format!("→ {}", cut(l, 60))));
    out
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max - 1).collect::<String>().trim_end()) }
}

/// One line for a canvas or database block in the history's "Antes:" note (instead of JSON).
pub fn before_line(kind: &str, text: &str) -> Option<String> {
    match kind {
        "canvas" => Some(match CanvasData::parse(text) {
            Ok(d) => {
                let texts = canvas_texts(&d);
                if texts.is_empty() { d.summary() } else { format!("{} · {}", d.summary(), texts.join(" · ")) }
            }
            Err(_) => folio_i18n::tr!("views-canvas-before-unreadable").into(),
        }),
        "database" => Some(match crate::database::table_of(text) {
            Some((head, rows)) => format!("{} · {}", tr!("views-canvas-db-rows", count = rows.len()), head.join(", ")),
            None => folio_i18n::tr!("views-canvas-before-db-unreadable").into(),
        }),
        _ => None,
    }
}

fn frame(theme: &Theme) -> gpui::Div {
    div().w_full().rounded(theme.radius).border_1().border_color(theme.border).bg(theme.surface).overflow_hidden().flex().flex_col()
}

fn header(theme: &Theme, icon: IconName, title: &str, detail: String) -> gpui::Div {
    div()
        .px(px(12.))
        .py(px(7.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(theme.divider)
        .text_size(theme.small_size)
        .child(Icon::new(icon).size(theme.icon_size).color(theme.text_muted))
        .child(div().text_color(theme.text_strong).font_weight(FontWeight::MEDIUM).child(SharedString::from(title.to_string())))
        .child(div().flex_1().min_w_0().truncate().text_color(theme.text_faint).child(SharedString::from(detail)))
}

/// A canvas block in the history: miniature, summary and texts.
pub fn canvas_read_only(source: &str, theme: &Theme) -> AnyElement {
    let data = match CanvasData::parse(source) {
        Ok(d) => d,
        Err(_) => {
            return frame(theme).child(header(theme, IconName::TriangleAlert, folio_i18n::tr_static!("views-canvas-title"), tr!("views-canvas-cannot-read"))).into_any_element();
        }
    };
    let texts = canvas_texts(&data);
    let summary = data.summary();
    let empty = data.is_empty();
    let data = std::rc::Rc::new(data);
    let mini = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let t = folio_ui::tokens(cx).clone();
            let pal = Pal::of(&t);
            let (w, h) = (f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64);
            let cam = match data.content_bounds() {
                Some(b) => Camera::fit(&b, w, h, 16., 1.),
                None => Camera { x: w / 2., y: h / 2., scale: 1. },
            };
            let stroke_bounds: Vec<_> = data.strokes.iter().map(|s| s.bounds()).collect();
            let (images, born, fading) = (HashMap::new(), HashMap::new(), HashSet::new());
            RASTER.with(|raster| {
                raster.borrow_mut().begin_frame();
                let scene = Scene {
                    data: &data,
                    cam,
                    sel: &[],
                    sel_edge: None,
                    hits: &[],
                    hit: None,
                    fading: &fading,
                    editing: None,
                    images: &images,
                    stroke_bounds: &stroke_bounds,
                    grid: false,
                    born: &born,
                    sel_t: 1.,
                    reduce_motion: true,
                    handles: false,
                    sel_strokes: &[],
                    raster: Some(raster),
                    still_images: true,
                    cards: None,
                    side_handles: None,
                    link_target: None,
                };
                paint::paint_scene(&scene, bounds, &pal, window, cx);
                raster.borrow_mut().drop_unused(window);
            });
        },
    )
    .w_full()
    .h(px(MINI_H));
    let mut el = frame(theme).child(header(theme, IconName::Pencil, folio_i18n::tr_static!("views-canvas-title"), summary));
    if !empty {
        el = el.child(div().bg(theme.editor_bg).child(mini));
    }
    if !texts.is_empty() {
        let more = texts.len().saturating_sub(MAX_TEXTS);
        let mut list = div().px(px(12.)).py(px(8.)).flex().flex_col().gap(px(2.)).border_t_1().border_color(theme.divider).text_size(theme.small_size).text_color(theme.text_muted);
        for t in texts.into_iter().take(MAX_TEXTS) {
            list = list.child(div().truncate().child(SharedString::from(t)));
        }
        if more > 0 {
            list = list.child(div().text_color(theme.text_faint).child(SharedString::from(tr!("views-canvas-more-texts", count = more))));
        }
        el = el.child(list);
    }
    el.into_any_element()
}

/// A database block in the history: its active view as a compact table.
pub fn database_read_only(source: &str, theme: &Theme) -> AnyElement {
    let Some((head, rows)) = crate::database::table_of(source) else {
        return frame(theme).child(header(theme, IconName::TriangleAlert, folio_i18n::tr_static!("views-canvas-db-title"), tr!("views-canvas-cannot-read"))).into_any_element();
    };
    let view = folio_core::database::Database::parse(source).map(|d| {
        let v = d.active_view();
        tr!("views-canvas-db-view", name = v.name.as_str(), kind = v.ty.label().to_lowercase())
    });
    let n = rows.len();
    let detail = format!("{} · {}", view.unwrap_or_default(), tr!("views-canvas-db-rows", count = n));
    let cols = head.len().min(MAX_COLS);
    let cell = |text: &str, strong: bool| {
        div()
            .flex_1()
            .min_w_0()
            .px(px(8.))
            .py(px(4.))
            .truncate()
            .when(strong, |d| d.font_weight(FontWeight::MEDIUM).text_color(theme.text_strong))
            .child(SharedString::from(cut(text, 60)))
    };
    let mut table = div().flex().flex_col().text_size(theme.small_size).text_color(theme.text);
    let mut hr = div().flex().bg(theme.code_bg).border_b_1().border_color(theme.divider);
    for h in head.iter().take(cols) {
        hr = hr.child(cell(h, true));
    }
    table = table.child(hr);
    for r in rows.iter().take(MAX_ROWS) {
        let mut row = div().flex().border_b_1().border_color(theme.divider);
        for c in 0..cols {
            row = row.child(cell(r.get(c).map(String::as_str).unwrap_or(""), false));
        }
        table = table.child(row);
    }
    let mut el = frame(theme).child(header(theme, IconName::Layers, folio_i18n::tr_static!("views-canvas-db-title"), detail)).child(table);
    let (more_rows, more_cols) = (n.saturating_sub(MAX_ROWS), head.len().saturating_sub(MAX_COLS));
    if more_rows > 0 || more_cols > 0 {
        let rows_s = tr!("views-canvas-db-more-rows", count = more_rows);
        let cols_s = tr!("views-canvas-db-more-cols", count = more_cols);
        let line = match (more_rows > 0, more_cols > 0) {
            (true, true) => tr!("views-canvas-db-more-both", rows = rows_s.as_str(), cols = cols_s.as_str()),
            (true, false) => tr!("views-canvas-db-more-one", what = rows_s.as_str()),
            _ => tr!("views-canvas-db-more-one", what = cols_s.as_str()),
        };
        el = el.child(div().px(px(12.)).py(px(5.)).text_size(theme.small_size).text_color(theme.text_faint).child(SharedString::from(line)));
    } else if n == 0 {
        el = el.child(div().px(px(12.)).py(px(5.)).text_size(theme.small_size).text_color(theme.text_faint).child(folio_i18n::tr_static!("views-canvas-db-no-rows")));
    }
    el.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_and_before_lines_read_well() {
        let src = r#"{"nodes":[{"id":"b","type":"text","x":0,"y":100,"width":200,"height":120,"text":"Abajo","shapeType":"rectangle"},{"id":"a","type":"folioBlock","x":0,"y":0,"width":200,"height":120,"shapeType":"rectangle","folioBlockType":"todo","folioBlockText":"Arriba","folioBlockChecked":true}],"edges":[{"id":"e","fromNodeId":"a","toNodeId":"b","label":"sigue","style":"arrow"}],"strokes":[]}"#;
        let d = CanvasData::parse(src).unwrap();
        assert_eq!(canvas_texts(&d), vec!["☑ Arriba".to_string(), "Abajo".into(), "→ sigue".into()]);
        let line = before_line("canvas", src).unwrap();
        assert!(line.starts_with("2 elementos, 1 conector · ☑ Arriba") && !line.contains('{'), "{line}");
        assert_eq!(before_line("canvas", "{roto").as_deref(), Some("lienzo que no se puede leer"));
        assert!(before_line("paragraph", "x").is_none());
    }
}
