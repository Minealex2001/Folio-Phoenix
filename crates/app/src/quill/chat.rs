//! The conversation, as the panel and the full screen draw it (mockup frames f-chat, f-full, f-err): the
//! questions, the answers streaming in, the citation chips that open the exact block or event, «no lo sé»
//! set apart, what left the computer under each answer, the error cards, and the composer.

use folio_llm::{Egress, ErrorKind, ProviderKind};
use folio_quill::{Citation, SourceKind};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::surfaces::{CalloutTone, EmptyState};
use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, Context, ExternalPaths, FontWeight, HighlightStyle, InteractiveText, ObjectFit, SharedString, StyledText, Window, div, px, relative};

use super::attachments::{ChatImage, DraftImage, PageHit};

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
        // Temporary chat: one quiet line while the chat is empty; afterwards the «Temporal» marks in the
        // header and under the composer are enough.
        if self.chat.temporary && self.chat.turns.is_empty() {
            let line = div()
                .flex()
                .justify_center()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_xs)
                .text_color(t.text_muted)
                .child(Icon::new(IconName::Clock).size(t.icon_sm).color(t.text_muted))
                .child("Temporal: no se guarda ni usa la memoria, y se borra al cerrarlo.");
            content = content.child(fade_in(line, replay_id("quill-temp-banner", self.chat.epoch), &t));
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
            // in the small chat of the corner, its own greeting (corner.rs)
            content = content.child(if self.look.in_corner { self.render_corner_greeting(&t, cx) } else { self.render_empty(surface, &t, cx) });
        }
        let last = self.chat.turns.last().map(|t| t.id);
        let turns = self.chat.turns.clone();
        // context.rs: the turns a summary covers are dimmed, and the summary's line goes after the last of them
        let covered = self.covered_turns();
        let divider_after = covered.last().copied();
        for turn in &turns {
            let el = self.render_turn(turn, Some(turn.id) == last, surface, &t, cx);
            content = content.child(if covered.is_empty() { el } else { self.dim_covered(el, turn.id, covered.contains(&turn.id), &t) });
            if Some(turn.id) == divider_after {
                content = content.children(self.render_summary_divider(surface, &t, cx));
            }
            // memory saved, updated or forgotten in this turn: the same bar as the learning one
            for (i, n) in turn.memory.iter().enumerate() {
                content = content.child(self.learn_bar(format!("quill-mem-{}-{}-{i}", surface as usize, turn.id), n, false, cx));
            }
        }
        // memory: «Quill aprendió N cosas · Ver» after the last turn
        content = content.children(self.render_learn_notice(cx));
        // «Compactar ahora» running
        content = content.children(self.render_compacting(&t));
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
            // the browser engine picker of «Buscar en la web…» (floats over the chat)
            .children(self.browser_picker.as_ref().map(|(p, _)| p.clone()))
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
        // live suggestions from the notebook (suggest.rs); a locked or closed notebook reveals nothing
        let sugg_ctx = match (&self.nb, self.locked) {
            (Some(nb), false) => Some(super::suggest::SuggestContext { db: nb.db.clone(), page: ctx.clone() }),
            _ => None,
        };
        let sugg = if surface == Surface::Full { self.sugg_full.clone() } else { self.sugg_panel.clone() };
        sugg.update(cx, |l, cx| l.set_context(sugg_ctx, cx));
        let list = div().w_full().child(sugg);
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_3)
            .pt(if surface == Surface::Full { t.space_10 } else { t.space_6 })
            // Quill himself (corner.rs: the mascot; hello when hovered)
            .child({
                let face = if surface == Surface::Full { self.look.face_full.clone() } else { self.look.face_panel.clone() };
                self.mascot_face(face, if surface == Surface::Full { "quill-face-full" } else { "quill-face-panel" }, cx)
            })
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
        let att = self.render_question_attachments(turn, t, cx);
        let q = slide_in(div().flex().flex_col().gap(t.space_1_5).children(att).child(ChatBubble::new(turn.question.clone())), replay_id("quill-q", turn.id as usize), t, Edge::Bottom, px(if last { 14. } else { 6. }), t.motion_slow);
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
    fn render_sources_row(&mut self, turn: &UiTurn, citations: &[Citation], egress: &Egress, place: &Place, provider: Option<ProviderKind>, model: &str, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        for c in citations {
            let s = &c.source;
            let icon = match s.kind {
                SourceKind::Page => IconName::FileText,
                SourceKind::Task => IconName::SquareCheck,
                SourceKind::Event => IconName::Calendar,
                SourceKind::Meeting => IconName::Video,
                SourceKind::Memory => IconName::Sparkles,
                SourceKind::Web => IconName::Link,
            };
            // a web shows its site; its title goes in the tip
            let title = match s.web_url() {
                Some(url) => folio_quill::web::site(url),
                None if s.title.trim().is_empty() => "Sin título".to_string(),
                None => s.title.clone(),
            };
            let snippet: String = s.text.chars().take(220).collect();
            let tip = if s.text.chars().count() > 220 { format!("{snippet}…") } else { snippet };
            let tip = if s.kind == SourceKind::Web { format!("{}\n{tip}\nSe abre en el navegador.", s.title) } else { tip };
            let cc = c.clone();
            row = row.child(
                folio_ui::tap(SharedString::from(format!("quill-cite-{}-{}", turn.id, c.n)))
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
            // «Guardar como página» (`crate::web_save`), never for a turn grounded with Google Search (its terms)
            if let Some(url) = s.web_url().filter(|_| !turn.acts.grounded) {
                let url = url.to_string();
                row = row.child(
                    folio_ui::tap(SharedString::from(format!("quill-cite-save-{}-{}", turn.id, c.n)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .ml(px(-4.))
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .hover(|st| st.bg(t.surface_hover))
                        .child(Icon::new(IconName::Download).size(t.icon_xs).color(t.text_faint))
                        .tooltip(Tooltip::text("Guardar como página"))
                        .on_click(cx.listener(move |this, _, _, cx| this.save_web(url.clone(), cx))),
                );
            }
        }
        // Google's «Search Suggestions» of a grounded answer (Gemini API terms: shown with it). Folio can't render
        // their HTML, so each suggestion is a chip in Google's style that opens the search in the browser.
        for (i, (label, url)) in turn.acts.suggestions.iter().enumerate() {
            let url = url.clone();
            row = row.child(
                folio_ui::tap(SharedString::from(format!("quill-suggest-{}-{i}", turn.id)))
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .h(px(24.))
                    .px(t.space_2)
                    .rounded(t.radius_full)
                    .bg(gpui::white())
                    .border_1()
                    .border_color(gpui::rgb(0xd2e3fc))
                    .cursor_pointer()
                    .hover(|st| st.bg(gpui::rgb(0xf1f3f4)))
                    .text_size(t.text_xs)
                    .text_color(gpui::rgb(0x3c4043))
                    .child(gpui::img(SharedString::from(folio_web::engines::BrowserEngine::Google.logo())).size(px(12.)))
                    .child(div().max_w(px(220.)).overflow_hidden().text_ellipsis().whitespace_nowrap().child(label.clone()))
                    .tooltip(Tooltip::text("Sugerencia de búsqueda de Google. Se abre en el navegador."))
                    .on_click(move |_, _, cx| {
                        crate::diag::info("quill: web: search suggestion opened in the browser", &[]);
                        crate::kinds::open_url(cx, &url);
                    }),
            );
        }
        let (mut icon, mut label, mut color) = egress_label(egress, place, t);
        // pictures that went with the question are said on the line itself
        if egress.left_machine() && !turn.images.is_empty() {
            label.push_str(if turn.images.len() == 1 { ", con la imagen" } else { ", con las imágenes" });
        }
        // other apps' tools it called (their data went to them)
        if let Some(apps) = external_apps(turn) {
            if egress.left_machine() {
                label.push_str(&format!(" · y a {apps}"));
            } else {
                label = format!("Usó otras apps: {apps}");
                icon = IconName::Puzzle;
                color = t.warning;
            }
        }
        // the web: searches and downloads leave the computer even with a local model
        if let Some(w) = web_phrase(&turn.acts) {
            if egress.left_machine() || external_apps(turn).is_some() {
                label.push_str(&format!(" · y {w}"));
            } else {
                label = format!("Salió del equipo: {w}");
                icon = IconName::Link;
                color = t.warning;
            }
        }
        // Only an icon in the answer; everything about it on hover.
        let (title, lines, foot) = egress_detail(turn, egress, place, provider, model);
        let tip = EgressTip { label: label.into(), icon, color, title: title.into(), lines: lines.into_iter().map(Into::into).collect(), foot: foot.map(Into::into) };
        row = row.child(
            folio_ui::tap(SharedString::from(format!("quill-egress-{}", turn.id)))
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(t.radius_sm)
                .hover(|st| st.bg(t.surface_hover))
                .child(Icon::new(icon).size(t.icon_sm).color(color))
                .tooltip(move |_, cx| {
                    let tip = tip.clone();
                    cx.new(|_| tip).into()
                }),
        );
        row.into_any_element()
    }
}

/// What left the computer for one answer, in the hover card of its icon.
#[derive(Clone)]
pub(crate) struct EgressTip {
    label: SharedString,
    icon: IconName,
    color: gpui::Hsla,
    title: SharedString,
    lines: Vec<SharedString>,
    foot: Option<SharedString>,
}

impl EgressTip {
    /// The same hover card for another surface (Quill inside the editor: `inline_view.rs`).
    pub(crate) fn new(label: String, icon: IconName, color: gpui::Hsla, title: String, lines: Vec<String>, foot: Option<String>) -> Self {
        Self { label: label.into(), icon, color, title: title.into(), lines: lines.into_iter().map(Into::into).collect(), foot: foot.map(Into::into) }
    }
}

impl EgressTip {
    /// Some line would not fit on one row of the card.
    fn long(&self) -> bool {
        let n = |x: &SharedString| x.chars().count();
        n(&self.label) > 40 || n(&self.title) > 48 || self.lines.iter().any(|l| n(l) > 44) || self.foot.as_ref().is_some_and(|f| n(f) > 48)
    }
}

impl Render for EgressTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if folio_ui::overlays::modal_shown(window, cx) {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            // GPUI wraps text only inside a known width: a card with long lines gets a fixed one (a maximum alone
            // let a line run out of the card, owner 2026-12-15).
            .map(|d| if self.long() { d.w(px(340.)) } else { d.max_w(px(340.)) })
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .font_family(t.sans.clone())
            .text_size(t.text_xs)
            .line_height(relative(t.line_normal))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(t.text_sm)
                    .text_color(t.text_strong)
                    .child(Icon::new(self.icon).size(t.icon_sm).color(self.color))
                    .child(self.label.clone()),
            )
            .when(!self.title.is_empty(), |d| d.child(div().w_full().min_w_0().text_color(t.text_muted).child(self.title.clone())));
        // Every text row takes the card's width so long lines wrap inside it (owner, 2026-12-15: a line ran out
        // of the card).
        for l in &self.lines {
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .gap(t.space_1_5)
                    .text_color(t.text_secondary)
                    .child(div().flex_none().text_color(t.text_faint).child("·"))
                    .child(div().flex_1().min_w_0().child(l.clone())),
            );
        }
        if let Some(f) = &self.foot {
            col = col.child(div().w_full().min_w_0().pt(t.space_1).text_color(t.text_faint).child(f.clone()));
        }
        col.into_any_element()
    }
}

/// What went to the web in a turn, for its line: «la búsqueda en Brave Search y 2 webs», «1 web».
pub(crate) fn web_phrase(acts: &super::changes::TurnActs) -> Option<String> {
    let search = match acts.web_engines.len() {
        0 => None,
        _ => Some(format!("la búsqueda en {}", acts.web_engines.join(" y "))),
    };
    let pages = match acts.web_pages {
        0 => None,
        1 => Some("1 web".to_string()),
        n => Some(format!("{n} webs")),
    };
    match (search, pages) {
        (Some(s), Some(p)) => Some(format!("{s} y {p}")),
        (Some(s), None) => Some(s),
        (None, Some(p)) => Some(p),
        (None, None) => None,
    }
}

/// The other apps (external MCP servers) a turn called, as a list for its line.
fn external_apps(turn: &UiTurn) -> Option<String> {
    let names: Vec<&str> = turn.acts.external.iter().map(|(s, _)| s.as_str()).collect();
    match names.len() {
        0 => None,
        1 => Some(names[0].to_string()),
        n => Some(format!("{} y {}", names[..n - 1].join(", "), names[n - 1])),
    }
}

/// The detail of what left the computer: heading, lines and a footnote.
fn egress_detail(turn: &UiTurn, egress: &Egress, place: &Place, provider: Option<ProviderKind>, model: &str) -> (String, Vec<String>, Option<String>) {
    {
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
            lines.push(if turn.sent.with_summary {
                "Tu pregunta, las últimas de esta conversación y un resumen de las anteriores.".into()
            } else {
                "Tu pregunta y las anteriores de esta conversación.".into()
            });
            if turn.sent.compacted > 0 {
                // the summary was made with the same provider: those turns went too
                lines.push(format!("Para que cupiera, antes le envió los {} mensajes más antiguos para resumirlos.", turn.sent.compacted * 2));
            }
            lines.push(match turn.sent.passages {
                0 => "Ningún fragmento de la libreta (no encontró nada sobre ello).".into(),
                1 => "1 fragmento de esta libreta.".into(),
                n => format!("{n} fragmentos de esta libreta, no la libreta entera."),
            });
            if turn.sent.from_open_page {
                lines.push("Parte de la página abierta.".into());
            }
            let attached = turn.pages.iter().filter(|p| Some(&p.page_id) != turn.open_page.as_ref()).count();
            if attached > 0 {
                lines.push(if attached == 1 { "Parte de la página que añadiste.".into() } else { format!("Parte de las {attached} páginas que añadiste.") });
            }
            match turn.images.len() {
                0 => {}
                1 => lines.push("La imagen que adjuntaste.".into()),
                n => lines.push(format!("Las {n} imágenes que adjuntaste.")),
            }
        } else {
            let read = match turn.sent.passages {
                0 => "La pregunta no salió de él.".to_string(),
                1 => "La pregunta y el fragmento que leyó no salieron de él.".to_string(),
                n => format!("La pregunta y los {n} fragmentos que leyó no salieron de él."),
            };
            lines.push(format!("El modelo ({}) se ejecutó en este equipo. {read}", if model.is_empty() { "local" } else { model }));
        }
        if !turn.acts.external.is_empty() {
            let remote: Vec<&str> = turn.acts.external.iter().filter(|e| e.1).map(|e| e.0.as_str()).collect();
            let local: Vec<&str> = turn.acts.external.iter().filter(|e| !e.1).map(|e| e.0.as_str()).collect();
            if !remote.is_empty() {
                lines.push(format!("{}o que permitiste enviar a {} (servidores remotos).", if left { "Y, aparte, l" } else { "L" }, remote.join(", ")));
            }
            if !local.is_empty() {
                lines.push(format!("{}o que permitiste enviar a {} (programas de este equipo, que pueden conectarse a internet por su cuenta).", if left && remote.is_empty() { "Y, aparte, l" } else { "L" }, local.join(", ")));
            }
        }
        if !turn.acts.web_engines.is_empty() {
            lines.push(format!("{}as palabras que buscó Quill, a {} (el buscador que elegiste).", if left { "Y, aparte, l" } else { "L" }, turn.acts.web_engines.join(" y ")));
        }
        match turn.acts.web_pages {
            0 => {}
            1 => lines.push("La petición de 1 web que leyó Quill (solo su dirección; no se envía nada tuyo).".into()),
            n => lines.push(format!("Las peticiones de {n} webs que leyó Quill (solo sus direcciones; no se envía nada tuyo).")),
        }
        let title = if left {
            format!("Qué salió, hacia {who}:")
        } else if !turn.acts.external.is_empty() || turn.acts.used_the_web() {
            "Qué salió:".to_string()
        } else {
            String::new()
        };
        let foot = left.then(|| format!("Modelo: {model}. El índice de la libreta se hizo en este equipo; no se envió."));
        (title, lines, foot)
    }
}

impl QuillHub {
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
            ErrorKind::Auth if provider == Some(ProviderKind::Copilot) => {
                actions.push(Button::new(("quill-fix-copilot", turn as usize), "Iniciar sesión").sm().icon(IconName::LogIn).on_click(cx.listener(move |this, _, _, cx| this.open_setup(Some(SetupPath::Copilot), cx))).into_any_element());
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                (IconName::LogIn, "GitHub Copilot no tiene la sesión iniciada".into(), "Inicia sesión con tu cuenta de GitHub y vuelve a preguntar.".into())
            }
            ErrorKind::Engine if provider == Some(ProviderKind::Copilot) => {
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                actions.push(setup("quill-fix-copilot-cli", "Revisar Copilot", Some(SetupPath::Copilot), cx));
                (IconName::TriangleAlert, "No se pudo usar GitHub Copilot".into(), String::new())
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
                // context.rs: the same words as the warning above the box (what to take out, or a bigger model)
                if last && self.chat.turns.iter().any(super::context::in_history) {
                    actions.push(Button::new(("quill-fix-compact", turn as usize), "Compactar ahora").sm().icon(IconName::Layers).on_click(cx.listener(|this, _, _, cx| this.compact_now(cx))).into_any_element());
                }
                if last {
                    actions.push(retry("Reintentar", cx));
                }
                actions.push(Button::new(("quill-fix-new", turn as usize), "Conversación nueva").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.new_chat(cx))).into_any_element());
                (IconName::CircleAlert, "No cabe en el modelo".into(), message.trim().to_string())
            }
            ErrorKind::Cancelled => (IconName::Square, "Cancelado".into(), String::new()),
            // stored when it was sent, and Folio closed before the answer ended
            ErrorKind::Server if message == super::backend::UNFINISHED => {
                if last {
                    actions.push(retry("Preguntar otra vez", cx));
                }
                (IconName::CircleAlert, "La respuesta no terminó".into(), String::new())
            }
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
                            .children((!message.trim().is_empty() && kind != ErrorKind::Auth && kind != ErrorKind::ContextTooLong).then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(message.trim().to_string()))),
                    ),
            );
        if !actions.is_empty() {
            card = card.child(div().flex().flex_wrap().gap(t.space_2).pl(t.space_6).children(actions));
        }
        card.into_any_element()
    }

    /// The question box (mockup `adjuntos.html`): pictures and page cards above the text, then the text (or the
    /// dictation line), then the bar with «+», «@», the microphone and send. Below it, a short note when needed.
    fn render_composer(&mut self, surface: Surface, t: &folio_ui::Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sid = surface as usize;
        self.want_page_info(cx);
        let input = self.input(surface).clone();
        let empty = input.read(cx).value().trim().is_empty();
        let focused = input.read(cx).is_focused(window);
        let busy = self.busy();
        let dictating = self.dictation.active() && self.dictation.surface == surface;
        // context.rs: not even summarising makes the question fit (the warning above the box says why)
        let too_big = !busy && self.ctx_too_big(surface, cx);
        let blocked = self.compose.loading() || dictating || too_big;
        // The send button: empty → ready → «Detener», each change pops in.
        let elsewhere = self.busy_elsewhere();
        let (state, action) = if elsewhere {
            // the other conversation's answer goes on; this one can ask once it is done
            (
                0usize,
                IconButton::new(("quill-send", sid), IconName::ArrowUp)
                    .filled()
                    .disabled(true)
                    .tooltip("Quill está terminando de contestar en otra conversación")
                    .into_any_element(),
            )
        } else if busy {
            (2usize, IconButton::new(("quill-stop", sid), IconName::Square).filled().tooltip("Detener").on_click(cx.listener(|this, _, _, cx| this.cancel(cx))).into_any_element())
        } else {
            (
                usize::from(!empty && !blocked),
                IconButton::new(("quill-send", sid), IconName::ArrowUp)
                    .filled()
                    .disabled(empty || blocked)
                    .tooltip("Preguntar (Intro). Mayús+Intro: otra línea")
                    .on_click(cx.listener(move |this, _, _, cx| this.submit(surface, cx)))
                    .into_any_element(),
            )
        };
        let action = folio_ui::motion::pop_in(div().flex_none().child(action), replay_id(SharedString::from(format!("quill-send-state-{sid}")), state), t);

        // -- the tray: pictures in their own row, then the page cards --
        let mut rows: Vec<AnyElement> = Vec::new();
        let images = self.compose.images.clone();
        let leaving = self.compose.leaving_images.clone();
        if !images.is_empty() || !leaving.is_empty() {
            let mut row = div().flex().flex_wrap().items_end().gap(t.space_2);
            for img in &images {
                row = row.child(self.draft_preview(surface, img, false, t, cx));
            }
            for img in &leaving {
                row = row.child(self.draft_preview(surface, img, true, t, cx));
            }
            rows.push(row.into_any_element());
        }
        let mut cards: Vec<AnyElement> = Vec::new();
        if let Some(p) = self.page_offered(surface) {
            let on = self.context_page(surface).is_some();
            let info = self.page_info(&p.page_id).cloned();
            cards.push(if on {
                let sub = match info.as_ref().map(|i| i.path.clone()).filter(|s| !s.is_empty()) {
                    Some(path) => format!(" · {path}"),
                    None => String::new(),
                };
                self.page_card(
                    SharedString::from(format!("quill-open-card-{sid}")),
                    &p.page_id,
                    &p.title,
                    info.as_ref(),
                    Some(("Abierta".into(), sub)),
                    true,
                    Some(Box::new(|this: &mut Self, cx: &mut Context<Self>| this.set_page_off(true, cx))),
                    "Quitar la página abierta: preguntar sin ella",
                    t,
                    cx,
                )
            } else {
                self.ghost_card(surface, &p.title, t, cx)
            });
        }
        let open_id = self.context_page(surface).map(|p| p.page_id);
        for p in self.chat.pages.clone() {
            if Some(&p.page_id) == open_id.as_ref() {
                continue;
            }
            let info = self.page_info(&p.page_id).cloned();
            let sub = info.as_ref().map(|i| if i.path.is_empty() { "Libreta".to_string() } else { i.path.clone() }).unwrap_or_default();
            let id = p.page_id.clone();
            cards.push(self.page_card(
                SharedString::from(format!("quill-page-card-{sid}-{}", p.page_id)),
                &p.page_id,
                &p.title,
                info.as_ref(),
                Some((String::new(), sub)),
                false,
                Some(Box::new(move |this: &mut Self, cx: &mut Context<Self>| this.remove_page(&id, cx))),
                "Quitar esta página de la conversación",
                t,
                cx,
            ));
        }
        for p in self.compose.leaving_pages.clone() {
            let info = self.page_info(&p.page_id).cloned();
            let card = self.page_card(SharedString::from(format!("quill-page-gone-{sid}-{}", p.page_id)), &p.page_id, &p.title, info.as_ref(), Some((String::new(), String::new())), false, None, "", t, cx);
            cards.push(collapse(card, SharedString::from(format!("quill-page-leave-{sid}-{}", p.page_id)), px(230.), t));
        }
        if !cards.is_empty() {
            rows.push(div().flex().flex_wrap().items_center().gap(t.space_2).children(cards).into_any_element());
        }
        let tray = (!rows.is_empty()).then(|| div().flex().flex_col().gap(t.space_2).px(t.space_2_5).pt(t.space_2_5).children(rows));

        // -- the text, or the dictation line --
        let text = if dictating {
            div()
                .flex()
                .flex_col()
                .child(self.dictation_line(surface, t))
                // the field stays (hidden) so Esc and the focus keep working
                .child(div().h(px(0.)).overflow_hidden().child(input))
                .into_any_element()
        } else {
            div().px(t.space_3_5).pt(t.space_2_5).pb(t.space_1).child(input).into_any_element()
        };

        // -- the bar --
        let menu_open = self.compose.menu == Some(surface);
        let picker_open = self.compose.picker.as_ref().is_some_and(|p| p.surface == surface);
        let mic_why = super::dictation::unavailable(self);
        let mic = if dictating {
            let listening = self.dictation.listening();
            IconButton::new(("quill-dict-stop", sid), if listening { IconName::Square } else { IconName::LoaderCircle })
                .selected(true)
                .spin(!listening)
                .disabled(!listening)
                .tooltip(if listening { "Parar y escribir lo dictado (Esc)" } else { "Transcribiendo en tu equipo…" })
                .on_click(cx.listener(move |this, _, _, cx| this.dictation_toggle(surface, cx)))
        } else {
            IconButton::new(("quill-dict", sid), IconName::Mic)
                .disabled(mic_why.is_some() || (self.dictation.active() && self.dictation.surface != surface))
                .tooltip(mic_why.unwrap_or_else(|| "Dictar: se transcribe en tu equipo y no se envía solo".into()))
                .on_click(cx.listener(move |this, _, _, cx| this.dictation_toggle(surface, cx)))
        };
        let bar = div()
            .flex()
            .items_center()
            .gap(t.space_0_5)
            .px(t.space_2)
            .pt(t.space_1_5)
            .pb(t.space_2)
            .child(
                IconButton::new(("quill-attach", sid), IconName::Plus)
                    .selected(menu_open)
                    .tooltip("Adjuntar una imagen o una página")
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_attach_menu(surface, cx))),
            )
            .child(
                IconButton::new(("quill-mention", sid), IconName::AtSign)
                    .selected(picker_open)
                    .tooltip("Añadir una página (@)")
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle_mention(surface, window, cx))),
            )
            .child(mic)
            .child(div().flex_1())
            // context.rs: how full the model's context is (a ring, no numbers; the card on hover says it all)
            .children(self.render_ctx_meter(surface, t, cx))
            .child(action);

        // The box; the border follows the focus, and lights up while a picture is dragged over it.
        let (border, ring) = (t.border_strong, t.accent);
        let accent_soft = t.accent_faint;
        let frame = div()
            .id(("quill-composer", sid))
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .bg(t.surface_sunken)
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(accent_soft).border_color(ring))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.on_drop_paths(paths.paths().to_vec(), cx)))
            .children(tray)
            .child(text)
            .child(bar);
        let frame = folio_ui::motion::tween_bool(frame, SharedString::from(format!("quill-composer-focus-{sid}")), t, focused || dictating, t.motion_base, 0., move |d, p| {
            d.border_color(folio_ui::motion::blend(border, ring, p.clamp(0., 1.)))
        });

        // Popovers rise above the box.
        let mut boxed = div().relative().w_full().child(frame);
        if menu_open {
            boxed = boxed.child(self.attach_menu(surface, t, cx));
        }
        if picker_open {
            boxed = boxed.child(self.page_picker(surface, t, cx));
        }

        // -- below the box: temporary chat, what goes with the question, a meeting recording --
        let mut foot = div().flex().flex_wrap().items_center().gap(t.space_1_5).px(t.space_1).text_size(t.text_xs).text_color(t.text_faint).min_w_0();
        let mut has_foot = false;
        if self.chat.temporary {
            foot = foot.child(Icon::new(IconName::Clock).size(t.icon_xs).color(t.info)).child(div().text_color(t.info).child("Temporal"));
            has_foot = true;
        }
        let n_pages = self.chat.pages.iter().filter(|p| Some(&p.page_id) != open_id.as_ref()).count() + usize::from(open_id.is_some());
        let n_img = self.compose.images.len();
        if n_pages + n_img > 1 {
            if has_foot {
                foot = foot.child("·");
            }
            let mut parts = Vec::new();
            if n_pages > 0 {
                parts.push(if n_pages == 1 { "1 página".to_string() } else { format!("{n_pages} páginas") });
            }
            if n_img > 0 {
                parts.push(if n_img == 1 { "1 imagen".to_string() } else { format!("{n_img} imágenes") });
            }
            foot = foot.child(format!("{} · y el resto de la libreta", parts.join(" · ")));
            has_foot = true;
        }
        if self.recording {
            if has_foot {
                foot = foot.child("·");
            }
            foot = foot.child(div().text_color(t.warning).child("Grabando una reunión: el índice espera"));
            has_foot = true;
        }
        let notice = self.compose.notice.clone().map(|n| {
            let mut row = div().flex().items_center().gap(t.space_2).px(t.space_1).text_size(t.text_xs).text_color(t.text_secondary);
            row = row.child(Icon::new(IconName::Info).size(t.icon_xs).color(t.text_muted)).child(div().flex_1().min_w_0().child(n));
            if matches!(self.vision(), super::attachments::Vision::NeedsPart { .. }) && !super::engine_impl::any_downloading() {
                row = row.child(Button::new(("quill-vision-dl", sid), "Descargar").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.download_vision(cx))));
            }
            if self.dictation_model.is_some() {
                row = row.child(Button::new(("quill-dict-dl", sid), "Descargar").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.dictation_download(cx))));
            }
            row = row.child(
                folio_ui::tap(("quill-notice-x", sid))
                    .flex_none()
                    .p(px(2.))
                    .rounded(t.radius_xs)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_faint))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.compose.notice = None;
                        this.dictation_model = None;
                        cx.notify();
                    })),
            );
            fade_in(row, SharedString::from(format!("quill-notice-{sid}")), t)
        });
        let (px_x, pb) = if surface == Surface::Full { (t.space_6, t.space_5) } else { (t.space_3_5, t.space_3) };
        let mut inner = div().flex().flex_col().gap(t.space_1_5).w_full();
        if surface == Surface::Full {
            inner = inner.max_w(px(720.)).mx_auto();
        }
        let mut root = div()
            .flex_none()
            .px(px_x)
            .pt(t.space_2)
            .pb(pb)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(inner.children(notice).children(self.render_ctx_warning(surface, t, cx)).child(boxed).when(has_foot, |d| d.child(foot)));
        if let Some(img) = self.compose.viewing.clone() {
            root = root.child(self.image_viewer(&img, t, window, cx));
        }
        root.into_any_element()
    }

    /// A picture in the composer: a 112×78 preview (cropped to fill) with its name and size, the spinner while
    /// it is prepared; on hover, enlarge (top left) and ✕ (top right).
    fn draft_preview(&mut self, surface: Surface, item: &DraftImage, leaving: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let key = item.key();
        let sid = surface as usize;
        let ready = match item {
            DraftImage::Ready(i) => Some(i.clone()),
            DraftImage::Loading { .. } => None,
        };
        let group = SharedString::from(format!("quill-thumb-{sid}-{key}"));
        let prev = image_box(ready.as_ref(), px(112.), px(78.), ready.as_ref().map(|i| i.label.clone()).unwrap_or_else(|| "Preparando…".into()), t);
        let mut el = div().relative().flex_none().group(group.clone()).child(prev);
        if !leaving {
            if let Some(img) = ready.clone() {
                el = el.child(
                    div()
                        .id(SharedString::from(format!("quill-thumb-zoom-{sid}-{key}")))
                        .absolute()
                        .top(px(5.))
                        .left(px(5.))
                        .size(px(20.))
                        .rounded(px(6.))
                        .bg(gpui::black().opacity(0.55))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .tooltip(Tooltip::text("Ver más grande"))
                        .child(Icon::new(IconName::Maximize2).size(t.icon_xs).color(gpui::white()))
                        .on_click(cx.listener(move |this, _, _, cx| this.view_image(Some(img.clone()), cx))),
                );
            }
            el = el.child(remove_x(SharedString::from(format!("quill-thumb-x-{sid}-{key}")), group.clone(), "Quitar la imagen", t).on_click(cx.listener(move |this, _, _, cx| this.remove_image(key, cx))));
        }
        if leaving {
            collapse(el, SharedString::from(format!("quill-thumb-leave-{sid}-{key}")), px(112.), t)
        } else {
            folio_ui::motion::pop_in(el, SharedString::from(format!("quill-thumb-in-{sid}-{key}")), t).into_any_element()
        }
    }

    /// A page card (46 px): its icon in a tinted square, the title, and a second line (`sub`: an accent part
    /// and the rest). With `on_remove`, a ✕ on hover.
    #[allow(clippy::too_many_arguments)]
    fn page_card(
        &mut self,
        id: SharedString,
        page_id: &str,
        title: &str,
        info: Option<&PageHit>,
        sub: Option<(String, String)>,
        accent: bool,
        on_remove: Option<Box<dyn Fn(&mut Self, &mut Context<Self>) + 'static>>,
        remove_tip: &'static str,
        t: &folio_ui::Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = SharedString::from(format!("{id}-g"));
        let pid = page_id.to_string();
        let mut text = div().flex().flex_col().min_w_0().child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).overflow_hidden().text_ellipsis().whitespace_nowrap().child(title.to_string()));
        if let Some((hot, rest)) = sub.filter(|(a, b)| !a.is_empty() || !b.is_empty()) {
            text = text.child(
                div()
                    .flex()
                    .min_w_0()
                    .text_size(t.text_caption)
                    .text_color(t.text_faint)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(!hot.is_empty(), |d| d.child(div().flex_none().text_color(t.accent_text).child(hot)))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().child(rest)),
            );
        }
        let mut card = folio_ui::tap(id.clone())
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .h(px(46.))
            .max_w(px(230.))
            .pl(t.space_1_5)
            .pr(t.space_3)
            .rounded(px(10.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_raised_hover).border_color(t.border_strong))
            .tooltip(Tooltip::text("Abrir la página"))
            .child(page_icon(info, accent, px(34.), px(8.), t))
            .child(text)
            .on_click(cx.listener(move |this, _, _, cx| this.open_page_card(&pid, cx)));
        if let Some(f) = on_remove {
            card = card.child(remove_x(SharedString::from(format!("{id}-x")), group, remove_tip, t).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                f(this, cx)
            })));
        }
        folio_ui::motion::pop_in(card, SharedString::from(format!("{id}-in")), t).into_any_element()
    }

    /// The open page while it is not the context: a dashed card that adds it back.
    fn ghost_card(&mut self, surface: Surface, title: &str, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let sid = surface as usize;
        let el = folio_ui::tap(("quill-ghost-card", sid))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .h(px(46.))
            .max_w(px(260.))
            .pl(t.space_1_5)
            .pr(t.space_3)
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(t.border_strong)
            .text_color(t.text_secondary)
            .cursor_pointer()
            .hover(|s| s.border_color(t.accent_border).text_color(t.text_strong))
            .tooltip(Tooltip::text("Añadir la página abierta como contexto"))
            .child(
                div()
                    .flex_none()
                    .size(px(34.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(t.border_strong)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Plus).size(t.icon_md).color(t.text_faint)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_size(t.text_sm).overflow_hidden().text_ellipsis().whitespace_nowrap().child(title.to_string()))
                    .child(div().text_size(t.text_caption).text_color(t.text_faint).whitespace_nowrap().child("Página abierta · clic para añadir")),
            )
            .on_click(cx.listener(|this, _, _, cx| this.set_page_off(false, cx)));
        fade_in(el, replay_id(SharedString::from(format!("quill-ghost-{sid}")), usize::from(self.chat.page_off)), t).into_any_element()
    }

    /// Recording: a red dot, the live level and «0:07 · Escuchando… se transcribe en tu equipo».
    fn dictation_line(&self, surface: Surface, t: &folio_ui::Tokens) -> AnyElement {
        let sid = surface as usize;
        let listening = self.dictation.listening();
        let mut bars = div().flex().items_center().gap(px(2.)).h(px(16.));
        let levels = &self.dictation.levels;
        for i in 0..5 {
            // the last five levels, newest on the right; a little floor so the bars never vanish
            let v = levels.len().checked_sub(5 - i).and_then(|j| levels.get(j)).copied().unwrap_or(0.);
            let h = 4. + 11. * (v * 2.5).clamp(0., 1.);
            bars = bars.child(div().w(px(3.)).h(px(h)).rounded(px(2.)).bg(t.accent));
        }
        let text = if listening { format!("{} · Escuchando… se transcribe en tu equipo", self.dictation.clock()) } else { "Transcribiendo en tu equipo…".to_string() };
        let dot = div().flex_none().size(px(8.)).rounded_full().bg(t.danger);
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_3_5)
            .pt(t.space_2_5)
            .pb(t.space_1)
            .text_size(t.text_md)
            .text_color(t.text_secondary)
            .child(folio_ui::motion::pulse(dot, SharedString::from(format!("quill-dict-dot-{sid}")), t, 0.35))
            .when(listening, |d| d.child(bars))
            .child(text)
            .into_any_element()
    }

    /// The «+» menu: Imagen…, Página…, and the open page as a switch.
    fn attach_menu(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let sid = surface as usize;
        let mut pop = popover(t).w(px(300.));
        let vision = self.vision();
        let downloading = matches!(vision, super::attachments::Vision::NeedsPart { .. }) && super::engine_impl::any_downloading();
        let (img_sub, img_on) = match &vision {
            super::attachments::Vision::Yes => ("También puedes pegarla o arrastrarla".to_string(), true),
            super::attachments::Vision::No(why) => (why.clone(), false),
            super::attachments::Vision::NeedsPart { mb, .. } if downloading => (format!("Descargando la parte de visión ({mb} MB)…"), false),
            super::attachments::Vision::NeedsPart { mb, .. } => (format!("Descargar antes la parte de visión ({mb} MB)"), true),
        };
        let needs_part = matches!(vision, super::attachments::Vision::NeedsPart { .. });
        pop = pop.child(
            menu_row(("quill-menu-image", sid), IconName::Image, "Imagen…", &img_sub, None, false, !img_on, t).when(img_on, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    if needs_part {
                        this.compose.menu = None;
                        this.download_vision(cx);
                    } else {
                        this.pick_images(window, cx);
                    }
                }))
            }),
        );
        pop = pop.child(menu_row(("quill-menu-page", sid), IconName::FileText, "Página…", "Buscar en la libreta", Some("@"), false, false, t).on_click(cx.listener(move |this, _, window, cx| this.start_mention(surface, window, cx))));
        if let Some(p) = self.page_offered(surface) {
            let on = self.context_page(surface).is_some();
            pop = pop.child(menu_row(("quill-menu-open", sid), IconName::Eye, "Página abierta", &p.title, None, on, false, t).on_click(cx.listener(move |this, _, _, cx| {
                this.compose.menu = None;
                this.set_page_off(on, cx);
            })));
        }
        let pop = pop.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_attach_menu(cx)));
        div().absolute().left_0().bottom(relative(1.)).pb(t.space_1_5).child(folio_ui::motion::pop_in(pop, SharedString::from(format!("quill-menu-{sid}")), t)).into_any_element()
    }

    /// The «@» list above the box: the pages matching what follows the «@», ↑↓ and Intro.
    fn page_picker(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let sid = surface as usize;
        let sel = self.compose.picker.as_ref().map(|p| p.sel).unwrap_or(0);
        let hits = self.picker_hits();
        let open_id = self.page_offered(surface).map(|p| p.page_id);
        let attached: Vec<String> = self.chat.pages.iter().map(|p| p.page_id.clone()).chain(self.context_page(surface).map(|p| p.page_id)).collect();
        let mut pop = popover(t).w(px(330.)).child(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).text_size(t.text_caption).text_color(t.text_faint).child("PÁGINAS"));
        if self.compose.pages.is_none() {
            pop = pop.child(div().px(t.space_2).py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child("Buscando páginas…"));
        } else if hits.is_empty() {
            pop = pop.child(div().px(t.space_2).py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child("Ninguna página se llama así"));
        }
        for (i, h) in hits.into_iter().enumerate() {
            let is_open = open_id.as_deref() == Some(h.id.as_str());
            let sub = match (h.path.is_empty(), is_open) {
                (true, true) => "Abierta".to_string(),
                (true, false) => "Libreta".to_string(),
                (false, true) => format!("{} · abierta", h.path),
                (false, false) => h.path.clone(),
            };
            let already = attached.contains(&h.id);
            let hit = h.clone();
            let row = div()
                .id(SharedString::from(format!("quill-pick-{sid}-{}", h.id)))
                .flex()
                .items_center()
                .gap(t.space_2_5)
                .px(t.space_2)
                .py(px(7.))
                .rounded(t.radius_md)
                .cursor_pointer()
                .when(i == sel, |d| d.bg(t.surface_hover))
                .hover(|s| s.bg(t.surface_hover))
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .child(page_icon(Some(&h), false, px(26.), px(6.), t))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(t.text_sm).text_color(t.text_strong).overflow_hidden().text_ellipsis().whitespace_nowrap().child(h.title.clone()))
                        .child(div().text_size(t.text_caption).text_color(t.text_faint).overflow_hidden().text_ellipsis().whitespace_nowrap().child(sub)),
                )
                .when(already, |d| d.child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text)))
                .when(i == sel && !already, |d| d.child(Kbd::new("Intro")))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_page(surface, hit.clone(), cx)));
            pop = pop.child(row);
        }
        let pop = pop.on_mouse_down_out(cx.listener(move |this, _, _, cx| this.picker_click_out(surface, cx)));
        div().absolute().left_0().bottom(relative(1.)).pb(t.space_1_5).child(folio_ui::motion::pop_in(pop, SharedString::from(format!("quill-picker-{sid}")), t)).into_any_element()
    }

    /// The larger view of a picture, over the whole window; a click or Esc closes it.
    fn image_viewer(&mut self, img: &ChatImage, t: &folio_ui::Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let size = window.viewport_size();
        let (mw, mh) = ((size.width - px(96.)).max(px(100.)), (size.height - px(120.)).max(px(100.)));
        let (w, h) = (img.width.max(1) as f32, img.height.max(1) as f32);
        let scale = (f32::from(mw) / w).min(f32::from(mh) / h).min(1.);
        let (vw, vh) = (px(w * scale), px(h * scale));
        let fh = self.compose.viewer_focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if !fh.is_focused(window) {
            window.focus(&fh, cx);
        }
        let body = div()
            .id("quill-image-viewer")
            .track_focus(&fh)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    this.view_image(None, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.space_3)
            .bg(gpui::black().opacity(0.72))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.view_image(None, cx)))
            .child(div().w(vw).h(vh).rounded(t.radius_lg).overflow_hidden().child(gpui::img(img.image.clone()).size_full().object_fit(ObjectFit::Contain)))
            .child(div().text_size(t.text_xs).text_color(gpui::white().opacity(0.8)).child(format!("{} · {}×{} · clic o Esc para cerrar", img.label, img.width, img.height)));
        crate::drive_viewer::window_layer(window, fade_in(body, "quill-image-viewer-in", t))
    }

    /// What went with a question, above its bubble: the pictures (220×150, right-aligned, a click enlarges
    /// them), then the pages (small cards; a click opens them).
    fn render_question_attachments(&mut self, turn: &UiTurn, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if turn.images.is_empty() && turn.pages.is_empty() {
            return None;
        }
        let mut col = div().flex().flex_col().items_end().gap(t.space_1_5);
        if !turn.images.is_empty() {
            let (w, h) = if turn.images.len() == 1 { (px(220.), px(150.)) } else { (px(150.), px(104.)) };
            let mut row = div().flex().flex_wrap().justify_end().gap(t.space_1_5);
            for img in &turn.images {
                let i2 = img.clone();
                let name = img.name();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("quill-q-img-{}-{}", turn.id, img.key)))
                        .cursor_pointer()
                        .tooltip(Tooltip::text("Ver más grande"))
                        .child(image_box(Some(img), w, h, name, t))
                        .on_click(cx.listener(move |this, _, _, cx| this.view_image(Some(i2.clone()), cx))),
                );
            }
            col = col.child(row);
        }
        if !turn.pages.is_empty() {
            let mut row = div().flex().flex_wrap().justify_end().gap(t.space_1_5);
            for p in &turn.pages {
                let info = self.page_info(&p.page_id).cloned();
                let open = turn.open_page.as_deref() == Some(p.page_id.as_str());
                let pid = p.page_id.clone();
                row = row.child(
                    folio_ui::tap(SharedString::from(format!("quill-q-page-{}-{}", turn.id, p.page_id)))
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .h(px(38.))
                        .max_w(px(200.))
                        .pl(t.space_1)
                        .pr(t.space_2_5)
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.surface_raised)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_raised_hover).border_color(t.border_strong))
                        .tooltip(Tooltip::text("Abrir la página"))
                        .child(page_icon(info.as_ref(), open, px(28.), px(7.), t))
                        .child(div().min_w_0().text_size(t.text_sm).text_color(t.text_strong).overflow_hidden().text_ellipsis().whitespace_nowrap().child(p.title.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_page_card(&pid, cx))),
                );
            }
            col = col.child(row);
        }
        Some(col.into_any_element())
    }
}

/// A picture cropped to fill `w`×`h`, with a dark gradient at the foot holding `label`; without a picture,
/// a dark box with the spinner (being prepared).
fn image_box(img: Option<&ChatImage>, w: gpui::Pixels, h: gpui::Pixels, label: String, t: &folio_ui::Tokens) -> gpui::Div {
    let mut b = div().relative().flex_none().w(w).h(h).rounded(px(10.)).overflow_hidden().border_1().border_color(t.border_strong).bg(t.surface_raised);
    match img {
        Some(i) => b = b.child(gpui::img(i.image.clone()).size_full().object_fit(ObjectFit::Cover)),
        None => {
            b = b.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::black().opacity(0.45))
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_lg).color(gpui::white()).spin(true)),
            )
        }
    }
    if !label.is_empty() {
        b = b.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .pt(px(14.))
                .pb(px(4.))
                .px(px(7.))
                .bg(gpui::linear_gradient(180., gpui::linear_color_stop(gpui::black().opacity(0.), 0.), gpui::linear_color_stop(gpui::black().opacity(0.65), 1.)))
                .text_size(px(10.5))
                .text_color(gpui::white())
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(label),
        );
    }
    b
}

/// The ✕ circle on the top-right corner of a card or picture, shown while the pointer is over it.
fn remove_x(id: SharedString, group: SharedString, tip: &'static str, t: &folio_ui::Tokens) -> folio_ui::Tap {
    folio_ui::tap(id)
        .absolute()
        .top(px(-7.))
        .right(px(-7.))
        .size(px(20.))
        .rounded_full()
        .bg(t.surface_raised_hover)
        .border_1()
        .border_color(t.border_strong)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .opacity(0.)
        .group_hover(group, |s| s.opacity(1.))
        .hover(|s| s.bg(t.surface_hover))
        .tooltip(Tooltip::text(tip))
        .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_strong))
}

/// The page's own icon (the one the user set), else the file icon (the video icon for a meeting's page), in a
/// tinted square; `accent` for the open page.
fn page_icon(info: Option<&PageHit>, accent: bool, size: gpui::Pixels, radius: gpui::Pixels, t: &folio_ui::Tokens) -> AnyElement {
    let (bg, fg) = if accent { (t.accent_soft, t.accent_text) } else { (t.surface_hover, t.text_secondary) };
    let inner: AnyElement = match info.and_then(|i| i.emoji.clone()) {
        Some(e) => div().text_size(size * 0.5).child(e).into_any_element(),
        None => Icon::new(if info.is_some_and(|i| i.meeting) { IconName::Video } else { IconName::FileText }).size(if size > px(30.) { t.icon_md } else { t.icon_sm }).color(fg).into_any_element(),
    };
    div().flex_none().size(size).rounded(radius).bg(bg).flex().items_center().justify_center().child(inner).into_any_element()
}

/// The box of the «+» menu and the «@» list.
fn popover(t: &folio_ui::Tokens) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .p(t.space_1_5)
        .rounded(t.radius_lg)
        .border_1()
        .border_color(t.border_strong)
        .bg(t.surface_raised)
        .shadow(t.shadow_raised())
        .occlude()
}

/// A row of the «+» menu: icon, label, hint below, and a key or a check on the right.
#[allow(clippy::too_many_arguments)]
fn menu_row(id: impl Into<gpui::ElementId>, icon: IconName, label: &str, hint: &str, key: Option<&'static str>, check: bool, disabled: bool, t: &folio_ui::Tokens) -> folio_ui::Tap {
    folio_ui::tap(id)
        .flex()
        .items_center()
        .gap(t.space_2_5)
        .px(t.space_2)
        .py(px(7.))
        .rounded(t.radius_md)
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
        .child(div().flex_none().size(px(26.)).rounded(px(6.)).bg(t.surface_hover).flex().items_center().justify_center().child(Icon::new(icon).size(t.icon_sm).color(t.text_secondary)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().text_size(t.text_sm).text_color(t.text_strong).child(label.to_string()))
                .child(div().text_size(t.text_caption).text_color(t.text_faint).overflow_hidden().text_ellipsis().whitespace_nowrap().child(hint.to_string())),
        )
        .children(key.map(Kbd::new))
        .when(check, |d| d.child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text)))
}

/// A card or picture on its way out: it fades and its width closes so the others slide over.
fn collapse(el: impl IntoElement + 'static, id: SharedString, width: gpui::Pixels, t: &folio_ui::Tokens) -> AnyElement {
    div()
        .flex_none()
        .overflow_hidden()
        .child(el)
        .with_animation(id, folio_ui::motion::anim(t, t.motion_base, t.ease_in), move |d, v| d.max_w(width * (1. - v)).opacity(1. - v))
        .into_any_element()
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
