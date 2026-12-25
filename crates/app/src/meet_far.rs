//! Meetings heard by Quill Cloud (docs/QUILL_CLOUD.md, mockup `crates/ui/mockup/quill-voz/`): where to transcribe, in the
//! sheet and in «Transcribir otra vez»; and following it piece by piece, with what to do when it stops halfway. The recording
//! is kept as one to finish (`Recoverable`): once all of it is heard, or when the person wants no more, this computer's engine
//! does the rest.

use folio_i18n::tr;
use folio_llm::ErrorKind;
use folio_quill::cloud::{self, What};
use folio_ui::motion::fade_in;
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, SharedString, Window, div};

use crate::app::FolioApp;
use crate::engine::Recoverable;
use crate::meeting_live::Phase;
use crate::quill::service::AfterConsent;

#[cfg(target_arch = "wasm32")]
mod hearing {
    //! Nothing is recorded in a browser.
    #[derive(Clone, Default)]
    pub struct Now {
        pub done: usize,
        pub of: usize,
        pub lines: Vec<folio_meeting::proto::Line>,
        pub end: Option<Result<(), (folio_llm::ErrorKind, String)>>,
    }
    #[derive(Clone)]
    pub struct Hearing;
    impl Hearing {
        pub fn start(_: std::path::PathBuf, _: bool, _: Vec<String>) -> Self {
            Self
        }
        pub fn now(&self) -> Now {
            Now::default()
        }
        pub fn stop(&self) {}
    }
}
#[cfg(not(target_arch = "wasm32"))]
use folio_quill::hearing;
pub use hearing::Hearing;

/// What waits for the permission to send a recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FarThen {
    /// «Empezar a grabar», with the sheet as it is.
    Start,
    /// The recording kept in this session.
    Go(String),
    /// The meeting shown, again.
    Again,
}

/// How the one being followed goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Far {
    pub session: String,
    pub done: usize,
    pub of: usize,
    /// It stopped before the end.
    pub stop: Option<(ErrorKind, String)>,
}

impl Far {
    pub fn new(session: String) -> Self {
        Self { session, done: 0, of: 0, stop: None }
    }

    pub fn fraction(&self) -> f32 {
        self.done as f32 / self.of.max(1) as f32
    }
}

fn eu(cx: &App) -> bool {
    crate::quill::inline_view::hub(cx).is_some_and(|h| h.read(cx).prefs.cloud_eu)
}

/// Quill Cloud can hear recordings, as far as is known now.
pub fn offered(cx: &App) -> bool {
    !cfg!(target_arch = "wasm32") && cloud::now().is_some_and(|i| cloud::offers(&i, What::Voice, eu(cx)))
}

/// It was chosen, and there is still who.
pub fn chosen(cx: &App) -> bool {
    crate::meeting_prefs::get(cx).far && offered(cx)
}

/// «22 gotas · quedan 1.412» for so much recording; `None`, nothing is counted.
pub fn cost(ms: i64) -> Option<String> {
    let i = cloud::now()?;
    let n = cloud::takes(&i, What::Voice, ms)?;
    Some(tr!("meet-far-cost", n = n, shown = number(n).as_str(), left = number(cloud::drops(cloud::left(i.ink.as_ref()?))).as_str()))
}

/// «Una hora gasta unas 210 gotas. Quedan 1.412.»
fn hour() -> String {
    let i = cloud::now().unwrap_or_default();
    match (cloud::takes(&i, What::Voice, 3_600_000), &i.ink) {
        (Some(n), Some(ink)) => tr!("meet-far-hour", n = number(n).as_str(), left = number(cloud::drops(cloud::left(ink))).as_str()),
        _ => tr!("meet-far-no-limit"),
    }
}

fn number(n: i64) -> String {
    crate::quill::context::thousands(n.max(0) as usize)
}

/// One of the two places, with its dot.
pub fn place(t: &Tokens, id: &'static str, icon: IconName, title: String, detail: String, on: bool, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    folio_ui::tap(id)
        .flex()
        .items_center()
        .gap(t.space_3)
        .w_full()
        .px(t.space_3)
        .py(t.space_2_5)
        .rounded(t.radius_lg)
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .bg(if on { t.accent_faint } else { t.surface })
        .cursor_pointer()
        .hover(|s| s.border_color(if on { t.accent } else { t.border_strong }))
        .child(Icon::new(icon).size(t.icon_md).color(if on { t.accent_text } else { t.text_muted }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail)),
        )
        .child(Radio::new(SharedString::from(format!("{id}-dot")), on))
        .on_click(f)
        .into_any_element()
}

impl FolioApp {
    /// «Transcripción» of the sheet, where Quill Cloud can do it too.
    pub(crate) fn meet_far_places(&self, gpu: bool, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !offered(cx) {
            return None;
        }
        let far = chosen(cx);
        let me = cx.entity();
        let pick = |v: bool| {
            let me = me.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                crate::meeting_prefs::update(cx, |p| p.far = v);
                me.update(cx, |_, cx| cx.notify());
            }
        };
        let col = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(place(t, "sheet-here", IconName::Monitor, tr!("meet-far-here"), if gpu { tr!("meet-far-here-gpu") } else { tr!("meet-far-here-cpu") }, !far, pick(false)))
            .child(place(t, "sheet-far", IconName::Cloud, "Quill Cloud".into(), tr!("meet-far-cloud-sub"), far, pick(true)))
            .children(far.then(|| fade_in(div().text_size(t.text_sm).text_color(t.text_muted).child(hour()), "sheet-far-hour", t)));
        Some(col.into_any_element())
    }

    /// Whether the recording may be sent; if not, it is asked, and `then` goes on.
    pub(crate) fn meet_far_may(&mut self, then: FarThen, cx: &mut Context<Self>) -> bool {
        let p = &self.quill.hub.read(cx).prefs;
        if cloud::now().is_none_or(|i| cloud::needed_of(&i, What::Voice, p.cloud_eu, &p.consent).is_empty()) {
            return true;
        }
        self.quill.hub.update(cx, |h, cx| h.ask_consent_to(folio_llm::ProviderKind::Cloud, None, AfterConsent::Recording(then), cx));
        false
    }

    pub(crate) fn meet_far_agreed(&mut self, then: FarThen, cx: &mut Context<Self>) {
        match then {
            FarThen::Start => self.meet_start(cx),
            FarThen::Go(id) => self.meet_far_go(&id, cx),
            FarThen::Again => self.meet_again(true, cx),
        }
    }

    /// Hear what is left of the recording being followed (`session`), or of one kept.
    pub(crate) fn meet_far_go(&mut self, session: &str, cx: &mut Context<Self>) {
        if self.meet.live.as_ref().is_none_or(|l| l.far.as_ref().is_none_or(|f| f.session != session)) {
            return self.meet_resume(session, true, cx);
        }
        if !self.meet_far_may(FarThen::Go(session.into()), cx) {
            // (declined, it stays as one to go on with)
            return self.meet_far_stopped(ErrorKind::Cancelled, String::new(), cx);
        }
        let Some(dir) = self.meet.sessions().map(|d| d.join(session)) else { return };
        let given = self.quill.hub.read(cx).prefs.consent.clone();
        if let Some(f) = self.meet.live.as_mut().and_then(|l| l.far.as_mut()) {
            f.stop = None;
        }
        self.meet.hearing = Some(Hearing::start(dir, eu(cx), given));
        self.meet_start_poll(cx);
        self.meet_sync_views(cx);
    }

    /// A step of the one being heard (from the loop that follows the engine). `false`: there is nothing to follow.
    pub(crate) fn meet_far_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.meet.live.as_ref().and_then(|l| l.far.as_ref()).map(|f| f.session.clone()) else { return true };
        let Some(h) = self.meet.hearing.clone() else {
            // just recorded
            self.meet_far_go(&session, cx);
            return self.meet.hearing.is_some();
        };
        let now = h.now();
        if let Some(l) = self.meet.live.as_mut() {
            l.segments = now.lines.iter().map(|x| crate::meeting::Segment { start_ms: Some(x.start_ms), end_ms: Some(x.end_ms), speaker: x.who().to_string(), text: x.text.clone() }).collect();
            if let Some(f) = &mut l.far {
                (f.done, f.of) = (now.done, now.of);
            }
        }
        match now.end {
            None => true,
            Some(Ok(())) => {
                self.meet_far_rest(cx);
                self.meet.live.as_ref().is_some_and(|l| l.far.is_none())
            }
            Some(Err((kind, message))) => {
                self.meet_far_stopped(kind, message, cx);
                false
            }
        }
    }

    /// It is kept, to go on with it later here or there; another one can be recorded meanwhile.
    fn meet_far_stopped(&mut self, kind: ErrorKind, message: String, cx: &mut Context<Self>) {
        self.meet.hearing = None;
        let Some(l) = self.meet.live.as_mut() else { return };
        let Some(f) = l.far.as_mut() else { return };
        f.stop = Some((kind, message));
        let kept = Recoverable {
            session_id: f.session.clone(),
            title: l.title.clone(),
            kept_ms: l.elapsed_ms,
            page_id: Some(l.page_id.clone()),
            block_id: Some(l.block_id.clone()),
            started_ms: Some(l.started_ms),
            far: true,
        };
        self.meet.keep(kept);
        self.meet_sync_views(cx);
    }

    pub(crate) fn meet_far_stop(&mut self) {
        if let Some(h) = &self.meet.hearing {
            h.stop();
        }
    }

    /// The engine of this computer does what is left: the lines and the audio, and hearing whatever was not.
    pub(crate) fn meet_far_rest(&mut self, cx: &mut Context<Self>) {
        self.meet.hearing = None;
        let Some(id) = self.meet.live.as_ref().and_then(|l| l.far.as_ref()).map(|f| f.session.clone()) else { return };
        match self.meet.recover_kept(&id, cx) {
            Ok(()) => {
                if let Some(l) = self.meet.live.as_mut() {
                    l.far = None;
                    l.phase = Phase::Processing;
                    // the engine tells them again
                    l.bookmarks.clear();
                }
                self.meet_start_poll(cx);
                self.meet_sync_views(cx);
            }
            Err(e) => {
                let why = crate::meetings_ui::problem_text(&e).body.to_string();
                self.meet_far_stopped(ErrorKind::Engine, why, cx);
            }
        }
    }
}

/// The card over the transcript while it is heard, and when it stopped.
pub fn card(f: &Far, t: &Tokens, on: impl Fn(FarCmd) -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>) -> AnyElement {
    let parts = || tr!("meet-far-done", n = f.done as i64, of = f.of.max(1) as i64);
    let words = |title: String, detail: String| {
        div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail))
    };
    let base = div().w_full().flex().flex_col().gap(t.space_3).p(t.space_4).rounded(t.radius_lg).border_1();
    let Some((kind, message)) = &f.stop else {
        let part = if f.of == 0 { tr!("meet-far-starting") } else { tr!("meet-far-part", n = (f.done + 1).min(f.of) as i64, of = f.of as i64) };
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.accent).spin(true))
            .child(words(tr!("meet-far-doing"), part))
            .child(Button::new("far-stop", tr!("meet-far-stop")).outline().sm().icon(IconName::Square).on_click(on(FarCmd::Stop)));
        return fade_in(base.border_color(t.border).bg(t.surface).child(head).child(ProgressBar::new(f.fraction()).tone(Tone::Accent).animated("far-bar")), "far-doing", t).into_any_element();
    };
    let ink = (*kind == ErrorKind::Ink).then(|| cloud::now().and_then(|i| i.ink)).flatten();
    let title = match kind {
        ErrorKind::Cancelled => tr!("meet-far-stopped"),
        ErrorKind::Ink => match ink.as_ref().filter(|i| i.month > 0 && i.renews_ms > 0) {
            Some(i) => tr!("meet-far-no-ink-until", date = crate::cloud::account_dialog::day(i.renews_ms).as_str()),
            None => message.clone(),
        },
        _ => message.clone(),
    };
    let buttons = div()
        .flex()
        .flex_wrap()
        .gap(t.space_2)
        .child(Button::new("far-here", tr!("meet-far-finish-here")).primary().sm().icon(IconName::Monitor).on_click(on(FarCmd::Here)))
        .child(match ink.as_ref().and_then(|i| i.page.clone()) {
            Some(page) => Button::new("far-buy", tr!("quillset-cloud-buy")).outline().sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, &page)),
            None => Button::new("far-retry", if *kind == ErrorKind::Cancelled { tr!("meet-far-go-on") } else { tr!("common-retry") }).outline().sm().icon(IconName::RefreshCw).on_click(on(FarCmd::Retry)),
        });
    let head = div().flex().items_start().gap(t.space_3).child(Icon::new(IconName::TriangleAlert).size(t.icon_md).color(t.warning)).child(words(title, parts()));
    fade_in(base.border_color(t.warning_border).bg(t.warning_soft).child(head).child(buttons), "far-stopped", t).into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FarCmd {
    Stop,
    Retry,
    /// «Terminar en este equipo».
    Here,
}
