//! Quill inside the editor: what the page needs from the hub (is Quill on, which model, consent, the set-up
//! flow, starting a request) and the egress icon of a proposal, the same hover card as the chat's answers. The
//! page reaches the hub through a global set when the window builds Quill ([`install`]).

use folio_llm::{CancelToken, Egress, ProviderKind};
use folio_ui::Icon;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, Global, SharedString, WeakEntity, px};

pub(crate) use super::chat::Place;
use super::chat::{EgressTip, cloud_who, egress_label};
use super::inline::{Finished, Msg, Request};
use super::prefs::Task;
use super::service::{AfterConsent, QuillHub, needs_consent};

/// The window's hub, for the pages of that window.
struct InlineHub(WeakEntity<QuillHub>);
impl Global for InlineHub {}

/// Called once the window has built Quill.
pub fn install(hub: &Entity<QuillHub>, cx: &mut App) {
    cx.set_global(InlineHub(hub.downgrade()));
}

pub fn hub(cx: &App) -> Option<Entity<QuillHub>> {
    cx.try_global::<InlineHub>()?.0.upgrade()
}

/// What the editor offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Quill switched off (or no notebook open): nothing at all (no button, no hint, no `/quill`).
    Off,
    /// On but without a model: the button opens the set-up flow.
    Setup,
    /// Ready: the model as shown in the menu («Qwen3.5 4B · en este equipo»).
    Ready { model: String, local: bool },
}

impl Status {
    pub fn on(&self) -> bool {
        !matches!(self, Status::Off)
    }
}

pub fn status(cx: &App) -> Status {
    let Some(hub) = hub(cx) else { return Status::Off };
    let h = hub.read(cx);
    if !h.prefs.enabled || h.nb.is_none() || h.locked {
        return Status::Off;
    }
    if !h.prefs.configured() {
        return Status::Setup;
    }
    // «Dentro de las páginas» switched off in Ajustes › Quill: nothing of Quill in the editor
    let Some(setup) = super::backend::ProviderSetup::for_task(&h.prefs, Task::Editor) else { return Status::Off };
    let kind = setup.kind;
    let shown = if kind == ProviderKind::Fake { super::backend::fake_as().unwrap_or(kind) } else { kind };
    let model = super::service::model_display(kind, &setup.model);
    let local = matches!(shown, ProviderKind::Embedded | ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::Fake);
    Status::Ready { model: if model.trim().is_empty() { shown.label().to_string() } else { model }, local }
}

/// Open Quill's set-up flow (no model chosen yet).
pub fn open_setup(cx: &mut App) {
    if let Some(hub) = hub(cx) {
        hub.update(cx, |h, cx| h.open_setup(None, cx));
    }
}

/// Why a request cannot start right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    Off,
    Setup,
    /// The consent sheet of this cloud provider is up; the request goes once it is accepted.
    Consent(ProviderKind),
}

/// A started request: its messages, how to stop it, and where a cloud answer was processed.
pub struct Started {
    pub rx: UnboundedReceiver<Msg>,
    pub cancel: CancelToken,
    pub place: Place,
}

/// Start `req` on its own thread with Quill's active connection and model.
pub fn start(req: Request, cx: &mut App) -> Result<Started, Blocked> {
    let Some(hub) = hub(cx) else { return Err(Blocked::Off) };
    let (enabled, nb) = {
        let h = hub.read(cx);
        (h.prefs.enabled && !h.locked, h.nb.clone())
    };
    let Some(nb) = nb.filter(|_| enabled) else { return Err(Blocked::Off) };
    let (configured, setup) = {
        let h = hub.read(cx);
        (h.prefs.configured(), super::backend::ProviderSetup::for_task(&h.prefs, Task::Editor))
    };
    if !configured {
        open_setup(cx);
        return Err(Blocked::Setup);
    }
    // switched off in Ajustes › Quill (the editor hides Quill then: only a request already on its way gets here)
    let Some(mut setup) = setup else { return Err(Blocked::Off) };
    let kind = setup.kind;
    // the fake playing a cloud provider (debug test mode) asks like that one
    let shown = if kind == ProviderKind::Fake { super::backend::fake_as().unwrap_or(kind) } else { kind };
    if needs_consent(shown) && !hub.read(cx).prefs.has_consent(shown) {
        let url = (kind != ProviderKind::Fake).then(|| setup.base_url.clone());
        hub.update(cx, |h, cx| h.ask_consent_to(shown, url, AfterConsent::Inline, cx));
        return Err(Blocked::Consent(shown));
    }
    if let Some(m) = super::backend::fake_model_for_question(setup.kind) {
        setup.model = m;
    }
    let (region, via) = super::service::endpoint_of(setup.kind, &setup.base_url);
    let engine = hub.update(cx, |h, cx| {
        h.quill_touch(cx);
        h.engine.handle()
    });
    let cancel = CancelToken::new();
    let (tx, rx) = unbounded::<Msg>();
    let job = cancel.clone();
    let db = nb.db.clone();
    crate::threads::job("folio-quill-inline", move || super::inline::run(db, setup, engine, req, job, tx));
    crate::diag::debug("quill: editor: request thread spawned", &[]);
    Ok(Started { rx, cancel, place: Place { region, via } })
}

/// Has the user accepted sending to `kind` (after the consent sheet)?
pub fn has_consent(kind: ProviderKind, cx: &App) -> bool {
    hub(cx).is_some_and(|h| h.read(cx).prefs.has_consent(kind))
}

/// Let the model rest again after a while (the hub's idle timer).
pub fn touched(cx: &mut App) {
    if let Some(hub) = hub(cx) {
        hub.update(cx, |h, _| h.engine.touch());
    }
}

/// The model's name as the margin mark says it («Escrito por Quill · <modelo>»).
pub fn model_name(fin: &Finished) -> String {
    let m = super::service::model_display(fin.provider, &fin.model);
    if m.trim().is_empty() { fin.provider.label().to_string() } else { m }
}

/// What went with the request, for the egress card.
#[derive(Clone, Debug, Default)]
pub struct SentWith {
    /// A selection (or a block) was the subject.
    pub selection: bool,
    pub page_title: Option<String>,
    /// «Quill: traducir la página»: how many blocks.
    pub blocks: usize,
}

/// The egress icon of a finished proposal: shield (nothing left the computer) or cloud, with the chat's hover card.
pub fn egress_icon(id: impl Into<SharedString>, fin: &Finished, place: &Place, sent: &SentWith, cx: &App) -> AnyElement {
    let t = folio_ui::tokens(cx);
    let place = &Place { region: place.region, via: fin.by.clone().or_else(|| place.via.clone()) };
    let (icon, label, color) = egress_label(&fin.egress, place, t);
    let model = model_name(fin);
    let left = fin.egress.left_machine();
    let mut lines: Vec<String> = Vec::new();
    let (title, foot) = if left {
        let who = match &fin.egress {
            Egress::Cloud { provider } => cloud_who(*provider, place),
            Egress::Network { host } => folio_i18n::tr!("quillui-misc-iv-network", host = host.as_str()),
            Egress::Local => String::new(),
        };
        if let (Egress::Cloud { .. }, Some(host)) = (&fin.egress, &place.via.clone().filter(|_| fin.by.is_none())) {
            lines.push(folio_i18n::tr!("quillui-misc-iv-via", host = host.as_str()));
        }
        lines.push(if sent.blocks > 0 {
            folio_i18n::tr!("quillui-misc-iv-blocks", n = sent.blocks)
        } else if sent.selection {
            folio_i18n::tr!("quillui-misc-iv-selection")
        } else {
            folio_i18n::tr!("quillui-misc-iv-request")
        });
        if let Some(p) = &sent.page_title {
            let untitled = folio_i18n::tr!("common-untitled");
            let p = if p.trim().is_empty() { untitled.as_str() } else { p.trim() };
            lines.push(folio_i18n::tr!("quillui-misc-iv-page", title = super::inline::short(p, 28).as_str()));
        }
        lines.push(folio_i18n::tr!("quillui-misc-iv-passages", count = fin.passages));
        lines.push(folio_i18n::tr!("quillui-misc-iv-model", model = model.as_str()));
        (folio_i18n::tr!("quillui-misc-iv-title", who = who.as_str()), Some(folio_i18n::tr!("quillui-misc-iv-foot")))
    } else {
        lines.push(folio_i18n::tr!("quillui-misc-iv-model-local", model = model.as_str()));
        lines.push(folio_i18n::tr!("quillui-misc-iv-page-stayed"));
        (String::new(), None)
    };
    let tip = EgressTip::new(label, icon, color, title, lines, foot);
    folio_ui::tap(id.into())
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(t.radius_sm)
        .hover(|st| st.bg(t.surface_hover))
        .child(Icon::new(icon).size(t.icon_sm).color(color))
        .tooltip(move |_, cx| {
            let tip = EgressTip::clone(&tip);
            cx.new(|_| tip).into()
        })
        .into_any_element()
}
