//! The day and time picker of a task's dates (start, due, and those of its subtasks), shared by the task
//! sheet (`kanban_sheet.rs`) and the details popover of a task in the page (`task_view.rs`).
//!
//! Only the picker's content: who opens it keeps the month shown, the time list's scroll and the typed field,
//! and writes what [`WhenAct`] says.

use folio_i18n::tr;
use std::rc::Rc;

use folio_store::queries::{civil_from_days, days_from_civil, iso_date};
use folio_ui::prelude::{Button, MiniCalendar};
use folio_ui::{Tokens, tokens};
use gpui::{AnyElement, App, IntoElement, ParentElement, ScrollHandle, SharedString, Styled, Window, div, prelude::*, px};

use crate::clock::{days_in_month, parse_iso};
use crate::task_block;

const STEP: u32 = 15;
const ROW: f32 = 28.;
const CAL_W: f32 = 244.;
const TIME_W: f32 = 84.;
const TIME_H: f32 = 250.;

/// What the user did in the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhenAct {
    /// A day (`YYYY-MM-DD`).
    Day(String),
    /// A time (`HH:MM`), or none. Without a day it is for today.
    Time(Option<String>),
    /// Show the month before (`-1`) or after (`1`).
    Month(i32),
    /// No date at all.
    Clear,
}

/// The month a picker shows first: the one of the date, or today's.
pub fn first_month(date: Option<&str>, today: i64) -> (i64, u32) {
    let (y, m, _) = civil_from_days(date.and_then(parse_iso).unwrap_or(today));
    (y, m)
}

pub fn shift_month((y, m): (i64, u32), by: i32) -> (i64, u32) {
    let n = y * 12 + i64::from(m) - 1 + i64::from(by);
    (n.div_euclid(12), n.rem_euclid(12) as u32 + 1)
}

/// The stored date after `act` on `cur` (a stored date); `None`: nothing to write (only the month changes).
pub fn after(cur: Option<&str>, act: &WhenAct, today: i64) -> Option<Option<String>> {
    let (day, time) = task_block::split_stamp(cur);
    match act {
        WhenAct::Day(d) => Some(Some(task_block::join_stamp(d, time.as_deref()))),
        WhenAct::Time(None) => Some(day),
        WhenAct::Time(Some(t)) => Some(Some(task_block::join_stamp(&day.unwrap_or_else(|| iso_date(today)), Some(t)))),
        WhenAct::Clear => Some(None),
        WhenAct::Month(_) => None,
    }
}

/// Put the time list so that the stored time (or the middle of the morning) is in the middle.
pub fn reveal_time(scroll: &ScrollHandle, time: Option<&str>) {
    let (h, m) = time.and_then(|t| t.split_once(':')).and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?))).unwrap_or((10, 0));
    let row = 1 + (h * 60 + m) / STEP;
    let y = (row as f32 * ROW - TIME_H / 2. + ROW / 2.).max(0.);
    scroll.set_offset(gpui::point(px(0.), px(-y)));
}

/// The picker: quick days, month, times, and `field` (where a date can be typed) under them.
#[allow(clippy::too_many_arguments)]
pub fn panel(
    id: &'static str,
    cur: Option<&str>,
    view: (i64, u32),
    today: i64,
    scroll: &ScrollHandle,
    field: AnyElement,
    on: Rc<dyn Fn(WhenAct, &mut Window, &mut App)>,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx).clone();
    let (day, time) = task_block::split_stamp(cur);
    let (y, m) = view;
    let in_month = |d: i64| {
        let (yy, mm, dd) = civil_from_days(d);
        (yy == y && mm == m).then_some(dd)
    };
    let act = |a: WhenAct| {
        let on = on.clone();
        move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| on(a.clone(), w, cx)
    };
    let mut quick = div().flex().flex_wrap().gap(t.space_1);
    for (i, (label, date)) in [
        (tr!("common-today"), task_block::iso_in(today, 0)),
        (tr!("common-tomorrow"), task_block::iso_in(today, 1)),
        (tr!("cal-taskwhen-next-monday"), task_block::next_week(today)),
    ]
    .into_iter()
    .enumerate()
    {
        let on_day = day.as_deref() == Some(date.as_str());
        quick = quick.child(pill(&t, format!("{id}-q{i}").into(), label, on_day).on_click(act(WhenAct::Day(date))));
    }
    let week_start = cx.try_global::<crate::prefs::PrefsGlobal>().map_or(0, |g| g.0.week_start);
    let pick = on.clone();
    let cal = MiniCalendar::new(SharedString::from(format!("{id}-cal")), y as i32, m)
        .bare(true)
        .week_start(week_start)
        .selected(day.as_deref().and_then(parse_iso).and_then(in_month))
        .today(in_month(today))
        .on_prev(act(WhenAct::Month(-1)))
        .on_next(act(WhenAct::Month(1)))
        .on_select(move |d, w, cx| {
            let d = d.clamp(1, days_in_month(y as i32, m));
            pick(WhenAct::Day(iso_date(days_from_civil(y, i64::from(m), i64::from(d)))), w, cx);
        });
    // Times: none, every quarter of an hour, and the stored one when it is not one of those.
    let mut times: Vec<Option<String>> = (0..1440 / STEP).map(|i| Some(crate::cal_model::hm(i * STEP))).collect();
    if time.is_some() && !times.contains(&time) {
        times.push(time.clone());
        times.sort();
    }
    times.insert(0, None);
    let rows = times.into_iter().enumerate().map(|(i, v)| {
        let on_time = v == time;
        let hover = t.surface_raised_hover;
        div()
            .id(SharedString::from(format!("{id}-t{i}")))
            .h(px(ROW))
            .flex_none()
            .px(t.space_2)
            .flex()
            .items_center()
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(if on_time { t.text_strong } else { t.text_secondary })
            .when(on_time, |d| d.bg(t.accent_soft))
            .when(!on_time, |d| d.hover(move |s| s.bg(hover)))
            .cursor_pointer()
            .child(SharedString::from(v.clone().unwrap_or_else(|| tr!("cal-taskwhen-no-time"))))
            .on_click(act(WhenAct::Time(v)))
    });
    let times = div()
        .id(SharedString::from(format!("{id}-times")))
        .w(px(TIME_W))
        .h(px(TIME_H))
        .flex_none()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(div().flex().flex_col().flex_none().children(rows));
    div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .w(px(CAL_W + TIME_W) + t.space_3 * 2.)
        .child(quick)
        .child(
            div()
                .flex()
                .gap(t.space_3)
                .child(div().w(px(CAL_W)).flex_none().child(cal))
                .child(div().w(px(1.)).bg(t.border_subtle))
                .child(times),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(div().flex_1().min_w_0().child(field))
                .when(day.is_some(), |d| {
                    d.child(Button::new(SharedString::from(format!("{id}-clear")), tr!("cal-taskwhen-clear")).ghost().sm().on_click(act(WhenAct::Clear)))
                }),
        )
        .into_any_element()
}

fn pill(t: &Tokens, id: SharedString, text: String, on: bool) -> folio_ui::Tap {
    let hover = t.surface_raised_hover;
    folio_ui::tap(id)
        .h(px(26.))
        .px(t.space_2_5)
        .flex()
        .items_center()
        .rounded(t.radius_full)
        .border_1()
        .border_color(if on { t.accent_border } else { t.border })
        .bg(if on { t.accent_soft } else { gpui::transparent_black() })
        .text_size(t.text_meta)
        .text_color(if on { t.text_strong } else { t.text_secondary })
        .cursor_pointer()
        .when(!on, |d| d.hover(move |s| s.bg(hover)))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picking_a_day_keeps_the_time_and_a_time_alone_is_for_today() {
        let today = days_from_civil(2026, 12, 16);
        let s = |v: &str| Some(Some(v.to_string()));
        let day = WhenAct::Day("2026-12-20".into());
        assert_eq!(after(Some("2026-12-17T09:30"), &day, today), s("2026-12-20T09:30"));
        assert_eq!(after(None, &day, today), s("2026-12-20"));
        assert_eq!(after(None, &WhenAct::Time(Some("08:15".into())), today), s("2026-12-16T08:15"));
        assert_eq!(after(Some("2026-12-17T09:30"), &WhenAct::Time(None), today), s("2026-12-17"));
        assert_eq!(after(None, &WhenAct::Time(None), today), Some(None));
        assert_eq!(after(Some("2026-12-17"), &WhenAct::Clear, today), Some(None));
        assert_eq!(after(Some("2026-12-17"), &WhenAct::Month(1), today), None);
    }

    #[test]
    fn months_turn_over_the_year() {
        assert_eq!(shift_month((2026, 12), 1), (2027, 1));
        assert_eq!(shift_month((2027, 1), -1), (2026, 12));
        assert_eq!(first_month(Some("2027-03-05"), 0), (2027, 3));
    }
}
