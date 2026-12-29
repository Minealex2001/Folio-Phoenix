//! What a table, a list and a gallery share: their rows in groups that fold, only the first ones of many, and what is
//! worked out under the columns (`folio_core::database::layout`).

use folio_core::database::chart::Agg;
use folio_core::database::layout::{self, PAGE_ROWS, Section};
use folio_core::database::{PropType, view_rows};
use folio_i18n::tr;
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled, Window, div, point, prelude::*, px};

use super::cells;
use super::ui;
use super::view::{DatabaseView, Pop};

impl DatabaseView {
    /// The rows shown, in their groups if the view has them.
    pub(super) fn laid(&self) -> Vec<(Option<Section>, Vec<usize>)> {
        let db = self.db();
        let view = db.active_view();
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        match layout::sections(db, view, &rows, self.ctx) {
            None => vec![(None, rows)],
            Some(all) => all.into_iter().map(|s| { let rows = s.rows.clone(); (Some(s), rows) }).collect(),
        }
    }

    /// How many of `n` rows of the group `key` are shown.
    pub(super) fn first(&self, key: &str, n: usize) -> usize {
        let first = if self.within.is_some() { super::panel::ROWS } else if self.full { PAGE_ROWS * 4 } else { PAGE_ROWS };
        n.min(self.more.get(key).copied().unwrap_or(first).max(first))
    }

    /// The name of a group: a press folds it.
    pub(super) fn section_head(&self, t: &Tokens, s: &Section, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let db = self.db();
        let Some(p) = db.active_view().rows_by.as_deref().and_then(|p| db.property(p)).cloned() else { return div().into_any_element() };
        let turn = folio_ui::motion::glided_bool(SharedString::from(format!("db-fold-{}", s.key)), t, !s.folded, t.motion_base, 0., window, cx);
        let group = SharedString::from(format!("db-sg-{}", s.key));
        let (key, vid) = (s.key.clone(), db.active_view().id.clone());
        let name = if matches!(p.ty, PropType::Select | PropType::MultiSelect) && !s.key.is_empty() {
            ui::chip(t, &s.name, cells::option_color(t, &p, &s.key))
        } else {
            div().truncate().font_weight(gpui::FontWeight::MEDIUM).text_color(if s.key.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(s.name.clone())).into_any_element()
        };
        let new = layout::value_for(&p, &s.key).filter(|_| !self.locked());
        div()
            .id(SharedString::from(format!("db-s-{}", s.key)))
            .group(group.clone())
            .flex_none()
            .w_full()
            .min_h(px(36.))
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .cursor_pointer()
            .child(div().flex_none().size(px(18.)).flex().items_center().justify_center().child(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint).rotate(turn * 0.25)))
            .child(name)
            .child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(s.rows.len().to_string())))
            .children(new.map(|v| {
                let pid = p.id.clone();
                div().flex_none().map(folio_ui::touch::hidden).group_hover(group, |s| s.visible()).child(
                    ui::tool(t, SharedString::from(format!("db-sn-{}", s.key)), IconName::Plus, None, false).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(move |this, _, window, cx| {
                        let mut with = this.defaults_for_view();
                        with.push((pid.clone(), v.clone()));
                        if let Some(id) = this.add_row(None, with, cx) {
                            this.after_add(&id, window, cx);
                        }
                    })),
                )
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.commit_edit(cx);
                let (key, vid) = (key.clone(), vid.clone());
                this.change(cx, |db| db.view_mut(&vid).map(|v| v.fold(&key)).is_some());
            }))
            .into_any_element()
    }

    /// «Ver 50 más», when there are more rows than those shown.
    pub(super) fn more_line(&self, t: &Tokens, key: &str, n: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let shown = self.first(key, n);
        let step = (n - shown).min(PAGE_ROWS);
        (step > 0).then(|| {
            let key = key.to_string();
            self.quiet_line(t, SharedString::from(format!("db-more-{key}")), IconName::ChevronDown, tr!("editor-db-ui-more-rows", n = step as i64))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.more.insert(key.clone(), shown + PAGE_ROWS);
                    cx.notify();
                }))
                .into_any_element()
        })
    }

    /// «Nueva fila», at the end.
    pub(super) fn new_line(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        (!self.locked()).then(|| {
            self.quiet_line(t, "db-add-row".into(), IconName::Plus, tr!("editor-db-ui-new-row"))
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(id) = this.add_row(None, this.defaults_for_view(), cx) {
                        this.more.insert(String::new(), usize::MAX / 2);
                        this.after_add(&id, window, cx);
                    }
                }))
                .into_any_element()
        })
    }

    fn quiet_line(&self, t: &Tokens, id: SharedString, icon: IconName, text: String) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .flex_none()
            .h(px(super::table::ROW_H))
            .px(t.space_1)
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(t.text_faint)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover).text_color(t.text_secondary))
            .child(Icon::new(icon).size(t.icon_sm).color(t.text_faint))
            .child(SharedString::from(text))
    }

    /// Under the columns of a table, what is worked out of them, if anything is (it is asked for in the menu of a column).
    pub(super) fn total_line(&self, t: &Tokens, key: &str, rows: &[usize], widths: &[(String, f32)], lead: f32, cx: &Context<Self>) -> Option<AnyElement> {
        let db = self.db();
        let view = db.active_view();
        let all = layout::totals(db, view, rows, self.ctx);
        let locked = view.locked;
        if all.is_empty() {
            return None;
        }
        let mut line = div().flex_none().flex().h(px(30.)).child(div().flex_none().w(px(lead)));
        for (n, (pid, w)) in widths.iter().enumerate() {
            let total = all.iter().find(|x| x.prop == *pid);
            let group = SharedString::from(format!("db-tg-{key}-{n}"));
            let id = pid.clone();
            line = line.child(
                div()
                    .id(SharedString::from(format!("db-tot-{key}-{pid}")))
                    .group(group.clone())
                    .flex_none()
                    .w(px(*w))
                    .h_full()
                    .px(t.space_2)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(t.space_1_5)
                    .rounded(t.radius_sm)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .overflow_hidden()
                    .when(!locked, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
                    .map(|d| match total {
                        Some(x) => d.child(div().truncate().child(x.what)).child(div().flex_none().text_size(t.text_sm).text_color(t.text).child(SharedString::from(x.value.clone()))),
                        None => d.child(div().invisible().group_hover(group, |s| s.visible()).child(tr!("editor-db-ui-calculate"))),
                    })
                    .when(!locked, |d| {
                        d.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_pop(Pop::Total(id.clone()), ev.position + point(px(-100.), px(14.)), window, cx);
                        }))
                    }),
            );
        }
        Some(line.into_any_element())
    }

    pub(super) fn pop_total(&self, t: &Tokens, prop: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(prop) else { return Vec::new() };
        let now = self.active().total_of(prop);
        let all = std::iter::once(None).chain(layout::totals_for(p.ty).map(Some));
        all.map(|a: Option<Agg>| {
            let prop = prop.to_string();
            let name = a.map_or_else(|| tr!("editor-db-ui-calculate-none"), |a| a.label().to_string());
            self.item(t, format!("db-tt-{}", a.map_or("none", Agg::stored)), None, &name, now == a, false, Box::new(move |this, _, _, cx| {
                this.close_pop(cx);
                let prop = prop.clone();
                this.change(cx, |db| {
                    let id = db.active_view().id.clone();
                    db.view_mut(&id).map(|v| v.set_total(&prop, a)).is_some()
                });
            }), cx)
        })
        .collect()
    }

    /// What the rows are put together by.
    pub(super) fn pop_group(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let view = self.active().clone();
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-group-by"))];
        rows.extend(self.prop_choices(t, "rb", layout::groups_by, view.rows_by.as_deref(), Some(&tr!("editor-db-ui-no-grouping")), |v, p| { v.rows_by = p; v.folded.clear(); }, cx));
        let Some(p) = view.rows_by.as_deref().and_then(|p| self.prop(p)) else { return rows };
        if p.ty == PropType::Date {
            rows.push(ui::sep(t));
            for &s in layout::steps() {
                rows.push(self.item(t, format!("db-gs-{}", s.stored()), None, s.label(), view.rows_step == s, false, Box::new(move |this, _, _, cx| this.set_view(cx, move |v| { v.rows_step = s; v.folded.clear(); })), cx));
            }
        }
        if matches!(p.ty, PropType::Select | PropType::MultiSelect) {
            rows.push(ui::sep(t));
            rows.push(self.item(t, "db-ghide".into(), None, &tr!("editor-db-ui-hide-empty"), view.hide_empty, false, Box::new(|this, _, _, cx| this.set_view(cx, |v| v.hide_empty = !v.hide_empty)), cx));
        }
        rows
    }

    /// Change the shown view.
    pub(super) fn set_view(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut folio_core::database::View)) {
        self.change(cx, |db| {
            let id = db.active_view().id.clone();
            db.view_mut(&id).map(f).is_some()
        });
    }

    /// The size of the cards and how their picture goes, of a gallery or a board.
    pub(super) fn card_options(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let view = self.active();
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-card-size"))];
        let mut seg = div().flex().gap(t.space_1).px(t.space_1).pb(t.space_1);
        for c in layout::Card::ALL {
            let on = view.card() == c;
            seg = seg.child(
                ui::segment(t, SharedString::from(format!("db-cs-{}", c.stored())), c.label(), on)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_view(cx, |v| v.card_size = Some(c));
                    })),
            );
        }
        rows.push(seg.into_any_element());
        rows.push(ui::label(t, &tr!("editor-db-ui-card-image")));
        rows.extend(self.prop_choices(t, "gi", |ty| matches!(ty, PropType::Files | PropType::Url | PropType::Text), view.gallery_image.as_deref(), Some(&tr!("editor-db-ui-no-image")), |v, p| v.gallery_image = p, cx));
        rows.push(self.item(t, "db-whole".into(), None, &tr!("editor-db-ui-whole-picture"), view.whole_picture, false, Box::new(|this, _, _, cx| this.set_view(cx, |v| v.whole_picture = !v.whole_picture)), cx));
        rows
    }
}
