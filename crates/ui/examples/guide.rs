//! Quill as a guide (`folio_ui::guide`), in a window like the installer's (780×480):
//! `cargo run -p folio-ui --example guide`.
//!
//! Every 2.5 s (or with Space) it goes to the next step: a line, a mode, a gesture and how far the work has
//! gone. Keys: T dark/light, M «Reducir movimiento», Space next step. `FOLIO_GUIDE_LIGHT=1` starts in the
//! light theme, `FOLIO_GUIDE_STILL=1` with less motion, `FOLIO_GUIDE_STEP=<n>` at step n without the timer.
//! (The lines are sample text: the real ones come from `folio-i18n`.)

use std::time::Duration;

use folio_ui::guide::Guide;
use folio_ui::mascot::{Gesture, Mode};
use folio_ui::prelude::*;
use folio_ui::{Appearance, Assets};
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, relative,
    size,
};

/// A line, a mode, a gesture and the progress.
const STEPS: &[(&str, Mode, Option<Gesture>, f32)] = &[
    ("", Mode::Sleeping, None, 0.),
    ("¡Hola! Soy Quill. Te ayudo a instalar Folio en un momento.", Mode::Idle, Some(Gesture::Hello), 0.),
    ("Copio los ficheros. Esto va rápido.", Mode::Writing, None, 0.3),
    ("Ahora preparo los motores de las reuniones…", Mode::Thinking, None, 0.7),
    ("Uy, Folio está abierto. Ciérralo y sigo.", Mode::Idle, Some(Gesture::Oops), 0.7),
    ("¡Listo! Sigo dentro de Folio para crear tu primera libreta.", Mode::Idle, Some(Gesture::Happy), 1.),
];

struct Demo {
    focus: FocusHandle,
    guide: Entity<Guide>,
    step: usize,
}

impl Demo {
    fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        self.step = step % STEPS.len();
        let (text, mode, gesture, p) = STEPS[self.step];
        self.guide.update(cx, |g, cx| {
            g.say(text, mode, gesture, cx);
            g.set_progress(p, cx);
            g.turn(cx);
        });
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "t" => {
                let next = if tokens(cx).appearance == Appearance::Dark { Appearance::Light } else { Appearance::Dark };
                folio_ui::set_appearance(cx, next);
            }
            "m" => {
                let on = !tokens(cx).reduce_motion;
                folio_ui::set_reduce_motion(cx, on);
            }
            "space" => self.go(self.step + 1, cx),
            _ => {}
        }
        cx.notify();
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (text, mode, _, p) = STEPS[self.step];
        let card = div()
            .size_full()
            .p(px(26.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().font_family(t.serif.clone()).text_size(px(24.)).text_color(t.text_strong).child(format!("Paso {}", self.step + 1)))
            .child(div().text_size(t.text_md).text_color(t.text_muted).line_height(relative(1.45)).child(format!("Modo {mode:?} · progreso {:.0} %", p * 100.)))
            .child(div().text_size(t.text_md).text_color(t.text).child(if text.is_empty() { "(sin bocadillo)" } else { text }))
            .child(div().flex_1())
            .child(div().flex().justify_end().child(Button::new("next", "Siguiente").variant(ButtonVariant::Primary)));
        let scene = self.guide.update(cx, |g, cx| g.compose(card, window, cx));
        let bar = div()
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(12.))
            .bg(t.bg_chrome)
            .border_b_1()
            .border_color(t.border_subtle)
            .text_size(t.text_meta)
            .text_color(t.text_muted)
            .child("Instalar Folio");
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_window)
            .font_family(t.sans.clone())
            .child(bar)
            .child(div().flex_1().relative().child(scene))
    }
}

fn main() {
    gpui_platform::application().with_assets(Assets).run(|cx: &mut App| {
        folio_ui::init(cx, Appearance::Dark);
        if std::env::var("FOLIO_GUIDE_LIGHT").is_ok() {
            folio_ui::set_appearance(cx, Appearance::Light);
        }
        if std::env::var("FOLIO_GUIDE_STILL").is_ok() {
            folio_ui::set_reduce_motion(cx, true);
        }
        let fixed: Option<usize> = std::env::var("FOLIO_GUIDE_STEP").ok().and_then(|v| v.parse().ok());
        let bounds = Bounds::centered(None, size(px(780.), px(480.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some("Folio guide".into()), ..Default::default() }),
                focus: true,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    let guide = cx.new(Guide::new);
                    let mut demo = Demo { focus, guide, step: 0 };
                    match fixed {
                        Some(n) => demo.go(n, cx),
                        None => {
                            cx.spawn(async move |this, cx| loop {
                                cx.background_executor().timer(Duration::from_millis(2500)).await;
                                if this.update(cx, |d, cx| d.go(d.step + 1, cx)).is_err() {
                                    break;
                                }
                            })
                            .detach();
                        }
                    }
                    demo
                })
            },
        );
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
