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
use folio_ui::primitives::Tooltip;
use gpui::{
    AnimationExt, AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowHandle, WindowKind, WindowOptions, div, prelude::*, px, size,
};

use crate::app::FolioApp;
use crate::meeting::{BookmarkType, clock};
use crate::meeting_live::{Live, Phase};
use crate::meeting_page::LiveCmd;
use crate::meetings_ui::{level_bars, speaker_chip, speaker_colors};

// wide enough for "Reanudar", "Marcador" and "Detener" with their icons side by side (the paused
// label is the longest) and a little to spare
const W_OPEN: f32 = 352.;
const H_OPEN: f32 = 226.;
/// The live line shows exactly this many lines of the current turn (its tail).
const TAIL_LINES: f32 = 3.;
const W_PILL: f32 = 236.;
const H_PILL: f32 = 40.;
/// Room for the end-of-event question under the open window's content.
const H_ASK: f32 = 128.;

pub struct PopupView {
    app: gpui::WeakEntity<FolioApp>,
    live: Option<Live>,
    collapsed: bool,
    main: AnyWindowHandle,
    /// The calendar's question at the end of the event (`cal_meet.rs`): the same one as in the tab strip.
    ask: Option<crate::cal_meet::Ask>,
    /// The window was folded when the question came: folded again once it is answered.
    fold_after_ask: bool,
    ask_epoch: usize,
    /// "Nota" open: the field takes the transcript's place until Intro or Escape.
    note: Option<(Entity<crate::textarea::TextArea>, gpui::Subscription)>,
}

impl PopupView {
    pub fn set_live(&mut self, live: Option<Live>, cx: &mut Context<Self>) {
        self.live = live;
        cx.notify();
    }

    fn cmd(&self, c: LiveCmd, cx: &mut Context<Self>) {
        // After this window's own update: the app answers by pushing the new state back into this
        // window, which cannot be done while it is still handling the click (the push failed, the
        // app took the window for closed and it never changed again).
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.meet_live_cmd(c, cx)).ok();
        });
    }

    /// Open the note field (focused: clicking it brought this window to the front).
    fn open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::textarea::{FieldEvent, TextArea};
        let f = cx.new(|cx| TextArea::new("pop-note", &folio_i18n::tr!("meet-pop-note-placeholder"), cx).max_chars(crate::meeting::BOOKMARK_LABEL_MAX).max_lines(3));
        let sub = cx.subscribe(&f, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().to_string();
                this.note = None;
                if !v.is_empty() {
                    this.cmd(LiveCmd::Note(v), cx);
                }
                cx.notify();
            }
            FieldEvent::Escape => {
                this.note = None;
                cx.notify();
            }
            _ => {}
        });
        f.update(cx, |f, cx| f.focus(window, cx));
        self.note = Some((f, sub));
        cx.notify();
    }

    fn set_collapsed(&mut self, collapsed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.collapsed = collapsed;
        self.fit(window);
        cx.notify();
    }

    fn fit(&self, window: &mut Window) {
        window.resize(match (self.collapsed, self.ask.is_some()) {
            (true, _) => size(px(W_PILL), px(H_PILL)),
            (false, false) => size(px(W_OPEN), px(H_OPEN)),
            (false, true) => size(px(W_OPEN), px(H_OPEN + H_ASK)),
        });
    }

    /// The end-of-event question appears (opening the window if it is folded) or goes. When the taller
    /// window would leave its screen at the bottom, it returns where it must be instead: gpui cannot move a
    /// window, so the app opens it again there (`meet_reopen_popup`).
    pub fn set_ask(&mut self, ask: Option<crate::cal_meet::Ask>, window: &mut Window, cx: &mut Context<Self>) -> Option<Bounds<gpui::Pixels>> {
        if ask == self.ask {
            return None;
        }
        let was = self.ask.is_some();
        self.ask = ask;
        let mut moved = None;
        match (was, self.ask.is_some()) {
            (false, true) => {
                self.ask_epoch += 1;
                self.fold_after_ask = self.collapsed;
                self.collapsed = false;
                let now = window.bounds();
                let want = size(px(W_OPEN), px(H_OPEN + H_ASK));
                let screen = window.display(cx).map(|d| d.bounds());
                if let Some(sc) = screen
                    && now.origin.y + want.height > sc.origin.y + sc.size.height - px(48.)
                {
                    let y = (sc.origin.y + sc.size.height - want.height - px(96.)).max(sc.origin.y);
                    let x = now.origin.x.min(sc.origin.x + sc.size.width - want.width - px(16.)).max(sc.origin.x);
                    moved = Some(Bounds { origin: gpui::point(x, y), size: want });
                }
                self.fit(window);
            }
            (true, false) => {
                self.collapsed = self.fold_after_ask;
                self.fit(window);
            }
            _ => {}
        }
        cx.notify();
        moved
    }

    /// Opened again at a new place for the question: it shows it from the start.
    pub fn take_ask_state(&mut self, ask: Option<crate::cal_meet::Ask>, fold_after: bool) {
        self.ask = ask;
        self.fold_after_ask = fold_after;
        self.collapsed = false;
        self.ask_epoch += 1;
    }

    /// Whether it was folded before the question opened it.
    pub fn fold_after_ask(&self) -> bool {
        self.fold_after_ask
    }

    fn answer(&self, a: crate::cal_meet::Answer, cx: &mut Context<Self>) {
        // deferred like `cmd`: the app answers by pushing the new state back into this window
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.cal_meet_answer(a, cx)).ok();
        });
    }
}

impl Render for PopupView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let Some(l) = self.live.clone() else {
            return div().size_full().bg(t.surface_raised).into_any_element();
        };
        let paused = l.phase == Phase::Paused;
        let processing = l.phase == Phase::Processing;
        let tone = if paused { Tone::Warning } else { Tone::Danger };
        let level = if paused || processing { 0. } else { l.mic.max(l.system) };
        // The window itself is the card: Windows rounds its corners and draws its edge and shadow
        // (`round_corners`), so the content fills it to the last pixel and nothing shows through.
        let shell = div().size_full().flex().bg(t.surface_raised).text_color(t.text).font_family(t.sans.clone()).overflow_hidden().child(folio_ui::touch::layer(|_, _, _| ()));
        let pause = |id: &'static str, cx: &mut Context<Self>| {
            IconButton::new(id, if paused { IconName::Play } else { IconName::Pause })
                .sm()
                .tooltip(if paused { folio_i18n::tr!("meet-pop-resume") } else { folio_i18n::tr!("meet-pop-pause") })
                .disabled(processing)
                .on_click(cx.listener(move |this, _, _, cx| this.cmd(if paused { LiveCmd::Resume } else { LiveCmd::Pause }, cx)))
        };
        if self.collapsed {
            return shell
                .id("popup-pill")
                .items_center()
                .gap(t.space_1)
                .pl(t.space_3)
                .pr(t.space_2)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(t.space_2_5)
                        .window_control_area(WindowControlArea::Drag)
                        .child(StatusDot::new(tone).pulsing(!paused && !processing))
                        .child(div().font_family(t.mono.clone()).text_size(t.text_md).text_color(t.text_strong).child(SharedString::from(if processing { folio_i18n::tr!("meet-pop-processing") } else { clock(l.elapsed_ms) })))
                        .when(!processing, |d| d.child(level_bars(&t, level, 12, tone, px(16.))))
                        .when(!processing && l.system_on && l.system_muted, |d| {
                            d.child(div().id("pill-sys-off").flex_none().child(Icon::new(IconName::VolumeX).size(t.icon_sm).color(t.warning)).tooltip(Tooltip::text(folio_i18n::tr!("meet-pop-system-muted"))))
                        }),
                )
                // a muted track says so even folded; talking into it lights the pill and a press unmutes
                .when(!processing && l.mic_on && l.mic_muted, |d| {
                    let talking = l.alert() == Some(crate::meeting_live::Alert::TalkingMuted);
                    let still = t.reduce_motion;
                    let icon = div()
                        .id("pill-mic-off")
                        .flex_none()
                        .p(px(2.))
                        .rounded(t.radius_sm)
                        .when(talking, |d| d.bg(t.warning_soft).cursor_pointer())
                        .child(Icon::new(IconName::MicOff).size(t.icon_sm).color(t.warning))
                        .tooltip(Tooltip::text(if talking { folio_i18n::tr!("meet-pop-talking-muted") } else { folio_i18n::tr!("meet-pop-mic-muted") }))
                        .when(talking, |d| d.on_click(cx.listener(|this, _, _, cx| this.cmd(LiveCmd::Mute { mic: true, on: false }, cx))));
                    if talking && !still {
                        d.child(icon.with_animation("pill-talk", gpui::Animation::new(web_time::Duration::from_millis(900)).repeat().with_easing(gpui::pulsating_between(0.45, 1.)), |d, v| d.opacity(v)).into_any_element())
                    } else {
                        d.child(icon.into_any_element())
                    }
                })
                // any other warning: its icon, and a press opens the window to read it
                .children(l.alert().filter(|a| *a != crate::meeting_live::Alert::TalkingMuted).map(|a| {
                    let (icon, text, _) = crate::meetings_ui::alert_words(a);
                    div()
                        .id("pill-alert")
                        .flex_none()
                        .p(px(2.))
                        .rounded(t.radius_sm)
                        .bg(t.warning_soft)
                        .cursor_pointer()
                        .child(Icon::new(icon).size(t.icon_sm).color(t.warning))
                        .tooltip(Tooltip::text(text))
                        .on_click(cx.listener(|this, _, window, cx| this.set_collapsed(false, window, cx)))
                }))
                .child(pause("pill-pause", cx))
                .child(IconButton::new("pop-expand", IconName::Maximize2).sm().tooltip(folio_i18n::tr!("meet-pop-expand")).on_click(cx.listener(|this, _, window, cx| this.set_collapsed(false, window, cx))))
                .into_any_element();
        }
        let colors = speaker_colors(&t, &l.segments.iter().map(|s| s.speaker.clone()).collect::<Vec<_>>());
        // the line being spoken, else the last one written; never an empty one
        let last = l.partial.clone().filter(|(_, text)| !text.trim().is_empty()).or_else(|| l.segments.iter().rev().find(|s| !s.text.trim().is_empty()).map(|s| (s.speaker.clone(), s.text.clone())));
        let color = last.as_ref().and_then(|(w, _)| l.segments.iter().position(|s| s.speaker == *w).and_then(|i| colors.get(i).copied())).unwrap_or(t.info);
        let state = if processing {
            folio_i18n::tr!("meet-pop-state-processing")
        } else if paused {
            folio_i18n::tr!("meet-pop-state-paused")
        } else {
            folio_i18n::tr!("meet-pop-state-recording")
        };
        let header = div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(t.control_md)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .window_control_area(WindowControlArea::Drag)
                    .child(StatusDot::new(tone).pulsing(!paused && !processing))
                    .child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).font_weight(gpui::FontWeight::MEDIUM).text_color(t.text_strong).child(SharedString::from(if l.title.trim().is_empty() { folio_i18n::tr!("meet-pop-untitled") } else { l.title.clone() }))),
            )
            .child(IconButton::new("pop-open", IconName::ExternalLink).sm().tooltip(folio_i18n::tr!("meet-pop-open")).on_click(cx.listener(|this, _, _, cx| {
                // Deferred, like `cmd`: the app closes this very window, which cannot happen while the
                // window is still handling the click (the close failed, the app dropped its handle and the
                // popup stayed on screen, dead, while a second one opened).
                let (main, app) = (this.main, this.app.clone());
                cx.defer(move |cx| {
                    app.update(cx, |app, cx| app.meet_focus_main(main, cx)).ok();
                });
            })))
            .child(IconButton::new("pop-collapse", IconName::Minus).sm().tooltip(folio_i18n::tr!("meet-pop-collapse")).on_click(cx.listener(|this, _, window, cx| this.set_collapsed(true, window, cx))));
        let track = |mic: bool, cx: &mut Context<Self>| {
            let (lv, muted) = if mic { (l.mic, l.mic_muted) } else { (l.system, l.system_muted) };
            crate::meetings_ui::track_toggle(&t, if mic { "pop-mute-mic" } else { "pop-mute-sys" }, mic, if paused { 0. } else { lv }, muted, false, true)
                .on_click(cx.listener(move |this, _, _, cx| this.cmd(LiveCmd::Mute { mic, on: !muted }, cx)))
        };
        let timer = div()
            .flex()
            .items_end()
            .gap(t.space_3)
            .window_control_area(WindowControlArea::Drag)
            .child(div().font_family(t.mono.clone()).text_size(t.text_h2).line_height(t.text_h2).text_color(if paused { t.text_muted } else { t.text_strong }).child(SharedString::from(clock(l.elapsed_ms))))
            .child(match &l.mark {
                // the confirmation of "Marcador": slides in, then the state line returns
                Some(m) => folio_ui::motion::slide_in(
                    div().flex_1().min_w_0().flex().items_center().gap(t.space_1).pb(px(2.)).text_size(t.text_xs).text_color(t.success).child(Icon::new(IconName::Check).size(t.icon_xs).color(t.success)).child(div().truncate().child(folio_i18n::tr!("meet-pop-marked"))),
                    SharedString::from(format!("pop-flash-{}", m.id)),
                    &t,
                    folio_ui::motion::Edge::Bottom,
                    t.space_1,
                    t.motion_base,
                )
                .into_any_element(),
                None => div().flex_1().min_w_0().truncate().pb(px(2.)).text_size(t.text_xs).text_color(if paused { t.warning } else { t.text_muted }).child(state).into_any_element(),
            })
            .when(processing, |d| d.child(level_bars(&t, level, 20, tone, px(22.))))
            .when(!processing && l.mic_on, |d| d.child(track(true, cx)))
            .when(!processing && l.system_on, |d| d.child(track(false, cx)));
        let tail = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .px(t.space_2_5)
            .py(t.space_2)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .children(match last {
                Some((who, text)) => {
                    // The tail of the turn: the newest words are what matter. The text box is as tall as
                    // the space left, anchored to its bottom: what does not fit leaves through the top,
                    // under a fade, and each new line rises into place.
                    let chars = text.chars().count();
                    let lines = chars / 44;
                    let body = div().w_full().font_family(t.serif.clone()).text_size(t.text_sm).line_height(t.text_sm * 1.4).text_color(t.text).child(SharedString::from(text));
                    let still = t.reduce_motion;
                    let rise = t.text_sm * 1.4;
                    let body = body.with_animation(
                        SharedString::from(format!("pop-tail-{lines}")),
                        gpui::Animation::new(t.motion_base).with_easing(gpui::ease_out_quint()),
                        move |d, v| if still { d } else { d.relative().top(rise * (1. - v)) },
                    );
                    vec![
                        div().flex_none().flex().child(speaker_chip(&t, &who, color)).into_any_element(),
                        div()
                            .relative()
                            .flex_none()
                            .h(t.text_sm * 1.4 * TAIL_LINES)
                            .w_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            // one line (about 44 characters or fewer) sits under the chip; more is bottom-anchored
                            .when(chars > 44, |d| d.justify_end())
                            .child(body)
                            .children((chars > 44 * TAIL_LINES as usize).then(|| {
                                div().absolute().top_0().left_0().right_0().h(t.text_sm * 1.4).bg(gpui::linear_gradient(
                                    180.,
                                    gpui::linear_color_stop(t.surface_sunken, 0.),
                                    gpui::linear_color_stop(t.surface_sunken.opacity(0.), 1.),
                                ))
                            }))
                            .into_any_element(),
                    ]
                }
                None => vec![
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(t.text_xs)
                        .text_color(t.text_faint)
                        .child(if !l.live_transcript { folio_i18n::tr!("meet-pop-empty-no-live") } else if paused { folio_i18n::tr!("meet-pop-empty-paused") } else { folio_i18n::tr!("meet-pop-empty-listening") })
                        .into_any_element(),
                ],
            });
        // what takes the transcript's place: the note being written, a bookmark just made (its type, to
        // change), or a warning about the recording
        let alert = l.alert();
        let line: AnyElement = if let Some((f, _)) = &self.note {
            folio_ui::motion::slide_in(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .px(t.space_2_5)
                    .py(t.space_2)
                    .rounded(t.radius_md)
                    .bg(t.surface_sunken)
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(folio_i18n::tr!("meet-pop-note-hint", time = clock(l.elapsed_ms)))))
                    .child(f.clone()),
                SharedString::from("pop-note-in"),
                &t,
                folio_ui::motion::Edge::Bottom,
                t.space_1,
                t.motion_base,
            )
            .into_any_element()
        } else if l.mark.is_none() && let Some(a) = alert {
            use crate::meeting_live::Alert;
            let action: Option<crate::meetings_ui::Click> =
                (a == Alert::TalkingMuted).then(|| Box::new(cx.listener(|this, _, _, cx| this.cmd(LiveCmd::Mute { mic: true, on: false }, cx))) as crate::meetings_ui::Click);
            div().w_full().flex_1().min_h_0().child(crate::meetings_ui::live_alert(&t, "pop-alert", a, true, action, Box::new(cx.listener(move |this, _, _, cx| this.cmd(LiveCmd::Dismiss(a), cx))))).into_any_element()
        } else {
        match &l.mark {
            Some(m) => folio_ui::motion::slide_in(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .px(t.space_2_5)
                    .py(t.space_2)
                    .rounded(t.radius_md)
                    .bg(t.surface_sunken)
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("meet-pop-marker-type")))
                    .child(crate::meetings_ui::bookmark_kind_chips(&t, "pop-kind", m.kind, |k| Box::new(cx.listener(move |this, _, _, cx| this.cmd(LiveCmd::Retype(k), cx))))),
                SharedString::from(format!("pop-kind-{}", m.id)),
                &t,
                folio_ui::motion::Edge::Bottom,
                t.space_1,
                t.motion_base,
            )
            .into_any_element(),
            None => tail.into_any_element(),
        }
        };
        let actions = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(
                Button::new("pop-pause", if paused { folio_i18n::tr!("meet-pop-resume") } else { folio_i18n::tr!("meet-pop-pause") })
                    .outline()
                    .sm()
                    .icon(if paused { IconName::Play } else { IconName::Pause })
                    .disabled(processing)
                    .on_click(cx.listener(move |this, _, _, cx| this.cmd(if paused { LiveCmd::Resume } else { LiveCmd::Pause }, cx))),
            )
            .child(Button::new("pop-mark", folio_i18n::tr!("meet-pop-marker")).outline().sm().icon(IconName::Pin).disabled(processing).on_click(cx.listener(|this, _, _, cx| {
                this.cmd(LiveCmd::Bookmark(BookmarkType::Important), cx);
            })))
            .child(IconButton::new("pop-note", IconName::Pencil).sm().tooltip(folio_i18n::tr!("meet-pop-note-tooltip")).disabled(processing || paused).on_click(cx.listener(|this, _, window, cx| {
                if this.note.is_some() {
                    this.note = None;
                    cx.notify();
                } else {
                    this.open_note(window, cx);
                }
            })))
            .child(div().flex_1())
            .child(Button::new("pop-stop", folio_i18n::tr!("meet-pop-stop")).danger().sm().icon(IconName::Square).disabled(processing).on_click(cx.listener(|this, _, _, cx| this.cmd(LiveCmd::Stop, cx))));
        let ask = self.ask.clone().map(|a| {
            use crate::cal_meet::Answer;
            let card = crate::cal_meet::ask_card(
                &t,
                "pop-ask",
                &a,
                cx.listener(|this, _, _, cx| this.answer(Answer::Stop, cx)),
                cx.listener(|this, _, _, cx| this.answer(Answer::Snooze, cx)),
                cx.listener(|this, _, _, cx| this.answer(Answer::Keep, cx)),
            )
            .flex_none()
            .shadow_none();
            folio_ui::motion::slide_in(card, folio_ui::motion::replay_id("pop-ask", self.ask_epoch), &t, folio_ui::motion::Edge::Top, t.space_1, t.motion_base)
        });
        shell
            .id("popup-open")
            .flex_col()
            .px(t.space_3)
            .pt(t.space_2)
            .pb(t.space_3)
            .gap(t.space_2_5)
            .child(header)
            .children(ask)
            .child(timer)
            .child(line)
            .child(actions)
            .into_any_element()
    }
}

/// Ask Windows 11 to round the corners of the borderless window and give it its edge and shadow.
/// Without it the window is a bare rectangle (older Windows ignores the request and keeps it square).
#[cfg(windows)]
fn round_corners(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(h) = handle.as_raw()
    {
        // SAFETY: a live window handle of this process and a 4-byte value, as the attribute expects.
        unsafe {
            DwmSetWindowAttribute(h.hwnd.get(), DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const u32 as *const _, 4);
        }
    }
}

/// Nothing to ask elsewhere: the system already draws the window as a card.
/// - macOS: gpui opens every window with `NSWindowStyleMask::Titled` (with `FullSizeContentView`, since
///   the title bar `appears_transparent`), and AppKit rounds the corners of titled windows and gives them
///   their edge and shadow itself (gpui_platform_macos 0.3.0, `MacWindow::open`).
/// - Linux: the frame belongs to the window manager or compositor. Under X11 gpui asks for server-side
///   decorations (`_MOTIF_WM_HINTS`), so the window manager draws its frame, corners and shadow as for any
///   other window; under Wayland, with server-side decorations (KDE, wlroots) the compositor does it, and
///   where there are none (GNOME) the window is a plain rectangle like every undecorated one there.
///   There is no portable request for rounded corners on either.
#[cfg(not(windows))]
fn round_corners(_: &Window) {}

/// Open the floating window. `collapsed` and `on_top` come from the settings.
/// `at`: where (and how big) instead of the bottom right corner of the main screen.
pub fn open(
    app: gpui::WeakEntity<FolioApp>,
    main: AnyWindowHandle,
    live: Option<Live>,
    collapsed: bool,
    on_top: bool,
    at: Option<Bounds<gpui::Pixels>>,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<WindowHandle<PopupView>>> {
    let (w, h) = if collapsed { (W_PILL, H_PILL) } else { (W_OPEN, H_OPEN) };
    let screen = cx.primary_display().map(|d| d.bounds().size).unwrap_or(size(px(1280.), px(800.)));
    let origin = gpui::point(screen.width - px(w + 32.), screen.height - px(h + 96.));
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(at.unwrap_or(Bounds { origin, size: size(px(w), px(h)) }))),
        titlebar: Some(TitlebarOptions { title: Some(folio_i18n::tr!("meet-pop-window-title").into()), appears_transparent: true, ..Default::default() }),
        // Never steals the keyboard from the application the user is in.
        focus: false,
        show: true,
        kind: if on_top { WindowKind::PopUp } else { WindowKind::Normal },
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };
    cx.open_window(opts, move |window, cx| -> Entity<PopupView> {
        round_corners(window);
        crate::fingers::watch(window, cx);
        cx.new(|_| PopupView { app, live, collapsed, main, ask: None, fold_after_ask: false, ask_epoch: 0, note: None })
    })
}
