//! Quill Cloud in Folio (docs/QUILL_CLOUD.md, mockup `crates/ui/mockup/quill-cloud/`): its card in Ajustes, the sheet that
//! asks who may answer, the ink that is left, and what is said when there is none. No model is named, only «Fast» or
//! «Capable». The provider itself is `folio_quill::cloud`.

use std::sync::Mutex;
use std::time::Duration;

use folio_i18n::tr;
use folio_llm::{ErrorKind, ProviderKind};
use folio_quill::cloud::{self, Place};
use folio_ui::forms::SettingsSection;
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px, relative};
use web_time::Instant;

use super::prefs::{CLOUD_ID, Connection};
use super::service::{AfterConsent, QuillHub};

/// How old what is known of the ink may be where it is shown.
const FRESH: Duration = Duration::from_secs(60);

fn day(ms: i64) -> String {
    crate::cloud::account_dialog::day(ms)
}

fn drops(units: i64) -> i64 {
    cloud::drops(units)
}

fn number(n: i64) -> String {
    super::context::thousands(n.max(0) as usize)
}

fn more_line(ink: &cloud::Ink) -> Option<String> {
    cloud::more_line(ink, day)
}

fn buy(id: &'static str, ink: &cloud::Ink) -> Option<Button> {
    let page = ink.page.clone()?;
    Some(Button::new(id, tr!("quillset-cloud-buy")).sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, &page)))
}

impl QuillHub {
    /// What the server offers came, or the account changed.
    pub fn cloud_came(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Ask the server again if what is known is old (`now`: whatever it is).
    pub(crate) fn cloud_fresh(&self, now: bool, cx: &mut Context<Self>) {
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if !now && last.is_some_and(|l| l.elapsed() < FRESH) {
            return;
        }
        *last = Some(Instant::now());
        cx.defer(|cx| {
            if let Some(c) = crate::cloud::boxes::get(cx) {
                c.update(cx, |c, cx| c.refresh_ink(cx));
            }
        });
    }

    fn drop_row(&self, title: String, sub: Option<String>, t: &folio_ui::Tokens) -> gpui::Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2_5)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .child(Icon::new(IconName::Droplet).size(t.icon_md).color(t.warning))
            .child(
                div()
                    .flex_1()
                    .min_w(px(150.))
                    .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(title))
                    .children(sub.map(|s| div().text_size(t.text_sm).text_color(t.text_muted).child(s))),
            )
    }

    /// Over the box: only when little is left.
    pub(crate) fn render_ink_low(&self, surface: usize, t: &folio_ui::Tokens) -> Option<AnyElement> {
        if self.prefs.provider != Some(ProviderKind::Cloud) {
            return None;
        }
        let info = cloud::now()?;
        let ink = info.ink.as_ref().filter(|i| cloud::is_low(i))?;
        // (with none, the answer that could not be says it)
        if self.chat.turns.last().is_some_and(|t| matches!(&t.state, super::service::TurnState::Failed { kind: ErrorKind::Ink, .. })) {
            return None;
        }
        let row = self.drop_row(cloud::left_line(&info)?, more_line(ink), t).children(buy("quill-ink-buy", ink));
        Some(fade_in(row, SharedString::from(format!("quill-ink-low-{surface}")), t).into_any_element())
    }

    /// What is said when Quill Cloud could not answer; the question is kept, and another model may be asked.
    pub(crate) fn render_cloud_failure(&mut self, turn: u64, kind: ErrorKind, message: &str, last: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ink = cloud::now().and_then(|i| i.ink);
        let none = kind == ErrorKind::Ink;
        let sub = if none { Some(ink.as_ref().and_then(more_line).unwrap_or_else(|| tr!("quillcore-cloud-not-sent"))) } else { None };
        let mut row = self.drop_row(message.trim().to_string(), sub, t);
        if last {
            let other = self.prefs.all_connections().into_iter().filter(|c| c.id != CLOUD_ID).find_map(|c| {
                let models = if c.id == super::prefs::ENGINE_ID { super::connections::engine_models() } else { c.models.clone() };
                Some((c.id.clone(), models.into_iter().next()?, c.display_name()))
            });
            if let Some((id, model, name)) = other {
                row = row.child(Button::new(("quill-ask-other", turn as usize), tr!("quillset-cloud-ask-other", name = name.as_str())).sm().primary().on_click(cx.listener(move |this, _, _, cx| {
                    this.use_model(&id, &model, cx);
                    this.retry(turn, cx);
                })));
            }
            if !none {
                row = row.child(Button::new(("quill-retry", turn as usize), tr!("common-retry")).sm().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.retry(turn, cx))));
            }
        }
        if none {
            row = row.children(ink.as_ref().and_then(|i| buy("quill-ink-buy-none", i)));
        }
        row.into_any_element()
    }

    /// The card of Ajustes › Quill › Modelo y proveedor.
    pub(crate) fn cloud_card(&mut self, c: &Connection, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        self.cloud_fresh(false, cx);
        let active = self.prefs.active.as_ref().filter(|a| a.connection == c.id).cloned();
        let on = active.is_some();
        let info = cloud::now();
        let line = |s: String, color| div().text_size(t.text_xs).text_color(color).child(s);
        let mut facts = div().flex_1().min_w_0().flex().flex_col().gap(t.space_0_5).child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(c.display_name()))
                .children(on.then(|| fade_in(div().flex_none().child(StatusChip::new(tr!("quillset-set-in-use")).tone(Tone::Accent).icon(IconName::Check)), replay_id("quill-conn-on-cloud", self.conns.active_epoch), t))),
        );
        let mut buttons = div().flex().flex_none().items_center().gap(t.space_1_5);
        match &info {
            Some(i) => {
                let who: Vec<&str> = cloud::companies(i, self.prefs.cloud_eu).into_iter().map(|p| p.name.as_str()).collect();
                let whose = if i.ink.is_some() { tr!("quillset-cloud-yours") } else { tr!("quillset-cloud-server") };
                facts = facts.child(line(if who.is_empty() { whose } else { format!("{whose} · {}", who.join(", ")) }, t.text_muted));
                let left = cloud::left_line(i);
                let shown: Vec<String> = c.models.iter().map(|m| cloud::name_of(m)).collect();
                let models = if shown.is_empty() { tr!("quillset-cloud-nobody-eu") } else { shown.join(" · ") };
                facts = facts.child(line(left.map(|l| format!("{models} · {l}")).unwrap_or(models), t.text_faint));
                if !on && !c.models.is_empty() {
                    buttons = buttons.child(Button::new("quill-conn-use-cloud", tr!("quillset-set-use")).sm().on_click(cx.listener(|this, _, _, cx| this.use_connection(CLOUD_ID, cx))));
                }
            }
            None => facts = facts.child(line(tr!("quillset-cloud-away"), t.text_muted)),
        }
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(Icon::new(IconName::Droplet).size(t.icon_md).color(if on { t.accent_text } else { t.text_muted }))
            .child(facts)
            .child(buttons);
        let mut card = div().flex().flex_col().gap(t.space_2).p(t.space_3).rounded(t.radius_md).border_1().border_color(if on { t.accent_soft } else { t.border }).bg(if on { t.surface_sunken } else { t.bg_content }).child(head);
        // (only where there is somebody outside to choose)
        if info.as_ref().is_some_and(|i| i.providers.iter().any(|p| p.place == Place::Other)) {
            let h = cx.entity();
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .pt(t.space_2)
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(t.text_sm).text_color(t.text).child(tr!("quillset-cloud-eu")))
                            .child(line(tr!("quillset-cloud-eu-desc"), t.text_faint)),
                    )
                    .child(Switch::new("quill-cloud-eu", self.prefs.cloud_eu).on_change(move |on, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.cloud_eu = on, cx)))),
            );
        }
        fade_in(card, replay_id("quill-conn-cloud", 0), t).into_any_element()
    }

    /// Ajustes › Quill › Consumo: the ink, over what is counted in this computer.
    pub(crate) fn cloud_usage(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.cloud_fresh(false, cx);
        let info = cloud::now()?;
        let row = |title: String, sub: String, right: String| {
            div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .px(t.space_4)
                .py(t.space_2_5)
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(t.text).child(title))
                        .when(!sub.is_empty(), |d| d.child(div().text_size(t.text_sm).text_color(t.text_muted).child(sub))),
                )
                .child(div().flex_none().text_size(t.text_sm).text_color(t.text_secondary).child(right))
        };
        let mut card = div().flex().flex_col().rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface_sunken);
        match &info.ink {
            Some(ink) => {
                let total = drops(cloud::left(ink));
                card = card.child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(t.space_2)
                        .p(t.space_4)
                        .child(div().font_family(t.title_family()).text_size(px(34.)).line_height(relative(1.)).text_color(t.text_strong).child(number(total)))
                        .child(div().flex_1().text_color(t.text_muted).child(tr!("quillset-cloud-drops", n = total)))
                        .children(buy("quill-usage-buy", ink)),
                );
                if ink.month > 0 {
                    let frac = (ink.month_left.max(0) as f32 / ink.month as f32).clamp(0., 1.);
                    card = card.child(row(tr!("quillset-cloud-month"), tr!("quillset-cloud-renews", date = day(ink.renews_ms).as_str()), tr!("quillset-cloud-of", left = number(drops(ink.month_left)).as_str(), all = number(drops(ink.month)).as_str())));
                    let fill = folio_ui::motion::tween(div().absolute().left_0().top_0().bottom_0().rounded(px(3.)).bg(t.accent), "quill-ink-month", t, frac, t.motion_base, 0., |d, v: f32| d.w(relative(v.clamp(0., 1.))));
                    card = card.child(div().px(t.space_4).pb(t.space_3).child(div().relative().w_full().h(px(6.)).rounded(px(3.)).bg(t.border_subtle).overflow_hidden().child(fill)));
                }
                if ink.bought > 0 {
                    card = card.child(row(tr!("quillset-cloud-bought"), tr!("quillset-cloud-keeps"), number(drops(ink.bought))));
                }
            }
            None => {
                let right = info.left_today.map(|n| tr!("quillcore-cloud-left-today", n = n)).unwrap_or_else(|| tr!("quillset-cloud-no-limit"));
                card = card.child(row(tr!("quillset-cloud-server"), String::new(), right).border_t_0());
            }
        }
        for u in info.used.iter().filter(|u| u.answers > 0) {
            let right = if info.ink.is_some() { tr!("quillset-cloud-n-drops", n = drops(u.cost), shown = number(drops(u.cost)).as_str()) } else { String::new() };
            card = card.child(row(cloud::name_of(&u.model), tr!("quillset-cloud-answers", n = u.answers), right));
        }
        Some(SettingsSection::new(ProviderKind::Cloud.label()).child(card).into_any_element())
    }

    /// The sheet before the first question, and again when somebody new may answer.
    pub(crate) fn render_cloud_consent(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.consent.clone()?;
        let t = tokens(cx).clone();
        let info = cloud::now().unwrap_or_default();
        let what = ask.then.what();
        let sent = match ask.then {
            AfterConsent::Recording(_) => tr!("quillset-cloud-sent-audio"),
            AfterConsent::Picture(super::draw::DrawThen::Chat(..)) => tr!("quillset-cloud-sent-picture"),
            AfterConsent::Picture(_) => tr!("quillset-cloud-sent-picture-page"),
            AfterConsent::Summarize { .. } | AfterConsent::LiveHelp => tr!("quillset-cloud-sent-meeting"),
            AfterConsent::Import => tr!("quillset-cloud-sent-import"),
            AfterConsent::Learn { ref kinds, .. } => tr!("quillset-cloud-sent-learn", what = folio_quill::learning::learnt_from(kinds).as_str()),
            _ => tr!("quillset-cloud-sent"),
        };
        let mut who = div().flex().flex_col().rounded(t.radius_md).bg(t.surface_sunken).border_1().border_color(t.border_subtle);
        for (i, p) in cloud::companies_of(&info, what, self.prefs.cloud_eu).into_iter().enumerate() {
            who = who.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .px(t.space_3)
                    .py(t.space_2)
                    .when(i > 0, |d| d.border_t_1().border_color(t.border_subtle))
                    .child(div().flex_1().min_w_0().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(p.name.clone()))
                    .child(div().flex_none().text_size(t.text_sm).text_color(if p.place == Place::Other || !p.keeps_nothing && p.place != Place::Home { t.warning } else { t.text_muted }).child(cloud::about(p))),
            );
        }
        let small = |s: String| div().text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_muted).child(s);
        let own = info.ink.is_none();
        let d = Dialog::new(tr!("quillset-cloud-before"))
            .icon(IconName::Droplet, false)
            .width(px(480.))
            .layer(true)
            .leaving(!self.consent_presence.is_open())
            .epoch(self.consent_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.consent_answer(false, cx)))
            .when(cloud::key_changed(&info, &self.prefs.consent), |d| d.child(Callout::new().tone(folio_ui::surfaces::CalloutTone::Warning).icon(IconName::TriangleAlert).text(tr!("quillset-cloud-key-changed"))))
            .child(div().line_height(relative(t.line_normal)).text_color(t.text).child(sent))
            .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(if what == cloud::What::Text { tr!("quillset-cloud-one-of") } else { tr!("quillset-cloud-one-does") }))
            .child(who)
            .child(small(if own { tr!("quillset-cloud-through-own") } else { tr!("quillset-cloud-through") }))
            .action(Button::new("quill-consent-no", tr!("quillset-cloud-not-now")).ghost().on_click(cx.listener(|this, _, _, cx| this.consent_answer(false, cx))))
            .action(Button::new("quill-consent-yes", tr!("quillset-cloud-allow")).primary().on_click(cx.listener(|this, _, _, cx| this.consent_answer(true, cx))));
        Some(d.into_any_element())
    }
}
