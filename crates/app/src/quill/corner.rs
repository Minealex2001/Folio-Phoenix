//! Quill's face and «Quill en la esquina» (mockup `crates/ui/mockup/quill/mascota.html`, frames 1 to 3).
//!
//! `Look` (owned by the hub) holds the mascots and what moves them: the mode comes from the real state of the
//! conversation (searching → magnifier, the answer coming in → quill pen, dictating → headphones with the
//! microphone's level, 10 minutes unused → asleep), and the gestures from what just happened (a change done or a
//! memory saved → happy, an error → oops, hovered → hello).
//!
//! The corner is Quill's only place (mockup `ventana`, approved 2026-12-15): a round button, bottom right, on
//! every screen, floating: over a page it stays left of the side rail (and of the side panel while that is
//! open), or, if the user prefers it
//! (`CornerPrefs::in_rail`, in Ajustes and its own menu), it rests at the foot of the rail, smaller. From it the same conversation is a small
//! chat, a column beside the page or the whole area. It is not drawn in the last two. Hover: what it can do here and a hello. Click: a small chat that grows
//! from it. It is the panel's conversation (`Surface::Panel`: the page open is the context, the draft and the
//! answers are the same), so «Pasar al panel» and «Pantalla completa» take it along. Right click: open in the
//! panel, hide on this page, hide always, Ajustes. The chrome decides whether it is shown (`set_corner_shown`)
//! and stacks the calendar's cards and the toasts above it, so nothing overlaps.

use web_time::{Duration, Instant};

use folio_ui::motion::{Edge, anim, fade_in, present, replay_id, slide_in, tween, tween_bool};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, App, Context, Entity, FontWeight, MouseButton, SharedString, Task, Window, div, px, relative};

use super::dictation::DictState;
use super::mascot::{Gesture, Mascot, Mode};
use super::service::{QuillEvent, QuillHub, Surface, TurnState};

/// The button and the mascot in it.
const BTN: f32 = 52.;
/// Small enough, and a little low, that the leaf (drawn above the mascot's box) stays inside the circle.
const BTN_FACE: f32 = 34.;
const BTN_NUDGE: f32 = 3.;
/// The chat that grows from the button.
pub const CHAT_W: f32 = 360.;
pub const CHAT_H: f32 = 460.;
/// The button at the foot of the side rail (`CornerPrefs::in_rail`).
const DOCK_BTN: f32 = 36.;
const DOCK_FACE: f32 = 24.;
const DOCK_NUDGE: f32 = 2.;
/// Mascot sizes: the empty chat's, the small chat's greeting and its header.
pub const FACE: f32 = 92.;
const HI: f32 = 64.;
const HEAD: f32 = 26.;

/// Without use for this long, Quill falls asleep.
fn sleep_after() -> Duration {
    // Test hook (debug builds only): `FOLIO_QUILL_SLEEP_SECS=<s>`.
    super::service::debug_env("FOLIO_QUILL_SLEEP_SECS").and_then(|v| v.trim().parse::<u64>().ok()).filter(|s| *s > 0).map(Duration::from_secs).unwrap_or(Duration::from_secs(600))
}

/// The mascots, what moves them, and the corner's state.
pub struct Look {
    /// The empty chat's face, full screen and panel (two: they may both be built in one frame).
    pub(crate) face_full: Entity<Mascot>,
    pub(crate) face_panel: Entity<Mascot>,
    /// Next to «Quill» on its screen: still (the face below is the one that moves).
    pub(crate) mark: Entity<Mascot>,
    btn: Entity<Mascot>,
    pub(crate) head: Entity<Mascot>,
    hi: Entity<Mascot>,
    cue_seq: u64,
    cue: Option<(Gesture, Instant)>,
    last_use: Instant,
    sleepy: bool,
    _sleep: Option<Task<()>>,
    /// The chrome shows the corner (the button).
    shown: Presence,
    /// What the side rail and the side panel take from the right edge: the corner stays left of them.
    pub(crate) inset: f32,
    /// Over a page, and the user wants the button in the rail.
    pub(crate) docked: bool,
    /// Focus the composer on the next frame (opened from outside, without a window at hand).
    focus: Option<Surface>,
    /// The small chat is open.
    open: Presence,
    /// The pointer is over the button (the tooltip).
    tip: bool,
    menu: Presence,
    /// Quill learnt or finished something with the small chat closed.
    badge: bool,
    /// The conversation is being drawn inside the small chat (`render_conversation` asks).
    pub(crate) in_corner: bool,
}

use folio_ui::motion::Presence;

impl Look {
    pub fn new(cx: &mut Context<QuillHub>) -> Self {
        let mk = |size: f32, cx: &mut Context<QuillHub>| cx.new(|_| Mascot::new(size));
        let face_full = mk(FACE, cx);
        let face_panel = mk(FACE, cx);
        let mark = cx.new(|_| Mascot::still(24.));
        let btn = mk(BTN_FACE, cx);
        let head = mk(HEAD, cx);
        let hi = mk(HI, cx);
        // falls asleep after a while without use (checked now and then; nothing repaints meanwhile)
        let every = (sleep_after() / 2).min(Duration::from_secs(15)).max(Duration::from_secs(1));
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(every).await;
                if this.update(cx, |h, cx| h.look_check_sleep(cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            face_full,
            face_panel,
            mark,
            btn,
            head,
            hi,
            cue_seq: 0,
            cue: None,
            last_use: Instant::now(),
            sleepy: false,
            _sleep: Some(task),
            shown: Presence::new(false),
            inset: 0.,
            docked: false,
            focus: None,
            open: Presence::new(false),
            tip: false,
            menu: Presence::new(false),
            badge: false,
            in_corner: false,
        }
    }

    pub fn corner_mounted(&self) -> bool {
        self.shown.mounted()
    }

    /// What the floating button takes from the right of the content, for controls placed in that corner.
    pub fn button_width(&self) -> f32 {
        if self.shown.mounted() && !self.docked { BTN + 12. } else { 0. }
    }

    /// What the corner takes from the bottom of the window, for what stacks over it (the calendar's cards and
    /// the toasts), over `status` px of status bar.
    pub fn corner_height(&self, status: f32) -> f32 {
        match (self.shown.mounted(), self.open.is_open(), self.docked) {
            (false, ..) | (true, false, true) => status,
            (true, true, _) => status + 12. + CHAT_H,
            (true, false, false) => status + 12. + BTN,
        }
    }
}

impl QuillHub {
    // -- what moves the mascots -------------------------------------------------------------------

    /// Quill is being used (asked, typed, hovered): it wakes up.
    pub(crate) fn quill_touch(&mut self, cx: &mut Context<Self>) {
        self.look.last_use = Instant::now();
        if self.look.sleepy {
            self.look.sleepy = false;
            cx.notify();
        }
    }

    fn look_check_sleep(&mut self, cx: &mut Context<Self>) {
        let sleepy = self.look.last_use.elapsed() >= sleep_after() && !self.busy() && !self.dictation.active();
        if sleepy != self.look.sleepy {
            self.look.sleepy = sleepy;
            cx.notify();
        }
    }

    /// A gesture for the mascots on screen.
    pub(crate) fn look_cue(&mut self, g: Gesture, cx: &mut Context<Self>) {
        self.look.cue_seq += 1;
        self.look.cue = Some((g, Instant::now()));
        self.look.last_use = Instant::now();
        self.look.sleepy = false;
        cx.notify();
    }

    /// Something finished (an answer, a change, a memory) while the small chat is closed: the green dot.
    pub(crate) fn look_finished(&mut self, cx: &mut Context<Self>) {
        if self.look.shown.is_open() && !self.look.open.is_open() && !self.look.badge {
            self.look.badge = true;
            cx.notify();
        }
    }

    /// A change Quill was allowed to make is done, or it saved a memory: happy (and the dot if closed).
    pub(crate) fn look_happy(&mut self, cx: &mut Context<Self>) {
        self.look_cue(Gesture::Happy, cx);
        self.look_finished(cx);
    }

    /// What Quill is doing now.
    pub(crate) fn mascot_mode(&self) -> Mode {
        if self.dictation.listening() {
            return Mode::Listening;
        }
        if matches!(self.dictation.state, DictState::Transcribing) {
            return Mode::Thinking;
        }
        if self.busy() {
            return match self.chat.turns.last().map(|t| (&t.state, t.acts.waiting())) {
                // waiting for the user's answer on a permission card
                Some((TurnState::Working(_), true)) => Mode::Idle,
                Some((TurnState::Streaming, _)) => Mode::Writing,
                _ => Mode::Thinking,
            };
        }
        if self.look.sleepy { Mode::Sleeping } else { Mode::Idle }
    }

    /// Give a mascot the mode, the microphone's level and the latest gesture.
    fn drive(&self, m: &Entity<Mascot>, cx: &mut App) {
        let mode = self.mascot_mode();
        // as the composer's bars show it
        let level = self.dictation.levels.last().map(|v| (v * 2.5).clamp(0., 1.)).unwrap_or(0.);
        let (seq, cue) = (self.look.cue_seq, self.look.cue);
        m.update(cx, |m, cx| {
            m.set_level(level);
            m.set_mode(mode, cx);
            m.take_cue(seq, cue, cx);
        });
    }

    /// A mascot that says hello when hovered (and wakes up).
    pub(crate) fn mascot_face(&mut self, m: Entity<Mascot>, id: impl Into<SharedString>, cx: &mut Context<Self>) -> AnyElement {
        self.drive(&m, cx);
        let id: SharedString = id.into();
        let mm = m.clone();
        div()
            .id(id)
            .flex_none()
            .child(m)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.greet(&mm, cx);
                }
            }))
            .into_any_element()
    }

    fn greet(&mut self, m: &Entity<Mascot>, cx: &mut Context<Self>) {
        self.quill_touch(cx);
        let mode = self.mascot_mode();
        m.update(cx, |m, cx| {
            if matches!(m.mode(), Mode::Idle | Mode::Sleeping) && mode == Mode::Idle {
                m.set_mode(Mode::Idle, cx);
                m.play(Gesture::Hello, cx);
            }
        });
    }

    // -- the corner ---------------------------------------------------------------------------------

    /// The chrome shows the corner or not (another screen, the panel's Quill tab, hidden by the user).
    pub fn set_corner_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        let shown = shown && cfg!(not(target_arch = "wasm32"));
        if self.look.shown.is_open() == shown {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.look.shown.set(shown, hold, cx);
        self.look.tip = false;
        if !shown {
            // gone with it: the small chat, the tooltip and the menu
            self.look.open = Presence::new(false);
            self.look.menu = Presence::new(false);
            self.look.tip = false;
        }
        cx.notify();
    }

    pub(crate) fn corner_is_open(&self) -> bool {
        self.look.open.is_open()
    }

    /// Says hello as the small chat opens.
    fn corner_hello(&mut self, cx: &mut Context<Self>) {
        // it greets as it opens (the mockup waits for the chat to grow)
        let hi = self.look.hi.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            hi.update(cx, |m, cx| {
                if m.mode() == Mode::Idle {
                    m.play(Gesture::Hello, cx)
                }
            });
        })
        .detach();
    }

    /// Open the small chat (the button, Ctrl+J, the meeting screen's «Preguntar»).
    pub(crate) fn open_corner_for(&mut self, cx: &mut Context<Self>) {
        if self.look.open.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.look.tip = false;
        self.look.menu.set(false, hold, cx);
        self.look.badge = false;
        self.panel_history = false;
        self.look.open.set(true, hold, cx);
        self.quill_touch(cx);
        self.corner_hello(cx);
        cx.notify();
    }

    /// Close the small chat (the conversation stays).
    pub(crate) fn close_corner(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.look.open.set(false, hold, cx);
        cx.notify();
    }

    /// Put the caret in the composer once there is a window (`render_corner`, `render_panel_body`, `render_full`).
    pub(crate) fn want_focus(&mut self, surface: Surface, cx: &mut Context<Self>) {
        self.look.focus = Some(surface);
        cx.notify();
    }

    pub(crate) fn take_focus(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        if self.look.focus == Some(surface) {
            self.look.focus = None;
            let input = self.input(surface).clone();
            // (after this frame: the field has to be in the window first)
            window.defer(cx, move |window, cx| input.update(cx, |a, cx| a.focus(window, cx)));
        }
    }

    fn close_corner_now(&mut self) {
        self.look.open = Presence::new(false);
        self.look.menu = Presence::new(false);
        self.look.tip = false;
    }

    fn corner_menu_action(&mut self, what: MenuItem, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.look.menu.set(false, hold, cx);
        match what {
            MenuItem::Panel => {
                self.close_corner_now();
                self.go_panel(cx);
            }
            MenuItem::Rail => self.change_prefs(|q| q.corner.in_rail = !q.corner.in_rail, cx),
            MenuItem::HidePage => {
                if let Some(p) = self.open_page.clone() {
                    self.change_prefs(
                        |q| {
                            if !q.corner.hidden_pages.contains(&p.page_id) {
                                q.corner.hidden_pages.push(p.page_id.clone());
                            }
                        },
                        cx,
                    );
                    cx.emit(QuillEvent::Toast { message: folio_i18n::tr!("quillui-misc-corner-off-page"), error: false });
                }
            }
            MenuItem::HideAlways => {
                self.change_prefs(|q| q.corner.shown = false, cx);
                cx.emit(QuillEvent::Toast { message: folio_i18n::tr!("quillui-misc-corner-off"), error: false });
            }
            // «General», where «Quill en la esquina» is
            MenuItem::Settings => cx.emit(QuillEvent::OpenSettingsPage(super::SettingsPage::General)),
        }
    }

    /// The corner (button, tooltip, menu and the small chat), or nothing while it is not shown.
    pub(crate) fn render_corner(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.look.shown.mounted() {
            return None;
        }
        if self.look.open.is_open() {
            self.take_focus(Surface::Panel, window, cx);
        }
        let t = tokens(cx).clone();
        let chat = self.look.open.mounted();
        let docked = self.look.docked;
        let (btn, face) = if docked { (DOCK_BTN, DOCK_FACE) } else { (BTN, BTN_FACE) };
        self.look.btn.update(cx, |m, cx| m.set_size(face, cx));
        // Where it is, from the window's bottom right: over the status bar and left of the side column, or at
        // the foot of the rail. The chat always opens left of the column.
        let status = f32::from(t.status_bar_height + t.space_3);
        let right = self.look.inset + f32::from(t.space_4);
        let (btn_right, btn_bottom) = if docked { ((f32::from(t.panel_rail_width) - DOCK_BTN) / 2., 8.) } else { (right, status) };
        let mut root = div().relative().size(px(btn));
        root = root.child(self.render_corner_button(&t, cx));
        if self.look.tip && !chat && !self.look.menu.mounted() {
            let what = match &self.open_page {
                Some(p) => folio_i18n::tr!("quillui-misc-corner-ask-page", title = p.title.as_str()),
                None => folio_i18n::tr!("quillui-misc-corner-ask"),
            };
            let tip = div()
                .whitespace_nowrap()
                .px(px(11.))
                .py(px(7.))
                .rounded(t.radius_md)
                .bg(t.surface_raised)
                .border_1()
                .border_color(t.border_strong)
                .shadow(t.shadow_raised())
                .text_size(t.text_sm)
                .text_color(t.text)
                .child(what)
                .child(div().text_color(t.text_faint).child(format!(" · {}", folio_i18n::tr!("quillui-misc-corner-click"))))
                .flex();
            // (the slide positions its element relatively: the absolute placement goes on a wrapper)
            root = root.child(div().absolute().right(px(btn + 12.)).bottom(px((btn - 32.) / 2.)).child(slide_in(tip, "quill-corner-tip", &t, Edge::Right, px(8.), t.motion_slow)));
        }
        if let Some(menu) = self.render_corner_menu(&t, cx) {
            root = root.child(menu);
        }
        let button = present(&self.look.shown, root.id("quill-corner"), "quill-corner-in", &t, Edge::Bottom, px(10.), cx)?;
        // It glides when the side column comes or goes, and between its two places.
        let button = tween(div().absolute().bottom_0().child(button), "quill-corner-x", &t, btn_right, t.motion_slow, 0., |e, x| e.right(px(x)));
        let button = tween(div().absolute().right_0().child(button), "quill-corner-y", &t, btn_bottom, t.motion_slow, 0., |e, y| e.bottom(px(y)));
        let mut layer = div().absolute().top_0().left_0().size_full().child(button);
        if chat {
            // (in a narrow window it goes over the side panel rather than over the sidebar)
            let room = f32::from(window.viewport_size().width - t.sidebar_width) - CHAT_W - f32::from(t.space_3);
            let side = right.min(room.max(f32::from(t.space_3)));
            let chat = div().absolute().bottom(px(status)).w(px(CHAT_W)).h(px(CHAT_H)).child(self.render_corner_chat(&t, window, cx));
            layer = layer.child(tween(chat, "quill-corner-chat-x", &t, side, t.motion_slow, 0., |e, x| e.right(px(x))));
        }
        Some(layer.into_any_element())
    }

    fn render_corner_button(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let face = self.look.btn.clone();
        self.drive(&face, cx);
        let open = self.look.open.is_open();
        let hover_m = face.clone();
        let mut b = div()
            .id("quill-corner-btn")
            // its click is not for what is under it (a day of the calendar)
            .occlude()
            .size(px(if self.look.docked { DOCK_BTN } else { BTN }))
            .rounded_full()
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border_strong)
            .when(!self.look.docked, |d| d.shadow(t.shadow_raised()))
            .flex()
            .items_center()
            .justify_center()
            .child(div().mt(px(if self.look.docked { DOCK_NUDGE } else { BTN_NUDGE })).child(face))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                // (on its way in or out the pointer may be over it without anybody asking)
                if this.look.open.is_open() || !this.look.shown.is_open() {
                    this.look.tip = false;
                    return;
                }
                this.look.tip = *hovered;
                if *hovered {
                    this.greet(&hover_m, cx);
                }
                cx.notify();
            }));
        if self.look.badge {
            b = b.child(div().absolute().top(px(-2.)).right(px(-2.)).size(px(12.)).rounded_full().bg(t.accent).border_2().border_color(t.bg_content));
        }
        if !open {
            b = b
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_raised_hover))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(QuillEvent::Pressed)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.look.tip = false;
                        let hold = tokens(cx).motion_base;
                        this.look.menu.toggle(hold, cx);
                    }),
                );
        }
        // lifts a little when hovered; fades out while the chat is open (it grows from here)
        let lift = tween_bool(b, "quill-corner-lift", t, self.look.tip && !open, t.motion_base, 0.2, |e, v| e.mb(px(2. * v)));
        let fade = tween_bool(div().absolute().right_0().bottom_0().child(lift), "quill-corner-fade", t, open, t.motion_base, 0., |e, v| e.opacity(1. - v.clamp(0., 1.)));
        fade.into_any_element()
    }

    fn render_corner_menu(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.look.menu.mounted() {
            return None;
        }
        let has_page = self.open_page.is_some();
        let mut col = div()
            .id("quill-corner-menu")
            .w(px(230.))
            .p(px(5.))
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border_strong)
            .shadow(t.shadow_raised())
            .text_size(t.text_md)
            .text_color(t.text)
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                let hold = tokens(cx).motion_base;
                this.look.menu.set(false, hold, cx);
            }));
        let rail = if self.prefs.corner.in_rail { folio_i18n::tr_static!("quillui-misc-corner-float") } else { folio_i18n::tr_static!("quillui-misc-corner-rail") };
        let rows: [(MenuItem, IconName, &str, bool); 4] = [
            (MenuItem::Panel, IconName::PanelRight, folio_i18n::tr_static!("quillui-misc-corner-open-side"), true),
            (MenuItem::Rail, IconName::ArrowRight, rail, has_page),
            (MenuItem::HidePage, IconName::EyeOff, folio_i18n::tr_static!("quillui-misc-corner-hide-page"), has_page),
            (MenuItem::HideAlways, IconName::EyeOff, folio_i18n::tr_static!("quillui-misc-corner-hide-always"), true),
        ];
        for (i, (item, icon, label, on)) in rows.into_iter().enumerate() {
            col = col.child(menu_row(("quill-corner-mi", i), icon, label, on, t).when(on, |d| d.on_click(cx.listener(move |this, _, _, cx| this.corner_menu_action(item, cx)))));
        }
        col = col.child(div().my(px(4.)).mx(px(2.)).h(px(1.)).bg(t.border_subtle));
        col = col.child(menu_row(("quill-corner-mi", 9usize), IconName::Settings, folio_i18n::tr_static!("quillui-misc-menu-settings"), true, t).on_click(cx.listener(|this, _, _, cx| this.corner_menu_action(MenuItem::Settings, cx))));
        let menu = present(&self.look.menu, col, "quill-corner-menu-p", t, Edge::Right, px(8.), cx)?;
        Some(div().absolute().right(px(if self.look.docked { DOCK_BTN } else { BTN } + 12.)).bottom(px(2.)).child(menu).into_any_element())
    }

    fn render_corner_chat(&mut self, t: &folio_ui::Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let head = self.look.head.clone();
        let head = self.mascot_face(head, "quill-corner-head", cx);
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(px(46.))
            .pl(t.space_3)
            .pr(t.space_2)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(head)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_md).text_color(t.text_strong).child("Quill"))
            .child(div().flex_1())
            .child(IconButton::new("quill-c-panel", IconName::PanelRight).sm().tooltip(folio_i18n::tr_static!("quillui-misc-tip-side")).on_click(cx.listener(|this, _, _, cx| {
                this.close_corner_now();
                this.go_panel(cx);
            })))
            .child(IconButton::new("quill-c-full", IconName::Maximize2).sm().tooltip(folio_i18n::tr_static!("quillui-misc-tip-full")).on_click(cx.listener(|this, _, _, cx| {
                this.close_corner_now();
                this.go_full(cx);
            })))
            .child(IconButton::new("quill-c-close", IconName::X).sm().tooltip(folio_i18n::tr_static!("quillui-misc-tip-close")).on_click(cx.listener(|this, _, _, cx| this.close_corner(cx))));
        self.look.in_corner = true;
        let body = self.render_conversation(Surface::Panel, window, cx);
        self.look.in_corner = false;
        let inner = div().absolute().right_0().bottom_0().w(px(CHAT_W)).h(px(CHAT_H)).flex().flex_col().child(header).child(div().flex_1().min_h_0().flex().flex_col().child(body));
        let frame = div()
            .id("quill-corner-chat")
            .absolute()
            .right_0()
            .bottom_0()
            .w(px(CHAT_W))
            .h(px(CHAT_H))
            .overflow_hidden()
            .rounded(px(16.))
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border_strong)
            .shadow(t.shadow_raised())
            .occlude()
            .child(inner);
        // it grows out of the button's corner (GPUI cannot scale a div: the frame's size grows, its content
        // stays put, anchored at the bottom right) and goes back the same way
        let opening = self.look.open.is_open();
        let still = t.reduce_motion;
        let (dur, ease) = if opening { (Duration::from_millis(320), t.ease_emphasized) } else { (Duration::from_millis(220), t.ease_in) };
        frame
            .with_animation(replay_id("quill-corner-chat-a", self.look.open.epoch()), anim(t, dur, ease), move |e, v| {
                let p = if opening { v } else { 1. - v };
                let k = if still { 1. } else { p.max(0.) };
                e.w(px(BTN + (CHAT_W - BTN) * k)).h(px(BTN + (CHAT_H - BTN) * k)).opacity((p * 1.6).clamp(0., 1.))
            })
            .into_any_element()
    }

    /// The small chat before the first question: Quill says hello, the suggestions for this page, and the
    /// composer below (drawn by `render_conversation`).
    pub(crate) fn render_corner_greeting(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let hi = self.look.hi.clone();
        let face = self.mascot_face(hi, "quill-corner-hi", cx);
        let page = self.context_page(Surface::Panel);
        let line = match &page {
            Some(p) => folio_i18n::tr!("quillui-misc-greet-page", title = p.title.as_str()),
            None => folio_i18n::tr!("quillui-misc-greet"),
        };
        // the panel's live suggestions (suggest.rs): the same conversation, the same page
        let sugg_ctx = match (&self.nb, self.locked) {
            (Some(nb), false) => Some(super::suggest::SuggestContext { db: nb.db.clone(), page }),
            _ => None,
        };
        let sugg = self.sugg_panel.clone();
        sugg.update(cx, |l, cx| l.set_context(sugg_ctx, cx));
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_1)
            .child(face)
            .child(div().text_center().font_family(t.title_family()).text_size(t.text_xl).line_height(relative(1.3)).text_color(t.text_strong).child(line))
            .child(div().pt(t.space_3).w_full().child(sugg));
        fade_in(body, replay_id("quill-corner-hi-in", self.look.open.epoch()), t).into_any_element()
    }
}

#[derive(Clone, Copy)]
enum MenuItem {
    Panel,
    /// In the rail, or floating again.
    Rail,
    HidePage,
    HideAlways,
    Settings,
}

fn menu_row(id: impl Into<gpui::ElementId>, icon: IconName, label: &str, enabled: bool, t: &folio_ui::Tokens) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(9.))
        .px(px(9.))
        .py(px(6.))
        .rounded(t.radius_sm)
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
        .when(!enabled, |d| d.opacity(t.disabled_opacity))
        .child(Icon::new(icon).size(t.icon_sm).color(t.text_muted))
        .child(label.to_string())
}
