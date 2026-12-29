//! The sheets over the window: the consent asked before the first request to each cloud provider (what is
//! sent, and to whom), the conversation delete confirmation, and the set-up flow (`setup.rs`).

use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_i18n::tr;
use folio_llm::ProviderKind;
use folio_quill::memory::MemorySourceKind;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div, px, relative};

use super::service::{AfterConsent, QuillHub};

/// «Tus chats, tus notas y tus reuniones».
pub(crate) fn learnt_from(kinds: &[MemorySourceKind]) -> String {
    let has = |k| kinds.contains(&k);
    match (has(MemorySourceKind::Chat), has(MemorySourceKind::Page), has(MemorySourceKind::Meeting)) {
        (true, true, true) => tr!("quillset-learn-of-all"),
        (true, true, false) => tr!("quillset-learn-of-chats-notes"),
        (true, false, true) => tr!("quillset-learn-of-chats-meetings"),
        (false, true, true) => tr!("quillset-learn-of-notes-meetings"),
        (false, true, false) => tr!("quillset-learn-of-notes"),
        (false, false, true) => tr!("quillset-learn-of-meetings"),
        _ => tr!("quillset-learn-of-chats"),
    }
}

impl QuillHub {
    pub(crate) fn render_overlays(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(el) = self.render_setup(cx) {
            // The consent sheet can open from the set-up flow's «Probar»: it goes on top.
            let consent = self.render_consent(cx);
            return Some(div().size_full().child(el).children(consent).into_any_element());
        }
        if let Some(el) = self.render_consent(cx) {
            return Some(el);
        }
        None
    }

    /// The sheet is waiting for an answer.
    pub(crate) fn consent_open(&self) -> bool {
        self.consent_presence.is_open()
    }

    fn render_consent(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.consent_presence.mounted() {
            return None;
        }
        let ask = self.consent.clone()?;
        if ask.kind == ProviderKind::Cloud {
            return self.render_cloud_consent(cx);
        }
        let t = tokens(cx).clone();
        let name = ask.kind.label();
        // Where it will really go: the address the set-up flow is testing, or the saved one.
        let url = match ask.then {
            AfterConsent::Test => self.setup_target().map(|s| s.base_url).unwrap_or_else(|| self.prefs.base_url_for(ask.kind)),
            AfterConsent::Ask(..) | AfterConsent::Apart(_) | AfterConsent::Learn { .. } | AfterConsent::Import | AfterConsent::Inline | AfterConsent::LiveHelp | AfterConsent::Summarize { .. } | AfterConsent::Recording(_) | AfterConsent::Picture(_) => ask.url.clone().unwrap_or_else(|| self.prefs.base_url_for(ask.kind)),
        };
        let host = super::prefs::host_of(&url);
        let (region, via) = super::service::endpoint_of(ask.kind, &url);
        let where_note = if via.is_some() {
            Some(tr!("quillset-consent-custom-address", host = host.as_str(), name = name))
        } else {
            super::service::provider_note(ask.kind, region).map(str::to_string)
        };
        // (the first use sets Quill up before any notebook is open)
        let nb = self.nb.as_ref().map(|n| format!("“{}”", n.name)).unwrap_or_else(|| tr!("quillset-consent-your-notebook"));
        let item = |icon: IconName, title: String, detail: String| {
            div()
                .flex()
                .items_start()
                .gap(t.space_2_5)
                .child(div().pt(px(2.)).child(Icon::new(icon).size(t.icon_sm).color(t.accent_text)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail)),
                )
        };
        let meeting = super::live_help::is_meeting(&ask.then);
        let sent_meeting = div()
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .p(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border_subtle)
            .child(item(IconName::FileText, tr!("quillset-consent-m1-title"), tr!("quillset-consent-m1-detail")))
            .child(item(IconName::Pin, tr!("quillset-consent-m2-title"), tr!("quillset-consent-m2-detail")));
        let learn = match &ask.then {
            AfterConsent::Learn { kinds, .. } => Some(learnt_from(kinds)),
            _ => None,
        };
        let import = matches!(ask.then, AfterConsent::Import);
        let sent_learn = (import || learn.is_some()).then(|| {
            let read = match &learn {
                Some(what) => item(IconName::FileText, tr!("quillset-consent-l1-title", what = what.as_str(), nb = nb.as_str()), tr!("quillset-consent-l1-detail")),
                None => item(IconName::FileText, tr!("quillset-consent-i1-title"), tr!("quillset-consent-i1-detail")),
            };
            div()
                .flex()
                .flex_col()
                .gap(t.space_2_5)
                .p(t.space_3)
                .rounded(t.radius_md)
                .bg(t.surface_sunken)
                .border_1()
                .border_color(t.border_subtle)
                .child(read)
                .child(item(IconName::Brain, tr!("quillset-consent-l2-title"), tr!("quillset-consent-l2-detail")))
        });
        let sent = div()
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .p(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border_subtle)
            .child(item(IconName::MessageSquare, tr!("quillset-consent-s1-title"), tr!("quillset-consent-s1-detail")))
            .child(item(IconName::FileText, tr!("quillset-consent-s2-title", nb = nb.as_str()), tr!("quillset-consent-s2-detail")))
            .child(item(IconName::PanelRight, tr!("quillset-consent-s3-title"), tr!("quillset-consent-s3-detail")))
            // a provider that is never given pictures (DeepSeek, Copilot) does not get them
            .when(ask.kind.sees_images(), |d| d.child(item(IconName::Image, tr!("quillset-consent-s4-title"), tr!("quillset-consent-s4-detail"))));
        let never = div()
            .flex()
            .items_start()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .line_height(relative(t.line_normal))
            .text_color(t.text_muted)
            .child(div().pt(px(2.)).child(Icon::new(IconName::ShieldCheck).size(t.icon_sm).color(t.text_faint)))
            .child(div().flex_1().min_w_0().child(if import || learn.is_some() { tr!("quillset-consent-l-never") } else { tr!("quillset-consent-never") }));
        let then = match ask.then {
            AfterConsent::Ask(..) | AfterConsent::Apart(_) | AfterConsent::LiveHelp => tr!("quillset-consent-then-ask"),
            AfterConsent::Test => tr!("quillset-consent-then-test"),
            AfterConsent::Learn { .. } => tr!("quillset-consent-then-learn"),
            AfterConsent::Import => tr!("quillset-consent-then-import"),
            AfterConsent::Inline | AfterConsent::Picture(super::draw::DrawThen::Page) => tr!("quillset-consent-then-inline"),
            AfterConsent::Picture(_) => tr!("quillset-consent-then-ask"),
            AfterConsent::Summarize { names: true, .. } => tr!("quillset-consent-then-names"),
            // (only Quill Cloud is asked for it, with its own sheet)
            AfterConsent::Summarize { .. } | AfterConsent::Recording(_) => tr!("quillset-consent-then-summary"),
        };
        // With the user's own address it goes to that host, not to the provider: say so first.
        let to = match (via.is_some(), host.is_empty()) {
            (true, _) => host.clone(),
            // no address of its own (GitHub Copilot goes through its CLI)
            (false, true) => name.to_string(),
            (false, false) => format!("{name} ({host})"),
        };
        let d = Dialog::new(if import || learn.is_some() { tr!("quillset-consent-title-learn", name = name) } else if meeting { tr!("quillset-consent-title-meeting", name = name) } else { tr!("quillset-consent-title-ask", name = name) })
            .subtitle(format!(
                "{}{}",
                tr!(
                    "quillset-consent-subtitle",
                    purpose = match ask.then {
                        AfterConsent::Summarize { names: true, .. } => tr!("quillset-consent-purpose-names"),
                        AfterConsent::Summarize { .. } => tr!("quillset-consent-purpose-summary"),
                        AfterConsent::Learn { .. } | AfterConsent::Import => tr!("quillset-consent-purpose-learn"),
                        _ => tr!("quillset-consent-purpose-answer"),
                    },
                    to = to.as_str(),
                    name = name
                ),
                where_note.map(|n| format!(" {n}")).unwrap_or_default()
            ))
            .icon(IconName::Cloud, false)
            .width(px(520.))
            .layer(true)
            .leaving(!self.consent_presence.is_open())
            .epoch(self.consent_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.consent_answer(false, cx)))
            .child(match sent_learn {
                Some(l) => l,
                None if meeting => sent_meeting,
                None => sent,
            })
            .child(never)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(if learn.is_some() { tr!("quillset-consent-l-once") } else { tr!("quillset-consent-once") }))
            .action(Button::new("quill-consent-no", tr!("common-cancel")).ghost().on_click(cx.listener(|this, _, _, cx| this.consent_answer(false, cx))))
            .action(Button::new("quill-consent-yes", then).primary().on_click(cx.listener(|this, _, _, cx| this.consent_answer(true, cx))));
        Some(d.into_any_element())
    }
}
