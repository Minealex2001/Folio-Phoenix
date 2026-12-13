//! The timeline view: a bar per row from its start date to its end date, on a scale of days,
//! weeks or months (40, 20 or 8 px per day, as in the old app), optionally grouped.

use folio_core::database::value::{DateTime, MONTHS};
use folio_core::database::{board_columns, timeline_bars, view_rows, Zoom};
use folio_ui::{Tokens, mix};
use gpui::{AnyElement, Context, FontWeight, MouseButton, ParentElement, SharedString, Styled, div, prelude::*, px};

use super::cells;
use super::ui;
use super::view::DatabaseView;

const LANE_H: f32 = 32.;
const NAMES_W: f32 = 200.;

fn day_w(z: Zoom) -> f32 {
    match z {
        Zoom::Day => 40.,
        Zoom::Week => 20.,
        Zoom::Month => 8.,
    }
}

impl DatabaseView {
    pub(super) fn render_timeline(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let view = db.active_view();
        if view.timeline_start.as_deref().and_then(|p| db.property(p)).is_none() {
            return self.need_setting(t, "La línea de tiempo necesita una propiedad de fecha de inicio.", "Elegir en «Vista»", cx);
        }
        let zoom = view.timeline_zoom;
        let w = day_w(zoom);
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let bars = timeline_bars(db, view, &rows, self.ctx);
        let undated = rows.len() - bars.len();
        let today = self.today();
        let lo = bars.iter().map(|b| b.start).min().unwrap_or(today).min(today) - 7;
        let hi = bars.iter().map(|b| b.end).max().unwrap_or(today).max(today) + 14;
        // Align to the zoom's unit.
        let lo = match zoom {
            Zoom::Day => lo,
            Zoom::Week => lo - i64::from(DateTime::from_day(lo).weekday() - 1),
            Zoom::Month => {
                let (y, m, _) = DateTime::from_day(lo).ymd();
                folio_core::database::value::days_from_civil(y, i64::from(m), 1)
            }
        };
        let span = (hi - lo + 1) as f32 * w;

        // Lanes, grouped when the view says so.
        let mut lanes: Vec<(Option<(String, gpui::Hsla)>, Vec<usize>)> = Vec::new();
        match view.timeline_group_by.as_deref().and_then(|g| db.property(g)) {
            Some(gp) => {
                let dated: Vec<usize> = bars.iter().map(|b| b.row).collect();
                for c in board_columns(db, gp, &dated) {
                    if c.rows.is_empty() {
                        continue;
                    }
                    let color = if c.key.is_empty() { t.text_faint } else { cells::option_color(t, gp, &c.key) };
                    lanes.push((Some((c.label.clone(), color)), c.rows.clone()));
                }
            }
            None => lanes.push((None, bars.iter().map(|b| b.row).collect())),
        }

        // The scale.
        let mut scale = div().relative().h(px(26.)).w(px(span)).border_b_1().border_color(t.border_subtle);
        let mut d = lo;
        while d <= hi {
            let dt = DateTime::from_day(d);
            let (y, m, dn) = dt.ymd();
            let mark = match zoom {
                Zoom::Day => Some(dn.to_string()),
                Zoom::Week => (dt.weekday() == 1).then(|| format!("{dn} {}", MONTHS[(m - 1) as usize])),
                Zoom::Month => (dn == 1).then(|| format!("{} {y}", MONTHS[(m - 1) as usize])),
            };
            if let Some(text) = mark {
                scale = scale.child(
                    div()
                        .absolute()
                        .left(px((d - lo) as f32 * w))
                        .top_0()
                        .h_full()
                        .pl(px(4.))
                        .flex()
                        .items_center()
                        .border_l_1()
                        .border_color(t.border_subtle)
                        .text_size(t.text_xs)
                        .text_color(if d == today { t.accent } else { t.text_faint })
                        .child(SharedString::from(text)),
                );
            }
            d += 1;
        }

        let mut names = div().flex_none().w(px(NAMES_W)).flex().flex_col().border_r_1().border_color(t.border_subtle).child(div().h(px(26.)).border_b_1().border_color(t.border_subtle));
        let mut track = div().relative().flex().flex_col().w(px(span)).child(scale);
        for (group, members) in &lanes {
            if let Some((label, color)) = group {
                names = names.child(div().h(px(28.)).px(t.space_2).flex().items_center().child(ui::chip(t, label, *color)));
                track = track.child(div().h(px(28.)).w(px(span)).bg(mix(*color, t.surface_sunken, 0.04)));
            }
            for &ri in members {
                let Some(bar) = bars.iter().find(|b| b.row == ri) else { continue };
                let row = &db.rows[ri];
                let title = db.row_title(row);
                let title = if title.is_empty() { "Sin título".to_string() } else { title };
                let color = group.as_ref().map(|g| g.1).unwrap_or_else(|| ui::tint(t, ri));
                let (rid, rid2) = (row.id.clone(), row.id.clone());
                let open = self.sheet.as_deref() == Some(row.id.as_str());
                names = names.child(
                    div()
                        .id(SharedString::from(format!("db-tl-name-{}", row.id)))
                        .h(px(LANE_H))
                        .px(t.space_2)
                        .flex()
                        .items_center()
                        .truncate()
                        .text_size(t.text_sm)
                        .text_color(t.text_strong)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .when(open, |d| d.bg(t.accent_faint))
                        .child(SharedString::from(title.clone()))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_sheet(&rid, cx);
                        })),
                );
                let left = (bar.start - lo) as f32 * w;
                let width = ((bar.end - bar.start + 1) as f32 * w).max(6.);
                // A bar too short for its title has it written after it.
                let outside = width < 90.;
                let after = outside.then(|| {
                    div().absolute().left(px(left + width + 6.)).top_0().h(px(LANE_H)).flex().items_center().text_size(t.text_xs).text_color(t.text_secondary).whitespace_nowrap().child(SharedString::from(title.clone()))
                });
                track = track.child(
                    div().relative().h(px(LANE_H)).w(px(span)).children(after).child(
                        div()
                            .id(SharedString::from(format!("db-tl-bar-{}", row.id)))
                            .absolute()
                            .left(px(left))
                            .top(px(5.))
                            .h(px(LANE_H - 10.))
                            .w(px(width))
                            .px(t.space_1_5)
                            .flex()
                            .items_center()
                            .rounded(t.radius_sm)
                            .bg(mix(color, t.surface_raised, 0.35))
                            .border_1()
                            .border_color(if open { t.accent_border } else { mix(color, t.surface_raised, 0.6) })
                            .text_size(t.text_xs)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_strong)
                            .overflow_hidden()
                            .cursor_pointer()
                            .hover(|s| s.border_color(color))
                            .when(!outside, |d| d.child(div().truncate().child(SharedString::from(title))))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_sheet(&rid2, cx);
                            })),
                    ),
                );
            }
        }
        // Today's line.
        track = track.child(div().absolute().top_0().bottom_0().left(px((today - lo) as f32 * w + w / 2.)).w(px(1.)).bg(t.accent));

        let mut out = div().size_full().flex().flex_col();
        if bars.is_empty() {
            out = out.child(div().px(t.space_3).py(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child("Ninguna fila tiene fecha de inicio."));
        }
        if undated > 0 {
            out = out.child(div().px(t.space_3).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(if undated == 1 { "1 fila sin fecha no aparece aquí.".to_string() } else { format!("{undated} filas sin fecha no aparecen aquí.") })));
        }
        out.child(
            div()
                .id("db-tl-y")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(div().flex_none().flex().child(names).child(div().id("db-tl-x").flex_1().min_w_0().overflow_x_scroll().child(track))),
        )
        .into_any_element()
    }
}
