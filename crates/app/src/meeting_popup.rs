//! The floating meeting window: a second, small, borderless window that stays above other applications
//! while a recording runs. Expanded it shows the timer, level, pause / bookmark / stop, the last
//! transcribed line and "Abrir en Folio"; collapsed it is a pill. It opens by itself, collapsed, when Folio
//! loses focus during a recording (a setting), and closes when Folio is back in front.
//!
//! What GPUI 0.3.0 gives (read from its source, see `docs/referencia/reuniones-motor.md`):
//! - `WindowKind::PopUp` is created with `WS_EX_TOPMOST | WS_EX_TOOLWINDOW` on Windows: always on top, no taskbar
//!   button. It cannot be switched at run time, so the "Siempre encima" setting applies the next time the
//!   window opens (off = a normal borderless window).
//! - Dragging uses `WindowControlArea::Drag` (the window manager moves it).
//! - Focus loss: `Context::observe_window_activation` on the main window.
//! - Missing: global (system-wide) shortcuts; GPUI has no API for them.

use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowHandle, WindowKind, WindowOptions, div, prelude::*, px, size,
};

use crate::app::FolioApp;
use crate::meeting::{BookmarkType, clock};
use crate::meeting_live::{Live, Phase};
use crate::meeting_page::LiveCmd;
use crate::meetings_ui::{level_bars, speaker_chip, speaker_colors};

const W_OPEN: f32 = 320.;
const H_OPEN: f32 = 214.;
const W_PILL: f32 = 214.;
const H_PILL: f32 = 40.;

pub struct PopupView {
    app: gpui::WeakEntity<FolioApp>,
    live: Option<Live>,
    collapsed: bool,
    main: AnyWindowHandle,
}

impl PopupView {
    pub fn set_live(&mut self, live: Option<Live>, cx: &mut Context<Self>) {
        self.live = live;
        cx.notify();
    }

    fn cmd(&self, c: LiveCmd, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| app.meet_live_cmd(c, cx)).ok();
    }

    fn set_collapsed(&mut self, collapsed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.collapsed = collapsed;
        window.resize(if collapsed { size(px(W_PILL), px(H_PILL)) } else { size(px(W_OPEN), px(H_OPEN)) });
        cx.notify();
    }
}

impl Render for PopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let Some(l) = self.live.clone() else {
            return div().size_full().into_any_element();
        };
        let paused = l.phase == Phase::Paused;
        let processing = l.phase == Phase::Processing;
        let shell = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(if self.collapsed { t.radius_full } else { t.radius_lg })
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_raised)
            .text_color(t.text)
            .font_family(t.sans.clone())
            .overflow_hidden();
        if self.collapsed {
            return shell
                .id("popup-pill")
                .flex_row()
                .items_center()
                .gap(t.space_2)
                .px(t.space_3)
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .window_control_area(WindowControlArea::Drag)
                        .child(StatusDot::new(Tone::Danger).pulsing(!paused && !processing))
                        .child(div().font_family(t.mono.clone()).text_size(t.text_md).text_color(t.text_strong).child(SharedString::from(if processing { "Procesando".to_string() } else { clock(l.elapsed_ms) })))
                        .child(level_bars(&t, l.mic.max(l.system), 10, Tone::Danger, px(14.))),
                )
                .child(IconButton::new("pop-expand", IconName::Maximize2).sm().tooltip("Expandir").on_click(cx.listener(|this, _, window, cx| this.set_collapsed(false, window, cx))))
                .into_any_element();
        }
        let colors = speaker_colors(&t, &l.segments.iter().map(|s| s.speaker.clone()).collect::<Vec<_>>());
        let last = l.partial.clone().or_else(|| l.segments.last().map(|s| (s.speaker.clone(), s.text.clone())));
        let color = last.as_ref().and_then(|(w, _)| l.segments.iter().position(|s| s.speaker == *w).and_then(|i| colors.get(i).copied())).unwrap_or(t.info);
        shell
            .id("popup-open")
            .p(t.space_3)
            .gap(t.space_2_5)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .window_control_area(WindowControlArea::Drag)
                    .child(StatusDot::new(Tone::Danger).pulsing(!paused && !processing))
                    .child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_secondary).child(SharedString::from(l.title.clone())))
                    .child(IconButton::new("pop-collapse", IconName::Minus).sm().tooltip("Plegar a una píldora").on_click(cx.listener(|this, _, window, cx| this.set_collapsed(true, window, cx)))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(div().font_family(t.mono.clone()).text_size(t.text_h2).text_color(t.text_strong).child(SharedString::from(clock(l.elapsed_ms))))
                    .child(div().flex_1().flex().justify_end().child(level_bars(&t, l.mic.max(l.system), 18, Tone::Danger, px(22.)))),
            )
            .child(
                div()
                    .flex()
                    .gap(t.space_2)
                    .child(
                        Button::new("pop-pause", if paused { "Reanudar" } else { "Pausar" })
                            .outline()
                            .sm()
                            .icon(if paused { IconName::Play } else { IconName::Pause })
                            .disabled(processing)
                            .on_click(cx.listener(move |this, _, _, cx| this.cmd(if paused { LiveCmd::Resume } else { LiveCmd::Pause }, cx))),
                    )
                    .child(Button::new("pop-mark", "Marcador").outline().sm().icon(IconName::Pin).disabled(processing).on_click(cx.listener(|this, _, _, cx| this.cmd(LiveCmd::Bookmark(BookmarkType::Important), cx))))
                    .child(IconButton::new("pop-stop", IconName::Square).tooltip("Detener").disabled(processing).on_click(cx.listener(|this, _, _, cx| this.cmd(LiveCmd::Stop, cx)))),
            )
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .p(t.space_2)
                    .rounded(t.radius_md)
                    .bg(t.surface_sunken)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .children(match last {
                        Some((who, text)) => vec![
                            div().flex().child(speaker_chip(&t, &who, color)).into_any_element(),
                            div().font_family(t.serif.clone()).text_size(t.text_sm).text_color(t.text_secondary).child(SharedString::from(text)).into_any_element(),
                        ],
                        None => vec![div().text_size(t.text_xs).text_color(t.text_faint).child("Todavía no se ha transcrito nada.").into_any_element()],
                    }),
            )
            .child(
                div().flex().justify_center().child(
                    Button::new("pop-open", "Abrir en Folio").ghost().sm().icon(IconName::ExternalLink).on_click(cx.listener(|this, _, window, cx| {
                        let main = this.main;
                        this.app.update(cx, |app, cx| app.meet_focus_main(main, cx)).ok();
                        let _ = window;
                    })),
                ),
            )
            .into_any_element()
    }
}

/// Open the floating window. `collapsed` and `on_top` come from the settings.
pub fn open(app: gpui::WeakEntity<FolioApp>, main: AnyWindowHandle, live: Option<Live>, collapsed: bool, on_top: bool, cx: &mut App) -> gpui::Task<anyhow::Result<WindowHandle<PopupView>>> {
    let (w, h) = if collapsed { (W_PILL, H_PILL) } else { (W_OPEN, H_OPEN) };
    let screen = cx.primary_display().map(|d| d.bounds().size).unwrap_or(size(px(1280.), px(800.)));
    let origin = gpui::point(screen.width - px(w + 32.), screen.height - px(h + 96.));
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size: size(px(w), px(h)) })),
        titlebar: Some(TitlebarOptions { title: Some("Folio · Reunión".into()), appears_transparent: true, ..Default::default() }),
        // Never steals the keyboard from the application the user is in.
        focus: false,
        show: true,
        kind: if on_top { WindowKind::PopUp } else { WindowKind::Normal },
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };
    cx.open_window(opts, move |_, cx| -> Entity<PopupView> { cx.new(|_| PopupView { app, live, collapsed, main }) })
}
