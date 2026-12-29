//! The board view (rows grouped by a selection, cards dragged between columns) and the pointer
//! machinery shared with the calendar and the column resize: presses become drags past a few
//! pixels, the target follows the pointer, and the drop is ONE change.

use folio_i18n::tr;
use folio_core::database::{PropType, board_columns, value, view_rows};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{
    AnimationExt, AnyElement, Bounds, Context, DispatchPhase, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    SharedString, Styled, anchored, canvas, deferred, div, prelude::*, px, size,
};
use serde_json::Value;

use super::cells;
use super::ui;
use super::view::{DRAG_SLOP, DatabaseView, Drag, Press};

const COL_W: f32 = 260.;
/// In the page, a column taller than this scrolls.
const LANE_H: f32 = 620.;

impl DatabaseView {
    pub(super) fn begin_press(&mut self, row: &str, from: &str, ev: &MouseDownEvent, bounds: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        let b = bounds.unwrap_or_else(|| Bounds::new(ev.position, size(px(COL_W - 24.), px(56.))));
        self.press = Some(Press { row: row.to_string(), from: from.to_string(), origin: ev.position, grab: ev.position - b.origin, size: b.size });
        cx.notify();
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.tiles.widen.is_some() {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.widened(cx);
            } else {
                self.widen_to(ev.position.x.into(), cx);
            }
            return;
        }
        if self.bar.is_some() {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.bar = None;
                cx.notify();
            } else {
                self.bar_move(f32::from(ev.position.x), cx);
            }
            return;
        }
        if let Some(r) = self.resize.as_mut() {
            r.width = (r.start_w + f32::from(ev.position.x) - r.start_x).clamp(folio_core::database::MIN_COL_W, folio_core::database::MAX_COL_W);
            cx.notify();
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            if self.drag.take().is_some() {
                cx.notify();
            }
            return;
        }
        if let Some(p) = &self.press {
            let moved = (ev.position.x - p.origin.x).abs().max((ev.position.y - p.origin.y).abs());
            if moved >= px(DRAG_SLOP) && !self.locked() {
                let p = self.press.take().unwrap();
                self.drag_epoch += 1;
                self.drag = Some(Drag { row: p.row, from: p.from, pos: ev.position, grab: p.grab, size: p.size, target: None, epoch: self.drag_epoch });
            }
        }
        if let Some(d) = self.drag.as_mut() {
            d.pos = ev.position;
            let target = self.drop_target(ev.position);
            let d = self.drag.as_mut().unwrap();
            if d.target != target {
                d.target = target;
            }
            cx.notify();
        }
    }

    pub(super) fn on_up(&mut self, cx: &mut Context<Self>) {
        if self.tiles.widen.is_some() {
            self.widened(cx);
            return;
        }
        if self.bar.is_some() {
            self.bar_up(cx);
            return;
        }
        if let Some(r) = self.resize.take() {
            let (prop, w) = (r.prop, r.width);
            self.change(cx, |db| {
                let id = db.active_view().id.clone();
                let v = db.view_mut(&id).unwrap();
                if v.width_of(&prop) == Some(w.round()) {
                    return false;
                }
                v.set_width(&prop, w);
                true
            });
            cx.notify();
            return;
        }
        if let Some(d) = self.drag.take() {
            self.drop_card(d, cx);
            cx.notify();
            return;
        }
        if let Some(p) = self.press.take() {
            // A click that did not move opens the row.
            self.open_sheet(&p.row, cx);
        }
    }

    /// Where the pointer would drop: (board column key, index) or (calendar day, 0).
    fn drop_target(&self, pos: Point<Pixels>) -> Option<(String, usize)> {
        let geo = self.geo.borrow();
        let d = self.drag.as_ref()?;
        if !geo.days.is_empty() && self.active().ty == folio_core::database::ViewType::Calendar {
            return geo.days.iter().find(|(_, b)| b.contains(&pos)).map(|(day, _)| (day.to_string(), 0));
        }
        let (key, _) = geo.cols.iter().find(|(_, b)| pos.x >= b.left() && pos.x < b.right())?;
        let mids: Vec<f32> = geo.cards.iter().filter(|(c, r, _)| c == key && *r != d.row).map(|(_, _, b)| f32::from(b.top() + b.size.height / 2.)).collect();
        let y = f32::from(pos.y);
        Some((key.clone(), mids.iter().filter(|m| **m < y).count()))
    }

    fn drop_card(&mut self, d: Drag, cx: &mut Context<Self>) {
        let Some((to, index)) = d.target.clone() else { return };
        let view = self.active().clone();
        if view.ty == folio_core::database::ViewType::Calendar {
            let Some(prop) = view.calendar_date.clone() else { return };
            let Ok(day) = to.parse::<i64>() else { return };
            let from = d.from.parse::<i64>().unwrap_or(day);
            let row = d.row.clone();
            self.change(cx, |db| {
                // It keeps its time and how long it is: it moves as many days as it was carried.
                let was = db.row(&row).and_then(|r| r.values.get(&prop)).and_then(|v| value::When::parse(&value::display(v)));
                let new = match was {
                    Some(w) => {
                        let by = (day - from) * value::DAY_MS;
                        value::When { at: value::DateTime(w.at.0 + by), end: w.end.map(|e| value::DateTime(e.0 + by)), ..w }.iso()
                    }
                    None => value::DateTime::from_day(day).iso_date(),
                };
                db.set_value(&row, &prop, Value::String(new))
            });
            return;
        }
        let Some(group) = view.group_by.clone() else { return };
        let db = self.db();
        let Some(gp) = db.property(&group).cloned() else { return };
        let rows = view_rows(db, &view, self.ctx, &self.search_text);
        let cols = board_columns(db, &gp, &rows);
        let Some(col) = cols.iter().find(|c| c.key == to) else { return };
        let others: Vec<String> = col.rows.iter().map(|&i| db.rows[i].id.clone()).filter(|r| *r != d.row).collect();
        // Manual order only when the view is not sorted.
        let place = if view.sorts.is_empty() {
            if index < others.len() { Some((others[index].clone(), true)) } else { others.last().map(|l| (l.clone(), false)) }
        } else {
            None
        };
        let row = d.row.clone();
        self.change(cx, |db| {
            let mut any = db.set_value(&row, &group, Value::String(to.clone()));
            if let Some((anchor, before)) = &place {
                any |= db.move_row(&row, anchor, *before);
            }
            any
        });
        self.fresh_epoch += 1;
        self.fresh.insert(d.row.clone(), self.fresh_epoch);
    }

    /// Window-wide listeners while something is pressed, dragged or resized, and the ghost.
    pub(super) fn render_drag_layer(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if self.press.is_none() && self.drag.is_none() && self.resize.is_none() && self.bar.is_none() && self.tiles.widen.is_none() {
            return out;
        }
        let weak = cx.entity().downgrade();
        out.push(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let w = weak.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            w.update(cx, |v, cx| v.on_move(ev, cx)).ok();
                        }
                    });
                    let w = weak.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            w.update(cx, |v, cx| v.on_up(cx)).ok();
                        }
                    });
                },
            )
            .absolute()
            .size_full()
            .into_any_element(),
        );
        if let Some(d) = &self.drag
            && let Some(row) = self.db.as_ref().and_then(|db| db.row(&d.row))
        {
            let title = self.db().row_title(row);
            let ghost = div()
                .w(d.size.width)
                .min_h(px(40.))
                .p(t.space_2_5)
                .rounded(t.radius_md)
                .bg(t.surface_raised)
                .border_1()
                .border_color(t.accent_border)
                .shadow(t.shadow_raised())
                .opacity(0.95)
                .text_size(t.text_sm)
                .text_color(t.text_strong)
                .child(SharedString::from(if title.is_empty() { tr!("editor-db-ui-untitled") } else { title }));
            out.push(deferred(anchored().position(d.pos - d.grab).child(ghost)).with_priority(3).into_any_element());
        }
        out
    }

    fn card(&self, t: &Tokens, col: &str, ri: usize, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let view = db.active_view();
        let row = &db.rows[ri];
        let title = db.row_title(row);
        let rid = row.id.clone();
        let colk = col.to_string();
        let geo = self.geo.clone();
        let (gk, gr) = (col.to_string(), row.id.clone());
        let dragging = self.drag.as_ref().is_some_and(|d| d.row == row.id);
        let props: Vec<_> = db.visible_properties(view).into_iter().filter(|p| p.id != db.title_property().id && Some(p.id.as_str()) != view.group_by.as_deref() && Some(p.id.as_str()) != view.gallery_image.as_deref()).take(6).collect();
        let mut card = div()
            .id(SharedString::from(format!("db-card-{}", row.id)))
            .relative()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .overflow_hidden()
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border_subtle)
            .cursor_pointer()
            .hover(|s| s.border_color(t.border_strong))
            .when(dragging, |d| d.opacity(0.35))
            .child(canvas(move |b, _, _| geo.borrow_mut().cards.push((gk, gr, b)), |_, _, _, _| {}).absolute().size_full())
            .children(self.cover(t, ri, "", cx));
        let mut body = div().p(t.space_2_5).flex().flex_col().gap(t.space_1_5)
            .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(if title.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(if title.is_empty() { tr!("editor-db-ui-untitled") } else { title })));
        for p in props {
            let v = folio_core::database::resolve(db, row, p, self.ctx).unwrap_or(Value::Null);
            if value::is_empty_value(&v) || (p.ty == PropType::Checkbox && v != Value::Bool(true)) {
                continue;
            }
            body = body.child(cells::card_line(t, db, row, p, self.ctx, view.wrap));
        }
        card = card.child(body).on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            let b = this.geo.borrow().cards.iter().find(|(c, r, _)| *c == colk && *r == rid).map(|x| x.2);
            this.begin_press(&rid, &colk, ev, b, cx);
        }));
        match self.fresh.get(&row.id) {
            Some(&ep) => {
                let still = t.reduce_motion;
                card.with_animation(folio_ui::motion::replay_id(SharedString::from(format!("db-cfresh-{}", row.id)), ep), folio_ui::motion::anim(t, t.motion_slow, t.ease_out), move |e, v| e.opacity(v).top(if still { px(0.) } else { px(6. * (1. - v)) })).into_any_element()
            }
            None => card.into_any_element(),
        }
    }

    pub(super) fn render_board(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        {
            let mut g = self.geo.borrow_mut();
            g.cols.clear();
            g.cards.clear();
            g.days.clear();
        }
        let db = self.db();
        let view = db.active_view();
        let Some(gp) = view.group_by.as_deref().and_then(|g| db.property(g)).cloned() else {
            return self.need_setting(t, &tr!("editor-db-ui-the-board-groups-rows-by-a-select-pr"), &tr!("editor-db-ui-choose-in-view"), cx);
        };
        let locked = view.locked;
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let cols = board_columns(db, &gp, &rows);
        let mut lanes = div().id("db-board").w_full().when(self.full, |d| d.h_full()).flex().items_start().gap(t.space_3).pt(t.space_1).pb(t.space_2).map(folio_ui::touch::sideways).restrict_scroll_to_axis();
        for (ci, c) in cols.iter().enumerate() {
            let accepting = self.drag.as_ref().and_then(|d| d.target.as_ref()).is_some_and(|(k, _)| *k == c.key);
            let tint = if c.key.is_empty() { t.text_faint } else { cells::option_color(t, &gp, &c.key) };
            let geo = self.geo.clone();
            let key = c.key.clone();
            let mut body = div().id(SharedString::from(format!("db-colb-{ci}"))).flex().flex_col().gap(t.space_2).min_h(px(40.)).when(!self.full, |d| d.max_h(px(LANE_H))).overflow_y_scroll();
            let drag = self.drag.as_ref();
            let gap_at = drag.and_then(|d| d.target.as_ref()).filter(|(k, _)| *k == c.key).map(|(_, i)| *i);
            let others: Vec<usize> = c.rows.iter().copied().filter(|&i| drag.is_none_or(|d| db.rows[i].id != d.row)).collect();
            for (k, &ri) in others.iter().enumerate() {
                if gap_at == Some(k) {
                    body = body.child(self.gap(t, &c.key, drag.unwrap()));
                }
                body = body.child(self.card(t, &c.key, ri, cx));
            }
            if gap_at.is_some_and(|g| g >= others.len()) {
                body = body.child(self.gap(t, &c.key, drag.unwrap()));
            }
            // The card being dragged stays in its column, faded.
            if let Some(d) = drag
                && d.from == c.key
                && let Some(i) = db.row_index(&d.row)
                && gap_at.is_none()
            {
                body = body.child(self.card(t, &c.key, i, cx));
            }
            if !locked {
                let (gid, key) = (gp.id.clone(), c.key.clone());
                body = body.child(
                    div()
                        .id(SharedString::from(format!("db-coladd-{ci}")))
                        .flex_none()
                        .h(t.control_sm)
                        .px(t.space_2)
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .rounded(t.radius_sm)
                        .text_size(t.text_meta)
                        .text_color(t.text_faint)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover).text_color(t.text_secondary))
                        .child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.text_faint))
                        .child(tr!("editor-db-ui-new"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut vals = this.defaults_for_view();
                            vals.push((gid.clone(), Value::String(key.clone())));
                            if let Some(id) = this.add_row(None, vals, cx) {
                                this.open_sheet(&id, cx);
                            }
                        })),
                );
            }
            let lane = div()
                .id(SharedString::from(format!("db-col-{ci}")))
                .relative()
                .flex_none()
                .w(px(view.card_size.map_or(COL_W, |c| c.width() + 50.)))
                .when(self.full, |d| d.max_h_full())
                .flex()
                .flex_col()
                .gap(t.space_2)
                .p(t.space_2)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(if accepting { t.accent_border } else { t.border_subtle })
                .bg(if accepting { mix(t.accent, t.surface_sunken, 0.08) } else { mix(tint, t.surface_sunken, 0.06) })
                .child(canvas(move |b, _, _| geo.borrow_mut().cols.push((key, b)), |_, _, _, _| {}).absolute().size_full())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_1)
                        .child(ui::chip(t, &c.label, tint))
                        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(c.rows.len().to_string()))),
                )
                .child(body);
            lanes = lanes.child(lane);
        }
        lanes.into_any_element()
    }

    /// The gap where the dragged card would land.
    fn gap(&self, t: &Tokens, col: &str, d: &Drag) -> AnyElement {
        let h = d.size.height;
        let still = t.reduce_motion;
        div()
            .flex_none()
            .overflow_hidden()
            .rounded(t.radius_md)
            .border_1()
            .border_dashed()
            .border_color(t.accent_border)
            .bg(t.accent_faint)
            .with_animation(SharedString::from(format!("db-gap-{col}-{}", d.epoch)), folio_ui::motion::anim(t, t.motion_fast, t.ease_out), move |e, v| e.h(if still { h } else { h * v }))
            .into_any_element()
    }

    /// A view that needs a property it does not have: say which, and offer the view's options.
    pub(super) fn need_setting(&self, t: &Tokens, text: &str, button: &str, cx: &Context<Self>) -> AnyElement {
        let locked = self.locked();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .child(SharedString::from(text.to_string()))
            .when(!locked, |d| {
                d.child(ui::tool(t, "db-need", IconName::SlidersHorizontal, Some(button.to_string()), true).on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_pop(super::view::Pop::ViewMenu, ev.position, window, cx);
                })))
            })
            .into_any_element()
    }
}
