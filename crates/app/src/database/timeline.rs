//! The timeline view: a bar per row from its start date to its end date, on a scale of days,
//! weeks or months (40, 20 or 8 px per day, as in the old app), optionally grouped.

use folio_i18n::tr;
use folio_core::database::value::{DateTime, months_short};
use folio_core::database::{BarDrag, board_columns, timeline_bars, view_rows, Zoom};
use folio_ui::{Tokens, mix};
use gpui::{AnyElement, Context, FontWeight, MouseButton, ParentElement, SharedString, Styled, div, prelude::*, px};

use super::cells;
use super::ui;
use super::view::{DRAG_SLOP, DatabaseView};

const LANE_H: f32 = 32.;
/// Width of the grip at each end of a bar (drag to change the start or the end).
const GRIP_W: f32 = 7.;

/// A bar pressed in the timeline: it becomes a drag past a few pixels; a press that does not
/// move opens the row. The drop is ONE change (one undo step).
pub struct BarPress {
    pub row: String,
    pub what: BarDrag,
    pub start_x: f32,
    pub day_w: f32,
    /// Days moved so far (whole days, live).
    pub days: i64,
    pub moved: bool,
}

/// Start and end of a bar while `press` drags it (the same rule as `Database::drag_bar`).
pub fn dragged(start: i64, end: i64, what: BarDrag, days: i64) -> (i64, i64) {
    match what {
        BarDrag::Move => (start + days, end + days),
        BarDrag::Start => (start + days.min(end - start), end),
        BarDrag::End => (start, end + days.max(start - end)),
    }
}

fn short_day(d: i64) -> String {
    let (_, m, dn) = DateTime::from_day(d).ymd();
    format!("{dn} {}", months_short()[(m - 1) as usize])
}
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
        let locked = self.locked();
        let db = self.db();
        let view = db.active_view();
        if view.timeline_start.as_deref().and_then(|p| db.property(p)).is_none() {
            return self.need_setting(t, &tr!("editor-db-ui-the-timeline-needs-a-start-date-prop"), &tr!("editor-db-ui-choose-in-view"), cx);
        }
        let zoom = view.timeline_zoom;
        let w = day_w(zoom);
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let mut bars = timeline_bars(db, view, &rows, self.ctx);
        let (can_start, can_end) = db.timeline_draggable(view);
        // The bar being dragged is drawn where it would drop.
        let live = self.bar.as_ref().filter(|b| b.moved);
        if let Some(b) = live
            && let Some(bar) = bars.iter_mut().find(|x| db.rows[x.row].id == b.row)
        {
            (bar.start, bar.end) = dragged(bar.start, bar.end, b.what, b.days);
        }
        let undated = rows.len() - bars.len();
        let today = self.today();
        let pad = if zoom == Zoom::Month { 0 } else { 7 };
        let lo = bars.iter().map(|b| b.start).min().unwrap_or(today).min(today) - pad;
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
                Zoom::Week => (dt.weekday() == 1).then(|| format!("{dn} {}", months_short()[(m - 1) as usize])),
                Zoom::Month => (dn == 1).then(|| format!("{} {y}", months_short()[(m - 1) as usize])),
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
                let title = if title.is_empty() { tr!("editor-db-ui-untitled") } else { title };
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
                let dragging = live.is_some_and(|b| b.row == row.id);
                // A bar too short for its title has it written after it.
                let outside = width < 90.;
                let after = (outside && !dragging).then(|| {
                    div().absolute().left(px(left + width + 6.)).top_0().h(px(LANE_H)).flex().items_center().text_size(t.text_xs).text_color(t.text_secondary).whitespace_nowrap().child(SharedString::from(title.clone()))
                });
                // While dragging: the dates it would get, after the bar.
                let dates = dragging.then(|| {
                    let text = if bar.start == bar.end { short_day(bar.start) } else { format!("{} – {}", short_day(bar.start), short_day(bar.end)) };
                    // Next to the edge being dragged (before the bar when the start moves and there is room).
                    let before = live.is_some_and(|b| b.what != BarDrag::End) && left > 130.;
                    div()
                        .absolute()
                        .when(before, |d| d.right(px(span - left + 6.)))
                        .when(!before, |d| d.left(px(left + width + 6.)))
                        .top(px(6.))
                        .h(px(LANE_H - 12.))
                        .px(t.space_1_5)
                        .flex()
                        .items_center()
                        .rounded(t.radius_xs)
                        .bg(t.surface_raised)
                        .border_1()
                        .border_color(t.accent_border)
                        .text_size(t.text_2xs)
                        .text_color(t.text_strong)
                        .whitespace_nowrap()
                        .child(SharedString::from(text))
                });
                let movable = !locked && can_start;
                let grip = |id: String, what: BarDrag, right: bool, rid: String| {
                    div()
                        .id(SharedString::from(id))
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .when(right, |d| d.right(px(-2.)))
                        .when(!right, |d| d.left(px(-2.)))
                        .w(px(GRIP_W))
                        .cursor_col_resize()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().w(px(2.)).h(px(10.)).rounded_full().bg(t.text_faint).opacity(0.).group_hover(SharedString::from(format!("db-tlg-{rid}")), |s| s.opacity(0.8)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.focus, cx);
                            this.press_bar(&rid, what, f32::from(ev.position.x), w, cx);
                        }))
                };
                let rid3 = row.id.clone();
                track = track.child(
                    div().relative().h(px(LANE_H)).w(px(span)).children(after).children(dates).child(
                        div()
                            .id(SharedString::from(format!("db-tl-bar-{}", row.id)))
                            .group(SharedString::from(format!("db-tlg-{}", row.id)))
                            .absolute()
                            .left(px(left))
                            .top(px(5.))
                            .h(px(LANE_H - 10.))
                            .w(px(width))
                            .px(t.space_1_5)
                            .flex()
                            .items_center()
                            .rounded(t.radius_sm)
                            .bg(mix(color, t.surface_raised, if dragging { 0.5 } else { 0.35 }))
                            .border_1()
                            .border_color(if open || dragging { t.accent_border } else { mix(color, t.surface_raised, 0.6) })
                            .when(dragging, |d| d.shadow(t.shadow_raised()))
                            .text_size(t.text_xs)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_strong)
                            .cursor(if movable { gpui::CursorStyle::OpenHand } else { gpui::CursorStyle::PointingHand })
                            .hover(|s| s.border_color(color))
                            .when(!outside, |d| d.child(div().truncate().child(SharedString::from(title))))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                // Ctrl+Z after a drag reaches the page through the database.
                                window.focus(&this.focus, cx);
                                if movable {
                                    this.press_bar(&rid2, BarDrag::Move, f32::from(ev.position.x), w, cx);
                                } else {
                                    this.open_sheet(&rid2, cx);
                                }
                            }))
                            .when(movable, |d| d.child(grip(format!("db-tl-gs-{}", row.id), BarDrag::Start, false, rid3.clone())))
                            .when(movable && can_end, |d| d.child(grip(format!("db-tl-ge-{}", row.id), BarDrag::End, true, rid3.clone()))),
                    ),
                );
            }
        }
        // Today's line.
        track = track.child(div().absolute().top_0().bottom_0().left(px((today - lo) as f32 * w + w / 2.)).w(px(1.)).bg(t.accent));

        let mut out = div().size_full().flex().flex_col();
        if bars.is_empty() {
            out = out.child(div().px(t.space_3).py(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(tr!("editor-db-ui-no-rows-have-a-start-date")));
        }
        if undated > 0 {
            out = out.child(div().px(t.space_3).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(tr!("editor-db-ui-undated-row", count = undated as i64))));
        }
        out.child(
            div()
                .id("db-tl-y")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(div().flex_none().flex().child(names).child(div().id("db-tl-x").flex_1().min_w_0().map(folio_ui::touch::sideways).child(track))),
        )
        .into_any_element()
    }
}

impl DatabaseView {
    fn press_bar(&mut self, row: &str, what: BarDrag, x: f32, day_w: f32, cx: &mut Context<Self>) {
        self.bar = Some(BarPress { row: row.to_string(), what, start_x: x, day_w, days: 0, moved: false });
        cx.notify();
    }

    pub(super) fn bar_move(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(b) = self.bar.as_mut() else { return };
        let dx = x - b.start_x;
        if !b.moved && dx.abs() >= DRAG_SLOP {
            b.moved = true;
        }
        if b.moved {
            let d = (dx / b.day_w).round() as i64;
            if d != b.days {
                b.days = d;
            }
            cx.notify();
        }
    }

    pub(super) fn bar_up(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.bar.take() else { return };
        if !b.moved {
            self.open_sheet(&b.row, cx);
        } else if b.days != 0 && !self.locked() {
            let vid = self.active().id.clone();
            self.change(cx, |db| db.drag_bar(&vid, &b.row, b.what, b.days));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_bar_keeps_its_ends_in_order() {
        assert_eq!(dragged(10, 12, BarDrag::Move, 3), (13, 15));
        assert_eq!(dragged(10, 12, BarDrag::Start, 5), (12, 12));
        assert_eq!(dragged(10, 12, BarDrag::Start, -2), (8, 12));
        assert_eq!(dragged(10, 12, BarDrag::End, -9), (10, 10));
        assert_eq!(dragged(10, 12, BarDrag::End, 4), (10, 16));
    }
}
