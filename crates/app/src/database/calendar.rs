//! The calendar view: a month grid of the rows by a date property. Rows are dragged between
//! days (the time of day is kept); "+" on a day adds a row on it; a click opens the row.

use folio_i18n::tr;
use folio_core::database::value::{DateTime, months_long};
use folio_core::database::{row_days, view_rows};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled, canvas, div, prelude::*, px};
use serde_json::Value;

use super::ui;
use super::view::DatabaseView;

fn weekdays() -> [&'static str; 7] {
    [
        folio_i18n::tr_static!("common-weekday-short-1"),
        folio_i18n::tr_static!("common-weekday-short-2"),
        folio_i18n::tr_static!("common-weekday-short-3"),
        folio_i18n::tr_static!("common-weekday-short-4"),
        folio_i18n::tr_static!("common-weekday-short-5"),
        folio_i18n::tr_static!("common-weekday-short-6"),
        folio_i18n::tr_static!("common-weekday-short-7"),
    ]
}
const PER_DAY: usize = 3;

impl DatabaseView {
    pub(super) fn today(&self) -> i64 {
        DateTime(self.ctx.now_ms + self.ctx.offset_ms).day()
    }

    fn shown_month(&self) -> (i64, u32) {
        self.month.unwrap_or_else(|| {
            let (y, m, _) = DateTime::from_day(self.today()).ymd();
            (y, m)
        })
    }

    pub(super) fn render_calendar(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        {
            let mut g = self.geo.borrow_mut();
            g.cols.clear();
            g.cards.clear();
            g.days.clear();
        }
        let db = self.db();
        let view = db.active_view();
        let Some(prop) = view.calendar_date.as_deref().and_then(|p| db.property(p)).cloned() else {
            return self.need_setting(t, &tr!("editor-db-ui-the-calendar-places-rows-by-a-date-p"), &tr!("editor-db-ui-choose-in-view"), cx);
        };
        let locked = view.locked;
        let (year, month) = self.shown_month();
        let (start, weeks) = crate::cal_model::month_grid(year, month, 0);
        let today = self.today();
        let rows = view_rows(db, view, self.ctx, &self.search_text);
        let mut by_day: std::collections::HashMap<i64, Vec<usize>> = Default::default();
        let mut undated = 0;
        for &ri in &rows {
            match row_days(db, &db.rows[ri], &prop.id, self.ctx) {
                // (each of its days that is seen)
                Some((a, b)) => (a.max(start)..=b.min(start + weeks * 7 - 1)).for_each(|d| by_day.entry(d).or_default().push(ri)),
                None => undated += 1,
            }
        }
        let nav = |id: &'static str, icon: IconName, delta: i32| {
            ui::tool(t, id, icon, None, false).on_click(cx.listener(move |this, _, _, cx| {
                let (y, m) = this.shown_month();
                let (ny, nm) = crate::clock::step_month(y as i32, m, delta);
                this.month = Some((i64::from(ny), nm));
                this.view_epoch += 1;
                cx.notify();
            }))
        };
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_1)
            .px(t.space_2)
            .py(t.space_1_5)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().text_size(t.text_sm).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).pr(t.space_2).child(SharedString::from(format!("{} {year}", capital(months_long()[(month - 1) as usize])))))
            .child(nav("db-cal-prev", IconName::ChevronLeft, -1))
            .child(nav("db-cal-next", IconName::ChevronRight, 1))
            .child(ui::tool(t, "db-cal-today", IconName::Calendar, Some(tr!("editor-db-ui-today").into()), false).on_click(cx.listener(|this, _, _, cx| {
                this.month = None;
                this.view_epoch += 1;
                cx.notify();
            })))
            .child(div().flex_1())
            .when(undated > 0, |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(tr!("editor-db-ui-undated", count = undated as i64)))));
        let mut names = div().flex_none().flex().border_b_1().border_color(t.border_subtle);
        for w in weekdays() {
            names = names.child(div().flex_1().py(t.space_1).px(t.space_2).text_size(t.text_xs).text_color(t.text_faint).child(w));
        }
        let target = self.drag.as_ref().and_then(|d| d.target.as_ref()).and_then(|(k, _)| k.parse::<i64>().ok());
        // (six weeks do not fit in the block: it scrolls)
        let mut grid = div().id("db-cal-grid").flex_1().min_h_0().overflow_y_scroll().flex().flex_col();
        for w in 0..weeks {
            let mut line = div().flex_1().min_h(px(64.)).flex().border_b_1().border_color(t.border_subtle);
            for d in 0..7 {
                let day = start + w * 7 + d;
                let (_, m, dn) = DateTime::from_day(day).ymd();
                let inside = m == month;
                let geo = self.geo.clone();
                let mut cell = div()
                    .id(SharedString::from(format!("db-day-{day}")))
                    .group("db-day")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .p(t.space_1)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .overflow_hidden()
                    .when(d < 6, |c| c.border_r_1().border_color(t.border_subtle))
                    .when(!inside, |c| c.bg(mix(t.surface_sunken, t.bg_content, 0.5)))
                    .when(target == Some(day), |c| c.bg(t.accent_faint))
                    .child(canvas(move |b, _, _| geo.borrow_mut().days.push((day, b)), |_, _, _, _| {}).absolute().size_full());
                let num = div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_size(t.text_xs)
                            .when(day == today, |n| n.bg(t.accent).text_color(t.on_accent).font_weight(FontWeight::SEMIBOLD))
                            .when(day != today, |n| n.text_color(if inside { t.text_secondary } else { t.text_faint }))
                            .child(SharedString::from(dn.to_string())),
                    )
                    .child(div().flex_1())
                    .when(!locked, |n| {
                        let pid = prop.id.clone();
                        n.child(
                            div()
                                .id(SharedString::from(format!("db-day-add-{day}")))
                                .map(folio_ui::touch::hidden)
                                .group_hover("db-day", |s| s.visible())
                                .size(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(t.radius_sm)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_hover))
                                .child(Icon::new(IconName::Plus).size(t.icon_xs).color(t.text_faint))
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let mut vals = this.defaults_for_view();
                                    vals.push((pid.clone(), Value::String(DateTime::from_day(day).iso_date())));
                                    if let Some(id) = this.add_row(None, vals, cx) {
                                        this.open_sheet(&id, cx);
                                    }
                                })),
                        )
                    });
                cell = cell.child(num);
                let items = by_day.get(&day).cloned().unwrap_or_default();
                for &ri in items.iter().take(PER_DAY) {
                    cell = cell.child(self.event_chip(t, ri, day, cx));
                }
                if items.len() > PER_DAY {
                    cell = cell.child(div().px(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(tr!("editor-db-ui-more", count = (items.len() - PER_DAY) as i64))));
                }
                line = line.child(cell);
            }
            grid = grid.child(line);
        }
        div().size_full().flex().flex_col().child(header).child(names).child(grid).into_any_element()
    }

    fn event_chip(&self, t: &Tokens, ri: usize, day: i64, cx: &Context<Self>) -> AnyElement {
        let db = self.db();
        let row = &db.rows[ri];
        let title = db.row_title(row);
        let rid = row.id.clone();
        let from = day.to_string();
        let dragging = self.drag.as_ref().is_some_and(|d| d.row == row.id);
        let color = ui::tint(t, ri);
        div()
            .id(SharedString::from(format!("db-ev-{}-{day}", row.id)))
            .flex_none()
            .h(px(20.))
            .px(t.space_1_5)
            .flex()
            .items_center()
            .gap(t.space_1)
            .rounded(t.radius_sm)
            .bg(mix(color, t.surface_raised, 0.18))
            .text_size(t.text_xs)
            .text_color(t.text_strong)
            .cursor_pointer()
            .overflow_hidden()
            .hover(|s| s.bg(mix(color, t.surface_raised, 0.3)))
            .when(dragging, |d| d.opacity(0.35))
            .child(div().w(px(3.)).h(px(12.)).flex_none().rounded_full().bg(color))
            .child(div().truncate().child(SharedString::from(if title.is_empty() { tr!("editor-db-ui-untitled") } else { title })))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.begin_press(&rid, &from, ev, Some(gpui::Bounds::new(ev.position - gpui::point(px(20.), px(10.)), gpui::size(px(140.), px(20.)))), cx);
            }))
            .into_any_element()
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
