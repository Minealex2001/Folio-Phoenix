//! Component gallery: `./x.ps1 run -p folio-ui --example gallery`.
//! Keys: T toggles dark/light, F toggles serif/sans titles, A cycles the accent, M toggles reduced motion.

use folio_ui::motion::{self, Edge, Presence};
use folio_ui::prelude::*;
use folio_ui::{Appearance, Assets, TitleFont};
use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};

struct Gallery {
    focus: FocusHandle,
    accent: usize,
    /// Replay counters for the motion demos: fade, slide, pop.
    replay: [usize; 3],
    /// Presence demo (enter and leave).
    presence: Presence,
    /// Value-transition demo.
    high: bool,
}

const ACCENTS: [u32; 4] = [0xa9c06a, 0xd9a066, 0x8fb6d9, 0xb9a5e6];

impl Gallery {
    fn key(&mut self, ev: &KeyDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "t" => {
                let next = match tokens(cx).appearance {
                    Appearance::Dark => Appearance::Light,
                    Appearance::Light => Appearance::Dark,
                };
                folio_ui::set_appearance(cx, next);
                self.accent = 0;
            }
            "f" => {
                let t = cx.global_mut::<Tokens>();
                t.title_font = if t.title_font == TitleFont::Serif { TitleFont::Sans } else { TitleFont::Serif };
                cx.refresh_windows();
            }
            "a" => {
                self.accent = (self.accent + 1) % ACCENTS.len();
                cx.global_mut::<Tokens>().set_accent(rgb(ACCENTS[self.accent]).into());
                cx.refresh_windows();
            }
            "m" => {
                let on = !tokens(cx).reduce_motion;
                folio_ui::set_reduce_motion(cx, on);
            }
            _ => {}
        }
        cx.notify();
    }
}

impl Gallery {
    /// The "Movimiento" section: each helper with a replay button.
    fn motion_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let stage = |label: &str, body: AnyElement, button: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .w(px(220.))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(label.to_string()))
                .child(div().h(px(64.)).flex().items_center().child(body))
                .child(button)
                .into_any_element()
        };
        let card = |label: &str| {
            div()
                .px(t.space_3)
                .py(t.space_2)
                .rounded(t.radius_md)
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .text_size(t.text_sm)
                .child(label.to_string())
        };
        let replay_btn = |ix: usize, cx: &mut Context<Self>| {
            Button::new(("replay", ix), "Repetir")
                .sm()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.replay[ix] += 1;
                    cx.notify();
                }))
                .into_any_element()
        };
        let fade = motion::fade_in(card("fade_in"), motion::replay_id("m-fade", self.replay[0]), &t).into_any_element();
        let slide = motion::slide_in(
            card("slide_in (desde abajo, 8 px)"),
            motion::replay_id("m-slide", self.replay[1]),
            &t,
            Edge::Bottom,
            px(8.),
            t.motion_slow,
        )
        .into_any_element();
        let pop = motion::pop_in(card("pop_in (menús, diálogos)"), motion::replay_id("m-pop", self.replay[2]), &t)
            .into_any_element();
        let pulse = motion::pulse(
            div().size(t.space_4).rounded(t.radius_full).bg(t.danger),
            "m-pulse",
            &t,
            0.4,
        )
        .into_any_element();
        let spinner = Icon::new(IconName::LoaderCircle).size(t.icon_xl).color(t.info).spin(true).into_any_element();
        let high = self.high;
        let tween = div()
            .w_full()
            .child(ProgressBar::new(if high { 0.9 } else { 0.15 }).animated("m-progress"))
            .into_any_element();
        let tween_btn = Button::new("m-tween", "Cambiar valor")
            .sm()
            .on_click(cx.listener(|this, _, _, cx| {
                this.high = !this.high;
                cx.notify();
            }))
            .into_any_element();
        let this = cx.entity();
        let sw = Switch::new("m-switch", high)
            .label("Interruptor")
            .on_change(move |v, _, cx| {
                this.update(cx, |g, cx| {
                    g.high = v;
                    cx.notify();
                })
            })
            .into_any_element();
        let presence = if let Some(el) = motion::present(
            &self.presence,
            card("Presence: entra y sale"),
            "m-presence",
            &t,
            Edge::Bottom,
            px(8.),
            cx,
        ) {
            el
        } else {
            div().h(px(32.)).into_any_element()
        };
        let presence_btn = Button::new("m-presence-btn", "Mostrar / ocultar")
            .sm()
            .on_click(cx.listener(|this, _, _, cx| {
                let hold = tokens(cx).motion_base;
                this.presence.toggle(hold, cx);
            }))
            .into_any_element();
        div()
            .flex()
            .flex_wrap()
            .gap(t.space_8)
            .child(stage("Fade", fade, replay_btn(0, cx)))
            .child(stage("Slide", slide, replay_btn(1, cx)))
            .child(stage("Pop", pop, replay_btn(2, cx)))
            .child(stage("Pulso (bucle)", pulse, div().into_any_element()))
            .child(stage("Spinner (bucle)", spinner, div().into_any_element()))
            .child(stage("Transición de valor (muelle)", tween, tween_btn))
            .child(stage("Casilla / interruptor (muelle con rebote)", sw, div().into_any_element()))
            .child(stage("Presencia (salida animada)", presence, presence_btn))
            .into_any_element()
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let sections: Vec<(&str, gpui::AnyElement)> = vec![
            ("Movimiento", self.motion_section(cx)),
            ("Primitivos", folio_ui::primitives::gallery(window, cx)),
            ("Navegación", folio_ui::navigation::gallery(window, cx)),
            ("Superficies", folio_ui::surfaces::gallery(window, cx)),
            ("Paneles y capas", folio_ui::overlays::gallery(window, cx)),
            ("Datos y multimedia", folio_ui::data::gallery(window, cx)),
            ("Paisaje", folio_ui::hero::gallery(window, cx)),
            ("Formularios y ajustes", folio_ui::forms::gallery(window, cx)),
        ];
        // FOLIO_GALLERY_ONLY=<part of a section name>: show only that section (for screenshots).
        let only = std::env::var("FOLIO_GALLERY_ONLY").ok().map(|s| s.to_lowercase());
        let sections: Vec<(&str, gpui::AnyElement)> = sections
            .into_iter()
            .filter(|(n, _)| only.as_ref().is_none_or(|o| n.to_lowercase().contains(o.as_str())))
            .collect();
        div()
            .id("gallery")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .overflow_y_scroll()
            .bg(t.bg_content)
            .text_color(t.text)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .p(t.space_8)
            .flex()
            .flex_col()
            .gap(t.space_8)
            .child(
                div()
                    .text_color(t.text_faint)
                    .text_size(t.text_xs)
                    .child("T: claro/oscuro · F: título serif/sans · A: color de acento · M: reducir movimiento"),
            )
            .children(sections.into_iter().map(|(name, el)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_4)
                    .child(
                        div()
                            .font_family(t.title_family())
                            .text_size(t.text_h2)
                            .text_color(t.text_strong)
                            .child(name.to_string()),
                    )
                    .child(el)
            }))
    }
}

fn main() {
    gpui_platform::application().with_assets(Assets).run(|cx: &mut App| {
        folio_ui::init(cx, Appearance::Dark);
        let dim = |name: &str, default: f32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
        // FOLIO_GALLERY_W / FOLIO_GALLERY_H: window size, FOLIO_GALLERY_LIGHT=1: light theme.
        if std::env::var("FOLIO_GALLERY_LIGHT").is_ok() {
            folio_ui::set_appearance(cx, Appearance::Light);
        }
        let bounds = Bounds::centered(None, size(px(dim("FOLIO_GALLERY_W", 1280.)), px(dim("FOLIO_GALLERY_H", 860.))), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some("Folio UI".into()), ..Default::default() }),
                focus: true,
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    Gallery { focus, accent: 0, replay: [0; 3], presence: Presence::new(true), high: false }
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
