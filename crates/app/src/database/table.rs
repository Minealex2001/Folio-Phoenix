//! The table view: a header of properties (menu, resize), a row per database row with cells
//! edited in place, and &tr!("editor-db-ui-new-row") at the end. Scrolls both ways inside the block.

use folio_i18n::tr;
use folio_core::database::{DEFAULT_COL_W, PropType, view_rows};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnimationExt, AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled, Window, canvas, div, point, prelude::*, px};

use super::cells;
use super::ui;
use super::view::{DatabaseView, Pop, Resize};

pub const ROW_H: f32 = 34.;
const HEAD_H: f32 = 32.;
const LEAD_W: f32 = 40.;
const ADD_W: f32 = 44.;

impl DatabaseView {
    /// Width of a column in the shown view (live while it is being resized).
    pub(super) fn col_width(&self, prop: &str) -> f32 {
        if let Some(r) = self.resize.as_ref().filter(|r| r.prop == prop) {
            return r.width;
        }
        let first = self.db().title_property().id == prop;
        self.active().width_of(prop).unwrap_or(if first { 240. } else { DEFAULT_COL_W })
    }

    pub(super) fn render_table(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.geo.borrow_mut().sel = None;
        let _ = window;
        let db = self.db();
        let view = db.active_view();
        let locked = view.locked;
        let props: Vec<_> = db.visible_properties(view).into_iter().cloned().collect();
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let widths: Vec<f32> = props.iter().map(|p| self.col_width(&p.id)).collect();
        let total = LEAD_W + widths.iter().sum::<f32>() + ADD_W;

        // Header.
        let mut head = div().flex_none().flex().h(px(HEAD_H)).bg(t.surface).border_b_1().border_color(t.border_subtle);
        head = head.child(div().flex_none().w(px(LEAD_W)));
        for (p, w) in props.iter().zip(&widths) {
            let pid = p.id.clone();
            let rid = p.id.clone();
            let w0 = *w;
            let cell = div()
                .id(SharedString::from(format!("db-h-{}", p.id)))
                .relative()
                .flex_none()
                .w(px(*w))
                .h_full()
                .px(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .border_r_1()
                .border_color(t.border_subtle)
                .text_size(t.text_xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .when(!locked, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
                .child(Icon::new(ui::prop_icon(p.ty)).size(t.icon_sm).color(t.text_faint))
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(p.name.clone())))
                .children(view.sorts.iter().find(|s| s.property_id == p.id).map(|s| Icon::new(if s.desc { IconName::ArrowDown } else { IconName::ArrowUp }).size(t.icon_xs).color(t.accent)))
                .when(!locked, |d| {
                    d.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_pop(Pop::Property(pid.clone()), ev.position + point(px(-12.), px(14.)), window, cx);
                    }))
                    // The edge: drag to resize.
                    .child(
                        div()
                            .id(SharedString::from(format!("db-rs-{}", p.id)))
                            .absolute()
                            .top_0()
                            .right(px(-3.))
                            .w(px(7.))
                            .h_full()
                            .cursor_col_resize()
                            .hover(|s| s.bg(t.accent_border))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.resize = Some(Resize { prop: rid.clone(), start_x: f32::from(ev.position.x), start_w: w0, width: w0 });
                                cx.notify();
                            })),
                    )
                });
            head = head.child(cell);
        }
        if !locked {
            head = head.child(
                div()
                    .id("db-add-prop")
                    .flex_none()
                    .w(px(ADD_W))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.text_faint))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_pop(Pop::AddProperty, ev.position + point(px(-180.), px(14.)), window, cx);
                    })),
            );
        }

        // Rows.
        let mut body = div().id("db-table-y").flex_1().min_h_0().w_full().flex().flex_col().overflow_y_scroll().track_scroll(&self.scroll_y);
        let selected = self.selected.clone();
        for (n, &ri) in rows.iter().enumerate() {
            let row = &db.rows[ri];
            let rid = row.id.clone();
            let group = SharedString::from(format!("db-r-{}", row.id));
            let menu_rid = rid.clone();
            let mut line = div()
                .id(SharedString::from(format!("db-row-{}", row.id)))
                .group(group.clone())
                .flex_none()
                .flex()
                .h(px(ROW_H))
                .border_b_1()
                .border_color(t.border_subtle)
                .bg(t.surface_sunken)
                .hover(|s| s.bg(t.surface));
            // Handle: the row's menu and &tr!("editor-db-ui-open").
            line = line.child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(LEAD_W))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .child(div().text_size(t.text_2xs).text_color(t.text_faint).group_hover(group.clone(), |s| s.invisible()).child(SharedString::from(format!("{}", n + 1))))
                    .child(
                        div()
                            .id(SharedString::from(format!("db-rm-{}", row.id)))
                            .absolute()
                            .map(folio_ui::touch::hidden)
                            .group_hover(group.clone(), |s| s.visible())
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(Icon::new(IconName::Ellipsis).size(t.icon_sm).color(t.text_secondary))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_pop(Pop::Row(menu_rid.clone()), ev.position + point(px(4.), px(10.)), window, cx);
                            })),
                    ),
            );
            for (p, w) in props.iter().zip(&widths) {
                let is_sel = selected.as_ref().is_some_and(|(r, q)| *r == row.id && *q == p.id);
                let editing = self.edit.as_ref().filter(|e| e.row == row.id && e.prop == p.id && !self.sheet_has(&row.id)).map(|e| e.editor.clone());
                let (cr, cp) = (rid.clone(), p.id.clone());
                let computed = p.ty.is_computed();
                let mut cell = div()
                    .id(SharedString::from(format!("db-c-{}-{}", row.id, p.id)))
                    .relative()
                    .flex_none()
                    .w(px(*w))
                    .h_full()
                    .px(t.space_2)
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .border_r_1()
                    .border_color(t.border_subtle)
                    .text_size(t.text_sm)
                    .when(!locked && !computed, |d| d.cursor_text())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.last_click = ev.position;
                        // Ctrl+click (Cmd on macOS) opens the cell's link, as in the editor.
                        if (ev.modifiers.control || ev.modifiers.platform) && this.open_link(&cr, &cp, true, cx) {
                            return;
                        }
                        window.focus(&this.focus, cx);
                        if this.edit.as_ref().is_some_and(|e| e.row == cr && e.prop == cp) {
                            return;
                        }
                        this.commit_edit(cx);
                        this.start_edit(&cr, &cp, ev.position + point(px(-8.), px(12.)), window, cx);
                        this.selected = Some((cr.clone(), cp.clone()));
                        cx.notify();
                    }));
                let has_link = editing.is_none() && row.values.get(&p.id).and_then(|v| super::media::cell_link(p, v)).is_some();
                cell = match editing {
                    Some(ed) => cell.bg(t.surface_raised).child(div().w_full().child(ed)),
                    None => cell.child(div().w_full().min_w_0().child(cells::cell_view(t, db, row, p, self.ctx, false, true))),
                };
                if has_link {
                    // The link opens with this button (or Ctrl+click on the cell).
                    let cg = SharedString::from(format!("db-cg-{}-{}", row.id, p.id));
                    let (lr, lp) = (rid.clone(), p.id.clone());
                    cell = cell.group(cg.clone()).child(
                        div().absolute().right(px(4.)).top_0().h_full().flex().items_center().map(folio_ui::touch::hidden).group_hover(cg, |s| s.visible()).child(
                            cells::open_button(t, SharedString::from(format!("db-co-{}-{}", row.id, p.id)), &tr!("editor-db-ui-open")).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_link(&lr, &lp, false, cx);
                            })),
                        ),
                    );
                }
                if is_sel {
                    let geo = self.geo.clone();
                    cell = cell
                        .child(canvas(move |b, _, _| geo.borrow_mut().sel = Some(b), |_, _, _, _| {}).absolute().size_full())
                        .child(div().absolute().inset_0().border_2().border_color(t.accent_border).rounded(t.radius_xs));
                }
                if p.ty == PropType::Checkbox {
                    cell = cell.justify_center();
                }
                line = line.child(cell);
            }
            let el = match self.fresh.get(&row.id) {
                Some(&ep) => {
                    let still = t.reduce_motion;
                    line.with_animation(folio_ui::motion::replay_id(SharedString::from(format!("db-fresh-{}", row.id)), ep), folio_ui::motion::anim(t, t.motion_slow, t.ease_out), move |e, v| {
                        e.opacity(v).ml(if still { px(0.) } else { px(-8. * (1. - v)) })
                    })
                    .into_any_element()
                }
                None => line.into_any_element(),
            };
            body = body.child(el);
        }
        if rows.is_empty() {
            let msg = if db.rows.is_empty() { tr!("editor-db-ui-no-rows-yet") } else { tr!("editor-db-ui-no-rows-match-the-search-or-filter") };
            body = body.child(div().flex_none().h(px(ROW_H)).pl(px(LEAD_W + 8.)).flex().items_center().text_size(t.text_sm).text_color(t.text_faint).child(msg));
        }
        if !locked {
            body = body.child(
                div()
                    .id("db-add-row")
                    .flex_none()
                    .h(px(ROW_H))
                    .pl(px(LEAD_W - 22.))
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_sm)
                    .text_color(t.text_faint)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface).text_color(t.text_secondary))
                    .child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.text_faint))
                    .child(tr!("editor-db-ui-new-row"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(id) = this.add_row(None, this.defaults_for_view(), cx) {
                            this.after_add(&id, window, cx);
                        }
                    })),
            );
        }
        body = body.child(div().flex_none().h(px(24.)));

        let inner = div().flex_none().w(px(total)).min_w_full().h_full().flex().flex_col().child(head).child(body);
        let _ = Icon::new(IconName::Plus);
        div().id("db-table-x").size_full().flex().flex_col().map(folio_ui::touch::sideways).track_scroll(&self.scroll_x).child(inner).into_any_element()
    }
}
