//! The screens of «Mover a Aplicaciones» (macOS) and «Añadir a las aplicaciones» (Linux): the same scene as the
//! Windows installer (`folio_ui::guide::Guide`: the landscape, Quill on the hill with a line, a card at the right),
//! shown over the window at startup, before the first use or the notebook. Reference: `crates/ui/mockup/instalador/`
//! (the `MAC` and `LNX` screens of its script), in both languages. The logic is `relocate.rs`; this only shows it.
//!
//! macOS: Mover · Ya hay uno (más antiguo: «Sustituir y abrir»; igual o más nuevo: «Abrir el de Aplicaciones») ·
//! Moviendo · Listo · Ahora no. Linux: Añadir · Ya hay uno · Añadiendo · Añadido · Ahora no.
//!
//! - After a move the copy in its place is started with `--relocated` and shows «Listo» (`RelocateView::arrived`);
//!   «Empezar» goes on to the first use or the notebook, as if nothing had come before.
//! - «Ahora no» is remembered for this version (`Settings::relocate_declined`); Ajustes › Actualizaciones offers
//!   the move again while the copy stays out of its place (`FolioApp::relocate_from_settings`).
//! - The language button switches Folio's language live (like the selector of the welcome), Quill comments on it.
//! - Motion: the guide's own (the line word by word, the sun rising with the progress, Quill's gestures); the card
//!   fades in with each screen; with «Reducir movimiento» the line and the sun jump and nothing slides.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use folio_ui::guide::Guide;
use folio_ui::mascot::{Gesture, Mode};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::surfaces::CalloutTone;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FontWeight, SharedString, Task, Window, div, px, relative};

use crate::app::FolioApp;
use crate::relocate::{self, Candidate, Kind, Reason};

/// Where the card is: the screens of the mockup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// «Pon Folio en Aplicaciones» / «Añade Folio a tus aplicaciones».
    Offer,
    /// An older copy is already in its place: it is replaced.
    Replace,
    /// The one in its place is the same or newer: it is opened instead.
    Newer,
    Moving,
    Done,
    Later,
    Error(String),
}

/// What the view tells the app.
pub enum RelocateEvent {
    /// «Empezar»: the normal start goes on (first use or notebook).
    Finished,
    /// «Ahora no»: remember it for this version.
    Declined,
    /// The language button: the code to keep in the settings.
    Language(String),
    /// The copy in its place is starting: Folio quits.
    Quit,
}

pub struct RelocateView {
    guide: Entity<Guide>,
    /// What would be moved; `None` after a move (this copy is the one in its place).
    cand: Option<Candidate>,
    kind: Kind,
    /// The move started from a mounted disk (macOS): «Listo» says the disk was ejected.
    from_disk: bool,
    screen: Screen,
    /// 0..=1000, written by the thread that copies.
    progress: Arc<AtomicU32>,
    task: Option<Task<()>>,
    _wake: Option<Task<()>>,
}

impl EventEmitter<RelocateEvent> for RelocateView {}

impl RelocateView {
    /// The offer for a copy that is out of its place.
    pub fn offer(cand: Candidate, cx: &mut Context<Self>) -> Self {
        let screen = match cand.existing.as_ref().map(|e| e.relation) {
            Some(r) if r.keep_installed() => Screen::Newer,
            Some(_) => Screen::Replace,
            None => Screen::Offer,
        };
        Self::build(cand.kind, Some(cand), screen, cx)
    }

    /// The copy that took over after a move: «Listo».
    pub fn arrived(kind: Kind, from_disk: bool, cx: &mut Context<Self>) -> Self {
        let mut v = Self::build(kind, None, Screen::Done, cx);
        v.from_disk = from_disk;
        v
    }

    fn build(kind: Kind, cand: Option<Candidate>, screen: Screen, cx: &mut Context<Self>) -> Self {
        let guide = cx.new(Guide::new);
        let mut v = Self {
            guide,
            from_disk: cand.as_ref().is_some_and(|c| c.reason == Reason::Volume),
            cand,
            kind,
            screen: screen.clone(),
            progress: Arc::new(AtomicU32::new(0)),
            task: None,
            _wake: None,
        };
        // Quill sleeps on the hill and wakes up with its first line (the mockup's `wake2`).
        v.guide.update(cx, |g, cx| g.set_mode(Mode::Sleeping, cx));
        if screen == Screen::Done {
            v.guide.update(cx, |g, cx| g.set_progress(1., cx));
        }
        let wake = if folio_ui::tokens(cx).reduce_motion { Duration::from_millis(60) } else { Duration::from_millis(900) };
        v._wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wake).await;
            this.update(cx, |this, cx| this.say_line(cx)).ok();
        }));
        v
    }

    /// Quill's line for the screen it is on, with its mode and gesture.
    fn line(&self) -> (String, Mode, Option<Gesture>) {
        use folio_i18n::tr;
        let mac = self.kind == Kind::Mac;
        match &self.screen {
            Screen::Offer => (if mac { tr!("relocate-mac-q-move") } else { tr!("relocate-linux-q-add") }, Mode::Idle, Some(Gesture::Hello)),
            Screen::Replace => (if mac { tr!("relocate-mac-q-replace") } else { tr!("relocate-linux-q-replace") }, Mode::Idle, Some(Gesture::Hello)),
            Screen::Newer => (if mac { tr!("relocate-mac-q-newer") } else { tr!("relocate-linux-q-newer") }, Mode::Idle, Some(Gesture::Hello)),
            Screen::Moving => (if mac { tr!("relocate-mac-q-moving") } else { tr!("relocate-linux-q-adding") }, Mode::Writing, None),
            Screen::Done => (if mac { tr!("relocate-mac-q-moved") } else { tr!("relocate-linux-q-done") }, Mode::Idle, Some(Gesture::Happy)),
            Screen::Later => (if mac { tr!("relocate-mac-q-later") } else { tr!("relocate-linux-q-later") }, Mode::Idle, Some(Gesture::Oops)),
            Screen::Error(_) => (tr!("relocate-q-error"), Mode::Idle, Some(Gesture::Oops)),
        }
    }

    fn say_line(&mut self, cx: &mut Context<Self>) {
        let (text, mode, gesture) = self.line();
        self.guide.update(cx, |g, cx| g.say(text, mode, gesture, cx));
    }

    /// A new screen: the card's content fades in again and Quill says its line.
    fn go(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.screen = screen;
        self.guide.update(cx, |g, cx| g.turn(cx));
        self.say_line(cx);
        cx.notify();
    }

    // -- what the buttons do ----------------------------------------------------------------------------------

    /// «Mover a Aplicaciones» / «Añadir» / «Sustituir y abrir»: copy on a thread of its own; the sun rises with it.
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(cand) = self.cand.clone() else { return };
        self.progress.store(0, Ordering::SeqCst);
        self.go(Screen::Moving, cx);
        let prog = self.progress.clone();
        let (tx, mut rx) = futures::channel::oneshot::channel();
        std::thread::Builder::new()
            .name("folio-relocate".into())
            .spawn(move || {
                let p = prog.clone();
                let r = relocate::relocate(&cand, &move |f| p.store((f.clamp(0., 1.) * 1000.) as u32, Ordering::SeqCst));
                let _ = tx.send(r);
            })
            .ok();
        let prog = self.progress.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let p = prog.load(Ordering::SeqCst) as f32 / 1000.;
                let done = match rx.try_recv() {
                    Ok(Some(r)) => Some(r),
                    Ok(None) => None,
                    Err(_) => Some(Err(folio_i18n::tr!("relocate-error-copy", app = relocate::title()))),
                };
                let finished = done.is_some();
                let alive = this
                    .update(cx, move |this, cx| {
                        this.guide.update(cx, |g, cx| g.set_progress(p, cx));
                        cx.notify();
                        if let Some(r) = done {
                            this.moved(r, cx);
                        }
                    })
                    .is_ok();
                if finished || !alive {
                    break;
                }
            }
        }));
    }

    fn moved(&mut self, r: relocate::Result<relocate::Relaunch>, cx: &mut Context<Self>) {
        match r {
            Ok(r) if r.spawned => cx.emit(RelocateEvent::Quit),
            Ok(_) => self.go(Screen::Done, cx),
            Err(e) => self.go(Screen::Error(e), cx),
        }
    }

    /// «Abrir el de Aplicaciones»: the installed copy is as good as this one.
    fn open_installed(&mut self, cx: &mut Context<Self>) {
        let Some(cand) = self.cand.clone() else { return };
        match relocate::open_existing(&cand) {
            Ok(r) if r.spawned => cx.emit(RelocateEvent::Quit),
            Ok(_) => self.go(Screen::Done, cx),
            Err(e) => self.go(Screen::Error(e), cx),
        }
    }

    /// «Ahora no».
    fn not_now(&mut self, cx: &mut Context<Self>) {
        cx.emit(RelocateEvent::Declined);
        self.go(Screen::Later, cx);
    }

    /// «Volver» from «Ahora no»: the offer again.
    fn back(&mut self, cx: &mut Context<Self>) {
        let screen = match self.cand.as_ref().and_then(|c| c.existing.as_ref()).map(|e| e.relation) {
            Some(r) if r.keep_installed() => Screen::Newer,
            Some(_) => Screen::Replace,
            None => Screen::Offer,
        };
        self.go(screen, cx);
    }

    /// The language button: the other language, at once, and Quill says so.
    fn toggle_language(&mut self, cx: &mut Context<Self>) {
        let next = match folio_i18n::lang() {
            folio_i18n::Lang::Es => folio_i18n::Lang::En,
            folio_i18n::Lang::En => folio_i18n::Lang::Es,
        };
        folio_i18n::set_lang(next);
        self.guide.update(cx, |g, cx| g.say(folio_i18n::tr!("relocate-q-language"), Mode::Idle, Some(Gesture::Happy), cx));
        cx.emit(RelocateEvent::Language(next.code().to_string()));
        cx.refresh_windows();
    }

    // -- the card ---------------------------------------------------------------------------------------------

    fn pair(&self, t: &Tokens, moving: bool) -> AnyElement {
        let tile = |icon: IconName, accent: bool| {
            div()
                .size(px(52.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(14.))
                .border_1()
                .border_color(if accent { t.accent_border } else { t.border })
                .bg(if accent { t.accent_soft } else { t.surface_raised })
                .child(Icon::new(icon).size(px(26.)).color(if accent { t.accent_text } else { t.text_secondary }))
        };
        let there = if self.kind == Kind::Mac { IconName::Folder } else { IconName::LayoutGrid };
        let arrow = div().child(Icon::new(IconName::ArrowRight).size(t.icon_xl).color(if moving { t.accent_text } else { t.text_faint }));
        div().flex().items_center().gap(t.space_3).child(tile(IconName::Leaf, true)).child(arrow).child(tile(there, false)).into_any_element()
    }

    fn lead(&self, t: &Tokens, text: impl Into<SharedString>) -> AnyElement {
        div().text_size(t.text_body).line_height(relative(1.5)).text_color(t.text_secondary).child(text.into()).into_any_element()
    }

    fn title(&self, t: &Tokens, text: impl Into<SharedString>, big: bool) -> AnyElement {
        div()
            .font_family(t.serif.clone())
            .text_size(if big { t.text_h2 + px(4.) } else { t.text_h2 })
            .line_height(relative(1.15))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text_strong)
            .child(text.into())
            .into_any_element()
    }

    fn fact(&self, t: &Tokens, icon: IconName, text: impl Into<SharedString>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .child(Icon::new(icon).size(t.icon_md).color(t.accent_text))
            .child(text.into())
            .into_any_element()
    }

    fn lang_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let other = match folio_i18n::lang() {
            folio_i18n::Lang::Es => folio_i18n::Lang::En,
            folio_i18n::Lang::En => folio_i18n::Lang::Es,
        };
        div()
            .flex()
            .justify_end()
            .child(Button::new("relocate-lang", other.native_name()).ghost().sm().icon(IconName::Languages).on_click(cx.listener(|this, _, _, cx| this.toggle_language(cx))))
            .into_any_element()
    }

    /// The buttons at the bottom: left, middle and the main one at the right.
    fn foot(&self, back: Option<AnyElement>, later: Option<AnyElement>, main: AnyElement, t: &Tokens) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .children(back)
            .child(div().flex_1())
            .children(later)
            .child(main)
            .into_any_element()
    }

    fn not_now_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("relocate-later", folio_i18n::tr!("relocate-not-now")).ghost().size(ControlSize::Lg).on_click(cx.listener(|this, _, _, cx| this.not_now(cx))).into_any_element()
    }

    fn start_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("relocate-start", folio_i18n::tr!("relocate-start"))
            .primary()
            .size(ControlSize::Xl)
            .trailing_icon(IconName::ArrowRight)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(RelocateEvent::Finished)))
            .into_any_element()
    }

    fn card(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        use folio_i18n::tr;
        let app = relocate::title();
        let mac = self.kind == Kind::Mac;
        let mut col = div().size_full().flex().flex_col().gap(t.space_3).px(px(26.)).pt(px(14.)).pb(px(22.));
        col = col.child(self.lang_button(cx));
        match self.screen.clone() {
            Screen::Offer => {
                let (title, lead, main) = if mac {
                    let lead = match self.cand.as_ref().map(|c| c.reason) {
                        Some(Reason::Downloads) => tr!("relocate-mac-lead-downloads"),
                        Some(Reason::Translocated) => tr!("relocate-mac-lead-temporary"),
                        _ => tr!("relocate-mac-lead-volume"),
                    };
                    (tr!("relocate-mac-title", app = app), lead, tr!("relocate-mac-move"))
                } else {
                    (tr!("relocate-linux-title", app = app), tr!("relocate-linux-lead"), tr!("relocate-linux-add"))
                };
                col = col.child(self.pair(t, false)).child(self.title(t, title, true)).child(self.lead(t, lead));
                if !mac {
                    col = col.child(self.fact(t, IconName::Folder, tr!("relocate-linux-fact-folder")));
                }
                col = col.child(self.fact(t, IconName::ShieldCheck, tr!("relocate-keep-notebooks"))).child(div().flex_1());
                let go = Button::new("relocate-go", main).primary().size(ControlSize::Xl).trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.start(cx)));
                col = col.child(self.foot(None, Some(self.not_now_button(cx)), go.into_any_element(), t));
            }
            Screen::Replace | Screen::Newer => {
                let newer = self.screen == Screen::Newer;
                let existing = self.cand.as_ref().and_then(|c| c.existing.clone());
                let versions = existing.as_ref().and_then(|e| e.version.clone()).map(|v| tr!("relocate-versions", from = v.as_str(), to = relocate::my_version()));
                let chip = div().flex().child(
                    Chip::new(format!("{}: {}", if mac { tr!("relocate-in-apps") } else { tr!("relocate-in-menu") }, versions.unwrap_or_else(|| "?".into()))).icon(IconName::RefreshCw),
                );
                let (title, note, main) = match (mac, newer) {
                    (true, false) => (tr!("relocate-mac-replace-title", app = app), tr!("relocate-mac-replace-note"), tr!("relocate-mac-replace")),
                    (true, true) => (tr!("relocate-mac-newer-title"), tr!("relocate-mac-newer-note"), tr!("relocate-mac-open-existing")),
                    (false, false) => (tr!("relocate-linux-replace-title", app = app), tr!("relocate-linux-replace-note"), tr!("relocate-linux-replace")),
                    (false, true) => (tr!("relocate-linux-newer-title"), tr!("relocate-linux-newer-note"), tr!("relocate-linux-open-existing")),
                };
                col = col
                    .child(self.pair(t, false))
                    .child(chip)
                    .child(self.title(t, title, false))
                    .child(Callout::new().tone(CalloutTone::Accent).icon(IconName::ShieldCheck).text(note))
                    .child(div().flex_1());
                let go = Button::new("relocate-go", main).primary().size(ControlSize::Xl).trailing_icon(IconName::ArrowRight).on_click(cx.listener(move |this, _, _, cx| {
                    if newer { this.open_installed(cx) } else { this.start(cx) }
                }));
                col = col.child(self.foot(None, Some(self.not_now_button(cx)), go.into_any_element(), t));
            }
            Screen::Moving => {
                let p = self.progress.load(Ordering::SeqCst) as f32 / 1000.;
                let (title, msg) = if mac {
                    (tr!("relocate-mac-moving"), if p > 0.9 { tr!("relocate-mac-reopening") } else { tr!("relocate-mac-copying", app = app) })
                } else {
                    (tr!("relocate-linux-adding"), String::new())
                };
                col = col.child(self.pair(t, true)).child(self.title(t, title, false)).child(ProgressBar::new(p).tone(Tone::Accent).animated("relocate-bar"));
                if !msg.is_empty() {
                    col = col.child(self.lead(t, msg));
                }
            }
            Screen::Done => {
                let (title, lead) = if mac {
                    (tr!("relocate-mac-moved-title", app = app), if self.from_disk { tr!("relocate-mac-moved-lead-disk") } else { tr!("relocate-mac-moved-lead") })
                } else {
                    (tr!("relocate-linux-done-title", app = app), tr!("relocate-linux-done-lead"))
                };
                let ok = div()
                    .size(px(52.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(t.accent_soft)
                    .child(Icon::new(IconName::Check).size(px(28.)).color(t.accent_text));
                col = col.child(ok).child(self.title(t, title, false)).child(self.lead(t, lead)).child(div().flex_1());
                col = col.child(self.foot(None, None, self.start_button(cx), t));
            }
            Screen::Later => {
                let lead = if mac { tr!("relocate-mac-later-lead", app = app) } else { tr!("relocate-linux-later-lead", app = app) };
                col = col.child(self.title(t, tr!("relocate-later-title"), false)).child(self.lead(t, lead)).child(div().flex_1());
                let back = Button::new("relocate-back", tr!("relocate-back")).ghost().size(ControlSize::Lg).icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.back(cx)));
                col = col.child(self.foot(Some(back.into_any_element()), None, self.start_button(cx), t));
            }
            Screen::Error(e) => {
                col = col
                    .child(self.title(t, tr!("relocate-error-title"), false))
                    .child(self.lead(t, tr!("relocate-error-lead", error = e.as_str())))
                    .child(div().flex_1());
                let retry = Button::new("relocate-retry", tr!("relocate-retry")).primary().size(ControlSize::Xl).icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.start(cx)));
                col = col.child(self.foot(None, Some(self.not_now_button(cx)), retry.into_any_element(), t));
            }
        }
        col.into_any_element()
    }
}

impl gpui::Render for RelocateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = folio_ui::tokens(cx).clone();
        let card = self.card(&t, cx);
        let stage = self.guide.clone().update(cx, |g, cx| g.compose(card, window, cx));
        let root = div()
            .id("relocate-root")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(t.bg_content)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .child(stage);
        fade_in(root, replay_id("relocate-root-in", 0), &t).into_any_element()
    }
}

// -- in the app ---------------------------------------------------------------------------------------------

impl FolioApp {
    /// At startup, before the first use or the notebook: the screens of a move (`relocate.rs`). Never when
    /// started hidden (`--background`) and never twice.
    pub(crate) fn offer_relocate(&mut self, cx: &mut Context<Self>) {
        if std::env::args().any(|a| a == "--background") {
            return;
        }
        let arrival = relocate::arrival();
        if arrival.relocated {
            let kind = relocate::test_mode().map(|(k, _)| k).unwrap_or(if cfg!(target_os = "macos") { Kind::Mac } else { Kind::Linux });
            let from_disk = arrival.eject.is_some();
            self.show_relocate(move |cx| RelocateView::arrived(kind, from_disk, cx), cx);
            return;
        }
        let cand = relocate::candidate();
        self.sec.relocate_candidate = cand.clone();
        let Some(cand) = cand.filter(|_| !relocate::declined(self.settings.relocate_declined.as_deref())) else { return };
        crate::diag::info("relocate: this copy is out of its place, offering to move it", &[("reason", crate::diag::text(format!("{:?}", cand.reason).to_lowercase()))]);
        self.show_relocate(move |cx| RelocateView::offer(cand, cx), cx);
    }

    /// Ajustes › Actualizaciones: «Mover a Aplicaciones» / «Añadir a las aplicaciones» (even after «Ahora no»).
    pub(crate) fn relocate_from_settings(&mut self, cx: &mut Context<Self>) {
        let Some(cand) = self.sec.relocate_candidate.clone() else { return };
        if self.sec.relocate.is_some() {
            return;
        }
        // Ajustes closes: the screens cover the window.
        self.sec.settings = None;
        self.sec.settings_sub = None;
        self.show_relocate(move |cx| RelocateView::offer(cand, cx), cx);
    }

    fn show_relocate(&mut self, make: impl FnOnce(&mut Context<RelocateView>) -> RelocateView, cx: &mut Context<Self>) {
        let view = cx.new(make);
        self.sec.relocate_sub = Some(cx.subscribe(&view, |this, _, ev: &RelocateEvent, cx| match ev {
            RelocateEvent::Finished => {
                this.sec.relocate = None;
                this.sec.relocate_sub = None;
                cx.notify();
            }
            RelocateEvent::Declined => {
                let mut s = this.settings.clone();
                s.relocate_declined = Some(relocate::my_version().to_string());
                this.save_relocate_settings(s, cx);
            }
            RelocateEvent::Language(code) => {
                let mut s = this.settings.clone();
                s.language = Some(code.clone());
                this.save_relocate_settings(s, cx);
            }
            RelocateEvent::Quit => crate::shell::quit_now(cx),
        }));
        self.sec.relocate = Some(view);
        cx.notify();
    }

    fn save_relocate_settings(&mut self, s: crate::prefs::Settings, cx: &mut Context<Self>) {
        let system = folio_ui::tokens(cx).appearance;
        self.apply_settings(s, system, cx);
    }

    /// The entry of Ajustes › Actualizaciones, when this copy is out of its place: (title, detail, button).
    pub(crate) fn relocate_entry(&self) -> Option<(String, String)> {
        let c = self.sec.relocate_candidate.as_ref()?;
        Some(match c.kind {
            Kind::Mac => (folio_i18n::tr!("relocate-settings-mac-title"), folio_i18n::tr!("relocate-settings-mac-detail")),
            Kind::Linux => (folio_i18n::tr!("relocate-settings-linux-title"), folio_i18n::tr!("relocate-settings-linux-detail")),
        })
    }
}
