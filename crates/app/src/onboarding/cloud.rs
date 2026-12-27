//! «Folio Cloud»: stay on this computer (chosen), make an account or sign in. The account dialogs open over the
//! flow; the notebook itself is put in the cloud at the end, once it is open.

use folio_ui::Tokens;

use super::*;
use crate::cloud::ui::AccountFlow;
use crate::cloud::{Cloud, CloudEvent, Session};
use crate::onb_scene::CloudPick;

impl Onboarding {
    /// The account made or opened in this flow.
    pub(super) fn cloud_event(&mut self, cloud: Entity<Cloud>, ev: &CloudEvent, cx: &mut Context<Self>) {
        if !matches!(ev, CloudEvent::Account) {
            return;
        }
        let signed = cloud.read(cx).account().is_some();
        if self.step == Step::Cloud && self.cloud_pick != CloudPick::Here && signed != self.cloud_sync {
            self.cloud_sync = signed;
            if signed {
                self.say(folio_i18n::tr_static!("onb-say-cloud-ready"), Some(Gesture::Happy), cx);
            }
            self.save_mark(cx);
        }
        cx.notify();
    }

    /// The notebook being made goes to this account.
    pub(super) fn cloud_email(&self, cx: &gpui::App) -> Option<String> {
        let c = self.cloud.read(cx);
        matches!(c.session(), Session::In(_) | Session::Opening { .. }).then(|| c.email()).flatten().filter(|_| self.cloud_sync)
    }

    /// Somebody who already has an account here, and did not make it in this step, is not asked again.
    pub(super) fn look_for_account(&mut self, cx: &gpui::App) {
        self.has_account = !self.cloud_sync && !matches!(self.cloud.read(cx).session(), Session::None);
    }

    /// Who signed in on the welcome screen, or has an account in this browser (where a notebook kept only here is lost
    /// with its data), finds the notebook being made ready to go there.
    pub(super) fn use_account(&mut self, cx: &gpui::App) {
        let signed = !matches!(self.cloud.read(cx).session(), Session::None);
        if signed && (cfg!(target_arch = "wasm32") || !self.has_account) {
            self.cloud_pick = CloudPick::SignIn;
            self.cloud_sync = true;
            self.has_account = false;
        }
    }

    fn pick_cloud(&mut self, p: CloudPick, cx: &mut Context<Self>) {
        if self.cloud_pick == p {
            return;
        }
        self.cloud_pick = p;
        let (line, gesture) = match p {
            CloudPick::Here => (folio_i18n::tr_static!("onb-say-cloud-here"), None),
            CloudPick::Create => (folio_i18n::tr_static!("onb-say-cloud-new"), None),
            CloudPick::SignIn => (folio_i18n::tr_static!("onb-say-cloud-in"), Some(Gesture::Happy)),
        };
        self.say(line, gesture, cx);
        cx.notify();
    }

    pub(super) fn cloud_next(&mut self, cx: &mut Context<Self>) {
        // (an account opened from the list of what to bring, or by a session that came back meanwhile)
        if self.cloud_pick != CloudPick::Here && self.cloud.read(cx).account().is_some() {
            self.cloud_sync = true;
        }
        match self.cloud_pick {
            CloudPick::Create if !self.cloud_sync => cx.emit(OnboardingEvent::Account(AccountFlow::Create)),
            CloudPick::SignIn if !self.cloud_sync => cx.emit(OnboardingEvent::Account(AccountFlow::SignIn)),
            _ => self.advance(cx),
        }
    }

    pub(super) fn cloud_label(&self) -> SharedString {
        match self.cloud_pick {
            CloudPick::Create if !self.cloud_sync => folio_i18n::tr_static!("onb-btn-cloud-create"),
            CloudPick::SignIn if !self.cloud_sync => folio_i18n::tr_static!("onb-btn-cloud-in"),
            _ => folio_i18n::tr_static!("common-continue"),
        }
        .into()
    }

    pub(super) fn cloud_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let col = div().flex().flex_col().gap(t.space_2).child(div().pb(t.space_2).child(parts::sub(t, folio_i18n::tr_static!("onb-cloud-sub"))));
        if let Some(email) = self.cloud_email(cx) {
            let row = div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .px(t.space_3_5)
                .py(t.space_3)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.accent)
                .bg(t.accent_faint)
                .child(Icon::new(IconName::CloudCheck).size(t.icon_lg).color(t.accent_text))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_size(t.text_md).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(email))
                        .child(div().text_size(t.text_meta).text_color(t.text_muted).child(folio_i18n::tr_static!("onb-cloud-ready"))),
                );
            let plans = self.cloud.read(cx).info.as_ref().and_then(|i| i.plans_at.clone()).map(|url| {
                div().flex().child(folio_ui::primitives::Button::new("onb-cl-plans", folio_i18n::tr_static!("cloud-plan-more")).ghost().sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, &url)))
            });
            return col.child(fade_in(row, "onb-cloud-ready", t)).children(plans).into_any_element();
        }
        let (here, here_text) = if cfg!(target_arch = "wasm32") {
            (folio_i18n::tr_static!("onb-cloud-browser"), folio_i18n::tr_static!("onb-cloud-browser-text"))
        } else {
            (folio_i18n::tr_static!("onb-cloud-here"), folio_i18n::tr_static!("onb-cloud-here-text"))
        };
        let options = [
            (CloudPick::Here, "onb-cl-here", IconName::Monitor, here, here_text),
            (CloudPick::Create, "onb-cl-new", IconName::CloudCheck, folio_i18n::tr_static!("onb-cloud-new"), folio_i18n::tr_static!("onb-cloud-new-text")),
            (CloudPick::SignIn, "onb-cl-in", IconName::KeyRound, folio_i18n::tr_static!("onb-cloud-in"), folio_i18n::tr_static!("onb-cloud-in-text")),
        ];
        col.children(options.map(|(p, id, icon, name, text)| parts::option(t, id, icon, name, text, Some(self.cloud_pick == p), cx.listener(move |this, _, _, cx| this.pick_cloud(p, cx))))).into_any_element()
    }
}
