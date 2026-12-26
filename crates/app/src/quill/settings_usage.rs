//! What Quill consumes, on screen (mockup `crates/ui/mockup/quill/consumo.html`, approved by the owner on
//! 2026-12-15). The numbers come from `usage.rs` (Folio's own count on this computer, never the provider's bill):
//!
//! 1. **The conversation's total** in the chat's header, next to the model: «12,4K tokens» (« · 3 créditos» when
//!    Copilot said a cost), only an icon when Copilot said nothing; a hover card with sent / received and «Ver
//!    consumo…»; a click opens Ajustes › Quill › Consumo with the connection's row lit for a moment.
//! 2. **Ajustes › Quill › Consumo**: one row per connection (not per provider) with today's and this month's tokens
//!    as bars that grow on entry, the cost when the provider said it, «Ver gasto en …» (the provider's console) and,
//!    for a connection with a key, the soft limit «Avisarme al pasar de N tokens al mes» (only a warning).
//!
//! The meter's card (`context.rs`) adds its own line with the conversation's tokens.

use std::collections::HashMap;
use web_time::Duration;

use folio_i18n::tr;
use folio_llm::ProviderKind;
use folio_ui::motion::{spring_for, tween, tween_bool};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, Context, Entity, FontWeight, SharedString, SpringAnimation, SpringPlayback, Subscription, Task, WeakEntity, Window, div, px, relative};

use super::prefs::Connection;
use super::service::{QuillHub, Surface, TurnState, UiTurn};
use super::usage::{self, Tally};
use crate::field::{FieldEvent, TextField};

/// How long the connection's row stays lit after arriving from the conversation's total.
const HIGHLIGHT: Duration = Duration::from_millis(2400);
/// The width of a row's name column (the soft limit's line starts after it).
const NAME_W: gpui::Pixels = px(150.);
/// The soft limit offered when it is switched on with nothing typed.
const DEFAULT_LIMIT: u64 = 1_000_000;

/// The state of the usage screens, kept by the hub.
#[derive(Default)]
pub struct UsageUi {
    /// The connection whose row is lit (arriving from the conversation's total).
    highlight: Option<String>,
    hl_task: Option<Task<()>>,
    /// The soft limit's number field of each connection.
    fields: HashMap<String, Entity<TextField>>,
    subs: Vec<Subscription>,
}

// ------------------------------------------------------------------ pure helpers

/// A token count in the header: «850», «12,4K», «1,2M».
pub fn k_label(n: u64) -> String {
    // tenths, rounded down (as the count goes up, «12,4K» never shows more than there is)
    fn tenths(n: u64, unit: u64, suffix: &str) -> String {
        let t = n / (unit / 10);
        if t % 10 == 0 { format!("{}{suffix}", t / 10) } else { format!("{}{}{}{suffix}", t / 10, folio_i18n::pick(',', '.'), t % 10) }
    }
    if n < 1000 {
        n.to_string()
    } else if n < 1_000_000 {
        tenths(n, 1000, "K")
    } else {
        tenths(n, 1_000_000, "M")
    }
}

/// The conversation's total: every turn's tally.
pub fn conv_total(turns: &[UiTurn]) -> Tally {
    let mut t = Tally::default();
    for turn in turns {
        t.add(&turn.sent.usage);
    }
    t
}

/// What the header shows for a conversation's total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TotalShow {
    /// Nothing counted yet.
    Hidden,
    /// Only GitHub Copilot answered and it said nothing: an icon.
    NotReported,
    /// Tokens (and maybe a cost) to show.
    Counted,
}

pub fn total_show(t: &Tally) -> TotalShow {
    if t.tokens() > 0 || !t.cost.is_empty() {
        TotalShow::Counted
    } else if t.unreported {
        TotalShow::NotReported
    } else {
        TotalShow::Hidden
    }
}

/// A number typed in the soft limit's field: «2.000.000», «2 000 000» or «2000000». `None`: not a number or 0.
pub fn parse_tokens(s: &str) -> Option<u64> {
    let digits: String = s.chars().filter(|c| !matches!(c, '.' | ' ' | '\u{a0}' | '\u{202f}' | '_' | '\'')).collect();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok().filter(|n| *n > 0)
}

/// How full a bar is: `value` over `scale` (0 when there is no scale), at most full.
pub fn bar_frac(value: u64, scale: u64) -> f32 {
    if scale == 0 { 0. } else { (value as f64 / scale as f64).clamp(0., 1.) as f32 }
}

/// The month bar's colour against the soft limit: 0 normal, 1 from 80 %, 2 past it.
pub fn limit_tone(month: u64, limit: Option<u64>) -> u8 {
    match limit {
        Some(l) if l > 0 && month > l => 2,
        Some(l) if l > 0 && month * 5 > l * 4 => 1,
        _ => 0,
    }
}

/// The scale of the bars when a connection has no limit: the busiest connection's month, with some room.
pub fn common_scale(months: impl IntoIterator<Item = u64>) -> u64 {
    let max = months.into_iter().max().unwrap_or(0);
    max + max / 7
}

/// The provider as the «Ver gasto en …» button says it.
pub fn provider_short(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAi => "OpenAI",
        ProviderKind::Anthropic => "Claude",
        ProviderKind::Gemini => "Gemini",
        ProviderKind::Mistral => "Mistral",
        ProviderKind::Meta => "Meta",
        ProviderKind::DeepSeek => "DeepSeek",
        ProviderKind::Copilot => "GitHub",
        k => k.label(),
    }
}

/// Whose bill Folio's count is not: «Anthropic», «Google»…
fn bill_of(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAi => "OpenAI",
        ProviderKind::Anthropic => "Anthropic",
        ProviderKind::Gemini => "Google",
        ProviderKind::Mistral => "Mistral AI",
        ProviderKind::Meta => "Meta",
        ProviderKind::DeepSeek => "DeepSeek",
        ProviderKind::Copilot => "GitHub",
        _ => "",
    }
}

/// How the estimated cost was made, or why there is none, for a connection with the user's key.
pub(crate) fn price_note(t: &Tally, kind: ProviderKind) -> Option<String> {
    let who = match kind {
        ProviderKind::Anthropic => "Anthropic",
        ProviderKind::Gemini => "Google",
        k => provider_short(k),
    };
    if t.cost_estimated {
        let eur = if super::prices::usd_per_eur().is_some() { tr!("quillset-usageset-price-eur") } else { String::new() };
        let short = if t.unpriced { tr!("quillset-usageset-price-short") } else { String::new() };
        Some(tr!("quillset-usageset-price-note", who = who, eur = eur.as_str(), short = short.as_str()))
    } else if t.unpriced && t.tokens() > 0 {
        Some(tr!("quillset-usageset-no-estimate", who = who))
    } else {
        None
    }
}

/// «Cuenta de Folio en este equipo; no es la factura de Anthropic.»
pub fn bill_note(kind: ProviderKind) -> String {
    if !kind.is_cloud() {
        return tr!("quillset-usageset-bill-nobody");
    }
    match bill_of(kind) {
        "" => tr!("quillset-usageset-bill-provider"),
        who => tr!("quillset-usageset-bill-who", who = who),
    }
}

/// The provider a connection really talks to (the fake provider may play another one in debug tests).
pub fn shown_kind(kind: ProviderKind) -> ProviderKind {
    if kind == ProviderKind::Fake { super::backend::fake_as().unwrap_or(ProviderKind::Fake) } else { kind }
}

/// The meter card's line about this conversation (`None` when nothing was counted).
pub fn meter_line(t: &Tally, kind: ProviderKind) -> Option<String> {
    match total_show(t) {
        TotalShow::Hidden => None,
        TotalShow::NotReported => Some(tr!("quillset-usageset-copilot-no-report")),
        TotalShow::Counted if !kind.is_cloud() => Some(tr!("quillset-usageset-meter-free", tokens = super::context::thousands(t.tokens() as usize))),
        TotalShow::Counted => {
            let mut s = tr!("quillset-usageset-meter", sent = super::context::thousands(t.sent as usize), received = super::context::thousands(t.received as usize));
            if let Some(c) = usage::cost_text(&t) {
                s.push_str(&format!(" · {c}"));
            }
            Some(s)
        }
    }
}

// ------------------------------------------------------------------ the hub

impl QuillHub {
    /// The connection and provider of the conversation on `surface` (the model it asks now).
    fn conv_target(&self, surface: Surface) -> (Option<String>, ProviderKind, String) {
        let setup = super::backend::ProviderSetup::for_task(&self.prefs, self.chat_task(surface));
        let conn = setup.as_ref().map(|s| s.key.id.clone()).filter(|id| !id.is_empty()).or_else(|| self.prefs.active.as_ref().map(|a| a.connection.clone()));
        // the provider and model of the last answer, else what it would ask now
        let last = self.chat.turns.iter().rev().find_map(|t| match &t.state {
            TurnState::Done { provider: Some(p), model, .. } => Some((*p, model.clone())),
            _ => None,
        });
        let (kind, model) = match (last, setup) {
            (Some((k, m)), _) => (k, m),
            (None, Some(s)) => (s.kind, s.model),
            (None, None) => (ProviderKind::Fake, String::new()),
        };
        let model = if model.is_empty() { String::new() } else { super::service::model_display(kind, &model) };
        (conn, shown_kind(kind), model)
    }

    /// Ajustes › Quill › Consumo with `connection`'s row lit for a moment.
    pub(crate) fn open_usage_for(&mut self, connection: Option<String>, cx: &mut Context<Self>) {
        self.usage_ui.highlight = connection;
        cx.emit(super::service::QuillEvent::OpenSettingsPage(super::SettingsPage::Usage));
        self.usage_ui.hl_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HIGHLIGHT).await;
            this.update(cx, |this, cx| {
                this.usage_ui.highlight = None;
                this.usage_ui.hl_task = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The conversation's total in the chat's header, next to the model (mockup frame 1). `None` when nothing was
    /// counted yet.
    pub(crate) fn render_conv_total(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let total = conv_total(&self.chat.turns);
        let show = total_show(&total);
        if show == TotalShow::Hidden {
            return None;
        }
        let (conn, kind, model) = self.conv_target(surface);
        let tip = UsageTip { total: total.clone(), kind, model, connection: conn.clone(), hub: cx.entity().downgrade() };
        let mut el = folio_ui::tap(("quill-usage-total", surface as usize))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(22.))
            .px(px(6.))
            .rounded(t.radius_sm)
            .cursor_pointer()
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .hover(|s| s.bg(t.surface_hover).text_color(t.text))
            .on_click(cx.listener(move |this, _, _, cx| this.open_usage_for(conn.clone(), cx)))
            .hoverable_tooltip(move |_, cx| {
                let tip = tip.clone();
                cx.new(|_| tip).into()
            });
        match show {
            TotalShow::NotReported => {
                el = el.child(Icon::new(IconName::Info).size(t.icon_xs).color(t.text_faint));
            }
            _ => {
                // the number counts up when it changes; a new conversation starts where it is (no count from 0)
                let n = total.tokens() as f32;
                let number = tween(div().flex_none(), SharedString::from(format!("quill-usage-n-{}-{}", surface as usize, self.chat.epoch)), t, n, Duration::from_millis(600), 0., |d, v: f32| {
                    d.child(format!("{} tokens", k_label(v.max(0.).round() as u64)))
                });
                el = el.child(number);
                if let Some(c) = usage::cost_short(&total) {
                    el = el.child(div().flex_none().text_color(t.accent_text).child(format!("· {c}")));
                }
            }
        }
        Some(el.into_any_element())
    }

    /// The field of a connection's soft limit (made the first time the page shows it).
    fn limit_field(&mut self, id: &str, limit: Option<u64>, cx: &mut Context<Self>) -> Entity<TextField> {
        if let Some(f) = self.usage_ui.fields.get(id) {
            return f.clone();
        }
        let start = super::context::thousands(limit.unwrap_or(DEFAULT_LIMIT) as usize);
        let field = cx.new(|cx| {
            let mut f = TextField::plain(&format!("quill-usage-limit-{id}"), "1.000.000", cx).compact().max_chars(16);
            f.set_value(&start, cx);
            f
        });
        let conn = id.to_string();
        let sub = cx.subscribe(&field, move |this, field, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed | FieldEvent::Submit => {
                let text = field.read(cx).value().to_string();
                let Some(n) = parse_tokens(&text) else {
                    if matches!(ev, FieldEvent::Submit) {
                        field.update(cx, |f, cx| f.fail(cx));
                    }
                    return;
                };
                if this.prefs.usage_limits.get(&conn).is_some_and(|l| *l != n) {
                    let c = conn.clone();
                    this.change_prefs(move |p| {
                        p.usage_limits.insert(c, n);
                    }, cx);
                    crate::diag::info("quill: usage limit", &[("tokens", n.into())]);
                }
                if matches!(ev, FieldEvent::Submit) {
                    // as it reads back: «2.000.000»
                    let shown = super::context::thousands(n as usize);
                    if shown != text {
                        field.update(cx, |f, cx| f.set_value(&shown, cx));
                    }
                }
            }
            FieldEvent::Escape => {}
        });
        self.usage_ui.subs.push(sub);
        self.usage_ui.fields.insert(id.to_string(), field.clone());
        field
    }

    /// Switch a connection's soft limit on (with what its field says) or off.
    fn set_usage_limit(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let typed = self.usage_ui.fields.get(id).and_then(|f| parse_tokens(f.read(cx).value()));
        let n = typed.unwrap_or(DEFAULT_LIMIT);
        if on && typed.is_none()
            && let Some(f) = self.usage_ui.fields.get(id).cloned()
        {
            f.update(cx, |f, cx| f.set_value(&super::context::thousands(n as usize), cx));
        }
        let c = id.to_string();
        self.change_prefs(move |p| {
            if on {
                p.usage_limits.insert(c, n);
            } else {
                p.usage_limits.remove(&c);
            }
        }, cx);
        crate::diag::info("quill: usage limit switched", &[("on", on.into())]);
        cx.notify();
    }

    /// Ajustes › Quill › Consumo (mockup frame 3).
    pub(crate) fn settings_usage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let ink = self.cloud_usage(&t, cx);
        let conns = self.prefs.all_connections().into_iter().filter(|c| c.kind != ProviderKind::Cloud).collect::<Vec<_>>();
        let rows: Vec<(Connection, Tally, Tally)> = conns.into_iter().map(|c| (usage::today(&c.id), usage::this_month(&c.id), c)).map(|(d, m, c)| (c, d, m)).collect();
        let scale = common_scale(rows.iter().map(|(_, _, m)| m.tokens()));
        let nothing = rows.iter().all(|(_, d, m)| d.is_empty() && m.is_empty());

        // Quill Cloud counts its own: with nothing else asked, there is nothing more to say.
        let ink = match ink {
            Some(ink) if nothing => return ink,
            ink => ink,
        };
        let honest = div()
            .flex()
            .items_start()
            .gap(t.space_2)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.surface_sunken)
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .child(div().pt(px(2.)).child(Icon::new(IconName::Info).size(t.icon_sm).color(t.text_faint)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(tr!("quillset-usageset-bill-provider")))
                    .child(tr!("quillset-usageset-account-desc")),
            );

        let mut list = div().flex().flex_col().w_full();
        for (i, (c, today, month)) in rows.iter().enumerate() {
            list = list.child(self.usage_row(i, c, today, month, scale, &t, cx));
        }

        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .w_full()
            .children(ink)
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-usageset-heading")))
            .child(honest);
        if nothing {
            col = col.child(
                folio_ui::surfaces::EmptyState::new(IconName::Activity, tr!("quillset-usageset-empty"))
                    .description(tr!("quillset-usageset-empty-desc")),
            );
        }
        col.child(list)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-usageset-per-connection")))
            .into_any_element()
    }

    /// One connection: name, today and this month, cost, the provider's page and the soft limit.
    #[allow(clippy::too_many_arguments)]
    fn usage_row(&mut self, i: usize, c: &Connection, today: &Tally, month: &Tally, scale: u64, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let kind = shown_kind(c.kind);
        let local = !kind.is_cloud();
        let copilot = kind == ProviderKind::Copilot;
        let with_key = kind.needs_key();
        let limit = if with_key { self.prefs.usage_limits.get(&c.id).copied().filter(|l| *l > 0) } else { None };
        let row_scale = limit.unwrap_or(scale);

        // -- name
        let sub = if copilot {
            tr!("quillset-usageset-via-cli")
        } else if local {
            tr!("quillset-usageset-local")
        } else {
            tr!("quillset-usageset-with-key")
        };
        let name = div()
            .w(NAME_W)
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(c.display_name()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .min_w_0()
                    .child(div().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_faint).child(sub))
                    .when(local, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px(px(7.))
                                .rounded_full()
                                .border_1()
                                .border_color(t.accent_soft)
                                .text_size(t.text_2xs)
                                .text_color(t.accent_text)
                                .child(tr!("quillset-usageset-free")),
                        )
                    }),
            );

        // -- the numbers
        let counted = today.tokens() > 0 || month.tokens() > 0;
        let mut body = div().flex_1().min_w_0().flex().flex_col().gap(px(6.));
        if copilot && !counted {
            body = body.child(div().text_size(t.text_sm).text_color(t.text_secondary).child(tr!("quillset-usageset-copilot-no-report")));
            body = body.child(div().text_size(t.text_xs).text_color(t.text_faint).child(match usage::cost_text(&month) {
                Some(cost) => tr!("quillset-usageset-copilot-month", cost = cost.as_str()),
                None => tr!("quillset-usageset-copilot-maybe"),
            }));
        } else if !counted && month.cost.is_empty() {
            body = body.child(div().text_size(t.text_sm).text_color(t.text_faint).child(tr!("quillset-usageset-none-yet")));
        } else {
            let free = if local { tr!("quillset-usageset-free-suffix") } else { String::new() };
            for (j, (label, tally)) in [(tr!("quillset-usageset-today"), today), (tr!("quillset-usageset-month"), month)].into_iter().enumerate() {
                let tone = if j == 1 { limit_tone(tally.tokens(), limit) } else { 0 };
                let color = match tone {
                    2 => t.danger,
                    1 => t.warning,
                    _ => t.accent,
                };
                let frac = bar_frac(tally.tokens(), row_scale);
                let mut track = div().relative().flex_1().h(px(6.)).rounded(px(3.)).bg(t.border_subtle).overflow_hidden();
                // grows from empty when the page is entered; glides when the number changes
                let mut grow = SpringAnimation::new(spring_for(Duration::from_millis(500), 0.)).to(frac).from(0f32).with_epsilon(0.002);
                if t.reduce_motion {
                    grow = grow.playback(SpringPlayback::Completed);
                }
                track = track.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .rounded(px(3.))
                        .bg(color)
                        .with_spring(SharedString::from(format!("quill-usage-bar-{}-{j}", c.id)), grow, |d, v: f32| d.w(relative(v.clamp(0., 1.)))),
                );
                if j == 1 && limit.is_some() {
                    // the soft limit, at the end of the bar
                    track = track.child(div().absolute().right_0().top_0().bottom_0().w(px(2.)).bg(t.text_secondary).opacity(0.7));
                }
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2_5)
                        .text_size(t.text_xs)
                        .text_color(t.text_faint)
                        .child(div().w(px(62.)).flex_none().child(label))
                        .child(track)
                        .child(
                            div()
                                .w(px(118.))
                                .flex_none()
                                .text_right()
                                .text_color(if tone == 2 { t.danger } else { t.text_secondary })
                                .child(tr!("quillset-usageset-tokens-line", tokens = super::context::thousands(tally.tokens() as usize), free = free.as_str())),
                        ),
                );
            }
            if let Some(cost) = usage::cost_text(&month) {
                let line = if month.cost_estimated {
                    tr!("quillset-usageset-est-month", cost = cost.as_str())
                } else {
                    let by = if copilot { "Copilot".to_string() } else { provider_short(kind).to_string() };
                    tr!("quillset-usageset-cost-month", by = by.as_str(), cost = cost.as_str())
                };
                body = body.child(div().text_size(t.text_xs).text_color(t.text_secondary).child(line));
            }
            if let Some(note) = price_note(&month, kind) {
                body = body.child(div().text_size(t.text_xs).text_color(t.text_faint).child(note));
            }
            if month.estimated || today.estimated {
                body = body.child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-usageset-partly-estimated")));
            }
        }

        // -- the provider's own page
        let action: AnyElement = match usage::console_url(kind) {
            Some(url) if !local => {
                let label = if copilot { tr!("quillset-usageset-see-github") } else { tr!("quillset-usageset-see-spend", name = provider_short(kind)) };
                Button::new(SharedString::from(format!("quill-usage-console-{}", c.id)), label)
                    .sm()
                    .outline()
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, _, cx| crate::kinds::open_url(cx, url))
                    .into_any_element()
            }
            _ if local => div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-usageset-nothing-leaves")).into_any_element(),
            _ => div().into_any_element(),
        };
        let action = div().flex_none().flex().justify_end().child(action);

        let mut row = div().flex().flex_col().gap(t.space_2).py(t.space_3).px(t.space_2).child(if t.phone.is_some() {
            // (three columns do not fit in a phone)
            div().flex().flex_col().gap(t.space_1_5).child(div().flex().items_start().justify_between().gap(t.space_3).child(name).child(action)).child(body)
        } else {
            div().flex().items_start().gap(t.space_4).child(name).child(body).child(action)
        });

        // -- the soft limit (connections with a key)
        if with_key {
            let on = limit.is_some();
            let field = self.limit_field(&c.id, limit, cx);
            field.update(cx, |f, cx| f.set_disabled(!on, cx));
            let hub = cx.entity();
            let id = c.id.clone();
            row = row.child(
                div()
                    .flex()
                    .when(t.phone.is_some(), |d| d.flex_wrap())
                    .items_center()
                    .gap(t.space_2)
                    .when(t.phone.is_none(), |d| d.pl(NAME_W + t.space_4))
                    .text_size(t.text_sm)
                    .text_color(t.text_secondary)
                    .child(Switch::new(SharedString::from(format!("quill-usage-limit-on-{}", c.id)), on).on_change(move |on, _, cx| hub.update(cx, |this, cx| this.set_usage_limit(&id, on, cx))))
                    .child(tr!("quillset-usageset-alert-me"))
                    .child(div().w(px(110.)).flex_none().child(field))
                    .child(tr!("quillset-usageset-tokens-month")),
            );
        }

        // lit for a moment when arriving from the conversation's total
        let lit = self.usage_ui.highlight.as_deref() == Some(c.id.as_str());
        let soft = t.accent_soft;
        let row = row.rounded(t.radius_md);
        let row = tween_bool(row, SharedString::from(format!("quill-usage-hl-{}", c.id)), t, lit, t.motion_slow, 0., move |d, p| {
            let mut bg = soft;
            bg.a *= p.clamp(0., 1.);
            d.bg(bg)
        });
        div()
            .when(i > 0, |d| d.border_t_1().border_color(t.border_subtle))
            .child(row)
            .into_any_element()
    }
}

// ------------------------------------------------------------------ the total's hover card

/// The card on hover of the conversation's total (mockup frame 1).
#[derive(Clone)]
pub(crate) struct UsageTip {
    total: Tally,
    kind: ProviderKind,
    model: String,
    connection: Option<String>,
    hub: WeakEntity<QuillHub>,
}

impl Render for UsageTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if folio_ui::overlays::modal_shown(window, cx) {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        let hub = self.hub.clone();
        let conn = self.connection.clone();
        let go = folio_ui::tap("quill-usage-go")
            .flex()
            .items_center()
            .gap(px(5.))
            .mt(t.space_1)
            .cursor_pointer()
            .text_color(t.accent_text)
            .hover(|s| s.underline())
            .child(tr!("quillset-usageset-see-usage"))
            .child(Icon::new(IconName::ArrowRight).size(t.icon_xs).color(t.accent_text))
            .on_click(move |_, _, cx| {
                if let Some(h) = hub.upgrade() {
                    let c = conn.clone();
                    h.update(cx, |h, cx| h.open_usage_for(c, cx));
                }
            });
        let foot = div().flex().flex_col().gap(px(2.)).mt(t.space_1).pt(t.space_2).border_t_1().border_color(t.border_subtle).text_color(t.text_faint);
        let card = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .w(px(310.))
            .px(t.space_3_5)
            .py(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .font_family(t.sans.clone())
            .text_size(t.text_xs)
            .line_height(relative(t.line_normal))
            .text_color(t.text_secondary)
            .capture_any_mouse_down(|_, window, _| window.prevent_default());
        let card = if total_show(&self.total) == TotalShow::NotReported {
            card.child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_sm).text_color(t.text_strong).child(tr!("quillset-usageset-copilot-no-report")))
                .child(div().text_color(t.text_faint).child(tr!("quillset-usageset-no-invent")))
                .child(foot.child(go))
        } else {
            let who = match (self.model.is_empty(), self.kind) {
                (_, ProviderKind::Fake) => self.model.clone(),
                (true, k) => k.label().to_string(),
                (false, k) => format!("{} · {}", self.model, k.label()),
            };
            let kv = |k: String, v: String, accent: bool| {
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(div().flex_1().child(k))
                    .child(div().text_color(if accent { t.accent_text } else { t.text_strong }).child(v))
            };
            let mut rows = div().flex().flex_col().gap(px(3.)).mt(t.space_1);
            rows = rows.child(kv(tr!("quillset-usageset-sent"), super::context::thousands(self.total.sent as usize), false));
            rows = rows.child(kv(tr!("quillset-usageset-received"), super::context::thousands(self.total.received as usize), false));
            if let Some(c) = usage::cost_text(&self.total) {
                let k = if self.total.cost_estimated {
                    tr!("quillset-usageset-est-spend")
                } else if self.kind == ProviderKind::Copilot {
                    tr!("quillset-usageset-cost-copilot")
                } else {
                    tr!("quillset-usageset-cost-according", name = provider_short(self.kind))
                };
                rows = rows.child(kv(k, c, true));
            } else if !self.kind.is_cloud() {
                rows = rows.child(kv(tr!("quillset-usageset-cost"), tr!("quillset-usageset-free-lower"), false));
            }
            let mut foot = foot.child(bill_note(self.kind));
            if self.total.estimated {
                foot = foot.child(tr!("quillset-usageset-part-estimated"));
            }
            if let Some(note) = price_note(&self.total, self.kind) {
                foot = foot.child(note);
            }
            card.child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_sm).text_color(t.text_strong).child(tr!("quillset-usageset-total")))
                .when(!who.is_empty(), |d| d.child(div().text_color(t.text_faint).child(who)))
                .child(rows)
                .child(foot.child(go))
        };
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn header_numbers_read_like_the_mockup() {
        assert_eq!(k_label(0), "0");
        assert_eq!(k_label(999), "999");
        assert_eq!(k_label(1000), "1K");
        assert_eq!(k_label(12_400), "12,4K");
        assert_eq!(k_label(12_499), "12,4K");
        assert_eq!(k_label(999_999), "999,9K");
        assert_eq!(k_label(1_000_000), "1M");
        assert_eq!(k_label(1_250_000), "1,2M");
    }

    #[test]
    fn the_total_shows_tokens_cost_or_only_an_icon() {
        assert_eq!(total_show(&Tally::default()), TotalShow::Hidden);
        assert_eq!(total_show(&Tally { unreported: true, ..Default::default() }), TotalShow::NotReported);
        assert_eq!(total_show(&Tally { sent: 3, ..Default::default() }), TotalShow::Counted);
        // Copilot with a cost and no tokens
        assert_eq!(total_show(&Tally { cost: BTreeMap::from([("credits".into(), 1.)]), unreported: true, ..Default::default() }), TotalShow::Counted);
        // one turn of a key and one of Copilot that said nothing
        assert_eq!(total_show(&Tally { sent: 10, received: 2, unreported: true, ..Default::default() }), TotalShow::Counted);
    }

    #[test]
    fn typed_limits_take_spanish_thousands() {
        assert_eq!(parse_tokens("2.000.000"), Some(2_000_000));
        assert_eq!(parse_tokens(" 2 000 000 "), Some(2_000_000));
        assert_eq!(parse_tokens("150000"), Some(150_000));
        assert_eq!(parse_tokens("0"), None);
        assert_eq!(parse_tokens(""), None);
        assert_eq!(parse_tokens("2M"), None);
        assert_eq!(parse_tokens("-5"), None);
    }

    #[test]
    fn bars_scale_to_the_limit_or_the_busiest_connection() {
        assert_eq!(bar_frac(5, 0), 0.);
        assert_eq!(bar_frac(50, 100), 0.5);
        assert_eq!(bar_frac(500, 100), 1.);
        assert_eq!(common_scale([0, 700, 70]), 800);
        assert_eq!(common_scale(std::iter::empty()), 0);
        assert_eq!(limit_tone(100, None), 0);
        assert_eq!(limit_tone(79, Some(100)), 0);
        assert_eq!(limit_tone(81, Some(100)), 1);
        assert_eq!(limit_tone(100, Some(100)), 1);
        assert_eq!(limit_tone(101, Some(100)), 2);
    }

    #[test]
    fn the_notes_name_the_right_bill() {
        assert_eq!(bill_note(ProviderKind::Anthropic), "Cuenta de Folio en este equipo; no es la factura de Anthropic.");
        assert!(bill_note(ProviderKind::Embedded).contains("nadie"));
        assert_eq!(provider_short(ProviderKind::Anthropic), "Claude");
        assert_eq!(meter_line(&Tally::default(), ProviderKind::OpenAi), None);
        assert_eq!(meter_line(&Tally { unreported: true, ..Default::default() }, ProviderKind::Copilot).unwrap(), tr!("quillset-usageset-copilot-no-report"));
        assert_eq!(meter_line(&Tally { sent: 41_300, received: 2_150, ..Default::default() }, ProviderKind::Anthropic).unwrap(), "Esta conversación: 41.300 tokens enviados · 2.150 recibidos");
        assert_eq!(meter_line(&Tally { sent: 1_000, received: 500, ..Default::default() }, ProviderKind::Ollama).unwrap(), "Esta conversación: 1.500 tokens · gratis");
    }
}
