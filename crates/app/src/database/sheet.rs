//! The row sheet: a panel on the right with every property of one row, editable in place
//! (text in place, the same choosers as the table for the rest).

use folio_i18n::tr;
use folio_core::database::{PropType, Property};
use folio_ui::motion::{Edge, present};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled, Window, div, prelude::*, px};

use super::cells;
use super::ui;
use super::view::DatabaseView;

const SHEET_W: f32 = 380.;

impl DatabaseView {
    /// Whether the sheet shows this row (its cell editor lives in the sheet then).
    pub(super) fn sheet_has(&self, row: &str) -> bool {
        self.sheet.as_deref() == Some(row) && self.sheet_presence.is_open()
    }

    /// The cells of a row, one under the other, with their names. `skip`: one that is not shown.
    pub(super) fn row_lines(&self, t: &Tokens, rid: &str, skip: Option<&str>, cx: &Context<Self>) -> Vec<AnyElement> {
        let db = self.db();
        let Some(row) = db.row(rid) else { return Vec::new() };
        let mut out = Vec::new();
        for p in db.properties.iter().filter(|p| Some(p.id.as_str()) != skip) {
            let value = self.cell_box(t, &rid, p, cx);
            let link = super::media::link_of(db, row, p).filter(|_| editing_none(&self.edit, rid, &p.id));
            let opener = link.map(|_| {
                let (lr, lp) = (rid.to_string(), p.id.clone());
                div().flex_none().h(px(28.)).flex().items_center().child(cells::open_button(t, SharedString::from(format!("db-so-{}", p.id)), &tr!("editor-db-ui-open")).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_link(&lr, &lp, false, cx);
                })))
            });
            out.push(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2)
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_meta)
                            .text_color(t.text_secondary)
                            .child(Icon::new(ui::prop_icon(p.ty)).size(t.icon_sm).color(t.text_faint))
                            .child(div().truncate().child(SharedString::from(p.name.clone()))),
                    )
                    .child(div().flex_1().min_w_0().child(value))
                    .children(opener)
                    .into_any_element(),
            );
        }
        out
    }

    /// A cell on its own, to be read and changed.
    pub(super) fn cell_box(&self, t: &Tokens, rid: &str, p: &Property, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let Some(row) = db.row(rid) else { return div().into_any_element() };
        let (rid, locked) = (rid.to_string(), db.active_view().locked);
        let editing = self.edit.as_ref().filter(|e| e.row == rid && e.prop == p.id).map(|e| e.editor.clone());
        let (r, pid) = (rid.clone(), p.id.clone());
        let computed = p.ty.is_fixed();
        match editing {
            Some(ed) => div().w_full().min_h(px(28.)).px(t.space_1_5).py(t.space_1).rounded(t.radius_sm).border_1().border_color(t.accent_border).bg(t.surface_raised).text_size(t.text_sm).child(ed).into_any_element(),
            None => {
                let empty = folio_core::database::resolve(db, row, p, self.ctx).map(|v| folio_core::database::value::is_empty_value(&v)).unwrap_or(false);
                div()
                    .id(SharedString::from(format!("db-sv-{}", p.id)))
                    .w_full()
                    .min_h(px(28.))
                    .px(t.space_1_5)
                    .flex()
                    .items_center()
                    .rounded(t.radius_sm)
                    .text_size(t.text_sm)
                    .when(!locked && !computed, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
                    .child(if empty && p.ty != PropType::Checkbox {
                        div().text_color(t.text_faint).child(if computed { "—".to_string() } else { tr!("editor-db-ui-emptyx") }).into_any_element()
                    } else {
                        cells::cell_view(t, db, row, p, self.ctx, true, false)
                    })
                    .when(!locked && !computed, |d| {
                        d.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if (ev.modifiers.control || ev.modifiers.platform) && this.open_link(&r, &pid, true, cx) {
                                return;
                            }
                            this.commit_edit(cx);
                            this.start_edit(&r, &pid, ev.position, window, cx);
                        }))
                    })
                    .into_any_element()
            }
        }
    }

    pub(super) fn render_sheet(&mut self, t: &Tokens, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rid = self.sheet.clone()?;
        let db = self.db.as_ref()?;
        let row = db.row(&rid)?;
        let locked = db.active_view().locked;
        let title_prop = db.title_property().clone();
        let title = db.row_title(row);
        let mut body = div().id("db-sheet-body").flex_1().min_h_0().flex().flex_col().gap(t.space_0_5).overflow_y_scroll().px(t.space_3).pb(t.space_3);
        body = body.children(self.row_lines(t, &rid, None, cx));
        let (dup, del) = (rid.clone(), rid.clone());
        let page = db.row_page(row);
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_1)
            .p(t.space_3)
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_lg).font_weight(FontWeight::SEMIBOLD).text_color(if title.is_empty() { t.text_faint } else { t.text_strong }).child(SharedString::from(if title.is_empty() { folio_i18n::tr!("editor-db-no-prop", name = title_prop.name.to_lowercase()) } else { title })))
            .when_some(page, |d, page| {
                d.child(ui::tool(t, "db-sheet-page", IconName::FileText, Some(tr!("editor-db-ui-open-page").into()), false).on_click(cx.listener(move |this, _, _, cx| {
                    this.commit_edit(cx);
                    this.open_address(&format!("folio://open/{page}"), false, cx);
                })))
            })
            .when(!locked, |d| {
                d.child(ui::tool(t, "db-sheet-dup", IconName::Copy, None, false).on_click(cx.listener(move |this, _, _, cx| {
                    let r = dup.clone();
                    let mut new = None;
                    this.change(cx, |db| {
                        new = db.duplicate_row(&r);
                        new.is_some()
                    });
                    if let Some(id) = new {
                        this.open_sheet(&id, cx);
                    }
                })))
                .child(ui::tool(t, "db-sheet-del", IconName::Trash2, None, false).on_click(cx.listener(move |this, _, _, cx| {
                    let r = del.clone();
                    this.close_sheet(cx);
                    this.change(cx, |db| db.delete_row(&r));
                })))
            })
            .child(ui::tool(t, "db-sheet-close", IconName::X, None, false).on_click(cx.listener(|this, _, _, cx| {
                this.commit_edit(cx);
                this.close_sheet(cx);
            })));
        let panel = div()
            .id("db-sheet")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.surface_raised)
            .border_l_1()
            .border_color(t.border_subtle)
            .shadow(t.shadow_raised())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(head)
            .child(body);
        // The animation makes its element `relative`: the placing is the wrapper's.
        let moving = present(&self.sheet_presence, panel, "db-sheet", t, Edge::Right, px(24.), cx)?;
        Some(div().absolute().top_0().right_0().bottom_0().w(t.phone.unwrap_or(px(SHEET_W)).min(px(SHEET_W))).child(moving).into_any_element())
    }
}

fn editing_none(edit: &Option<super::view::CellEdit>, row: &str, prop: &str) -> bool {
    !edit.as_ref().is_some_and(|e| e.row == row && e.prop == prop)
}
