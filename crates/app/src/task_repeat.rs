//! How a task repeats, chosen without writing a rule: the calendar's quick choices and, for «Personalizada», the
//! same parts its event sheet has (every how many, on which days, until when).
//!
//! Only the content of the popover, as `task_when.rs`: who opens it keeps [`View`] and stores what [`Act`] says.

use std::rc::Rc;

use folio_core::calendar::date::{civil_from_days, days_from_civil, iso, weekday};
use folio_core::calendar::recur::Freq;
use folio_core::calendar::repeat::{Ends, MonthDay, Preset, Repeat};
use folio_i18n::{tr, tr_static};
use folio_ui::motion::{Edge, slide_in};
use folio_ui::forms::Segmented;
use folio_ui::prelude::MiniCalendar;
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{AnyElement, App, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*, px};

use crate::cal_sheet::{Rep, choice_pill, date_label, default_custom, month_mode_labels, nth_of, set_freq, stepper, toggle_weekday, unit_label};
use crate::clock::days_in_month;
use crate::task_block::{Edit, TaskData};

const WIDTH: f32 = 380.;

/// What the popover shows besides the stored rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    /// The parts of «Personalizada» are open (a rule that happens to be a quick choice does not close them).
    pub custom: bool,
    /// Month of the calendar of «hasta el».
    pub month: (i64, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// A quick choice (`None`: it does not repeat): stored, and the popover closes.
    Pick(Option<String>),
    /// A part of the custom rule: stored, and the popover stays.
    Change(Repeat),
    Month(i32),
}

impl View {
    pub fn of(d: &TaskData, today: i64) -> View {
        let day = d.repeat_day(today);
        let rep = Rep::of(d.repeat_rule().as_deref(), day);
        let until = match &rep {
            Rep::Custom(Repeat { ends: Ends::Until(u), .. }) => *u,
            _ => day,
        };
        let (y, m, _) = civil_from_days(until);
        View { custom: matches!(rep, Rep::Custom(_)), month: (y, m) }
    }
}

/// How the task repeats, in words.
pub fn label(d: &TaskData, today: i64) -> String {
    Rep::of(d.repeat_rule().as_deref(), d.repeat_day(today)).label(d.repeat_day(today))
}

/// The first day from `day` on that a weekly rule happens on; any other rule happens on `day` itself.
fn first_day(rule: &str, day: i64) -> i64 {
    let Ok(r) = folio_core::calendar::recur::parse_rrule(rule) else { return day };
    if r.freq != Freq::Weekly || r.by_day.is_empty() {
        return day;
    }
    (day..day + 7).find(|d| r.by_day.iter().any(|(_, w)| *w == weekday(*d))).unwrap_or(day)
}

/// The changes that store `rule`. A task that repeats needs a day to count from: without one it is given today, and
/// it moves to the first of the chosen weekdays when its own is not among them.
pub fn edits(d: &TaskData, rule: Option<String>, today: i64) -> Vec<Edit> {
    let mut out = Vec::new();
    if let Some(r) = &rule {
        let day = first_day(r, d.repeat_day(today));
        if d.due_date() != Some(iso(day)) {
            out.push(Edit::Due(Some(iso(day))));
        }
    }
    out.push(Edit::Repeat(rule));
    out
}

/// [`edits`] of a custom rule. One weekday alone is stored without naming it (it is the one of the date), so the
/// date has to move to it.
pub fn custom_edits(d: &TaskData, r: &Repeat, today: i64) -> Vec<Edit> {
    let day = d.repeat_day(today);
    let to = match (r.freq, r.weekdays.as_slice()) {
        (Freq::Weekly, days) if !days.is_empty() => (day..day + 7).find(|d| days.contains(&weekday(*d))).unwrap_or(day),
        _ => day,
    };
    let mut out = Vec::new();
    if d.due_date() != Some(iso(to)) {
        out.push(Edit::Due(Some(iso(to))));
    }
    out.push(Edit::Repeat(Some(r.to_rrule())));
    out
}

/// The popover: the quick choices, and the parts of a custom rule under them.
pub fn panel(id: &'static str, d: &TaskData, view: View, today: i64, on: Rc<dyn Fn(Act, &mut Window, &mut App)>, cx: &App) -> AnyElement {
    let t = tokens(cx).clone();
    let day = d.repeat_day(today);
    let rep = Rep::of(d.repeat_rule().as_deref(), day);
    let act = |a: Act| {
        let on = on.clone();
        move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| on(a.clone(), w, cx)
    };
    let row = |n: usize, text: String, checked: bool| {
        let hover = t.surface_raised_hover;
        folio_ui::tap(SharedString::from(format!("{id}-{n}")))
            .h(t.tree_row)
            .px(t.space_2)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(if checked { t.text_strong } else { t.text })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(div().flex_1().min_w_0().truncate().child(text))
            .when(checked, |d| d.child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
    };
    let mut list = div().flex().flex_col();
    for (i, (p, text)) in Preset::menu(day).into_iter().enumerate() {
        let on_now = !view.custom && rep == Rep::Preset(p.clone());
        list = list.child(row(i, text, on_now).on_click(act(Act::Pick(p.rrule(day)))));
    }
    // What the parts edit: the rule itself, or a start for one.
    let cur = d.repeat_rule().and_then(|r| Repeat::from_rrule(&r, day)).unwrap_or_else(|| default_custom(day));
    if matches!(rep, Rep::Advanced(_)) {
        list = list.child(row(90, tr!("cal-sheet-rep-advanced"), true));
    }
    list = list.child(row(91, tr!("cal-sheet-custom"), view.custom).on_click(act(Act::Change(cur.clone()))));
    div()
        .w(px(WIDTH))
        .flex()
        .flex_col()
        .gap(t.space_2)
        .child(list)
        .when(view.custom, |c| c.child(slide_in(parts(id, &cur, day, view, &on, &t), SharedString::from(format!("{id}-parts")), &t, Edge::Top, px(4.), t.motion_base)))
        .into_any_element()
}

fn parts(id: &'static str, r: &Repeat, day: i64, view: View, on: &Rc<dyn Fn(Act, &mut Window, &mut App)>, t: &Tokens) -> gpui::Div {
    let change = |f: Rc<dyn Fn(&mut Repeat)>| {
        let (on, r) = (on.clone(), r.clone());
        move |w: &mut Window, cx: &mut App| {
            let mut r = r.clone();
            f(&mut r);
            r.interval = r.interval.clamp(1, 99);
            on(Act::Change(r), w, cx);
        }
    };
    let line = || div().flex().flex_wrap().items_center().gap(t.space_2).min_h(px(30.));
    let word = |s: String| div().min_w(px(56.)).flex_none().text_size(t.text_sm).text_color(t.text_muted).child(s);
    // Every how many, and of what.
    let freqs = [Freq::Daily, Freq::Weekly, Freq::Monthly, Freq::Yearly];
    let units = {
        let (on, r) = (on.clone(), r.clone());
        Segmented::new(
            "tr-unit",
            freqs.iter().map(|f| (SharedString::from(unit_label(*f, r.interval)), None)).collect(),
            freqs.iter().position(|f| *f == r.freq).unwrap_or(1),
        )
        .on_select(move |i: usize, w, cx| {
            let mut r = r.clone();
            set_freq(&mut r, freqs[i.min(3)], day);
            on(Act::Change(r), w, cx);
        })
    };
    let every = {
        let (on, r) = (on.clone(), r.clone());
        stepper("tr-n", r.interval, t, move |by, w, cx| {
            let mut r = r.clone();
            r.interval = (r.interval as i32 + by).clamp(1, 99) as u32;
            on(Act::Change(r), w, cx);
        })
    };
    let mut out = div()
        .flex()
        .flex_col()
        .gap(t.space_2_5)
        .p(t.space_3)
        .rounded(t.radius_md)
        .border_1()
        .border_color(t.border)
        .bg(t.surface_sunken)
        .child(line().child(word(tr!("cal-sheet-every"))).child(every).child(units));
    match r.freq {
        Freq::Weekly => {
            let letters = [
                tr_static!("common-weekday-letter-1"),
                tr_static!("common-weekday-letter-2"),
                tr_static!("common-weekday-letter-3"),
                tr_static!("common-weekday-letter-4"),
                tr_static!("common-weekday-letter-5"),
                tr_static!("common-weekday-letter-6"),
                tr_static!("common-weekday-letter-7"),
            ];
            let chips = div().flex().gap(t.space_1).children((0..7u32).map(|wd| {
                let sel = r.weekdays.contains(&wd);
                let (hover, go) = (t.border_strong, change(Rc::new(move |r| toggle_weekday(r, wd))));
                folio_ui::tap((id, wd as usize))
                    .size(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_full)
                    .border_1()
                    .border_color(if sel { t.accent } else { t.border })
                    .bg(if sel { t.accent } else { t.bg_content })
                    .text_size(t.text_sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if sel { t.on_accent } else { t.text_secondary })
                    .cursor_pointer()
                    .when(!sel, |d| d.hover(move |s| s.border_color(hover)))
                    .child(letters[wd as usize])
                    .on_click(move |_, w, cx| go(w, cx))
            }));
            out = out.child(line().child(word(tr!("cal-sheet-days"))).child(chips));
        }
        Freq::Monthly => {
            let (same, nth) = month_mode_labels(day);
            let is_nth = matches!(r.month_day, MonthDay::NthWeekday(..));
            let to_same = change(Rc::new(|r| r.month_day = MonthDay::SameDay));
            let to_nth = change(Rc::new(move |r| r.month_day = MonthDay::NthWeekday(nth_of(day), weekday(day))));
            out = out.child(
                line()
                    .child(choice_pill("tr-same", same, !is_nth, t).on_click(move |_, w, cx| to_same(w, cx)))
                    .child(choice_pill("tr-nth", nth, is_nth, t).on_click(move |_, w, cx| to_nth(w, cx))),
            );
        }
        Freq::Daily | Freq::Yearly => {}
    }
    // Until when.
    let ends = {
        let (on, r) = (on.clone(), r.clone());
        let sel = match r.ends {
            Ends::Never => 0,
            Ends::Until(_) => 1,
            Ends::Count(_) => 2,
        };
        Segmented::new("tr-ends", vec![(tr!("cal-sheet-end-never").into(), None), (tr!("cal-sheet-end-on").into(), None), (tr!("cal-sheet-end-after").into(), None)], sel).on_select(
            move |i: usize, w, cx| {
                let mut r = r.clone();
                r.ends = match (i, r.ends) {
                    (0, _) => Ends::Never,
                    (1, Ends::Until(d)) => Ends::Until(d),
                    (1, _) => Ends::Until(day + 90),
                    (_, Ends::Count(c)) => Ends::Count(c),
                    _ => Ends::Count(10),
                };
                on(Act::Change(r), w, cx);
            },
        )
    };
    let mut end = line().child(word(tr!("cal-sheet-ends"))).child(ends);
    match r.ends {
        Ends::Never => {}
        Ends::Count(c) => {
            let (on, r) = (on.clone(), r.clone());
            end = end.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(stepper("tr-count", c, t, move |by, w, cx| {
                        let mut r = r.clone();
                        r.ends = Ends::Count((c as i32 + by).clamp(1, 99) as u32);
                        on(Act::Change(r), w, cx);
                    }))
                    .child(div().text_size(t.text_sm).text_color(t.text_faint).child(tr!("cal-sheet-times", n = c))),
            );
        }
        Ends::Until(d) => end = end.child(div().text_size(t.text_sm).text_color(t.text_strong).child(date_label(d))),
    }
    out = out.child(end);
    if let Ends::Until(d) = r.ends {
        let (y, m) = view.month;
        let shown = |n: i64| {
            let (yy, mm, dd) = civil_from_days(n);
            (yy == y && mm == m).then_some(dd)
        };
        let (prev, next, pick, r) = (on.clone(), on.clone(), on.clone(), r.clone());
        out = out.child(
            MiniCalendar::new("tr-until", y as i32, m)
                .bare(true)
                .selected(shown(d))
                .on_prev(move |_, w, cx| prev(Act::Month(-1), w, cx))
                .on_next(move |_, w, cx| next(Act::Month(1), w, cx))
                .on_select(move |d, w, cx| {
                    let d = d.clamp(1, days_in_month(y as i32, m));
                    let mut r = r.clone();
                    // Never before the task's own day: the series would be over before it starts.
                    r.ends = Ends::Until(days_from_civil(y, i64::from(m), i64::from(d)).max(day));
                    pick(Act::Change(r), w, cx);
                }),
        );
    }
    out.child(div().text_size(t.text_sm).text_color(t.text_strong).child(r.summary(day)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_block::{apply, parse};

    // 2026-12-10, a Thursday.
    const THU: i64 = 20_797;

    fn after(raw: &str, edits: Vec<Edit>) -> TaskData {
        parse(&edits.iter().fold(raw.to_string(), |t, e| apply(&t, e).unwrap())).unwrap()
    }

    #[test]
    fn a_repeating_task_gets_a_day_that_the_rule_happens_on() {
        let none = parse(r#"{"title":"x"}"#).unwrap();
        let d = after(r#"{"title":"x"}"#, edits(&none, Some("FREQ=DAILY".into()), THU));
        assert_eq!((d.due.as_deref(), d.recurrence.as_deref()), (Some("2026-12-10"), Some("daily")));
        // A Saturday with «lunes a viernes» goes to the Monday, and keeps its time.
        let raw = r#"{"title":"x","dueDate":"2026-12-12T09:00"}"#;
        let d = after(raw, edits(&parse(raw).unwrap(), Preset::Weekdays.rrule(THU), THU));
        assert_eq!(d.due.as_deref(), Some("2026-12-14T09:00"));
        // Not repeating any more leaves the date alone.
        let d = after(raw, edits(&parse(raw).unwrap(), None, THU));
        assert_eq!((d.due.as_deref(), d.repeat_rule()), (Some("2026-12-12T09:00"), None));
    }

    #[test]
    fn one_weekday_alone_moves_the_date_so_that_the_rule_can_be_read_back() {
        let raw = r#"{"title":"x","dueDate":"2026-12-10"}"#;
        let mut r = default_custom(THU);
        r.interval = 2;
        r.weekdays = vec![1];
        let d = after(raw, custom_edits(&parse(raw).unwrap(), &r, THU));
        assert_eq!(d.due.as_deref(), Some("2026-12-15"));
        assert_eq!(Rep::of(d.repeat_rule().as_deref(), d.repeat_day(THU)), Rep::Custom(r));
    }
}
