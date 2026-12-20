//! The pieces of the card, as the mockup draws them (`crates/ui/mockup/instalador/index.html`: `.chip`, `h1`, `h2`,
//! `.lead`, `.facts`, `.foot`, `.fld`, `.tg`, `.callout`, `.pct`, `.bar`, `.steps`, `.big-ok`, `.det`). Colours and
//! fonts come from the tokens.

use std::time::Duration;

use folio_ui::motion::{anim, pop_in};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, Div, FontWeight, Hsla, SharedString, div,
    linear_color_stop, linear_gradient, px, relative,
};

pub fn chip(t: &Tokens, icon: IconName, text: impl Into<SharedString>, accent: bool) -> Div {
    div()
        .flex_none()
        .self_start()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(9.))
        .py(px(3.))
        .mb(px(14.))
        .rounded_full()
        .bg(if accent { t.accent_soft } else { t.chip })
        .text_color(if accent {
            t.text_strong
        } else {
            t.text_secondary
        })
        .text_size(t.text_caption)
        .font_weight(FontWeight::SEMIBOLD)
        .child(Icon::new(icon).size(px(13.)).color(if accent {
            t.accent
        } else {
            t.text_secondary
        }))
        .child(text.into())
}

/// `h1` (30 px) or `h2` (26 px), in the title font.
pub fn title(t: &Tokens, text: impl Into<SharedString>, big: bool) -> Div {
    div()
        .font_family(t.serif.clone())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(if big { 30. } else { 26. }))
        .line_height(relative(if big { 1.1 } else { 1.15 }))
        .text_color(t.text_strong)
        .mb(px(if big { 10. } else { 8. }))
        .child(text.into())
}

pub fn lead(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div()
        .max_w(px(350.))
        .mb(px(16.))
        .text_size(px(14.))
        .line_height(relative(1.45))
        .text_color(t.text_secondary)
        .child(text.into())
}

pub fn fact(t: &Tokens, icon: IconName, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(t.text_sm)
        .text_color(t.text_secondary)
        .child(Icon::new(icon).size(px(16.)).color(t.accent))
        .child(text.into())
}

pub fn grow() -> Div {
    div().flex_1().min_h(px(8.))
}

/// The row at the bottom: a small text that takes the room left, then the buttons.
pub fn foot(t: &Tokens, small: impl IntoElement, buttons: Vec<AnyElement>) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(t.text_xs)
                .text_color(t.text_muted)
                .line_height(relative(1.4))
                .child(small),
        )
        .children(buttons)
}

pub fn label(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div()
        .mt(px(8.))
        .mb(px(7.))
        .text_size(t.text_meta)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text_secondary)
        .child(text.into())
}

pub fn hint(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div()
        .mb(px(16.))
        .text_size(t.text_xs)
        .text_color(t.text_muted)
        .child(text.into())
}

/// The folder field: icon, path (cut at the start when long), and a button.
pub fn field(t: &Tokens, path: impl Into<SharedString>, button: AnyElement) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(38.))
        .pl(px(11.))
        .pr(px(5.))
        .mb(px(6.))
        .rounded(px(10.))
        .border(px(1.5))
        .border_color(t.border_strong)
        .bg(t.bg_content)
        .child(
            Icon::new(IconName::Folder)
                .size(px(16.))
                .color(t.text_secondary),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_start()
                .text_size(t.text_sm)
                .text_color(t.text_strong)
                .child(path.into()),
        )
        .child(button)
}

/// `.callout`: a soft box in the accent (or the danger colour).
pub fn callout(t: &Tokens, icon: IconName, bad: bool, body: impl IntoElement) -> Div {
    let (bg, border, ink) = if bad {
        (t.danger_soft, t.danger_border, t.danger)
    } else {
        (t.accent_soft, t.accent_border, t.accent)
    };
    div()
        .flex_none()
        .flex()
        .gap(px(11.))
        .px(px(13.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(t.text_sm)
        .line_height(relative(1.45))
        .text_color(t.text)
        .child(
            div()
                .pt(px(1.))
                .flex_none()
                .child(Icon::new(icon).size(px(16.)).color(ink)),
        )
        .child(div().flex_1().min_w_0().child(body))
}

/// The big round mark of «Listo» (a tick that pops in) or of «Error» (a cross).
pub fn big_mark(t: &Tokens, ok: bool, id: &'static str) -> impl IntoElement {
    let (bg, fg, icon) = if ok {
        (t.accent, t.on_accent, IconName::Check)
    } else {
        (t.danger, gpui::white(), IconName::X)
    };
    let mark = div()
        .flex_none()
        .size(px(62.))
        .mb(px(16.))
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(px(30.)).color(fg));
    pop_in(mark, id, t)
}

/// The big percentage.
pub fn pct(t: &Tokens, p: f32) -> Div {
    div()
        .mt(px(6.))
        .mb(px(12.))
        .font_family(t.serif.clone())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(44.))
        .line_height(relative(1.))
        .text_color(t.text_strong)
        .child(format!("{} %", (p.clamp(0., 1.) * 100.).round() as u32))
}

/// The progress bar, with a light that runs along it (not with «Reducir movimiento»).
pub fn bar(t: &Tokens, p: f32) -> Div {
    let fill = div()
        .absolute()
        .top_0()
        .left_0()
        .bottom_0()
        .w(relative(p.clamp(0., 1.)))
        .rounded(px(9.))
        .bg(t.accent)
        .overflow_hidden();
    let fill = if t.reduce_motion {
        fill
    } else {
        let half = |from: f32, to: f32| {
            div().w(px(60.)).h_full().bg(linear_gradient(
                90.,
                linear_color_stop(gpui::white().opacity(from), 0.),
                linear_color_stop(gpui::white().opacity(to), 1.),
            ))
        };
        let shine = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(120.))
            .flex()
            .child(half(0., 0.33))
            .child(half(0.33, 0.))
            .with_animation(
                "shine",
                Animation::new(Duration::from_millis(1400)).repeat(),
                |d, v| d.left(px(-120. + 520. * v)),
            );
        fill.child(shine)
    };
    div()
        .flex_none()
        .relative()
        .h(px(7.))
        .mb(px(18.))
        .rounded(px(9.))
        .bg(t.chip)
        .overflow_hidden()
        .child(fill)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Waiting,
    Now,
    Done,
}

/// One line of `.steps`: its dot (empty, turning, ticked), the text, and a note at the right.
pub fn step(
    t: &Tokens,
    i: usize,
    state: StepState,
    text: impl Into<SharedString>,
    note: Option<String>,
) -> Div {
    let dot = div()
        .flex_none()
        .size(px(16.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center();
    let dot: AnyElement = match state {
        StepState::Waiting => dot
            .border(px(1.5))
            .border_color(t.border_strong)
            .into_any_element(),
        StepState::Now => div()
            .flex_none()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::LoaderCircle)
                    .size(px(16.))
                    .color(t.accent)
                    .spin(!t.reduce_motion),
            )
            .into_any_element(),
        StepState::Done => pop_in(
            dot.bg(t.accent)
                .child(Icon::new(IconName::Check).size(px(10.)).color(t.on_accent)),
            ("step-ok", i),
            t,
        )
        .into_any_element(),
    };
    let color = match state {
        StepState::Waiting => t.text_faint,
        StepState::Now => t.text_strong,
        StepState::Done => t.text_secondary,
    };
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(t.text_sm)
        .text_color(color)
        .child(dot)
        .child(text.into())
        .child(div().flex_1())
        .children(note.map(|n| div().text_color(t.text_muted).child(n)))
}

/// The folded technical details of an error (monospace, in English).
pub fn details(t: &Tokens, text: impl Into<SharedString>) -> impl IntoElement {
    let body = div()
        .flex_none()
        .mt(px(12.))
        .max_h(px(96.))
        .overflow_hidden()
        .px(px(11.))
        .py(px(9.))
        .rounded(px(9.))
        .bg(t.bg_content)
        .border_1()
        .border_color(t.border_subtle)
        .font_family(t.mono.clone())
        .text_size(px(11.5))
        .line_height(relative(1.5))
        .text_color(t.text_muted)
        .child(text.into());
    body.with_animation("details", anim(t, t.motion_slow, t.ease_out), |d, v| {
        d.opacity(v)
    })
}

/// A link inside a line of text.
pub fn link_color(t: &Tokens) -> Hsla {
    mix(t.accent, t.text_strong, 0.25)
}
