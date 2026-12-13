//! The list and gallery views: rows as lines or cards; a click opens the row in the sheet.

use folio_core::database::{PropType, resolve, value, view_rows};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnimationExt, AnyElement, Context, FontWeight, MouseButton, ObjectFit, ParentElement, SharedString, Styled, StyledImage, div, img, prelude::*, px};
use serde_json::Value;

use super::cells;
use super::ui;
use super::view::DatabaseView;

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
            .child(if filtered { "Ninguna fila cumple el filtro o la búsqueda." } else { "Todavía no hay filas. Pulsa «Nueva» para añadir una." })
            .into_any_element()
    }

    pub(super) fn render_list(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let view = db.active_view();
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let title_id = db.title_property().id.clone();
        let props: Vec<_> = db.visible_properties(view).into_iter().filter(|p| p.id != title_id).collect();
        let mut list = div().id("db-list").size_full().flex().flex_col().overflow_y_scroll().p(t.space_1);
        if rows.is_empty() {
            return list.child(self.empty_note(t)).into_any_element();
        }
        for &ri in &rows {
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
                .id(SharedString::from(format!("db-li-{}", row.id)))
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
                .child(div().min_w_0().flex_1().truncate().text_size(t.text_sm).text_color(if title.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(if title.is_empty() { "Sin título".to_string() } else { title })))
                .child(meta)
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_sheet(&rid, cx);
                }));
            list = list.child(self.entering(t, &row.id, line));
        }
        list.into_any_element()
    }

    pub(super) fn render_gallery(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let view = db.active_view();
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let cols = view.gallery_columns.clamp(1, 6) as usize;
        let title_prop = view.gallery_title.as_deref().and_then(|id| db.property(id)).unwrap_or(db.title_property()).clone();
        let image_prop = view.gallery_image.as_deref().and_then(|id| db.property(id)).cloned();
        let props: Vec<_> = db.visible_properties(view).into_iter().filter(|p| p.id != title_prop.id && Some(&p.id) != image_prop.as_ref().map(|i| &i.id)).take(4).collect();
        let mut grid = div().id("db-gallery").size_full().flex().flex_col().gap(t.space_3).p(t.space_3).overflow_y_scroll();
        if rows.is_empty() {
            return grid.child(self.empty_note(t)).into_any_element();
        }
        for chunk in rows.chunks(cols) {
            let mut line = div().flex_none().w_full().flex().gap(t.space_3);
            for &ri in chunk {
                let row = &db.rows[ri];
                let rid = row.id.clone();
                let title = folio_core::database::cell_text(db, row, &title_prop, self.ctx);
                // A local image file, when the view has an image property.
                let picture = image_prop.as_ref().and_then(|p| {
                    let v = resolve(db, row, p, self.ctx).ok()?;
                    let first = value::list_of(&v).into_iter().next().or_else(|| v.as_str().map(str::to_string)).filter(|s| !s.is_empty())?;
                    let path = std::path::PathBuf::from(first.strip_prefix("file://").unwrap_or(&first));
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                    (path.is_file() && ["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&ext.as_str())).then_some(path)
                });
                let cover = match picture {
                    Some(path) => div().h(px(120.)).w_full().overflow_hidden().child(img(path).w_full().h(px(120.)).object_fit(ObjectFit::Cover)).into_any_element(),
                    None => {
                        let letter = title.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                        div()
                            .h(px(if image_prop.is_some() { 120. } else { 56. }))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(folio_ui::mix(ui::tint(t, ri), t.surface_sunken, 0.14))
                            .text_size(t.text_lg)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui::tint(t, ri))
                            .child(SharedString::from(letter))
                            .into_any_element()
                    }
                };
                let mut body = div()
                    .p(t.space_2_5)
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(div().truncate().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(if title.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(if title.is_empty() { "Sin título".to_string() } else { title.clone() })));
                for p in &props {
                    let v = resolve(db, row, p, self.ctx).unwrap_or(Value::Null);
                    if value::is_empty_value(&v) || (p.ty == PropType::Checkbox && v != Value::Bool(true)) {
                        continue;
                    }
                    body = body.child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).overflow_hidden().child(Icon::new(ui::prop_icon(p.ty)).size(t.icon_xs).color(t.text_faint)).child(div().min_w_0().flex_1().child(cells::cell_view(t, db, row, p, self.ctx, false, false))));
                }
                let card = div()
                    .id(SharedString::from(format!("db-gc-{}", row.id)))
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
                    .child(cover)
                    .child(body)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_sheet(&rid, cx);
                    }));
                line = line.child(self.entering(t, &row.id, card));
            }
            // Keep the cards of a short last line the same width.
            for _ in chunk.len()..cols {
                line = line.child(div().flex_1().min_w_0());
            }
            grid = grid.child(line);
        }
        grid.into_any_element()
    }
}
