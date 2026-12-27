//! The words of the head of Home: the date, the greeting and one sentence that says what today holds,
//! with its figures as links. The sentence is a pure function of the day's counts, so every form of it
//! is unit-tested. What lies under them is `home_header.rs`.

use std::rc::Rc;

use folio_ui::hero::text_reach;
use folio_ui::{Tokens, tokens};
use gpui::{App, BoxShadow, ClickEvent, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, point, prelude::*, px, relative};

use crate::clock::{Clock, DAY_MS, greeting, long_date};

pub use folio_interop::home::{DayCounts, Piece, Target, sentence};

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

    #[test]
    fn the_hour_carries_its_minutes_and_the_offset() {
        let c = Clock { now_ms: 10 * DAY_MS + 8 * 3_600_000 + 30 * 60_000, offset_ms: 3_600_000 };
        assert!((hour_of(&c) - 9.5).abs() < 1e-3);
    }
}
