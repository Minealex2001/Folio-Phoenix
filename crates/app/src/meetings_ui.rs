//! Small drawing helpers shared by the Meetings screens: speaker chips, the "who spoke" fingerprint,
//! level meters, minute links, highlighted snippets and the cards of the states frame.
//! Colours and sizes come from the design tokens only.

use folio_ui::primitives::{Button, Tone, Tooltip};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::prelude::*;
use gpui::AnimationExt as _;
use gpui::{AnyElement, ClickEvent, ElementId, Hsla, SharedString, Window, div, px};

use crate::engine::EngineError;
use crate::meeting::find_all;

/// Colour of a speaker: "Tú" (the microphone) is green, the others cycle through the other tones.
pub fn speaker_color(t: &Tokens, name: &str, order: usize) -> Hsla {
    if name == "Tú" {
        return t.success;
    }
    [t.info, t.violet, t.warning, t.accent, t.danger][order % 5]
}

/// Colours of `speakers` in order, with "Tú" fixed and the rest numbered among themselves.
pub fn speaker_colors(t: &Tokens, speakers: &[String]) -> Vec<Hsla> {
    let mut n = 0;
    speakers
        .iter()
        .map(|s| {
            if s == "Tú" {
                t.success
            } else {
                n += 1;
                speaker_color(t, s, n - 1)
            }
        })
        .collect()
}

/// A rounded tag with a dot: the speaker's name.
pub fn speaker_chip(t: &Tokens, name: &str, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(t.space_1_5)
        .px(t.space_2)
        .py(px(1.))
        .rounded(t.radius_full)
        .bg(mix(color, t.bg_content, 0.18))
        .text_color(mix(color, t.text_strong, 0.7))
        .text_size(t.text_xs)
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(div().size(px(6.)).rounded_full().bg(color))
        .child(SharedString::from(name.to_string()))
}

/// The conversation fingerprint: a row of thin bars, each coloured by who spoke there.
pub fn fingerprint_row(t: &Tokens, bins: &[Option<usize>], colors: &[Hsla], height: gpui::Pixels) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .h(height)
        .children(bins.iter().enumerate().map(|(i, b)| {
            // A fixed pseudo-random height per bin: the shape is stable between frames.
            let k = ((i * 37 + 11) % 7) as f32 / 7.;
            let (h, c) = match b {
                Some(s) => (height * (0.35 + 0.65 * k), colors.get(*s).copied().unwrap_or(t.text_faint)),
                None => (px(2.), t.border),
            };
            div().w(px(3.)).h(h).rounded(px(1.5)).bg(c)
        }))
        .into_any_element()
}

/// A level meter of `n` small bars lit up to `level` (0..=1), in the danger tone while recording.
pub fn level_bars(t: &Tokens, level: f32, n: usize, tone: Tone, height: gpui::Pixels) -> AnyElement {
    let on = match tone {
        Tone::Danger => t.danger,
        Tone::Warning => t.warning,
        _ => t.accent,
    };
    let lit = (level.clamp(0., 1.) * n as f32).round() as usize;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(1.5))
        .h(height)
        .children((0..n).map(|i| {
            let wave = 0.55 + 0.45 * (((i * 5 + 3) % 7) as f32 / 7.);
            let (c, h) = if i < lit { (on, height * wave) } else { (t.border_strong, height * 0.4) };
            div().w(px(2.5)).h(h).rounded(px(1.)).bg(c)
        }))
        .into_any_element()
}

/// Icon and tooltip of a track's mute toggle: `mic` = the microphone, else the system output.
pub fn mute_icon(mic: bool, muted: bool) -> IconName {
    match (mic, muted) {
        (true, false) => IconName::Mic,
        (true, true) => IconName::MicOff,
        (false, false) => IconName::Volume2,
        (false, true) => IconName::VolumeX,
    }
}

pub fn mute_tooltip(mic: bool, muted: bool) -> &'static str {
    match (mic, muted) {
        (true, false) => "Silenciar el micrófono",
        (true, true) => "Activar el micrófono",
        (false, false) => "Silenciar el audio del sistema",
        (false, true) => "Activar el audio del sistema",
    }
}

/// A recorded track while recording: its mute toggle with its own meter. Muted, the icon is crossed out,
/// the pill turns warning-coloured and says «Silenciado» instead of moving bars. `compact` drops the
/// word (tight places: the floating window). The caller adds the click and the tooltip.
pub fn track_toggle(t: &Tokens, id: impl Into<ElementId>, mic: bool, level: f32, muted: bool, disabled: bool, compact: bool) -> gpui::Stateful<gpui::Div> {
    let id: ElementId = id.into();
    let still = t.reduce_motion;
    let icon_color = if muted { t.warning } else { t.text_secondary };
    // the icon pops when the state changes (the id carries the state, so the animation runs again)
    let icon = div().flex_none().child(Icon::new(mute_icon(mic, muted)).size(t.icon_sm).color(icon_color)).with_animation(
        SharedString::from(format!("mute-icon-{id}-{muted}")),
        gpui::Animation::new(t.motion_fast).with_easing(gpui::ease_out_quint()),
        move |d, v| if still { d } else { d.opacity(0.4 + 0.6 * v) },
    );
    let meter: AnyElement = if muted {
        if compact {
            div().into_any_element()
        } else {
            div().flex_none().text_size(t.text_xs).text_color(t.warning).child("Silenciado").into_any_element()
        }
    } else {
        level_bars(t, level, if compact { 6 } else { 10 }, Tone::Danger, px(14.))
    };
    let (bg, border) = if muted { (t.warning_soft, t.warning_border) } else { (gpui::transparent_black(), t.border) };
    let hover = if muted { t.warning_soft } else { t.surface_hover };
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .h(t.control_sm)
        .px(t.space_2)
        .rounded(t.radius_full)
        .border_1()
        .border_color(border)
        .bg(bg)
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
        .tooltip(Tooltip::text(mute_tooltip(mic, muted)))
        .child(icon)
        .child(meter)
}

/// «En pausa»: the recording is paused (nothing is being recorded). Fades in.
pub fn paused_badge(t: &Tokens) -> AnyElement {
    let still = t.reduce_motion;
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .px(t.space_2)
        .py(px(1.))
        .rounded(t.radius_full)
        .bg(t.warning_soft)
        .text_size(t.text_xs)
        .text_color(t.warning)
        .child(Icon::new(IconName::Pause).size(t.icon_xs).color(t.warning))
        .child("En pausa")
        .with_animation("paused-badge", gpui::Animation::new(t.motion_base).with_easing(gpui::ease_out_quint()), move |d, v| if still { d } else { d.opacity(v) })
        .into_any_element()
}

/// A click handler for the shared pieces below.
pub type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static>;

/// Words of a warning about the recording: its text and the label of its action, if it has one.
pub fn alert_words(a: crate::meeting_live::Alert) -> (IconName, &'static str, Option<&'static str>) {
    use crate::meeting_live::Alert;
    match a {
        Alert::TalkingMuted => (IconName::MicOff, "Estás hablando con el micrófono silenciado: no se graba.", Some("Activar micrófono")),
        Alert::NoSystemAudio => (IconName::VolumeX, "No llega sonido del equipo desde hace 30 s. ¿La llamada suena por otro dispositivo?", None),
        Alert::DiskLow => (IconName::TriangleAlert, "El disco está casi lleno. Libera espacio o detén la grabación; lo grabado está a salvo.", None),
        Alert::Long => (IconName::Clock, "Llevas más de 2 horas grabando. Si la reunión ya terminó, pulsa Detener.", None),
    }
}

/// A warning about the recording (talking muted, no system audio): text, its action and a close button.
/// `compact` stacks the buttons under the text (the floating window).
pub fn live_alert(t: &Tokens, prefix: &str, a: crate::meeting_live::Alert, compact: bool, on_action: Option<Click>, on_dismiss: Click) -> AnyElement {
    let (icon, text, action) = alert_words(a);
    let still = t.reduce_motion;
    let action = action.zip(on_action).map(|(label, f)| {
        folio_ui::primitives::Button::new(SharedString::from(format!("{prefix}-act")), label).sm().icon(IconName::Mic).on_click(f)
    });
    let close = folio_ui::primitives::IconButton::new(SharedString::from(format!("{prefix}-close")), IconName::X).sm().tooltip("Cerrar").on_click(on_dismiss);
    let body = div().flex_1().min_w_0().text_size(t.text_sm).text_color(t.text).child(text);
    let row = div()
        .id(SharedString::from(format!("{prefix}-{a:?}")))
        .w_full()
        .flex()
        .gap(t.space_2)
        .px(t.space_3)
        .py(t.space_2)
        .rounded(t.radius_md)
        .border_1()
        .border_color(t.warning_border)
        .bg(t.warning_soft)
        .child(div().flex_none().pt(px(2.)).child(Icon::new(icon).size(t.icon_sm).color(t.warning)));
    let row = if compact {
        row.items_start().child(div().flex_1().min_w_0().flex().flex_col().gap(t.space_1_5).child(body).children(action.map(|b| div().child(b)))).child(close)
    } else {
        row.items_center().child(body).children(action).child(close)
    };
    row.with_animation(SharedString::from(format!("{prefix}-in-{a:?}")), gpui::Animation::new(t.motion_base).with_easing(gpui::ease_out_quint()), move |d, v| if still { d } else { d.opacity(v).mt(px(-6. * (1. - v))) })
        .into_any_element()
}

/// The types of a bookmark as small chips, `current` lit. `on_pick` makes each chip's click.
pub fn bookmark_kind_chips(
    t: &Tokens,
    prefix: &str,
    current: crate::meeting::BookmarkType,
    on_pick: impl Fn(crate::meeting::BookmarkType) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(t.space_1).children(crate::meeting::BookmarkType::ALL.into_iter().map(|k| {
        let on = k == current;
        let hover = if on { t.accent_soft } else { t.surface_hover };
        div()
            .id(SharedString::from(format!("{prefix}-{}", k.stored())))
            .flex_none()
            .h(px(22.))
            .px(t.space_2)
            .flex()
            .items_center()
            .rounded(t.radius_full)
            .border_1()
            .border_color(if on { t.accent_border } else { t.border })
            .bg(if on { t.accent_soft } else { gpui::transparent_black() })
            .text_size(t.text_xs)
            .text_color(if on { t.accent_text } else { t.text_secondary })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(on_pick(k))
            .child(k.label())
    }))
}

/// `mm:ss` in the mono font: a clickable minute link when `on_click` is given.
pub fn minute_link(
    t: &Tokens,
    id: impl Into<ElementId>,
    ms: i64,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static>>,
) -> AnyElement {
    let label = SharedString::from(crate::meeting::clock(ms));
    let base = div()
        .id(id)
        .flex_none()
        .px(px(5.))
        .rounded(t.radius_xs)
        .font_family(t.mono.clone())
        .text_size(t.text_caption)
        .text_color(t.accent_text)
        .child(label);
    match on_click {
        Some(f) => {
            let hover = t.accent_soft;
            base.cursor_pointer().hover(move |s| s.bg(hover)).on_click(move |e, w, cx| f(e, w, cx)).into_any_element()
        }
        None => base.text_color(t.text_faint).into_any_element(),
    }
}

/// `text` with the hits of `query` marked, cut to about `max` characters around the first hit.
pub fn highlighted(t: &Tokens, text: &str, query: &str, max: usize) -> AnyElement {
    let hits = find_all(text, query);
    let (from, to) = match hits.first() {
        Some(h) if text.chars().count() > max => {
            let before = text[..h.start].chars().count();
            let start_c = before.saturating_sub(max / 4);
            let s = text.char_indices().nth(start_c).map_or(0, |c| c.0);
            let e = text.char_indices().nth(start_c + max).map_or(text.len(), |c| c.0);
            (s, e)
        }
        _ => (0, text.len().min(text.char_indices().nth(max).map_or(text.len(), |c| c.0))),
    };
    let mut row = div().flex().flex_wrap().items_baseline();
    if from > 0 {
        row = row.child("… ");
    }
    let mut at = from;
    for h in hits.iter().filter(|h| h.start >= from && h.end <= to) {
        if h.start > at {
            row = row.child(SharedString::from(text[at..h.start].to_string()));
        }
        row = row.child(
            div()
                .bg(t.accent_highlight)
                .text_color(t.text_strong)
                .rounded(px(2.))
                .child(SharedString::from(text[h.clone()].to_string())),
        );
        at = h.end;
    }
    if at < to {
        row = row.child(SharedString::from(text[at..to].to_string()));
    }
    if to < text.len() {
        row = row.child(" …");
    }
    row.into_any_element()
}

/// What a problem says and offers, as the states frame writes it.
pub struct ProblemText {
    pub title: &'static str,
    pub badge: &'static str,
    pub body: String,
    pub tone: Tone,
    pub icon: IconName,
}

/// The text of the card for an engine problem (what happened, what is kept, what can be done).
pub fn problem_text(e: &EngineError) -> ProblemText {
    match e {
        EngineError::NotInstalled => ProblemText {
            title: "Motor de audio",
            badge: "No instalado",
            body: "Esta versión de Folio todavía no incluye el motor que graba y transcribe. Las reuniones que ya tienes se pueden leer, buscar y exportar.".into(),
            tone: Tone::Neutral,
            icon: IconName::CircleAlert,
        },
        EngineError::MicPermission => ProblemText {
            title: "Micrófono",
            badge: "Sin permiso",
            body: crate::wording::mic_refused(),
            tone: Tone::Danger,
            icon: IconName::Mic,
        },
        EngineError::SystemAudioUnavailable => ProblemText {
            title: "Audio del sistema",
            badge: "No disponible",
            body: "Los altavoces están en uso exclusivo por otra aplicación, y no se puede capturar lo que suena. Se oirá tu voz, pero no la de quien hable por la videollamada.".into(),
            tone: Tone::Warning,
            icon: IconName::Volume2,
        },
        EngineError::ModelDownloadFailed { percent, done_mb, total_mb } => ProblemText {
            title: "La descarga del modelo falló",
            badge: "Interrumpida",
            body: format!("Se cortó la conexión al {percent} %: {done_mb} de {total_mb} MB. Lo descargado se conserva."),
            tone: Tone::Danger,
            icon: IconName::CloudOff,
        },
        EngineError::DiskLow { free_mb, minutes_left } => ProblemText {
            title: "Disco casi lleno",
            badge: "Poco espacio",
            body: format!(
                "Quedan {:.1} GB en el disco: unas {} horas de audio. Folio sigue grabando; libera espacio o detén la reunión antes de que se llene. El audio ya grabado está a salvo.",
                *free_mb as f32 / 1000.,
                (*minutes_left as f32 / 60.).round()
            ),
            tone: Tone::Warning,
            icon: IconName::TriangleAlert,
        },
        EngineError::NoGpu => ProblemText {
            title: "Sin tarjeta gráfica compatible",
            badge: "Procesador",
            body: "Se transcribirá con el procesador. Sin tarjeta gráfica usamos un modelo más pequeño: la transcripción en directo irá unos segundos por detrás, y tras una reunión larga el procesado final tardará un rato.".into(),
            tone: Tone::Info,
            icon: IconName::Monitor,
        },
        EngineError::NoMic => ProblemText {
            title: "Micrófono",
            badge: "No hay ninguno",
            body: crate::wording::no_mic(),
            tone: Tone::Danger,
            icon: IconName::Mic,
        },
        EngineError::DeviceLost { mic, detail } => ProblemText {
            title: if *mic { "Micrófono desconectado" } else { "Salida de audio desconectada" },
            badge: "Sin señal",
            body: format!("{detail}. La reunión sigue grabándose; esa pista queda en silencio y Folio la recupera en cuanto el dispositivo vuelva."),
            tone: Tone::Warning,
            icon: if *mic { IconName::Mic } else { IconName::Volume2 },
        },
        EngineError::DeviceBack { mic } => ProblemText {
            title: if *mic { "Micrófono" } else { "Audio del sistema" },
            badge: "Grabando otra vez",
            body: "El dispositivo ha vuelto y se graba de nuevo.".into(),
            tone: Tone::Info,
            icon: if *mic { IconName::Mic } else { IconName::Volume2 },
        },
        EngineError::ModelMissing { name, size_mb } => ProblemText {
            title: "Modelo de transcripción",
            badge: "Sin descargar",
            body: if *size_mb > 0 {
                format!("{name} todavía no está en este equipo. Se descarga una vez ({size_mb} MB) y funciona sin conexión.")
            } else {
                format!("El modelo no está en este equipo: {name}")
            },
            tone: Tone::Warning,
            icon: IconName::Download,
        },
        EngineError::Restarted => ProblemText {
            title: "Motor de audio",
            badge: "Reiniciado",
            body: "El motor de audio se cerró y se ha vuelto a abrir. La grabación sigue; el audio y lo transcrito hasta ahora se conservan.".into(),
            tone: Tone::Info,
            icon: IconName::RefreshCw,
        },
        EngineError::Other(m) => ProblemText {
            title: "Algo ha fallado",
            badge: "Error",
            body: m.clone(),
            tone: Tone::Danger,
            icon: IconName::TriangleAlert,
        },
    }
}

/// A card for one problem, with its action buttons (the app wires what they do).
pub fn problem_card(t: &Tokens, id: &'static str, e: &EngineError, actions: Vec<AnyElement>) -> AnyElement {
    let p = problem_text(e);
    let (bg, border, fg) = match p.tone {
        Tone::Danger => (t.danger_soft, t.danger_border, t.danger_text),
        Tone::Warning => (t.warning_soft, t.warning_border, t.warning),
        Tone::Info => (t.info_soft, t.info_border, t.info),
        _ => (t.surface, t.border, t.text_muted),
    };
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .child(
            div()
                .flex()
                .items_start()
                .gap(t.space_3)
                .p(t.space_3_5)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .child(
                    div()
                        .flex_none()
                        .size(t.control_lg)
                        .rounded(t.radius_md)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(mix(fg, t.bg_content, 0.14))
                        .child(Icon::new(p.icon).size(t.icon_md).color(fg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(p.title))
                                .child(
                                    div()
                                        .px(t.space_1_5)
                                        .rounded(t.radius_sm)
                                        .border_1()
                                        .border_color(border)
                                        .text_size(t.text_xs)
                                        .text_color(fg)
                                        .child(p.badge),
                                ),
                        )
                        .child(div().text_size(t.text_sm).text_color(t.text_secondary).line_height(t.text_sm * t.line_relaxed).child(SharedString::from(p.body))),
                ),
        )
        .when(!actions.is_empty(), |d| d.child(div().flex().items_center().gap(t.space_2).children(actions)))
        .into_any_element()
}

/// A ghost text button used as the secondary action of a card.
pub fn text_action(id: impl Into<ElementId>, label: &'static str, on: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
    Button::new(id, label).ghost().sm().on_click(on).into_any_element()
}

/// Spanish count: "1 acción abierta" / "3 acciones abiertas".
pub fn open_actions_label(n: usize) -> String {
    if n == 1 { "1 acción abierta".into() } else { format!("{n} acciones abiertas") }
}
