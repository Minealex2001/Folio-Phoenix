//! The list and gallery views: rows as lines or cards; a click opens the row in the sheet.

use folio_i18n::tr;
use std::collections::HashMap;

use folio_core::database::{PropType, resolve, value};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnimationExt, AnyElement, Context, FontWeight, MouseButton, ObjectFit, ParentElement, SharedString, Styled, StyledImage, Window, div, img, prelude::*, px};
use serde_json::Value;

use super::cells;
use super::ui;
use super::view::DatabaseView;
use crate::page_ext::ImgState;

impl DatabaseView {
    /// The entrance of a row just added (or the plain element).
    fn entering(&self, t: &Tokens, id: &str, el: gpui::Stateful<gpui::Div>) -> AnyElement {
        match self.fresh.get(id) {
            Some(&ep) => {
                let still = t.reduce_motion;
                el.with_animation(folio_ui::motion::replay_id(SharedString::from(format!("db-in-{id}")), ep), folio_ui::motion::anim(t, t.motion_slow, t.ease_out), move |e, v| e.opacity(v).top(if still { px(0.) } else { px(6. * (1. - v)) })).into_any_element()
            }
            None => el.into_any_element(),
        }
    }

    fn empty_note(&self, t: &Tokens) -> AnyElement {
        let filtered = self.active().filter.as_ref().is_some_and(|f| !f.is_empty()) || !self.search_text.trim().is_empty();
        div()
            .p(t.space_6)
            .w_full()
            .flex()
            .justify_center()
            .text_size(t.text_sm)
            .text_color(t.text_faint)
            .child(if filtered { tr!("editor-db-ui-no-rows-match-the-filter-or-search") } else { tr!("editor-db-ui-there-are-no-rows-yet-press-new-to-a") })
            .into_any_element()
    }

    pub(super) fn render_list(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let laid = self.laid();
        let heads: Vec<Option<AnyElement>> = laid.iter().map(|(s, _)| s.as_ref().map(|s| self.section_head(t, s, window, cx))).collect();
        let cx: &Context<Self> = cx;
        let db = self.db();
        let view = db.active_view();
        let title_id = db.title_property().id.clone();
        let props: Vec<_> = db.visible_properties(view).into_iter().filter(|p| p.id != title_id).collect();
        let mut list = div().id("db-list").w_full().flex().flex_col().when(self.full, |d| d.h_full().overflow_y_scroll());
        if laid.iter().all(|(_, rows)| rows.is_empty()) {
            list = list.child(self.empty_note(t));
        }
        for ((section, rows), name) in laid.iter().zip(heads) {
            let key = section.as_ref().map_or("", |s| s.key.as_str());
            list = list.children(name);
            if section.as_ref().is_some_and(|s| s.folded) {
                continue;
            }
            for &ri in &rows[..self.first(key, rows.len())] {
                let row = &db.rows[ri];
                let title = db.row_title(row);
                let rid = row.id.clone();
                let mut meta = div().flex().items_center().gap(t.space_3).flex_none().max_w(px(560.)).overflow_hidden();
                for p in props.iter().take(5) {
                    let v = resolve(db, row, p, self.ctx).unwrap_or(Value::Null);
                    if value::is_empty_value(&v) || (p.ty == PropType::Checkbox && v != Value::Bool(true)) {
                        continue;
                    }
                    meta = meta.child(div().flex_none().max_w(px(180.)).overflow_hidden().text_size(t.text_xs).child(cells::cell_view(t, db, row, p, self.ctx, false, false)));
                }
                let line = div()
                    .id(SharedString::from(format!("db-li-{key}-{}", row.id)))
                    .relative()
                    .flex_none()
                    .h(px(36.))
                    .px(t.space_2_5)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .when(self.sheet.as_deref() == Some(row.id.as_str()), |d| d.bg(t.accent_faint))
                    .child(Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint))
                    .child(div().min_w_0().flex_1().truncate().text_size(t.text_sm).text_color(if title.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(if title.is_empty() { tr!("editor-db-ui-untitled") } else { title })))
                    .child(meta)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_sheet(&rid, cx);
                    }));
                list = list.child(self.entering(t, &row.id, line));
            }
            list = list.children(self.more_line(t, key, rows.len(), cx));
        }
        list = list.children(self.new_line(t, cx));
        list.into_any_element()
    }

    /// The pictures of the rows of a gallery or a board, asking for the missing ones.
    pub(super) fn pictures(&mut self, cx: &mut Context<Self>) -> HashMap<usize, (String, ImgState)> {
        let addrs: Vec<(usize, String)> = {
            let db = self.db();
            let Some(p) = db.active_view().gallery_image.as_deref().and_then(|id| db.property(id)) else { return HashMap::new() };
            let laid = self.laid();
            let shown = laid.iter().filter(|(s, _)| s.as_ref().is_none_or(|s| !s.folded)).flat_map(|(s, rows)| &rows[..self.first(s.as_ref().map_or("", |s| &s.key), rows.len())]);
            shown.filter_map(|&ri| Some((ri, self.card_picture(&db.rows[ri], p)?))).collect()
        };
        addrs.into_iter().filter_map(|(ri, a)| Some((ri, (a.clone(), self.picture(&a, cx)?)))).collect()
    }

    /// The picture at the top of a card. `None`: the view has no pictures.
    pub(super) fn cover(&self, t: &Tokens, ri: usize, key: &str, cx: &Context<Self>) -> Option<AnyElement> {
        let db = self.db();
        let view = db.active_view();
        view.gallery_image.as_deref().and_then(|id| db.property(id))?;
        let (row, tall) = (&db.rows[ri], px(view.card().picture()));
        let nothing = |icon: Option<IconName>, note: Option<String>| {
            div()
                .h(tall)
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .items_center()
                .justify_center()
                .bg(folio_ui::mix(ui::tint(t, ri), t.surface_sunken, 0.1))
                .children(icon.map(|i| Icon::new(i).size(t.icon_md).color(t.text_faint)))
                .children(note.map(|n| div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(n))))
        };
        Some(match self.covers.get(&ri) {
            Some((_, ImgState::Ready { image, .. })) => {
                let still = t.reduce_motion;
                let fit = if view.whole_picture { ObjectFit::Contain } else { ObjectFit::Cover };
                div()
                    .h(tall)
                    .w_full()
                    .overflow_hidden()
                    .bg(t.surface_sunken)
                    .child(img(image.clone()).w_full().h(tall).object_fit(fit).with_animation(SharedString::from(format!("db-gimg-{key}-{}", row.id)), folio_ui::motion::anim(t, t.motion_base, t.ease_out), move |e, v| e.opacity(if still { 1. } else { v })))
                    .into_any_element()
            }
            Some((_, ImgState::Loading)) => nothing(Some(IconName::Image), Some(tr!("editor-db-ui-loading"))).into_any_element(),
            Some((_, ImgState::Awaited)) => nothing(Some(IconName::RefreshCw), Some(tr!("editor-blocks-awaited"))).into_any_element(),
            Some((_, ImgState::Broken(_))) => nothing(Some(IconName::TriangleAlert), Some(tr!("editor-db-ui-couldnt-load"))).into_any_element(),
            Some((addr, ImgState::RemoteOff)) => {
                let url = addr.clone();
                nothing(Some(IconName::Image), None)
                    .child(
                        folio_ui::tap(SharedString::from(format!("db-gload-{key}-{}", row.id)))
                            .px(t.space_2)
                            .h(t.control_sm)
                            .flex()
                            .items_center()
                            .rounded(t.radius_sm)
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface)
                            .text_size(t.text_xs)
                            .text_color(t.text)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(tr!("editor-db-ui-load-image"))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.allow_remote(&url, cx);
                            })),
                    )
                    .into_any_element()
            }
            None => nothing(None, None).into_any_element(),
        })
    }

    pub(super) fn render_gallery(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let laid = self.laid();
        let heads: Vec<Option<AnyElement>> = laid.iter().map(|(s, _)| s.as_ref().map(|s| self.section_head(t, s, window, cx))).collect();
        let cx: &Context<Self> = cx;
        let gap = t.space_3;
        let wide = Some(self.wide.get()).filter(|w| *w > px(0.)).unwrap_or(px(700.));
        let cols = self.active().card().across(f32::from(wide), f32::from(gap));
        let mut grid = div().id("db-gallery").w_full().flex().flex_col().gap(gap).pt(t.space_1).when(self.full, |d| d.h_full().overflow_y_scroll());
        if laid.iter().all(|(_, rows)| rows.is_empty()) {
            grid = grid.child(self.empty_note(t));
        }
        for ((section, rows), name) in laid.iter().zip(heads) {
            let key = section.as_ref().map_or("", |s| s.key.as_str());
            grid = grid.children(name);
            if section.as_ref().is_some_and(|s| s.folded) {
                continue;
            }
            for chunk in rows[..self.first(key, rows.len())].chunks(cols) {
                let mut line = div().flex_none().w_full().flex().gap(gap);
                for &ri in chunk {
                    line = line.child(self.gallery_card(t, key, ri, cx));
                }
                // Keep the cards of a short last line the same width.
                for _ in chunk.len()..cols {
                    line = line.child(div().flex_1().min_w_0());
                }
                grid = grid.child(line);
            }
            grid = grid.children(self.more_line(t, key, rows.len(), cx));
        }
        grid = grid.children(self.new_line(t, cx));
        grid.into_any_element()
    }

    fn gallery_card(&self, t: &Tokens, key: &str, ri: usize, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let view = db.active_view();
        let row = &db.rows[ri];
        let rid = row.id.clone();
        let title_prop = view.gallery_title.as_deref().and_then(|id| db.property(id)).unwrap_or(db.title_property());
        let title = if title_prop.id == db.title_property().id { db.row_title(row) } else { folio_core::database::cell_text(db, row, title_prop, self.ctx) };
        let mut body = div()
            .p(t.space_2_5)
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(div().when(!view.wrap, |d| d.truncate()).text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(if title.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(if title.is_empty() { tr!("editor-db-ui-untitled") } else { title })));
        for p in db.visible_properties(view).into_iter().filter(|p| p.id != title_prop.id && Some(p.id.as_str()) != view.gallery_image.as_deref()).take(6) {
            let v = resolve(db, row, p, self.ctx).unwrap_or(Value::Null);
            if value::is_empty_value(&v) || (p.ty == PropType::Checkbox && v != Value::Bool(true)) {
                continue;
            }
            body = body.child(cells::card_line(t, db, row, p, self.ctx, view.wrap));
        }
        let card = div()
            .id(SharedString::from(format!("db-gc-{key}-{}", row.id)))
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .overflow_hidden()
            .bg(t.surface_raised)
            .border_1()
            .border_color(if self.sheet.as_deref() == Some(row.id.as_str()) { t.accent_border } else { t.border_subtle })
            .cursor_pointer()
            .hover(|s| s.border_color(t.border_strong))
            .children(self.cover(t, ri, key, cx))
            .child(body)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_sheet(&rid, cx);
            }));
        self.entering(t, &row.id, card)
    }
}
