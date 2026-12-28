//! «Llamada detectada» (mockup `crates/ui/mockup/calendario`, section 11.4): when a meeting app starts using the
//! microphone, Folio asks whether to record the call. It never records by itself and never listens: it only asks the
//! system which programs capture from a microphone (`folio_meeting::calls`), every few seconds, while a notebook is
//! open and unlocked and «Detectar llamadas» is on (Ajustes › Reuniones, on by default).
//!
//! What counts as a call:
//! - A meeting app (Teams, Zoom, Webex, Slack, Discord…) using the microphone for [`APP_AFTER`].
//! - A browser using it for [`BROWSER_AFTER`], or for [`EVENT_AFTER`] while an event with a meeting link is on.
//! - A program the system does not name (older macOS), only while an event with a meeting link is on.
//!
//! One question per call: «Grabar», «Ahora no» (not asked again for this call) or «No preguntar más por …» (that
//! program, until it is taken off the list in Ajustes). A call ends when its program stops using the microphone for
//! [`FORGET_AFTER`]. While Folio records, nothing is asked. If an event is on, the meeting takes its name and its
//! prepared note (`cal_meet.rs`); otherwise it is «Llamada de Teams».

use std::collections::{HashMap, HashSet};
use web_time::{Duration, Instant};

use folio_core::calendar::JoinKind;
use folio_meeting::calls::MicUser;
use folio_ui::motion::{Edge, Presence, present};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{AnyElement, Context, Global, InteractiveElement, ParentElement, SharedString, Styled, Task, div, prelude::*, px};

use crate::app::FolioApp;
use crate::cal_meet::EventRef;
use crate::clock::Clock;
use crate::engine::StartConfig;
use crate::meetings_glue::Target;

/// How often the system is asked.
const EVERY: Duration = Duration::from_secs(3);
/// A meeting app using the microphone this long is a call.
pub const APP_AFTER: i64 = 5_000;
/// A browser using it this long is a call (Meet, Teams or Zoom on the web), without an event on.
pub const BROWSER_AFTER: i64 = 45_000;
/// With an event with a meeting link on, a browser (or an unnamed program) this long.
pub const EVENT_AFTER: i64 = 5_000;
/// A call is over when its program has not used the microphone for this long.
pub const FORGET_AFTER: i64 = 60_000;
/// The card leaves when its program has not used the microphone for this long.
const CARD_GONE_AFTER: i64 = 10_000;

// ------------------------------------------------------------------------------ programs

/// A program a call can come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Teams,
    Zoom,
    Webex,
    Slack,
    Discord,
    Skype,
    FaceTime,
    WhatsApp,
    GoTo,
    Chrome,
    Edge,
    Firefox,
    Brave,
    Opera,
    Vivaldi,
    Arc,
    Safari,
    /// The system says the microphone is in use but not by whom.
    Unknown,
}

/// Executable names, bundle ids and application names of each program, lowercase. A program matches when its
/// executable or name is one of these, or starts with one followed by «.» or « » (helpers: `com.google.chrome.helper`).
const KNOWN: &[(&str, Service)] = &[
    ("ms-teams", Service::Teams),
    ("msteams", Service::Teams),
    ("teams", Service::Teams),
    ("microsoft teams", Service::Teams),
    ("com.microsoft.teams2", Service::Teams),
    ("com.microsoft.teams", Service::Teams),
    ("zoom", Service::Zoom),
    ("zoom.us", Service::Zoom),
    ("us.zoom.xos", Service::Zoom),
    ("zoom meetings", Service::Zoom),
    ("webex", Service::Webex),
    ("ciscowebexstart", Service::Webex),
    ("atmgr", Service::Webex),
    ("cisco webex meetings", Service::Webex),
    ("com.cisco.webexmeetingsapp", Service::Webex),
    ("com.webex.meetingmanager", Service::Webex),
    ("slack", Service::Slack),
    ("com.tinyspeck.slackmacgap", Service::Slack),
    ("discord", Service::Discord),
    ("com.hnc.discord", Service::Discord),
    ("skype", Service::Skype),
    ("com.skype.skype", Service::Skype),
    ("facetime", Service::FaceTime),
    ("com.apple.facetime", Service::FaceTime),
    ("whatsapp", Service::WhatsApp),
    ("net.whatsapp.whatsapp", Service::WhatsApp),
    ("g2mcomm", Service::GoTo),
    ("gotomeeting", Service::GoTo),
    ("goto", Service::GoTo),
    ("com.logmein.gotomeeting", Service::GoTo),
    ("chrome", Service::Chrome),
    ("google-chrome", Service::Chrome),
    ("google chrome", Service::Chrome),
    ("com.google.chrome", Service::Chrome),
    ("chromium", Service::Chrome),
    ("chromium-browser", Service::Chrome),
    ("org.chromium.chromium", Service::Chrome),
    ("msedge", Service::Edge),
    ("microsoft-edge", Service::Edge),
    ("microsoft edge", Service::Edge),
    ("com.microsoft.edgemac", Service::Edge),
    ("firefox", Service::Firefox),
    ("firefox-esr", Service::Firefox),
    ("org.mozilla.firefox", Service::Firefox),
    ("brave", Service::Brave),
    ("brave-browser", Service::Brave),
    ("com.brave.browser", Service::Brave),
    ("opera", Service::Opera),
    ("com.operasoftware.opera", Service::Opera),
    ("vivaldi", Service::Vivaldi),
    ("com.vivaldi.vivaldi", Service::Vivaldi),
    ("arc", Service::Arc),
    ("company.thebrowser.browser", Service::Arc),
    ("safari", Service::Safari),
    ("com.apple.safari", Service::Safari),
    ("com.apple.webkit.gpu", Service::Safari),
];

impl Service {
    /// Stored in «No preguntar más» (`meetings.json`).
    pub fn id(self) -> &'static str {
        match self {
            Service::Teams => "teams",
            Service::Zoom => "zoom",
            Service::Webex => "webex",
            Service::Slack => "slack",
            Service::Discord => "discord",
            Service::Skype => "skype",
            Service::FaceTime => "facetime",
            Service::WhatsApp => "whatsapp",
            Service::GoTo => "goto",
            Service::Chrome => "chrome",
            Service::Edge => "edge",
            Service::Firefox => "firefox",
            Service::Brave => "brave",
            Service::Opera => "opera",
            Service::Vivaldi => "vivaldi",
            Service::Arc => "arc",
            Service::Safari => "safari",
            Service::Unknown => "unknown",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        ALL.iter().copied().find(|s| s.id() == id)
    }

    /// As the screens say it.
    pub fn name(self) -> &'static str {
        match self {
            Service::Teams => "Microsoft Teams",
            Service::Zoom => "Zoom",
            Service::Webex => "Webex",
            Service::Slack => "Slack",
            Service::Discord => "Discord",
            Service::Skype => "Skype",
            Service::FaceTime => "FaceTime",
            Service::WhatsApp => "WhatsApp",
            Service::GoTo => "GoTo Meeting",
            Service::Chrome => "Chrome",
            Service::Edge => "Edge",
            Service::Firefox => "Firefox",
            Service::Brave => "Brave",
            Service::Opera => "Opera",
            Service::Vivaldi => "Vivaldi",
            Service::Arc => "Arc",
            Service::Safari => "Safari",
            Service::Unknown => folio_i18n::tr_static!("meet-call-unknown-app"),
        }
    }

    pub fn is_browser(self) -> bool {
        matches!(self, Service::Chrome | Service::Edge | Service::Firefox | Service::Brave | Service::Opera | Service::Vivaldi | Service::Arc | Service::Safari)
    }

    /// The service of a meeting link, when it is this program's (a Teams link and the Teams app).
    pub(crate) fn matches(self, kind: JoinKind) -> bool {
        matches!((self, kind), (Service::Teams, JoinKind::Teams) | (Service::Zoom, JoinKind::Zoom) | (Service::Webex, JoinKind::Webex))
    }
}

const ALL: &[Service] = &[
    Service::Teams,
    Service::Zoom,
    Service::Webex,
    Service::Slack,
    Service::Discord,
    Service::Skype,
    Service::FaceTime,
    Service::WhatsApp,
    Service::GoTo,
    Service::Chrome,
    Service::Edge,
    Service::Firefox,
    Service::Brave,
    Service::Opera,
    Service::Vivaldi,
    Service::Arc,
    Service::Safari,
    Service::Unknown,
];

/// The program a microphone user is, if it can hold a call. Others (dictation, recorders, games…) are ignored.
pub fn classify(u: &MicUser) -> Option<Service> {
    if u.pid == 0 && u.exe.is_empty() && u.name.is_empty() {
        return Some(Service::Unknown);
    }
    let fits = |s: &str, needle: &str| s == needle || s.strip_prefix(needle).is_some_and(|rest| rest.starts_with('.') || rest.starts_with(' '));
    let exe = u.exe.trim().to_lowercase();
    let exe = exe.strip_suffix(".exe").unwrap_or(&exe).to_string();
    let name = u.name.trim().to_lowercase();
    KNOWN.iter().find(|(needle, _)| (!exe.is_empty() && fits(&exe, needle)) || (!name.is_empty() && fits(&name, needle))).map(|(_, s)| *s)
}

// ------------------------------------------------------------------------------ when it is a call

/// A program using the microphone: since when, and when last seen.
#[derive(Clone, Copy, Debug)]
struct Seen {
    since: i64,
    last: i64,
}

/// A call: the program and its process.
pub type CallKey = (Service, u32);

/// Follows who uses the microphone and says when a call starts, once per call.
#[derive(Default)]
pub struct Detector {
    seen: HashMap<CallKey, Seen>,
    asked: HashSet<CallKey>,
}

impl Detector {
    /// One look at `now` (ms): `users` use the microphone now; `event_link`: an event with a meeting link is on;
    /// `quiet`: Folio records (nothing is asked, and what is on now counts as answered). The call to ask about, if any.
    pub fn step(&mut self, now: i64, users: &[CallKey], event_link: bool, quiet: bool, muted: &[String]) -> Option<CallKey> {
        for k in users {
            let s = self.seen.entry(*k).or_insert(Seen { since: now, last: now });
            s.last = now;
        }
        let gone: Vec<CallKey> = self.seen.iter().filter(|(_, s)| now - s.last > FORGET_AFTER).map(|(k, _)| *k).collect();
        for k in gone {
            self.seen.remove(&k);
            self.asked.remove(&k);
        }
        if quiet {
            self.asked.extend(users.iter().copied());
            return None;
        }
        let due = |k: &CallKey, s: &Seen| {
            let on = now - s.since;
            match k.0 {
                Service::Unknown => event_link && on >= EVENT_AFTER,
                b if b.is_browser() => on >= BROWSER_AFTER || (event_link && on >= EVENT_AFTER),
                _ => on >= APP_AFTER,
            }
        };
        let pick = self
            .seen
            .iter()
            .filter(|(k, s)| s.last == now && !self.asked.contains(*k) && !muted.iter().any(|m| m == k.0.id()) && due(k, s))
            .min_by_key(|(k, s)| (s.since, k.1))
            .map(|(k, _)| *k)?;
        self.asked.insert(pick);
        Some(pick)
    }

    /// Whether the program of a call still uses the microphone (seen in the last `within` ms).
    fn on(&self, k: &CallKey, now: i64, within: i64) -> bool {
        self.seen.get(k).is_some_and(|s| now - s.last <= within)
    }
}

// ------------------------------------------------------------------------------ the app

/// Whether detection works on this computer (`None`: yes, or not asked yet), for Ajustes. Kept by the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CallAvailability(pub Option<String>);

impl Global for CallAvailability {}

/// The question on screen.
struct Card {
    id: usize,
    key: CallKey,
    /// How the call is named: the meeting link's service (Google Meet in Chrome) or the program.
    service: String,
    event: Option<EventRef>,
    presence: Presence,
}

#[derive(Default)]
pub struct Calls {
    detector: Detector,
    next: Option<Instant>,
    job: Option<Task<()>>,
    card: Option<Card>,
    seq: usize,
    unavailable: Option<String>,
    /// The programs seen using the microphone at the last look (to log only when they change).
    last_users: Vec<String>,
}

impl FolioApp {
    /// Called from the app's tick: every [`EVERY`], ask the system who uses the microphone (off the UI thread).
    pub(crate) fn call_tick(&mut self, cx: &mut Context<Self>) {
        let on = crate::meeting_prefs::get(cx).call_detect && self.db.is_some() && !self.in_memory && !self.is_locked();
        let now = Clock::now().now_ms;
        // the card leaves once its call is over (or detection was turned off, or the notebook closed)
        if let Some(c) = &mut self.calls.card
            && c.presence.is_open()
            && (!on || !self.calls.detector.on(&c.key, now, CARD_GONE_AFTER))
        {
            let hold = tokens(cx).motion_base;
            c.presence.set(false, hold, cx);
        }
        if self.calls.card.as_ref().is_some_and(|c| !c.presence.mounted()) {
            self.calls.card = None;
        }
        if !on {
            self.calls.detector = Detector::default();
            return;
        }
        let t = Instant::now();
        if self.calls.job.is_some() || self.calls.next.is_some_and(|n| t < n) {
            return;
        }
        self.calls.next = Some(t + EVERY);
        self.calls.job = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { folio_meeting::calls::mic_users() }).await;
            let _ = this.update(cx, |this, cx| {
                this.calls.job = None;
                this.call_looked(res, cx);
            });
        }));
    }

    fn call_looked(&mut self, res: Result<Vec<MicUser>, String>, cx: &mut Context<Self>) {
        let users = match res {
            Ok(u) => {
                self.call_set_unavailable(None, cx);
                u
            }
            Err(e) => {
                self.call_set_unavailable(Some(e), cx);
                return;
            }
        };
        let names: Vec<String> = users.iter().map(|u| format!("{}#{}", if u.exe.is_empty() { "?" } else { &u.exe }, u.pid)).collect();
        if names != self.calls.last_users {
            crate::diag::debug("calls: programs with the mic open", &[("count", users.len().into()), ("programs", crate::diag::text(names.join(" ")))]);
            self.calls.last_users = names;
        }
        let now = Clock::now().now_ms;
        // (a system that does not say who: it is Folio, waiting for «Oye Quill»)
        let ours = crate::assist::hears(cx);
        let keys: Vec<CallKey> = users.iter().filter_map(|u| classify(u).map(|s| (s, u.pid))).filter(|k| k.0 != Service::Unknown || !ours).collect();
        let event_link = self.cal_meet_event_now(now, None).is_some_and(|e| e.join.is_some());
        let quiet = self.meet.busy() || self.calls.card.as_ref().is_some_and(|c| c.presence.is_open());
        let muted = crate::meeting_prefs::get(cx).call_muted;
        if let Some(key) = self.calls.detector.step(now, &keys, event_link, quiet, &muted) {
            self.call_ask(key, now, cx);
        }
    }

    fn call_set_unavailable(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if self.calls.unavailable != why {
            match &why {
                Some(w) => crate::diag::warn("calls: call detection unavailable", &[("error", crate::diag::text(w))]),
                None => crate::diag::info("calls: call detection available again", &[]),
            }
            self.calls.unavailable = why.clone();
            cx.set_global(CallAvailability(why));
        }
    }

    /// Show the question (and the system notice) for a call.
    fn call_ask(&mut self, key: CallKey, now: i64, cx: &mut Context<Self>) {
        let kind = |e: &EventRef| e.join.as_ref().map(|j| j.kind);
        // the event on now, one with this program's link first
        let event = self
            .cal_meet_event_now(now, Some(key.0))
            .filter(|e| key.0 != Service::Unknown || e.join.is_some());
        let service = match event.as_ref().and_then(kind) {
            // a browser in a Meet: «Google Meet»; the program itself otherwise
            Some(k) if key.0.is_browser() || key.0 == Service::Unknown || key.0.matches(k) => crate::cal_meet::service_name(k).to_string(),
            _ => key.0.name().to_string(),
        };
        let body = match &event {
            Some(e) => folio_i18n::tr!("meet-call-body-event", title = e.title_text()),
            None => folio_i18n::tr!("meet-call-body"),
        };
        crate::diag::info("calls: call detected, offering to record it", &[("service", crate::diag::text(&service)), ("pid", key.1.into()), ("with_calendar_event", event.is_some().into())]);
        crate::tray::notify_open(&folio_i18n::tr!("meet-call-detected", service = service.as_str()), &body);
        let hold = tokens(cx).motion_base;
        let mut presence = Presence::new(false);
        presence.set(true, hold, cx);
        self.calls.seq += 1;
        self.calls.card = Some(Card { id: self.calls.seq, key, service, event, presence });
        cx.notify();
    }

    fn call_close(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if let Some(c) = &mut self.calls.card {
            c.presence.set(false, hold, cx);
        }
        cx.notify();
    }

    /// «Grabar»: the event's meeting (its prepared note) or «Llamada de …».
    fn call_record(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &self.calls.card else { return };
        let (event, service) = (c.event.clone(), c.service.clone());
        crate::diag::info("calls: user records the detected call", &[("service", crate::diag::text(&service)), ("with_event", event.is_some().into())]);
        self.call_close(cx);
        if let Some(ev) = event {
            self.cal_meet_record(ev, false, cx);
            return;
        }
        if self.meet.busy() {
            self.toast_info(folio_i18n::tr!("meet-call-busy"), cx);
            return;
        }
        let title = folio_i18n::tr!("meet-call-title", service = service.as_str());
        if self.meet_ready_now(cx) {
            let cfg = StartConfig {
                title: title.clone(),
                language: Some(crate::meeting_prefs::get(cx).language).filter(|l| l != "auto"),
                mic: true,
                system: true,
                live_transcript: true, expected_speakers: None, far: false,
            };
            match self.meet_begin(cfg, Target::NewPage, None, false, cx) {
                Ok(()) => {
                    self.toast(
                        folio_i18n::tr!("meet-call-recording", title = title.as_str()),
                        folio_ui::overlays::ToastTone::Neutral,
                        Some((folio_i18n::tr_static!("meet-call-view"), std::rc::Rc::new(|app: &mut FolioApp, cx: &mut Context<FolioApp>| app.meet_open_live(cx)))),
                        cx,
                    );
                    return;
                }
                Err(e) => crate::diag::warn("calls: could not start recording the call", &[("error", crate::diag::text(format!("{e:?}")))]),
            }
        }
        // no model or device yet: the usual sheet, with the name
        self.meet_open_sheet(cx);
        self.meet.sheet_title.update(cx, |f, cx| f.set_value(&title, cx));
    }

    /// «Ahora no»: not asked again for this call.
    fn call_not_now(&mut self, cx: &mut Context<Self>) {
        crate::diag::debug("calls: detected call dismissed (not now)", &[]);
        self.call_close(cx);
        self.toast_info(folio_i18n::tr!("meet-call-not-asked-again"), cx);
    }

    /// «No preguntar más por …»: that program, until it is taken off the list in Ajustes.
    fn call_mute(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &self.calls.card else { return };
        let s = c.key.0;
        self.call_close(cx);
        crate::meeting_prefs::update(cx, |p| {
            if !p.call_muted.iter().any(|m| m == s.id()) {
                p.call_muted.push(s.id().to_string());
            }
        });
        self.toast(
            folio_i18n::tr!("meet-call-muted-toast", name = s.name()),
            folio_ui::overlays::ToastTone::Neutral,
            Some((
                folio_i18n::tr_static!("meet-call-undo"),
                std::rc::Rc::new(move |_: &mut FolioApp, cx: &mut Context<FolioApp>| crate::meeting_prefs::update(cx, |p| p.call_muted.retain(|m| m != s.id()))),
            )),
            cx,
        );
    }

    /// The question, for the bottom-right column of cards (`cal_meet_overlay`).
    pub(crate) fn call_overlay(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.calls.card.as_ref()?;
        let id = c.id;
        let (sub, info, info_icon) = match &c.event {
            Some(e) => (folio_i18n::tr!("meet-call-sub-event", title = e.title_text()), folio_i18n::tr!("meet-call-info-event", title = e.title_text()), IconName::Calendar),
            None => (folio_i18n::tr!("meet-call-sub-none"), folio_i18n::tr!("meet-call-info-none", service = c.service.as_str()), IconName::Info),
        };
        let program = c.key.0;
        let busy = self.meet.busy();
        let icon = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(t.radius_md)
            .bg(t.accent_soft)
            .child(Icon::new(IconName::Phone).size(t.icon_md).color(t.accent));
        let mut buttons = div().flex().flex_wrap().items_center().gap(t.space_2).child(
            Button::new(SharedString::from(format!("call-rec-{id}")), folio_i18n::tr!("meet-call-record"))
                .sm()
                .primary()
                .icon(IconName::Mic)
                .disabled(busy)
                .when(busy, |b| b.tooltip(folio_i18n::tr!("meet-call-busy-tooltip")))
                .on_click(cx.listener(|this, _, _, cx| this.call_record(cx))),
        );
        buttons = buttons.child(Button::new(SharedString::from(format!("call-no-{id}")), folio_i18n::tr!("meet-call-not-now")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.call_not_now(cx))));
        if program != Service::Unknown {
            buttons = buttons.child(
                Button::new(SharedString::from(format!("call-mute-{id}")), folio_i18n::tr!("meet-call-never", name = program.name()))
                    .sm()
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.call_mute(cx))),
            );
        }
        let card = div()
            .id(SharedString::from(format!("call-card-{id}")))
            .occlude()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2_5)
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.text_md)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_strong)
                                    .child(SharedString::from(folio_i18n::tr!("meet-call-detected", service = c.service.as_str()))),
                            )
                            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(sub))),
                    )
                    .child(
                        IconButton::new(SharedString::from(format!("call-x-{id}")), IconName::X)
                            .sm()
                            .tooltip(folio_i18n::tr!("meet-call-not-now"))
                            .on_click(cx.listener(|this, _, _, cx| this.call_not_now(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_1_5)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(info_icon).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().min_w_0().child(SharedString::from(info))),
            )
            .child(buttons);
        present(&c.presence, card, SharedString::from(format!("call-card-p-{id}")), t, Edge::Bottom, px(8.), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(exe: &str, pid: u32, name: &str) -> MicUser {
        MicUser { pid, exe: exe.into(), name: name.into() }
    }

    #[test]
    fn programs_are_recognised_by_executable_bundle_or_name() {
        assert_eq!(classify(&u("ms-teams", 10, "")), Some(Service::Teams));
        assert_eq!(classify(&u("Teams.exe", 10, "")), Some(Service::Teams));
        assert_eq!(classify(&u("", 10, "com.microsoft.teams2")), Some(Service::Teams));
        assert_eq!(classify(&u("zoom.us", 11, "us.zoom.xos")), Some(Service::Zoom));
        assert_eq!(classify(&u("Zoom", 11, "")), Some(Service::Zoom));
        assert_eq!(classify(&u("chrome", 12, "Google Chrome")), Some(Service::Chrome));
        assert_eq!(classify(&u("", 12, "com.google.Chrome.helper")), Some(Service::Chrome));
        assert_eq!(classify(&u("firefox", 13, "Firefox")), Some(Service::Firefox));
        assert_eq!(classify(&u("msedge.exe", 14, "")), Some(Service::Edge));
        assert_eq!(classify(&u("", 0, "")), Some(Service::Unknown));
        // dictation, recorders and the like are not calls
        assert_eq!(classify(&u("audacity", 20, "Audacity")), None);
        assert_eq!(classify(&u("obs64", 21, "")), None);
        assert_eq!(classify(&u("zoomit", 22, "")), None);
        for s in ALL {
            assert_eq!(Service::from_id(s.id()), Some(*s));
        }
    }

    const T: CallKey = (Service::Teams, 10);
    const C: CallKey = (Service::Chrome, 12);

    #[test]
    fn a_meeting_app_is_asked_about_once_per_call() {
        let mut d = Detector::default();
        assert_eq!(d.step(0, &[T], false, false, &[]), None);
        assert_eq!(d.step(3_000, &[T], false, false, &[]), None);
        assert_eq!(d.step(6_000, &[T], false, false, &[]), Some(T));
        assert_eq!(d.step(9_000, &[T], false, false, &[]), None, "once per call");
        // a short break is the same call; a long one ends it, and the next call asks again
        assert_eq!(d.step(30_000, &[T], false, false, &[]), None);
        assert_eq!(d.step(30_000 + FORGET_AFTER + 1, &[], false, false, &[]), None);
        let t0 = 30_000 + FORGET_AFTER + 2;
        assert_eq!(d.step(t0, &[T], false, false, &[]), None);
        assert_eq!(d.step(t0 + APP_AFTER, &[T], false, false, &[]), Some(T));
    }

    #[test]
    fn a_browser_needs_longer_or_an_event_with_a_link() {
        let mut d = Detector::default();
        d.step(0, &[C], false, false, &[]);
        assert_eq!(d.step(10_000, &[C], false, false, &[]), None);
        assert_eq!(d.step(BROWSER_AFTER, &[C], false, false, &[]), Some(C));
        let mut d = Detector::default();
        d.step(0, &[C], true, false, &[]);
        assert_eq!(d.step(EVENT_AFTER, &[C], true, false, &[]), Some(C));
        // an unnamed program only with an event with a link
        let x: CallKey = (Service::Unknown, 0);
        let mut d = Detector::default();
        d.step(0, &[x], false, false, &[]);
        assert_eq!(d.step(BROWSER_AFTER * 2, &[x], false, false, &[]), None);
        assert_eq!(d.step(BROWSER_AFTER * 2 + 1, &[x], true, false, &[]), Some(x));
    }

    #[test]
    fn nothing_is_asked_while_recording_or_for_a_muted_program() {
        let mut d = Detector::default();
        d.step(0, &[T], false, true, &[]);
        assert_eq!(d.step(10_000, &[T], false, true, &[]), None);
        // the recording stopped, the call goes on: it was already handled
        assert_eq!(d.step(20_000, &[T], false, false, &[]), None);
        let mut d = Detector::default();
        d.step(0, &[T], false, false, &["teams".into()]);
        assert_eq!(d.step(10_000, &[T], false, false, &["teams".into()]), None);
    }
}
