//! The words of the head of Home: the date, the greeting and one sentence that says what today holds,
//! with its figures as links. The sentence is a pure function of the day's counts, so every form of it
//! is unit-tested. What lies under them is `home_header.rs`.

use std::rc::Rc;

use folio_ui::hero::text_reach;
use folio_ui::{Tokens, tokens};
use gpui::{App, BoxShadow, ClickEvent, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, point, prelude::*, px, relative};

use crate::clock::{Clock, DAY_MS, greeting, long_date};

/// What is left of today, for the sentence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DayCounts {
    /// Open tasks due today or overdue.
    pub tasks: usize,
    /// There may be more than `tasks`: the loader stopped at its limit.
    pub tasks_more: bool,
    /// Events of today that are not over yet.
    pub events: usize,
    pub events_more: bool,
    /// Tasks completed while Home is on screen.
    pub done: usize,
    /// Events of today already over.
    pub past: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Tasks,
    Events,
}

/// A piece of the sentence: words, or a link followed by its punctuation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(&'static str),
    Link { label: String, tail: &'static str, target: Target },
}

fn amount(n: usize, more: bool, tasks: bool) -> String {
    match (n, more) {
        // At least `n`, so «más de n-1» is always true.
        (_, true) if n > 1 => {
            let count = n - 1;
            if tasks { folio_i18n::tr!("shell-home-more-tasks", count = count) } else { folio_i18n::tr!("shell-home-more-events", count = count) }
        }
        _ => {
            if tasks { folio_i18n::tr!("shell-home-tasks", count = n) } else { folio_i18n::tr!("shell-home-events", count = n) }
        }
    }
}

/// «Hoy tienes 3 tareas y 2 eventos.» and its other forms.
pub fn sentence(c: DayCounts) -> Vec<Piece> {
    let tasks = |tail| Piece::Link { label: amount(c.tasks, c.tasks_more, true), tail, target: Target::Tasks };
    let events = |tail| Piece::Link { label: amount(c.events, c.events_more, false), tail, target: Target::Events };
    let started = c.done + c.past > 0;
    match (c.tasks, c.events) {
        (0, 0) if c.done > 0 => vec![Piece::Text(folio_i18n::tr_static!("shell-home-all-done"))],
        (0, 0) if c.past > 0 => vec![Piece::Text(folio_i18n::tr_static!("shell-home-nothing-left"))],
        (0, 0) => vec![Piece::Text(folio_i18n::tr_static!("shell-home-nothing-today"))],
        (0, e) if c.done > 0 => {
            vec![Piece::Text(if e == 1 { folio_i18n::tr_static!("shell-home-all-done-one-left") } else { folio_i18n::tr_static!("shell-home-all-done-more-left") }), events(".")]
        }
        (t, e) => {
            let lead = match (started, t + e) {
                (false, _) => folio_i18n::tr_static!("shell-home-lead-fresh"),
                (true, 1) => folio_i18n::tr_static!("shell-home-lead-one-left"),
                (true, _) => folio_i18n::tr_static!("shell-home-lead-more-left"),
            };
            match (t, e) {
                (_, 0) => vec![Piece::Text(lead), tasks(".")],
                (0, _) => vec![Piece::Text(lead), events(".")],
                _ => vec![Piece::Text(lead), tasks(""), Piece::Text(folio_i18n::tr_static!("shell-home-and")), events(".")],
            }
        }
    }
}

/// Local hour with its fraction, 0..24.
pub fn hour_of(clock: &Clock) -> f32 {
    ((clock.now_ms + clock.offset_ms).rem_euclid(DAY_MS) as f64 / 3_600_000.) as f32
}

/// Make an element reachable with Tab, with the same ring as the controls of `folio-ui`.
pub fn tabbable<E: StatefulInteractiveElement + Styled>(el: E, t: &Tokens) -> E {
    let ring = vec![BoxShadow {
        color: t.focus_ring,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: t.focus_ring_width,
        inset: false,
    }];
    el.focusable().tab_stop(true).focus_visible(move |s| s.shadow(ring))
}

type OnLink = Rc<dyn Fn(Target, &ClickEvent, &mut Window, &mut App)>;

/// The words over the landscape.
#[derive(IntoElement)]
pub struct HomeWords {
    clock: Clock,
    /// `None` while the notebook is being read: the line keeps its place, empty.
    counts: Option<DayCounts>,
    on_link: OnLink,
}

impl HomeWords {
    pub fn new(clock: Clock, counts: Option<DayCounts>, on_link: impl Fn(Target, &ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        Self { clock, counts, on_link: Rc::new(on_link) }
    }
}

impl RenderOnce for HomeWords {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let mut line = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(t.space_1)
            .min_h(t.space_6)
            .text_size(t.text_xl)
            .text_color(t.text);
        for (i, p) in self.counts.map(sentence).unwrap_or_default().into_iter().enumerate() {
            line = line.child(match p {
                Piece::Text(s) => div().child(s).into_any_element(),
                Piece::Link { label, tail, target } => {
                    let on = self.on_link.clone();
                    let link = div()
                        .id(SharedString::from(format!("home-line-{i}")))
                        .rounded(t.radius_xs)
                        .cursor_pointer()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_strong)
                        .underline()
                        .text_decoration_color(t.accent)
                        .hover(|s| s.text_color(t.accent_text))
                        .on_click(move |ev, window, cx| on(target, ev, window, cx))
                        .child(label);
                    div().flex().items_baseline().child(tabbable(link, &t)).child(tail).into_any_element()
                }
            });
        }
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(t.space_1)
            // (the veil of a picture and the stars count on the text ending here)
            .max_w(text_reach())
            .pl(t.space_8)
            .pt(t.space_6)
            .child(div().text_size(t.text_lg).text_color(t.text).child(long_date(self.clock.today())))
            .child(
                div()
                    .font_family(t.title_family())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(t.text_title)
                    .line_height(relative(t.line_tight))
                    .text_color(t.text_strong)
                    .child(greeting(self.clock.hour())),
            )
            .child(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(c: DayCounts) -> String {
        sentence(c)
            .into_iter()
            .map(|p| match p {
                Piece::Text(s) => s.to_string(),
                Piece::Link { label, tail, .. } => format!("{label}{tail}"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn day(tasks: usize, events: usize) -> DayCounts {
        DayCounts { tasks, events, ..Default::default() }
    }

    #[test]
    fn a_fresh_day() {
        assert_eq!(said(day(3, 2)), "Hoy tienes 3 tareas y 2 eventos.");
        assert_eq!(said(day(1, 1)), "Hoy tienes 1 tarea y 1 evento.");
        assert_eq!(said(day(1, 0)), "Hoy tienes 1 tarea.");
        assert_eq!(said(day(0, 1)), "Hoy tienes 1 evento.");
        assert_eq!(said(day(0, 4)), "Hoy tienes 4 eventos.");
        assert_eq!(said(day(0, 0)), "No tienes nada para hoy.");
    }

    #[test]
    fn a_day_already_under_way() {
        assert_eq!(said(DayCounts { past: 1, ..day(2, 1) }), "Hoy te quedan 2 tareas y 1 evento.");
        assert_eq!(said(DayCounts { past: 1, ..day(1, 1) }), "Hoy te quedan 1 tarea y 1 evento.");
        assert_eq!(said(DayCounts { past: 1, ..day(0, 1) }), "Hoy te queda 1 evento.");
        assert_eq!(said(DayCounts { past: 2, ..day(0, 0) }), "No te queda nada para hoy.");
        assert_eq!(said(DayCounts { done: 1, ..day(0, 0) }), "Todas las tareas de hoy, hechas.");
        assert_eq!(said(DayCounts { done: 2, ..day(0, 1) }), "Todas las tareas de hoy, hechas. Te queda 1 evento.");
        assert_eq!(said(DayCounts { done: 2, ..day(0, 2) }), "Todas las tareas de hoy, hechas. Te quedan 2 eventos.");
    }

    #[test]
    fn a_list_cut_by_the_loader_does_not_claim_an_exact_figure() {
        assert_eq!(said(DayCounts { tasks_more: true, ..day(6, 2) }), "Hoy tienes más de 5 tareas y 2 eventos.");
    }

    #[test]
    fn links_go_to_their_screen() {
        let targets: Vec<Target> = sentence(day(2, 2)).into_iter().filter_map(|p| if let Piece::Link { target, .. } = p { Some(target) } else { None }).collect();
        assert_eq!(targets, [Target::Tasks, Target::Events]);
    }

    #[test]
    fn the_hour_carries_its_minutes_and_the_offset() {
        let c = Clock { now_ms: 10 * DAY_MS + 8 * 3_600_000 + 30 * 60_000, offset_ms: 3_600_000 };
        assert!((hour_of(&c) - 9.5).abs() < 1e-3);
    }
}
