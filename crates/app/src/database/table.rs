//! The table view: a header of properties (menu, resize), a row per database row with cells
//! edited in place, and &tr!("editor-db-ui-new-row") at the end. Scrolls both ways inside the block.

use folio_i18n::tr;
use folio_core::database::{DEFAULT_COL_W, PropType, Property};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnimationExt, AnyElement, Context, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled, Window, canvas, div, point, prelude::*, px};

use super::cells;
use super::ui;
use super::view::{DatabaseView, Pop, Resize};

pub const ROW_H: f32 = 34.;
const HEAD_H: f32 = 32.;
/// Where the menu of a row shows.
const LEAD_W: f32 = 26.;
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
        let laid = self.laid();
        let heads: Vec<Option<AnyElement>> = laid.iter().map(|(s, _)| s.as_ref().map(|s| self.section_head(t, s, window, cx))).collect();
        let cx: &Context<Self> = cx;
        let db = self.db();
        let view = db.active_view();
        let locked = view.locked;
        let props: Vec<_> = db.visible_properties(view).into_iter().cloned().collect();
        let widths: Vec<f32> = props.iter().map(|p| self.col_width(&p.id)).collect();
        let total = LEAD_W + widths.iter().sum::<f32>() + ADD_W;

        // Header.
        let mut head = div().flex_none().flex().h(px(HEAD_H)).border_b_1().border_color(t.border_subtle);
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
                .rounded(t.radius_sm)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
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

        // Rows, in their groups if they are in some.
        let (full, grouped) = (self.full, laid.iter().any(|(s, _)| s.is_some()));
        let columns: Vec<(String, f32)> = props.iter().zip(&widths).map(|(p, w)| (p.id.clone(), *w)).collect();
        let mut body = div().id("db-table-y").w_full().flex().flex_col().when(full, |d| d.flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll_y));
        let mut any = false;
        for ((section, rows), name) in laid.iter().zip(heads) {
            let key = section.as_ref().map_or("", |s| s.key.as_str());
            any |= !rows.is_empty();
            body = body.children(name);
            if section.as_ref().is_some_and(|s| s.folded) {
                continue;
            }
            for &ri in &rows[..self.first(key, rows.len())] {
                body = body.child(self.table_row(t, key, ri, &props, &widths, cx));
            }
            if grouped || full {
                body = body.children(self.more_line(t, key, rows.len(), cx));
            }
            if grouped && !view.totals.is_empty() && !rows.is_empty() {
                body = body.children(self.total_line(t, key, rows, &columns, LEAD_W, cx));
            }
        }
        if !any {
            let msg = if db.rows.is_empty() { tr!("editor-db-ui-no-rows-yet") } else { tr!("editor-db-ui-no-rows-match-the-search-or-filter") };
            body = body.child(div().flex_none().h(px(ROW_H)).pl(px(LEAD_W + 8.)).flex().items_center().text_size(t.text_sm).text_color(t.text_faint).child(msg));
        }
        if any && !grouped {
            body = body.children(self.total_line(t, "", &laid[0].1, &columns, LEAD_W, cx));
        }
        // (what is not of a column stays where it is when the columns slide)
        let mut after = div().flex_none().w_full().flex().flex_col();
        if !grouped && !full {
            after = after.children(self.more_line(t, "", laid[0].1.len(), cx));
        }
        after = after.children(self.new_line(t, cx));

        let inner = div().flex_none().w(px(total)).min_w_full().when(full, |d| d.h_full()).flex().flex_col().child(head).child(body);
        let slides = div().id("db-table-x").w_full().when(full, |d| d.flex_1().min_h_0()).flex().flex_col().map(folio_ui::touch::sideways).restrict_scroll_to_axis().track_scroll(&self.scroll_x).child(inner);
        div().w_full().when(full, |d| d.h_full()).flex().flex_col().child(slides).child(after).into_any_element()
    }

    /// A row, cell by cell. `key`: its group (a row can be in several).
    fn table_row(&self, t: &Tokens, key: &str, ri: usize, props: &[Property], widths: &[f32], cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let view = db.active_view();
        let (locked, wrap) = (view.locked, view.wrap);
        let row = &db.rows[ri];
        let rid = row.id.clone();
        let group = SharedString::from(format!("db-r-{key}-{}", row.id));
        let menu_rid = rid.clone();
        let mut line = div()
            .id(SharedString::from(format!("db-row-{key}-{}", row.id)))
            .group(group.clone())
            .flex_none()
            .flex()
            .map(|d| if wrap { d.min_h(px(ROW_H)) } else { d.h(px(ROW_H)) })
            .border_b_1()
            .border_color(t.border_subtle)
            .hover(|s| s.bg(t.surface_hover.opacity(0.4)));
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
                .child(
                    div()
                        .id(SharedString::from(format!("db-rm-{key}-{}", row.id)))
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
        for (p, w) in props.iter().zip(widths) {
            let is_sel = self.selected.as_ref().is_some_and(|(r, q)| *r == row.id && *q == p.id);
            let editing = self.edit.as_ref().filter(|e| e.row == row.id && e.prop == p.id && !self.sheet_has(&row.id)).map(|e| e.editor.clone());
            let (cr, cp) = (rid.clone(), p.id.clone());
            let computed = p.ty.is_computed();
            let mut cell = div()
                .id(SharedString::from(format!("db-c-{key}-{}-{}", row.id, p.id)))
                .relative()
                .flex_none()
                .w(px(*w))
                .map(|d| if wrap { d.py(px(6.)) } else { d.h_full() })
                .px(t.space_2)
                .flex()
                .items_center()
                .overflow_hidden()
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
                None => cell.child(div().w_full().min_w_0().child(cells::cell_view(t, db, row, p, self.ctx, wrap, true))),
            };
            if has_link {
                // The link opens with this button (or Ctrl+click on the cell).
                let cg = SharedString::from(format!("db-cg-{key}-{}-{}", row.id, p.id));
                let (lr, lp) = (rid.clone(), p.id.clone());
                cell = cell.group(cg.clone()).child(
                    div().absolute().right(px(4.)).top_0().h_full().flex().items_center().map(folio_ui::touch::hidden).group_hover(cg, |s| s.visible()).child(
                        cells::open_button(t, SharedString::from(format!("db-co-{key}-{}-{}", row.id, p.id)), &tr!("editor-db-ui-open")).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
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
        match self.fresh.get(&row.id) {
            Some(&ep) => {
                let still = t.reduce_motion;
                line.with_animation(folio_ui::motion::replay_id(SharedString::from(format!("db-fresh-{key}-{}", row.id)), ep), folio_ui::motion::anim(t, t.motion_slow, t.ease_out), move |e, v| {
                    e.opacity(v).ml(if still { px(0.) } else { px(-8. * (1. - v)) })
                })
                .into_any_element()
            }
            None => line.into_any_element(),
        }
    }
}
