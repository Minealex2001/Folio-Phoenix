//! The conversation, as the panel and the full screen draw it (mockup frames f-chat, f-full, f-err): the
//! questions, the answers streaming in, the citation chips that open the exact block or event, «no lo sé»
//! set apart, what left the computer under each answer, the error cards, and the composer.

use folio_i18n::{tr, tr_static};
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
                .child(tr!("quillui-chat-temp-banner"));
            content = content.child(fade_in(line, replay_id("quill-temp-banner", self.chat.epoch), &t));
        }
        if full && t.phone.is_none() && self.chat.from_panel && !self.chat.page_off {
            if let Some(p) = &self.chat.pinned_page {
                let row = div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(div().flex_1().min_w_0().child(tr!("quillui-chat-handoff", title = p.title.as_str())))
                    .child(
                        Button::new("quill-handoff-drop", tr_static!("quillui-chat-handoff-drop"))
                            .sm()
                            .ghost()
                            .tooltip(tr_static!("quillui-chat-handoff-drop-tip"))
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
            return Some(EmptyState::new(IconName::BookOpen, tr_static!("quillui-chat-open-notebook")).description(tr_static!("quillui-chat-open-notebook-desc")).into_any_element());
        }
        if self.locked {
            return Some(error_card(t, IconName::Lock, tr_static!("quillui-chat-locked"), tr_static!("quillui-chat-locked-desc"), Vec::new()));
        }
        if !self.prefs.enabled && self.prefs.provider.is_some() {
            let on = Button::new("quill-turn-on", tr_static!("quillui-chat-turn-on")).primary().icon(IconName::Sparkles).on_click(cx.listener(|this, _, _, cx| this.change_prefs(|p| p.enabled = true, cx)));
            return Some(error_card(t, IconName::Sparkles, tr_static!("quillui-chat-off"), tr_static!("quillui-chat-off-desc"), vec![on.into_any_element()]));
        }
        if !self.prefs.configured() {
            if folio_quill::cloud::now().is_some_and(|i| !folio_quill::cloud::choices(&i, self.prefs.cloud_eu).is_empty()) {
                let cloud = Button::new("quill-gate-cloud", tr_static!("quillset-cloud-use")).primary().icon(IconName::Droplet).on_click(cx.listener(|this, _, _, cx| this.use_connection(super::prefs::CLOUD_ID, cx)));
                let other = Button::new("quill-gate-other", tr_static!("quillset-cloud-other-model")).outline().on_click(cx.listener(|this, _, _, cx| this.open_setup(None, cx)));
                return Some(error_card(t, IconName::Sparkles, tr_static!("quillui-chat-needs-model"), tr_static!("quillset-cloud-gate"), vec![cloud.into_any_element(), other.into_any_element()]));
            }
            let engine = Button::new("quill-gate-engine", tr_static!("quillui-chat-gate-engine")).primary().icon(IconName::Zap).on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Engine), cx)));
            let server = Button::new("quill-gate-server", tr_static!("quillui-chat-gate-server")).outline().icon(IconName::Monitor).on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Server), cx)));
            let key = Button::new("quill-gate-key", tr_static!("quillui-chat-gate-key")).outline().icon(IconName::KeyRound).on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Key), cx)));
            return Some(error_card(
                t,
                IconName::Sparkles,
                tr_static!("quillui-chat-needs-model"),
                if cfg!(target_arch = "wasm32") { tr_static!("quillui-chat-needs-key-desc") } else { tr_static!("quillui-chat-needs-model-desc") },
                if cfg!(target_arch = "wasm32") { vec![key.primary().into_any_element()] } else { vec![engine.into_any_element(), server.into_any_element(), key.into_any_element()] },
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
            .child(div().font_family(t.title_family()).text_size(t.text_h2).text_color(t.text_strong).child(tr!("quillui-chat-hello")))
            .child(
                div()
                    .text_center()
                    .text_size(t.text_sm)
                    .line_height(relative(t.line_relaxed))
                    .text_color(t.text_muted)
                    .child(tr!("quillui-chat-ask-anything", name = name.as_str())),
            )
            .child(div().pt(t.space_2).w_full().child(list));
        slide_in(body, replay_id("quill-empty", self.chat.epoch), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element()
    }

    fn render_turn(&mut self, turn: &UiTurn, last: bool, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        // The question just sent rises from the composer into the conversation.
        let att = self.render_question_attachments(turn, t, cx);
        let q = slide_in(div().flex().flex_col().gap(t.space_1_5).children(att).child(self.question_row(turn, t, cx)), replay_id("quill-q", turn.id as usize), t, Edge::Bottom, px(if last { 14. } else { 6. }), t.motion_slow);
        let mut answer = div().flex().flex_col().gap(t.space_2_5);
        answer = answer.children(self.render_thought(turn, t, cx));
        // actions: what Quill read and wants to change, with its permission cards
        if let Some(steps) = self.render_steps(turn, t, cx) {
            answer = answer.child(steps);
        }
        match &turn.state {
            // While a card waits, the card is what to look at; after the tools, the retrieval's line is old news.
            TurnState::Working(_) if turn.acts.waiting() => {}
            TurnState::Working(step) => {
                let step = if turn.acts.steps.is_empty() { step.clone() } else { tr!("quillui-chat-preparing") };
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
                                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-chat-no-sources"))),
                            ),
                    );
                } else if let Some(card) = self.render_plan(turn, last, surface, t, cx) {
                    let before = folio_quill::plan::parse(&turn.text).map(|(b, _)| b).unwrap_or_default();
                    if !before.is_empty() {
                        answer = answer.child(self.render_text(turn, &before, citations, false, t, cx));
                    }
                    answer = answer.child(card);
                } else if !turn.text.is_empty() {
                    answer = answer.child(self.render_text(turn, &turn.text, citations, false, t, cx));
                } else if turn.drawn.is_empty() {
                    answer = answer.child(note(t, IconName::Image, &tr!("quillui-draw-none")));
                }
                if *truncated {
                    answer = answer.child(note(t, IconName::TriangleAlert, &tr!("quillui-chat-cut")));
                }
                let place = Place { region: *region, via: via.clone() };
                if !turn.text.is_empty() {
                    answer = answer.child(self.render_sources_row(turn, citations, egress, &place, *provider, model, t, cx));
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
                let mut row = div().flex().items_center().gap(t.space_2).child(note(t, IconName::Square, &tr!("quillui-chat-stopped")));
                // A stopped answer that already changed something keeps its changes (and their undo): no retry.
                if last && turn.acts.changes.is_empty() {
                    row = row.child(Button::new(("quill-retry-c", id as usize), tr_static!("common-retry")).sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.retry(id, cx))));
                }
                answer = answer.child(row);
            }
        }
        answer = answer.children(self.render_drawings(turn, surface, t, cx));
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

    /// The question, with «Guardar como flujo» beside it.
    fn question_row(&mut self, turn: &UiTurn, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let bubble = ChatBubble::new(turn.question.clone());
        if turn.plan.carries() || self.chat.temporary {
            return bubble.into_any_element();
        }
        let group = SharedString::from(format!("quill-q-row-{}", turn.id));
        let q = turn.question.clone();
        let keep = folio_ui::touch::hidden(div().flex_none())
            .group_hover(group.clone(), |s| s.visible())
            .child(IconButton::new(("quill-q-flow", turn.id as usize), IconName::Zap).sm().tooltip(tr_static!("quillui-chat-flow-from")).on_click(cx.listener(move |this, _, window, cx| this.flow_from(&q, window, cx))));
        div().group(group).w_full().flex().items_center().justify_end().gap(t.space_1).child(keep).child(bubble).into_any_element()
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
                None if s.title.trim().is_empty() => tr!("common-untitled"),
                None => s.title.clone(),
            };
            let snippet: String = s.text.chars().take(220).collect();
            let tip = if s.text.chars().count() > 220 { format!("{snippet}…") } else { snippet };
            let tip = if s.kind == SourceKind::Web { format!("{}\n{tip}\n{}", s.title, tr!("quillui-chat-web-opens")) } else { tip };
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
                        .tooltip(Tooltip::text(tr_static!("quillui-chat-save-as-page")))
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
                    .tooltip(Tooltip::text(tr_static!("quillui-chat-google-suggest")))
                    .on_click(move |_, _, cx| {
                        crate::diag::info("quill: web: search suggestion opened in the browser", &[]);
                        crate::kinds::open_url(cx, &url);
                    }),
            );
        }
        let (mut icon, mut label, mut color) = egress_label(egress, place, t);
        // pictures that went with the question are said on the line itself
        if egress.left_machine() && !turn.images.is_empty() {
            label.push_str(&format!(", {}", if turn.images.len() == 1 { tr!("quillui-chat-with-image") } else { tr!("quillui-chat-with-images") }));
        }
        // other apps' tools it called (their data went to them)
        if let Some(apps) = external_apps(turn) {
            if egress.left_machine() {
                label.push_str(&format!(" · {}", tr!("quillui-chat-and-what", what = apps.as_str())));
            } else {
                label = tr!("quillui-chat-used-apps", apps = apps.as_str());
                icon = IconName::Puzzle;
                color = t.warning;
            }
        }
        // the web: searches and downloads leave the computer even with a local model
        if let Some(w) = web_phrase(&turn.acts) {
            if egress.left_machine() || external_apps(turn).is_some() {
                label.push_str(&format!(" · {}", tr!("quillui-chat-and-what", what = w.as_str())));
            } else {
                label = tr!("quillui-chat-left-what", what = w.as_str());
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
        _ => Some(tr!("quillui-chat-web-search", engines = join_and(&acts.web_engines).as_str())),
    };
    let pages = match acts.web_pages {
        0 => None,
        n => Some(tr!("quillui-chat-web-pages", count = n)),
    };
    match (search, pages) {
        (Some(s), Some(p)) => Some(tr!("quillui-chat-join-2", a = s.as_str(), b = p.as_str())),
        (Some(s), None) => Some(s),
        (None, Some(p)) => Some(p),
        (None, None) => None,
    }
}

/// The other apps (external MCP servers) a turn called, as a list for its line.
fn external_apps(turn: &UiTurn) -> Option<String> {
    let names: Vec<&str> = turn.acts.external.iter().map(|(s, _)| s.as_str()).collect();
    if names.is_empty() { None } else { Some(join_and(&names)) }
}

/// «A», «A y B», «A, B y C» (“A, B and C”).
fn join_and<S: AsRef<str>>(items: &[S]) -> String {
    match items {
        [] => String::new(),
        [one] => one.as_ref().to_string(),
        [head @ .., last] => {
            let head = head.iter().map(|s| s.as_ref()).collect::<Vec<_>>().join(", ");
            tr!("quillui-chat-join-2", a = head.as_str(), b = last.as_ref())
        }
    }
}

/// The detail of what left the computer: heading, lines and a footnote.
fn egress_detail(turn: &UiTurn, egress: &Egress, place: &Place, provider: Option<ProviderKind>, model: &str) -> (String, Vec<String>, Option<String>) {
    {
        let left = egress.left_machine();
        let mut lines: Vec<String> = Vec::new();
        let who = match egress {
            Egress::Local => tr!("quillui-chat-eg-who-local", provider = provider_name(provider).as_str()),
            Egress::Network { host } => tr!("quillui-chat-eg-who-network", host = host.as_str()),
            Egress::Cloud { provider } => cloud_who(*provider, place),
        };
        if let (Egress::Cloud { provider }, Some(host)) = (egress, &place.via)
            && *provider != ProviderKind::Cloud
        {
            lines.push(tr!("quillui-chat-eg-via", host = host.as_str(), provider = provider.label()));
        }
        if left {
            lines.push(if turn.sent.with_summary {
                tr!("quillui-chat-eg-sent-summary")
            } else {
                tr!("quillui-chat-eg-sent-all")
            });
            if turn.sent.compacted > 0 {
                // the summary was made with the same provider: those turns went too
                lines.push(tr!("quillui-chat-eg-compacted", n = turn.sent.compacted * 2));
            }
            lines.push(tr!("quillui-chat-eg-passages", count = turn.sent.passages));
            if turn.sent.from_open_page {
                lines.push(tr!("quillui-chat-eg-open-page"));
            }
            let attached = turn.pages.iter().filter(|p| Some(&p.page_id) != turn.open_page.as_ref()).count();
            if attached > 0 {
                lines.push(tr!("quillui-chat-eg-attached", count = attached));
            }
            if !turn.images.is_empty() {
                lines.push(tr!("quillui-chat-eg-images", count = turn.images.len()));
            }
        } else {
            let read = tr!("quillui-chat-eg-read", count = turn.sent.passages);
            let model_name = if model.is_empty() { tr!("quillui-chat-eg-model-local") } else { model.to_string() };
            lines.push(tr!("quillui-chat-eg-local-ran", model = model_name.as_str(), read = read.as_str()));
        }
        if !turn.acts.external.is_empty() {
            let remote: Vec<&str> = turn.acts.external.iter().filter(|e| e.1).map(|e| e.0.as_str()).collect();
            let local: Vec<&str> = turn.acts.external.iter().filter(|e| !e.1).map(|e| e.0.as_str()).collect();
            if !remote.is_empty() {
                lines.push(tr!("quillui-chat-eg-ext-remote", aside = if left { "yes" } else { "no" }, names = remote.join(", ").as_str()));
            }
            if !local.is_empty() {
                lines.push(tr!("quillui-chat-eg-ext-local", aside = if left && remote.is_empty() { "yes" } else { "no" }, names = local.join(", ").as_str()));
            }
        }
        if !turn.acts.web_engines.is_empty() {
            lines.push(tr!("quillui-chat-eg-search", aside = if left { "yes" } else { "no" }, engines = join_and(&turn.acts.web_engines).as_str()));
        }
        if turn.acts.web_pages > 0 {
            lines.push(tr!("quillui-chat-eg-web-pages", count = turn.acts.web_pages));
        }
        let title = if left {
            tr!("quillui-chat-eg-title-left", who = who.as_str())
        } else if !turn.acts.external.is_empty() || turn.acts.used_the_web() {
            tr!("quillui-chat-eg-title")
        } else {
            String::new()
        };
        let model = provider.map_or_else(|| model.to_string(), |k| super::service::model_display(k, model));
        let foot = left.then(|| tr!("quillui-chat-eg-foot", model = model.as_str()));
        (title, lines, foot)
    }
}

impl QuillHub {
    /// The f-err cards, by what failed.
    #[allow(clippy::too_many_arguments)]
    fn render_failure(&mut self, turn: u64, kind: ErrorKind, message: &str, provider: Option<ProviderKind>, last: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        if provider == Some(ProviderKind::Cloud) && !matches!(kind, ErrorKind::Cancelled | ErrorKind::ContextTooLong) && message != super::backend::UNFINISHED {
            return self.render_cloud_failure(turn, kind, message, last, t, cx);
        }
        let name = provider_name(provider);
        let local = matches!(provider, Some(ProviderKind::Ollama | ProviderKind::LmStudio));
        let mut actions: Vec<AnyElement> = Vec::new();
        let retry = |label: &str, cx: &mut Context<Self>| {
            let label = label.to_string();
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
                    Button::new(("quill-use-global", turn as usize), tr_static!("quillui-chat-err-use-global"))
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
                actions.push(setup("quill-fix-key", tr_static!("quillui-chat-err-change-key"), Some(SetupPath::Key), cx));
                (IconName::KeyRound, tr!("quillui-chat-err-rejected-key", name = name.as_str()), super::service::eu_key_refused_text().into())
            }
            ErrorKind::Auth if provider == Some(ProviderKind::Copilot) => {
                actions.push(Button::new(("quill-fix-copilot", turn as usize), tr_static!("quillui-chat-err-sign-in")).sm().icon(IconName::LogIn).on_click(cx.listener(move |this, _, _, cx| this.open_setup(Some(SetupPath::Copilot), cx))).into_any_element());
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                (IconName::LogIn, tr!("quillui-chat-err-copilot-signed-out"), tr!("quillui-chat-err-copilot-signed-out-body"))
            }
            ErrorKind::Engine if provider == Some(ProviderKind::Copilot) => {
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                actions.push(setup("quill-fix-copilot-cli", tr_static!("quillui-chat-err-check-copilot"), Some(SetupPath::Copilot), cx));
                (IconName::TriangleAlert, tr!("quillui-chat-err-copilot"), String::new())
            }
            ErrorKind::Auth => {
                actions.push(setup("quill-fix-key", tr_static!("quillui-chat-err-change-key"), Some(SetupPath::Key), cx));
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                (IconName::KeyRound, tr!("quillui-chat-err-rejected-key", name = name.as_str()), tr!("quillui-chat-err-key-body"))
            }
            ErrorKind::Network if local => {
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                actions.push(setup("quill-fix-server", tr_static!("quillui-chat-err-another-model"), Some(SetupPath::Server), cx));
                (IconName::Monitor, tr!("quillui-chat-err-no-response", name = name.as_str()), tr!("quillui-chat-err-no-response-body", host = host_of(&provider.map(|p| self.prefs.base_url_for(p)).unwrap_or_default())))
            }
            ErrorKind::Network => {
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                actions.push(setup("quill-fix-engine", tr_static!("quillui-chat-gate-engine"), Some(SetupPath::Engine), cx));
                (IconName::WifiOff, tr!("quillui-chat-err-offline"), tr!("quillui-chat-err-offline-body", name = mid_sentence(&name).as_str()))
            }
            ErrorKind::ModelNotFound => match provider {
                Some(p) => {
                    actions.push(setup("quill-fix-model", tr_static!("quillui-chat-err-choose-other"), None, cx));
                    (IconName::CircleAlert, tr!("quillui-chat-err-model-missing"), match self.prefs.model_for(p) {
                        m if m.is_empty() => tr!("quillui-chat-err-model-missing-body", name = name.as_str()),
                        m => tr!("quillui-chat-err-model-missing-named", name = name.as_str(), model = m.as_str()),
                    })
                }
                None => {
                    actions.push(setup("quill-fix-model", tr_static!("quillui-chat-err-choose-model"), None, cx));
                    (IconName::CircleAlert, tr!("quillui-chat-needs-model"), message.to_string())
                }
            },
            ErrorKind::Engine => {
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                actions.push(Button::new(("quill-fix-settings", turn as usize), tr_static!("quillui-chat-err-quill-settings")).sm().ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(super::service::QuillEvent::OpenSettings))).into_any_element());
                (IconName::Zap, tr!("quillui-chat-err-engine"), tr!("quillui-chat-err-engine-body"))
            }
            ErrorKind::RateLimit => {
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                (IconName::Clock, tr!("quillui-chat-err-wait", name = name.as_str()), tr!("quillui-chat-err-wait-body"))
            }
            ErrorKind::ContextTooLong => {
                // context.rs: the same words as the warning above the box (what to take out, or a bigger model)
                if last && self.chat.turns.iter().any(super::context::in_history) {
                    actions.push(Button::new(("quill-fix-compact", turn as usize), tr_static!("quillui-chat-err-compact")).sm().icon(IconName::Layers).on_click(cx.listener(|this, _, _, cx| this.compact_now(cx))).into_any_element());
                }
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                actions.push(Button::new(("quill-fix-new", turn as usize), tr_static!("quillui-chat-err-new-chat")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.new_chat(cx))).into_any_element());
                (IconName::CircleAlert, tr!("quillui-chat-err-too-big"), message.trim().to_string())
            }
            ErrorKind::Cancelled => (IconName::Square, tr!("quillui-chat-err-cancelled"), String::new()),
            // stored when it was sent, and Folio closed before the answer ended
            ErrorKind::Server if message == super::backend::UNFINISHED => {
                if last {
                    actions.push(retry(tr_static!("quillui-chat-err-ask-again"), cx));
                }
                (IconName::CircleAlert, tr!("quillui-chat-err-unfinished"), String::new())
            }
            ErrorKind::Server | ErrorKind::BadRequest | ErrorKind::ToolsUnsupported | ErrorKind::Ink => {
                if last {
                    actions.push(retry(tr_static!("common-retry"), cx));
                }
                (IconName::CircleAlert, tr!("quillui-chat-err-returned", name = name.as_str()), tr!("quillui-chat-err-returned-body"))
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
                    .tooltip(tr_static!("quillui-chat-send-busy"))
                    .into_any_element(),
            )
        } else if busy {
            (2usize, IconButton::new(("quill-stop", sid), IconName::Square).filled().tooltip(tr_static!("quillui-chat-stop")).on_click(cx.listener(|this, _, _, cx| this.cancel(cx))).into_any_element())
        } else {
            (
                usize::from(!empty && !blocked),
                IconButton::new(("quill-send", sid), IconName::ArrowUp)
                    .filled()
                    .disabled(empty || blocked)
                    .tooltip(tr_static!("quillui-chat-send-tip"))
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
        if self.compose.drawing {
            let chip = div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .pl(t.space_2_5)
                .pr(t.space_1)
                .py(px(3.))
                .rounded(t.radius_md)
                .bg(t.accent_soft)
                .text_size(t.text_sm)
                .text_color(t.accent_text)
                .child(Icon::new(IconName::Pencil).size(t.icon_sm).color(t.accent_text))
                .child(tr!("quillui-draw-menu"))
                .child(IconButton::new(("quill-draw-off", sid), IconName::X).tooltip(tr_static!("common-close")).on_click(cx.listener(move |this, _, window, cx| this.start_drawing_mode(surface, false, window, cx))));
            rows.push(div().flex().child(fade_in(chip, SharedString::from(format!("quill-draw-mode-{sid}")), t)).into_any_element());
        }
        let mut cards: Vec<AnyElement> = Vec::new();
        if let Some(p) = self.page_offered(surface).filter(|_| !self.compose.drawing) {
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
                    Some((tr!("quillui-chat-open-label"), sub)),
                    true,
                    Some(Box::new(|this: &mut Self, cx: &mut Context<Self>| this.set_page_off(true, cx))),
                    tr_static!("quillui-chat-open-remove-tip"),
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
            let sub = info.as_ref().map(|i| if i.path.is_empty() { tr!("quillui-chat-notebook") } else { i.path.clone() }).unwrap_or_default();
            let id = p.page_id.clone();
            cards.push(self.page_card(
                SharedString::from(format!("quill-page-card-{sid}-{}", p.page_id)),
                &p.page_id,
                &p.title,
                info.as_ref(),
                Some((String::new(), sub)),
                false,
                Some(Box::new(move |this: &mut Self, cx: &mut Context<Self>| this.remove_page(&id, cx))),
                tr_static!("quillui-chat-page-remove-tip"),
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
                .tooltip(if listening { tr_static!("quillui-chat-dict-stop-tip") } else { tr_static!("quillui-chat-dict-transcribing") })
                .on_click(cx.listener(move |this, _, _, cx| this.dictation_toggle(surface, cx)))
        } else {
            IconButton::new(("quill-dict", sid), IconName::Mic)
                .disabled(mic_why.is_some() || (self.dictation.active() && self.dictation.surface != surface))
                .tooltip(mic_why.unwrap_or_else(|| tr!("quillui-chat-dict-tip")))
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
                    .tooltip(tr_static!("quillui-chat-attach-tip"))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_attach_menu(surface, cx))),
            )
            .child(
                IconButton::new(("quill-mention", sid), IconName::AtSign)
                    .selected(picker_open)
                    .tooltip(tr_static!("quillui-chat-mention-tip"))
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle_mention(surface, window, cx))),
            )
            .child(mic)
            .child(self.plan_chip(surface, t, cx))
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
            foot = foot.child(Icon::new(IconName::Clock).size(t.icon_xs).color(t.info)).child(div().text_color(t.info).child(tr!("quillui-chat-temporary")));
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
                parts.push(tr!("quillui-chat-foot-pages", count = n_pages));
            }
            if n_img > 0 {
                parts.push(tr!("quillui-chat-foot-images", count = n_img));
            }
            foot = foot.child(tr!("quillui-chat-foot-rest", parts = parts.join(" · ").as_str()));
            has_foot = true;
        }
        if self.recording {
            if has_foot {
                foot = foot.child("·");
            }
            foot = foot.child(div().text_color(t.warning).child(tr!("quillui-chat-foot-recording")));
            has_foot = true;
        }
        let notice = self.compose.notice.clone().map(|n| {
            let mut row = div().flex().items_center().gap(t.space_2).px(t.space_1).text_size(t.text_xs).text_color(t.text_secondary);
            row = row.child(Icon::new(IconName::Info).size(t.icon_xs).color(t.text_muted)).child(div().flex_1().min_w_0().child(n));
            if matches!(self.vision(), super::attachments::Vision::NeedsPart { .. }) && !super::engine_impl::any_downloading() {
                row = row.child(Button::new(("quill-vision-dl", sid), tr_static!("quillui-chat-download")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.download_vision(cx))));
            }
            if self.dictation_model.is_some() {
                row = row.child(Button::new(("quill-dict-dl", sid), tr_static!("quillui-chat-download")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.dictation_download(cx))));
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
            .child(inner.children(notice).children(self.render_ink_low(sid, t)).children(self.render_ctx_warning(surface, t, cx)).child(boxed).when(has_foot, |d| d.child(foot)));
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
        let prev = image_box(ready.as_ref(), px(112.), px(78.), ready.as_ref().map(|i| i.label.clone()).unwrap_or_else(|| tr!("quillui-chat-preparing-img")), t);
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
                        .opacity(folio_ui::touch::faint())
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .tooltip(Tooltip::text(tr_static!("quillui-chat-view-larger")))
                        .child(Icon::new(IconName::Maximize2).size(t.icon_xs).color(gpui::white()))
                        .on_click(cx.listener(move |this, _, _, cx| this.view_image(Some(img.clone()), cx))),
                );
            }
            el = el.child(remove_x(SharedString::from(format!("quill-thumb-x-{sid}-{key}")), group.clone(), tr_static!("quillui-chat-remove-image"), t).on_click(cx.listener(move |this, _, _, cx| this.remove_image(key, cx))));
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
            .tooltip(Tooltip::text(tr_static!("quillui-chat-open-page")))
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
            .tooltip(Tooltip::text(tr_static!("quillui-chat-ghost-tip")))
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
                    .child(div().text_size(t.text_caption).text_color(t.text_faint).whitespace_nowrap().child(tr!("quillui-chat-ghost-label"))),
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
        let text = if listening { tr!("quillui-chat-dict-listening", clock = self.dictation.clock().as_str()) } else { tr!("quillui-chat-dict-transcribing") };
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
            super::attachments::Vision::Yes => (tr!("quillui-chat-vision-yes"), true),
            super::attachments::Vision::No(why) => (why.clone(), false),
            super::attachments::Vision::NeedsPart { mb, .. } if downloading => (tr!("quillui-chat-vision-downloading", mb = *mb), false),
            super::attachments::Vision::NeedsPart { mb, .. } => (tr!("quillui-chat-vision-download", mb = *mb), true),
        };
        let needs_part = matches!(vision, super::attachments::Vision::NeedsPart { .. });
        pop = pop.child(
            menu_row(("quill-menu-image", sid), IconName::Image, tr_static!("quillui-chat-menu-image"), &img_sub, None, false, !img_on, t).when(img_on, |d| {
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
        pop = pop.child(menu_row(("quill-menu-page", sid), IconName::FileText, tr_static!("quillui-chat-menu-page"), tr_static!("quillui-chat-menu-page-sub"), Some("@"), false, false, t).on_click(cx.listener(move |this, _, window, cx| this.start_mention(surface, window, cx))));
        if let Some(p) = self.page_offered(surface) {
            let on = self.context_page(surface).is_some();
            pop = pop.child(menu_row(("quill-menu-open", sid), IconName::Eye, tr_static!("quillui-chat-menu-open-page"), &p.title, None, on, false, t).on_click(cx.listener(move |this, _, _, cx| {
                this.compose.menu = None;
                this.set_page_off(on, cx);
            })));
        }
        if self.painter().is_some() {
            let on = self.compose.drawing;
            pop = pop.child(menu_row(("quill-menu-draw", sid), IconName::Pencil, tr_static!("quillui-draw-menu"), tr_static!("quillui-draw-menu-sub"), None, on, false, t).on_click(cx.listener(move |this, _, window, cx| this.start_drawing_mode(surface, !on, window, cx))));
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
        let mut pop = popover(t).w(px(330.)).child(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).text_size(t.text_caption).text_color(t.text_faint).child(tr!("quillui-chat-pages-head")));
        if self.compose.pages.is_none() {
            pop = pop.child(div().px(t.space_2).py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillui-chat-pages-searching")));
        } else if hits.is_empty() {
            pop = pop.child(div().px(t.space_2).py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillui-chat-pages-none")));
        }
        for (i, h) in hits.into_iter().enumerate() {
            let is_open = open_id.as_deref() == Some(h.id.as_str());
            let sub = match (h.path.is_empty(), is_open) {
                (true, true) => tr!("quillui-chat-open-label"),
                (true, false) => tr!("quillui-chat-notebook"),
                (false, true) => tr!("quillui-chat-pick-open-path", path = h.path.as_str()),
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
                .when(i == sel && !already, |d| d.child(Kbd::new(tr_static!("quillui-chat-key-enter"))))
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
            .child(div().text_size(t.text_xs).text_color(gpui::white().opacity(0.8)).child(tr!("quillui-chat-viewer-hint", label = img.label.as_str(), w = img.width, h = img.height)));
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
                        .tooltip(Tooltip::text(tr_static!("quillui-chat-view-larger")))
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
                        .tooltip(Tooltip::text(tr_static!("quillui-chat-open-page")))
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
        .opacity(folio_ui::touch::faint())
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
        Some(e) => div().text_size(size * 0.5).child(folio_ui::Glyph::new(e).size(size * 0.6)).into_any_element(),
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
        Some((first @ ("El" | "Un" | "The" | "An" | "A"), rest)) => format!("{} {rest}", first.to_lowercase()),
        _ => name.to_string(),
    }
}

fn provider_name(k: Option<ProviderKind>) -> String {
    match k {
        Some(ProviderKind::Embedded) => tr!("quillui-chat-prov-embedded"),
        Some(ProviderKind::Fake) if super::service::fake_mode() => tr!("quillui-chat-prov-fake"),
        Some(ProviderKind::Fake) | None => tr!("quillui-chat-prov-unknown"),
        Some(other) => other.label().to_string(),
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
        Egress::Local => (IconName::ShieldCheck, tr!("quillui-chat-egress-local"), t.accent),
        Egress::Network { host } => (IconName::Monitor, tr!("quillui-chat-egress-left", who = host.as_str()), t.warning),
        Egress::Cloud { provider } => (IconName::Cloud, tr!("quillui-chat-egress-left", who = cloud_who(*provider, place).as_str()), t.warning),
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
