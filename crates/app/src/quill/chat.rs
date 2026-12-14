//! The conversation, as the panel and the full screen draw it (mockup frames f-chat, f-full, f-err): the
//! questions, the answers streaming in, the citation chips that open the exact block or event, «no lo sé»
//! set apart, what left the computer under each answer, the error cards, and the composer.

use folio_llm::{Egress, ErrorKind, ProviderKind};
use folio_quill::{Citation, SourceKind};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::surfaces::{CalloutTone, EmptyState};
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, HighlightStyle, InteractiveText, SharedString, StyledText, Window, div, px, relative};

use super::answer_text::{self, ParaKind};
use super::service::{QuillHub, Surface, TurnState, UiTurn};
use super::setup::Path as SetupPath;

impl QuillHub {
    /// The whole conversation column: messages (scrolling) and the composer below.
    pub(crate) fn render_conversation(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let full = surface == Surface::Full;
        let (pad_x, gap) = if full { (t.space_6, t.space_6) } else { (t.space_3_5, t.space_4) };
        let mut content = div().flex().flex_col().flex_none().w_full().gap(gap).px(pad_x).pt(t.space_4).pb(t.space_6);
        if full {
            content = content.max_w(px(720.)).mx_auto();
        }
        if let Some(gate) = self.render_gate(surface, &t, cx) {
            content = content.child(gate);
            return div().size_full().min_h_0().flex().flex_col().child(div().id(("quill-gate", surface as usize)).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().child(content)).into_any_element();
        }
        if self.chat.temporary {
            content = content.child(fade_in(
                Callout::new().tone(CalloutTone::Info).icon(IconName::Clock).text("Chat temporal. No se guarda en la libreta y desaparece al cerrarlo o al empezar otro."),
                replay_id("quill-temp-banner", self.chat.epoch),
                &t,
            ));
        }
        if full && self.chat.from_panel && !self.chat.page_off {
            if let Some(p) = &self.chat.pinned_page {
                let row = div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(div().flex_1().min_w_0().child(format!("Seguida desde el panel, junto a «{}». La página sigue siendo el contexto.", p.title)))
                    .child(
                        Button::new("quill-handoff-drop", "Quitar la página")
                            .sm()
                            .ghost()
                            .tooltip("Preguntar a toda la libreta, sin esta página como contexto")
                            .on_click(cx.listener(|this, _, _, cx| this.set_page_off(true, cx))),
                    );
                content = content.child(fade_in(Callout::new().tone(CalloutTone::Accent).icon(IconName::PanelRight).child(row), replay_id("quill-handoff", self.chat.epoch), &t));
            }
        }
        if self.chat.turns.is_empty() {
            content = content.child(self.render_empty(surface, &t, cx));
        }
        let last = self.chat.turns.last().map(|t| t.id);
        let turns = self.chat.turns.clone();
        for turn in &turns {
            content = content.child(self.render_turn(turn, Some(turn.id) == last, surface, &t, cx));
            // memory saved, updated or forgotten in this turn: the same bar as the learning one
            for (i, n) in turn.memory.iter().enumerate() {
                content = content.child(self.learn_bar(format!("quill-mem-{}-{}-{i}", surface as usize, turn.id), n, false, cx));
            }
        }
        // memory: «Quill aprendió N cosas · Ver» after the last turn
        content = content.children(self.render_learn_notice(cx));
        let scroll = if full { self.scroll_full.clone() } else { self.scroll_panel.clone() };
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(("quill-scroll", surface as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .flex()
                    .flex_col()
                    .child(content),
            )
            .child(self.render_composer(surface, &t, window, cx))
            .into_any_element()
    }

    /// Before any conversation: no notebook, locked, Quill off or without a model.
    fn render_gate(&mut self, _surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.nb.is_none() {
            return Some(EmptyState::new(IconName::BookOpen, "Abre una libreta").description("Quill responde sobre la libreta abierta.").into_any_element());
        }
        if self.locked {
            return Some(error_card(t, IconName::Lock, "La libreta está bloqueada", "Desbloquéala para preguntar. Quill no lee nada mientras está bloqueada.", Vec::new()));
        }
        if !self.prefs.enabled && self.prefs.provider.is_some() {
            let on = Button::new("quill-turn-on", "Encender Quill").primary().icon(IconName::Sparkles).on_click(cx.listener(|this, _, _, cx| this.change_prefs(|p| p.enabled = true, cx)));
            return Some(error_card(t, IconName::Sparkles, "Quill está apagado", "Con Quill apagado no se carga ningún modelo ni se indexa la libreta.", vec![on.into_any_element()]));
        }
        if !self.prefs.configured() {
            let engine = Button::new("quill-gate-engine", "Usar uno de este equipo").primary().icon(IconName::Zap).on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Engine), cx)));
            let server = Button::new("quill-gate-server", "Ollama o LM Studio").outline().icon(IconName::Monitor).on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Server), cx)));
            let key = Button::new("quill-gate-key", "Usar mi clave").outline().icon(IconName::KeyRound).on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Key), cx)));
            return Some(error_card(
                t,
                IconName::Sparkles,
                "Quill necesita un modelo",
                "Elige con qué piensa: un modelo en este equipo (privado, sin instalar nada) o tu clave de un proveedor.",
                vec![engine.into_any_element(), server.into_any_element(), key.into_any_element()],
            ));
        }
        None
    }

    fn render_empty(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let ctx = self.context_page(surface);
        let mut sugg: Vec<String> = Vec::new();
        if let Some(p) = &ctx {
            sugg.push(format!("Resume «{}»", p.title));
        }
        sugg.push("¿Qué tengo pendiente esta semana?".into());
        sugg.push("¿Qué se decidió en la última reunión?".into());
        let mut list = div().flex().flex_col().gap(t.space_1_5).w_full();
        for (i, s) in sugg.into_iter().enumerate() {
            let q = s.clone();
            list = list.child(
                div()
                    .id(("quill-sugg", i))
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_3)
                    .py(t.space_2)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(t.border_subtle)
                    .bg(t.surface)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover).border_color(t.border))
                    .text_size(t.text_sm)
                    .text_color(t.text_secondary)
                    .child(Icon::new(IconName::CornerDownLeft).size(t.icon_xs).color(t.text_faint))
                    .child(div().flex_1().min_w_0().child(s))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask(q.clone(), surface, cx);
                    })),
            );
        }
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_3)
            .pt(if surface == Surface::Full { t.space_10 } else { t.space_6 })
            .child(
                div()
                    .size(px(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_full)
                    .bg(t.accent_soft)
                    .child(Icon::new(IconName::Sparkles).size(t.icon_xl).color(t.accent_text)),
            )
            .child(div().font_family(t.title_family()).text_size(t.text_h2).text_color(t.text_strong).child("¿En qué te ayudo?"))
            .child(
                div()
                    .text_center()
                    .text_size(t.text_sm)
                    .line_height(relative(t.line_relaxed))
                    .text_color(t.text_muted)
                    .child(format!("Pregunta lo que quieras sobre «{name}». Quill busca en tus páginas, tareas, reuniones y eventos, y te dice de dónde lo saca.")),
            )
            .child(div().pt(t.space_2).w_full().child(list));
        slide_in(body, replay_id("quill-empty", self.chat.epoch), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element()
    }

    fn render_turn(&mut self, turn: &UiTurn, last: bool, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        // The question just sent rises from the composer into the conversation.
        let q = slide_in(div().flex().flex_col().child(ChatBubble::new(turn.question.clone())), replay_id("quill-q", turn.id as usize), t, Edge::Bottom, px(if last { 14. } else { 6. }), t.motion_slow);
        let mut answer = div().flex().flex_col().gap(t.space_2_5);
        // actions: what Quill read and wants to change, with its permission cards
        if let Some(steps) = self.render_steps(turn, t, cx) {
            answer = answer.child(steps);
        }
        match &turn.state {
            // While a card waits, the card is what to look at; after the tools, the retrieval's line is old news.
            TurnState::Working(_) if turn.acts.waiting() => {}
            TurnState::Working(step) => {
                let step = if turn.acts.steps.is_empty() { step.clone() } else { "Preparando la respuesta…".to_string() };
                answer = answer.child(fade_in(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .text_size(t.text_sm)
                        .text_color(t.text_muted)
                        .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent_text).spin(true))
                        .child(step.clone()),
                    replay_id(SharedString::from(format!("quill-step-{}", turn.id)), step.len()),
                    t,
                ));
            }
            TurnState::Streaming => {
                answer = answer.child(self.render_text(turn, &turn.text, &[], true, t, cx));
            }
            TurnState::Done { citations, unknown, egress, region, via, provider, model, truncated } => {
                if *unknown {
                    answer = answer.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(t.space_2)
                            .px(t.space_3)
                            .py(t.space_2_5)
                            .rounded(t.radius_md)
                            .bg(t.surface_sunken)
                            .border_1()
                            .border_color(t.border_subtle)
                            .child(div().pt(px(2.)).child(Icon::new(IconName::Info).size(t.icon_sm).color(t.text_faint)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(t.space_0_5)
                                    .child(div().text_size(t.text_md).text_color(t.text_secondary).child(turn.text.clone()))
                                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child("Quill solo responde con lo que hay en la libreta. Prueba con otras palabras o añade la nota.")),
                            ),
                    );
                } else {
                    answer = answer.child(self.render_text(turn, &turn.text, citations, false, t, cx));
                }
                if *truncated {
                    answer = answer.child(note(t, IconName::TriangleAlert, "La respuesta se cortó: el modelo llegó a su límite de longitud."));
                }
                let place = Place { region: *region, via: via.clone() };
                answer = answer.child(self.render_sources_row(turn, citations, egress, &place, *provider, model, t, cx));
                if self.egress_open == Some(turn.id) {
                    answer = answer.child(self.render_egress_detail(turn, egress, &place, *provider, model, t));
                }
            }
            TurnState::Failed { kind, message, provider } => {
                if !turn.text.is_empty() {
                    answer = answer.child(self.render_text(turn, &turn.text, &[], false, t, cx));
                }
                answer = answer.child(self.render_failure(turn.id, *kind, message, *provider, last, t, cx));
            }
            TurnState::Cancelled => {
                if !turn.text.is_empty() {
                    answer = answer.child(self.render_text(turn, &turn.text, &[], false, t, cx));
                }
                let id = turn.id;
                let mut row = div().flex().items_center().gap(t.space_2).child(note(t, IconName::Square, "Detenido. Puedes seguir preguntando."));
                // A stopped answer that already changed something keeps its changes (and their undo): no retry.
                if last && turn.acts.changes.is_empty() {
                    row = row.child(Button::new(("quill-retry-c", id as usize), "Reintentar").sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.retry(id, cx))));
                }
                answer = answer.child(row);
            }
        }
        let _ = surface;
        // actions: the list of changes, with undo and redo
        if let Some(list) = self.render_changes(turn, t, cx) {
            answer = answer.child(list);
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(q)
            .child(fade_in(answer, replay_id("quill-a", turn.id as usize), t))
            .into_any_element()
    }

    /// The answer's paragraphs, with `[n]` markers that open their source. While streaming, a caret.
    fn render_text(&mut self, turn: &UiTurn, text: &str, citations: &[Citation], streaming: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let paras = answer_text::parse(text);
        let count = paras.len();
        let mut col = div().flex().flex_col().gap(t.space_2).text_size(t.text_md).line_height(relative(t.line_relaxed)).text_color(t.text);
        let hub = cx.entity();
        for (i, p) in paras.into_iter().enumerate() {
            let mut shown = p.text.clone();
            let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
            for r in &p.bold {
                highlights.push((r.clone(), HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), color: Some(t.text_strong), ..Default::default() }));
            }
            let mut ranges = Vec::new();
            let mut targets: Vec<Citation> = Vec::new();
            for (r, n) in &p.cites {
                let known = citations.iter().find(|c| c.n == *n).cloned();
                let color = if known.is_some() { t.accent_text } else { t.text_faint };
                highlights.push((r.clone(), HighlightStyle { color: Some(color), background_color: Some(t.accent_faint), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }));
                if let Some(c) = known {
                    ranges.push(r.clone());
                    targets.push(c);
                }
            }
            if streaming && i + 1 == count {
                let s = shown.len();
                shown.push_str(" ▍");
                highlights.push((s + 1..shown.len(), HighlightStyle { color: Some(t.accent), ..Default::default() }));
            }
            highlights.sort_by_key(|h| h.0.start);
            let styled = StyledText::new(shown).with_highlights(highlights);
            let id = SharedString::from(format!("quill-text-{}-{i}", turn.id));
            let el: AnyElement = if ranges.is_empty() {
                styled.into_any_element()
            } else {
                let hub = hub.clone();
                InteractiveText::new(id, styled)
                    .on_click(ranges, move |ix, _, cx| {
                        if let Some(c) = targets.get(ix).cloned() {
                            hub.update(cx, |h, cx| h.open_citation(&c, cx));
                        }
                    })
                    .into_any_element()
            };
            col = col.child(match p.kind {
                ParaKind::Text => div().child(el),
                ParaKind::Heading => div().pt(t.space_1).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(el),
                ParaKind::Bullet => div().flex().gap(t.space_2).child(div().flex_none().text_color(t.text_faint).child("•")).child(div().flex_1().min_w_0().child(el)),
                ParaKind::Numbered(n) => div().flex().gap(t.space_2).child(div().flex_none().text_color(t.text_faint).child(format!("{n}."))).child(div().flex_1().min_w_0().child(el)),
            });
        }
        if count == 0 && streaming {
            col = col.child(div().text_color(t.accent).child("▍"));
        }
        col.into_any_element()
    }

    /// Numbered chips (open the passage) and what left the computer.
    #[allow(clippy::too_many_arguments)]
    fn render_sources_row(&mut self, turn: &UiTurn, citations: &[Citation], egress: &Egress, place: &Place, provider: Option<ProviderKind>, _model: &str, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        for c in citations {
            let s = &c.source;
            let icon = match s.kind {
                SourceKind::Page => IconName::FileText,
                SourceKind::Task => IconName::SquareCheck,
                SourceKind::Event => IconName::Calendar,
                SourceKind::Meeting => IconName::Video,
                SourceKind::Memory => IconName::Sparkles,
            };
            let title = if s.title.trim().is_empty() { "Sin título".to_string() } else { s.title.clone() };
            let snippet: String = s.text.chars().take(220).collect();
            let tip = if s.text.chars().count() > 220 { format!("{snippet}…") } else { snippet };
            let cc = c.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("quill-cite-{}-{}", turn.id, c.n)))
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .h(px(24.))
                    .pl(t.space_1)
                    .pr(t.space_2)
                    .rounded(t.radius_sm)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_subtle)
                    .cursor_pointer()
                    .hover(|st| st.bg(t.surface_hover).border_color(t.border))
                    .text_size(t.text_xs)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_w(px(16.))
                            .h(px(16.))
                            .px(px(3.))
                            .rounded(t.radius_xs)
                            .bg(t.accent_soft)
                            .text_color(t.accent_text)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(t.text_2xs)
                            .child(c.n.to_string()),
                    )
                    .child(Icon::new(icon).size(t.icon_xs).color(t.text_muted))
                    .child(div().max_w(px(180.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(t.text_secondary).child(title))
                    .tooltip(Tooltip::text(tip))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_citation(&cc, cx))),
            );
        }
        let (icon, label, color) = egress_label(egress, place, t);
        let _ = provider;
        let open = self.egress_open == Some(turn.id);
        let id = turn.id;
        row = row.child(
            div()
                .id(SharedString::from(format!("quill-egress-{}", turn.id)))
                .flex()
                .items_center()
                .gap(t.space_1)
                .h(px(24.))
                .px(t.space_1_5)
                .rounded(t.radius_sm)
                .cursor_pointer()
                .when(open, |d| d.bg(t.surface_hover))
                .hover(|st| st.bg(t.surface_hover))
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child(Icon::new(icon).size(t.icon_xs).color(color))
                .child(label)
                .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.egress_open = if this.egress_open == Some(id) { None } else { Some(id) };
                    cx.notify();
                })),
        );
        row.into_any_element()
    }

    fn render_egress_detail(&self, turn: &UiTurn, egress: &Egress, place: &Place, provider: Option<ProviderKind>, model: &str, t: &folio_ui::Tokens) -> AnyElement {
        let left = egress.left_machine();
        let mut lines: Vec<String> = Vec::new();
        let who = match egress {
            Egress::Local => format!("{} en este equipo", provider_name(provider)),
            Egress::Network { host } => format!("un servidor de tu red ({host})"),
            Egress::Cloud { provider } => cloud_who(*provider, place),
        };
        if let (Egress::Cloud { provider }, Some(host)) = (egress, &place.via) {
            lines.push(format!("Fue a {host}, una dirección que pusiste tú en vez de la oficial de {}.", provider.label()));
        }
        if left {
            lines.push("Tu pregunta y las anteriores de esta conversación.".into());
            lines.push(match turn.sent.passages {
                0 => "Ningún fragmento de la libreta (no encontró nada sobre ello).".into(),
                1 => "1 fragmento de esta libreta.".into(),
                n => format!("{n} fragmentos de esta libreta, no la libreta entera."),
            });
            if turn.sent.from_open_page {
                lines.push("Parte de la página abierta.".into());
            }
        } else {
            let read = match turn.sent.passages {
                0 => "La pregunta no salió de él.".to_string(),
                1 => "La pregunta y el fragmento que leyó no salieron de él.".to_string(),
                n => format!("La pregunta y los {n} fragmentos que leyó no salieron de él."),
            };
            lines.push(format!("El modelo ({}) se ejecutó en este equipo. {read}", if model.is_empty() { "local" } else { model }));
        }
        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .p(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .line_height(relative(t.line_normal))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .text_size(t.text_sm)
                    .child(if left { format!("Qué salió del equipo, hacia {who}") } else { "Nada salió del equipo".to_string() }),
            );
        for l in lines {
            col = col.child(div().flex().gap(t.space_1_5).text_color(t.text_secondary).child(div().text_color(t.text_faint).child("·")).child(div().flex_1().child(l)));
        }
        if left {
            col = col.child(div().pt(t.space_1).text_color(t.text_faint).child(format!("Modelo: {model}. El índice de la libreta se hizo en este equipo; no se envió.")));
        }
        fade_in(col, replay_id("quill-egress-detail", turn.id as usize), t).into_any_element()
    }

    /// The f-err cards, by what failed.
    #[allow(clippy::too_many_arguments)]
    fn render_failure(&mut self, turn: u64, kind: ErrorKind, message: &str, provider: Option<ProviderKind>, last: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = provider_name(provider);
        let local = matches!(provider, Some(ProviderKind::Ollama | ProviderKind::LmStudio));
        let mut actions: Vec<AnyElement> = Vec::new();
        let retry = |label: &'static str, cx: &mut Context<Self>| {
            Button::new(("quill-retry", turn as usize), label).sm().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.retry(turn, cx))).into_any_element()
        };
        let setup = |id: &'static str, label: &'static str, path: Option<SetupPath>, cx: &mut Context<Self>| {
            Button::new((id, turn as usize), label).sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.open_setup(path, cx))).into_any_element()
        };
        let (icon, title, body): (IconName, String, String) = match kind {
            // OpenAI's EU endpoint with a key of a project without European residency: offer the global region (the
            // user's choice, never automatic).
            ErrorKind::Auth if provider.is_some_and(|p| super::service::eu_key_refused(p, &self.prefs.base_url_for(p), kind)) => {
                actions.push(
                    Button::new(("quill-use-global", turn as usize), "Usar la región Global")
                        .sm()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_prefs(|p| {
                                p.regions.insert(ProviderKind::OpenAi.id().to_string(), folio_llm::Region::Global.id().to_string());
                            }, cx);
                            if last {
                                this.retry(turn, cx);
                            }
                        }))
                        .into_any_element(),
                );
                actions.push(setup("quill-fix-key", "Cambiar la clave", Some(SetupPath::Key), cx));
                (IconName::KeyRound, format!("{name} rechazó la clave"), super::service::EU_KEY_REFUSED.into())
            }
            ErrorKind::Auth => {
                actions.push(setup("quill-fix-key", "Cambiar la clave", Some(SetupPath::Key), cx));
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                (IconName::KeyRound, format!("{name} rechazó la clave"), "Falta la clave, no es válida o ya no tiene permiso. Cámbiala y vuelve a intentarlo.".into())
            }
            ErrorKind::Network if local => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                actions.push(setup("quill-fix-server", "Otro modelo", Some(SetupPath::Server), cx));
                (IconName::Monitor, format!("{name} no responde"), format!("¿Está abierto? Quill lo busca en {}.", host_of(&provider.map(|p| self.prefs.base_url_for(p)).unwrap_or_default())))
            }
            ErrorKind::Network => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                actions.push(setup("quill-fix-engine", "Usar uno de este equipo", Some(SetupPath::Engine), cx));
                (IconName::WifiOff, "No hay conexión".into(), format!("No se pudo llegar a {}. Comprueba la conexión a internet. Con un modelo de este equipo, Quill funciona sin ella.", mid_sentence(name)))
            }
            ErrorKind::ModelNotFound => match provider {
                Some(p) => {
                    actions.push(setup("quill-fix-model", "Elegir otro modelo", None, cx));
                    (IconName::CircleAlert, "Falta el modelo".into(), match self.prefs.model_for(p) {
                        m if m.is_empty() => format!("{name} no tiene ese modelo."),
                        m => format!("{name} no tiene el modelo «{m}»."),
                    })
                }
                None => {
                    actions.push(setup("quill-fix-model", "Elegir un modelo", None, cx));
                    (IconName::CircleAlert, "Quill necesita un modelo".into(), message.to_string())
                }
            },
            ErrorKind::Engine => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                actions.push(Button::new(("quill-fix-settings", turn as usize), "Ajustes de Quill").sm().ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(super::service::QuillEvent::OpenSettings))).into_any_element());
                (IconName::Zap, "El motor de Folio falló".into(), "No se pudo cargar o ejecutar el modelo en este equipo.".into())
            }
            ErrorKind::RateLimit => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                (IconName::Clock, format!("{name} pide esperar"), "Has llegado al límite de peticiones o de gasto de tu cuenta. Prueba dentro de un rato.".into())
            }
            ErrorKind::ContextTooLong => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                actions.push(Button::new(("quill-fix-new", turn as usize), "Conversación nueva").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.new_chat(cx))).into_any_element());
                (IconName::CircleAlert, "No cabe en el modelo".into(), "La conversación es demasiado larga para este modelo. Empieza una nueva.".into())
            }
            ErrorKind::Cancelled => (IconName::Square, "Cancelado".into(), String::new()),
            ErrorKind::Server | ErrorKind::BadRequest | ErrorKind::ToolsUnsupported => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                (IconName::CircleAlert, format!("{name} devolvió un error"), "No pudo responder a esta pregunta.".into())
            }
        };
        let mut card = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .bg(t.danger_soft)
            .border_1()
            .border_color(t.danger_border)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2)
                    .child(div().pt(px(2.)).child(Icon::new(icon).size(t.icon_md).color(t.danger)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.space_0_5)
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
                            .children((!body.is_empty()).then(|| div().text_size(t.text_sm).text_color(t.text_secondary).child(body)))
                            // The provider's own words, when they add something (a rejected key always reads the same).
                            .children((!message.trim().is_empty() && kind != ErrorKind::Auth).then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(message.trim().to_string()))),
                    ),
            );
        if !actions.is_empty() {
            card = card.child(div().flex().flex_wrap().gap(t.space_2).pl(t.space_6).children(actions));
        }
        card.into_any_element()
    }

    /// The question box: the field, send (or stop), and below it what Quill is looking at.
    fn render_composer(&mut self, surface: Surface, t: &folio_ui::Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let input = self.input(surface).clone();
        let empty = input.read(cx).value().trim().is_empty();
        let focused = input.read(cx).is_focused(window);
        let busy = self.busy();
        // The send button: empty → ready → «Detener», each change pops in.
        let (state, action) = if busy {
            (2usize, IconButton::new(("quill-stop", surface as usize), IconName::Square).filled().tooltip("Detener").on_click(cx.listener(|this, _, _, cx| this.cancel(cx))).into_any_element())
        } else {
            (
                usize::from(!empty),
                IconButton::new(("quill-send", surface as usize), IconName::ArrowUp)
                    .filled()
                    .disabled(empty)
                    .tooltip("Preguntar (Intro). Mayús+Intro: otra línea")
                    .on_click(cx.listener(move |this, _, _, cx| this.submit(surface, cx)))
                    .into_any_element(),
            )
        };
        let action = folio_ui::motion::pop_in(div().flex_none().child(action), replay_id(SharedString::from(format!("quill-send-state-{}", surface as usize)), state), t);
        let ctx = self.context_page(surface);
        let mut foot = div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).min_w_0();
        if self.chat.temporary {
            foot = foot.child(Icon::new(IconName::Clock).size(t.icon_xs).color(t.info)).child(div().text_color(t.info).child("Temporal"));
            foot = foot.child("·");
        }
        let offered = self.page_offered(surface);
        let sid = surface as usize;
        foot = foot.child(match (&ctx, &offered) {
            // The page is the context: its name and a cross to take it off.
            (Some(p), _) => div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .min_w_0()
                .child(Icon::new(IconName::FileText).size(t.icon_xs).color(t.text_faint))
                .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(format!("Junto a «{}»", p.title)))
                .child(
                    div()
                        .id(("quill-ctx-drop", sid))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(16.))
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .tooltip(Tooltip::text("Quitar la página: preguntar a toda la libreta"))
                        .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_faint))
                        .on_click(cx.listener(|this, _, _, cx| this.set_page_off(true, cx))),
                ),
            // Taken off: the whole notebook, and a way back.
            (None, Some(p)) => div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .min_w_0()
                .child(div().flex_none().child("Toda la libreta ·"))
                .child(
                    div()
                        .id(("quill-ctx-add", sid))
                        .flex()
                        .items_center()
                        .gap(t.space_1)
                        .min_w_0()
                        .cursor_pointer()
                        .text_color(t.text_secondary)
                        .hover(|s| s.text_color(t.accent_text))
                        .child(Icon::new(IconName::Plus).size(t.icon_xs))
                        .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(format!("Añadir «{}»", p.title)))
                        .on_click(cx.listener(|this, _, _, cx| this.set_page_off(false, cx))),
                ),
            (None, None) => div().child("Toda la libreta"),
        });
        if self.recording {
            foot = foot.child("·").child(div().text_color(t.warning).child("Grabando una reunión: el índice espera"));
        }
        // The box: the text area (it grows by itself) and the button at its foot; the border follows the focus.
        let (border, ring) = (t.border, t.accent);
        let frame = div()
            .flex()
            .items_end()
            .gap(t.space_2)
            .w_full()
            .pl(t.space_3)
            .pr(t.space_1_5)
            .py(t.space_1_5)
            .rounded(t.radius_lg)
            .border_1()
            .bg(t.surface_sunken)
            .child(div().flex_1().min_w_0().py(px(3.)).child(input))
            .child(action);
        let frame = folio_ui::motion::tween_bool(frame, SharedString::from(format!("quill-composer-focus-{}", surface as usize)), t, focused, t.motion_base, 0., move |d, p| {
            d.border_color(folio_ui::motion::blend(border, ring, p.clamp(0., 1.)))
        });
        let (px_x, pb) = if surface == Surface::Full { (t.space_6, t.space_5) } else { (t.space_3_5, t.space_3) };
        let mut inner = div().flex().flex_col().gap(t.space_1_5).w_full();
        if surface == Surface::Full {
            inner = inner.max_w(px(720.)).mx_auto();
        }
        div()
            .flex_none()
            .px(px_x)
            .pt(t.space_2)
            .pb(pb)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(inner.child(frame).child(foot))
            .into_any_element()
    }
}

/// «El motor de Folio» inside a sentence: «el motor de Folio» (names like «OpenAI» stay as they are).
fn mid_sentence(name: &str) -> String {
    match name.split_once(' ') {
        Some((first @ ("El" | "Un"), rest)) => format!("{} {rest}", first.to_lowercase()),
        _ => name.to_string(),
    }
}

fn provider_name(k: Option<ProviderKind>) -> &'static str {
    match k {
        Some(ProviderKind::Embedded) => "El motor de Folio",
        Some(ProviderKind::Fake) if super::service::fake_mode() => "El proveedor de prueba",
        Some(ProviderKind::Fake) | None => "Un proveedor desconocido",
        Some(other) => other.label(),
    }
}

/// Where a cloud answer was processed, as far as is known: the region of the official endpoint, or the host of the
/// user's own address.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Place {
    pub region: Option<folio_llm::Region>,
    pub via: Option<String>,
}

/// «Mistral AI (UE)», «OpenAI», or the user's own host («proxy.empresa.com»: never a region for it).
pub(crate) fn cloud_who(provider: ProviderKind, place: &Place) -> String {
    match &place.via {
        Some(host) => host.clone(),
        None => format!("{}{}", provider.label(), super::service::region_suffix(place.region)),
    }
}

/// «Todo se quedó en este equipo» / «Salió del equipo: <proveedor> (UE)».
pub(crate) fn egress_label(e: &Egress, place: &Place, t: &folio_ui::Tokens) -> (IconName, String, gpui::Hsla) {
    match e {
        Egress::Local => (IconName::ShieldCheck, "Todo se quedó en este equipo".into(), t.accent),
        Egress::Network { host } => (IconName::Monitor, format!("Salió del equipo: {host}"), t.warning),
        Egress::Cloud { provider } => (IconName::Cloud, format!("Salió del equipo: {}", cloud_who(*provider, place)), t.warning),
    }
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url).to_string()
}

fn note(t: &folio_ui::Tokens, icon: IconName, text: &str) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .text_size(t.text_xs)
        .text_color(t.text_muted)
        .child(Icon::new(icon).size(t.icon_xs).color(t.text_faint))
        .child(text.to_string())
        .into_any_element()
}

/// A card for a state that stops the conversation (no model, locked…).
pub(crate) fn error_card(t: &folio_ui::Tokens, icon: IconName, title: &str, body: &str, actions: Vec<AnyElement>) -> AnyElement {
    let card = div()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .p(t.space_4)
        .rounded(t.radius_lg)
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_start()
                .gap(t.space_3)
                .child(
                    div()
                        .flex_none()
                        .size(px(34.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_md)
                        .bg(t.accent_soft)
                        .child(Icon::new(icon).size(t.icon_lg).color(t.accent_text)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_lg).text_color(t.text_strong).child(title.to_string()))
                        .child(div().text_size(t.text_sm).line_height(relative(t.line_relaxed)).text_color(t.text_muted).child(body.to_string())),
                ),
        )
        .when(!actions.is_empty(), |d| d.child(div().flex().flex_wrap().gap(t.space_2).children(actions)));
    slide_in(card, "quill-gate-card", t, Edge::Bottom, px(6.), t.motion_slow).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_llm::Region;

    #[test]
    fn egress_names_the_region_or_the_users_host() {
        let eu = Place { region: Some(Region::Eu), via: None };
        assert_eq!(format!("Salió del equipo: {}", cloud_who(ProviderKind::Mistral, &eu)), "Salió del equipo: Mistral AI (UE)");
        assert_eq!(cloud_who(ProviderKind::OpenAi, &Place { region: Some(Region::Global), via: None }), "OpenAI");
        assert_eq!(cloud_who(ProviderKind::Anthropic, &Place::default()), "Claude (Anthropic)");
        assert_eq!(format!("Salió del equipo: {}", cloud_who(ProviderKind::DeepSeek, &Place::default())), "Salió del equipo: DeepSeek");
        let proxy = Place { region: Some(Region::Eu), via: Some("proxy.empresa.com".into()) };
        assert_eq!(cloud_who(ProviderKind::OpenAi, &proxy), "proxy.empresa.com");
    }
}
