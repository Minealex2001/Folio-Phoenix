//! «Flujos»: the requests kept for Quill, a screen inside it like the memory (`folio_quill::flows`).

use folio_i18n::{tr, tr_static};
use folio_quill::flows::Flow;
use folio_ui::motion::{fade_in, replay_id, slide_in};
use folio_ui::primitives::{Button, IconButton, Switch};
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, SharedString, Window, div, px};

use super::service::{QuillEvent, QuillHub, Surface};
use crate::field::{FieldEvent, TextField};
use crate::notebook_prefs;
use crate::textarea::TextArea;

/// The flow being written.
struct Writing {
    /// `None`: a new one.
    id: Option<String>,
    name: Entity<TextField>,
    prompt: Entity<TextArea>,
    plan: bool,
}

/// The flow about to run, with a field for each word it asks for.
struct Asking {
    id: String,
    fields: Vec<(String, Entity<TextField>, gpui::Subscription)>,
}

#[derive(Default)]
pub struct Flows {
    pub(super) shown: bool,
    epoch: usize,
    writing: Option<Writing>,
    asking: Option<Asking>,
    /// The last deleted one, while it can be brought back.
    gone: Option<(String, Flow)>,
}

fn examples() -> [Flow; 3] {
    let f = |name: String, prompt: String| Flow { name, prompt, plan: true, made: 0 };
    [
        f(tr!("quillui-chat-flow-week"), tr!("quillui-chat-flow-week-prompt")),
        f(format!("{} {{{{{}}}}}", tr!("quillui-chat-flow-minutes"), tr!("quillui-chat-flow-word-person")), tr!("quillui-chat-flow-minutes-prompt", person = format!("{{{{{}}}}}", tr!("quillui-chat-flow-word-person")))),
        f(tr!("quillui-chat-flow-translate"), tr!("quillui-chat-flow-translate-prompt", language = format!("{{{{{}}}}}", tr!("quillui-chat-flow-word-language")))),
    ]
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl QuillHub {
    pub(crate) fn open_flows(&mut self, cx: &mut Context<Self>) {
        if self.nb.is_none() || self.locked {
            return;
        }
        self.memory_close(cx);
        self.flows.shown = true;
        self.flows.epoch += 1;
        self.panel_history = false;
        cx.emit(QuillEvent::GoFull);
        cx.notify();
    }

    pub(super) fn flows_shown(&self) -> bool {
        self.flows.shown && self.nb.is_some() && !self.locked
    }

    /// Another notebook, or back to the conversation.
    pub(super) fn flows_close(&mut self) {
        self.flows = Flows { epoch: self.flows.epoch, ..Default::default() };
    }

    /// «Guardar como flujo» of a question.
    pub(super) fn flow_from(&mut self, question: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_flows(cx);
        let name: String = question.split_whitespace().take(6).collect::<Vec<_>>().join(" ").chars().take(60).collect();
        self.write_flow(None, Flow { name, prompt: question.to_string(), plan: true, made: 0 }, window, cx);
    }

    fn write_flow(&mut self, id: Option<String>, f: Flow, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextField::plain("quill-flow-name", &tr!("quillui-chat-flow-name"), cx).max_chars(80));
        name.update(cx, |x, cx| {
            x.set_value(&f.name, cx);
            x.focus(window, cx);
        });
        let prompt = cx.new(|cx| TextArea::new("quill-flow-prompt", &tr!("quillui-chat-flow-prompt"), cx).multiline().max_lines(12).max_chars(4000));
        prompt.update(cx, |x, cx| x.set_value(&f.prompt, cx));
        self.flows.asking = None;
        self.flows.writing = Some(Writing { id, name, prompt, plan: f.plan });
        cx.notify();
    }

    fn save_flow(&mut self, cx: &mut Context<Self>) {
        let Some(w) = &self.flows.writing else { return };
        let prompt = w.prompt.read(cx).value().trim().to_string();
        if prompt.is_empty() {
            w.prompt.clone().update(cx, |f, cx| f.fail(cx));
            return;
        }
        let name = w.name.read(cx).value().trim().to_string();
        let name = if name.is_empty() { prompt.lines().next().unwrap_or_default().chars().take(60).collect() } else { name };
        let id = w.id.clone().unwrap_or_else(|| folio_core::canvas::new_id());
        let made = notebook_prefs::flows().into_iter().find(|(i, _)| *i == id).map(|(_, f)| f.made).unwrap_or_else(|| super::context::now_ms());
        notebook_prefs::set_flow(&id, Some(&Flow { name, prompt, plan: w.plan, made }));
        self.flows.writing = None;
        cx.notify();
    }

    fn launch_flow(&mut self, id: String, f: Flow, window: &mut Window, cx: &mut Context<Self>) {
        let words = f.words();
        if words.is_empty() {
            return self.run_flow(f.filled(&[]), f.plan, cx);
        }
        if self.flows.asking.as_ref().is_some_and(|a| a.id == id) {
            self.flows.asking = None;
            cx.notify();
            return;
        }
        let fields: Vec<_> = words
            .into_iter()
            .enumerate()
            .map(|(i, w)| {
                let e = cx.new(|cx| TextField::plain(&format!("quill-flow-word-{i}"), "", cx).max_chars(400));
                let sub = cx.subscribe(&e, |this, _, ev: &FieldEvent, cx| {
                    if matches!(ev, FieldEvent::Submit) {
                        this.start_flow(cx);
                    }
                });
                (w, e, sub)
            })
            .collect();
        if let Some((_, e, _)) = fields.first() {
            e.update(cx, |f, cx| f.focus(window, cx));
        }
        self.flows.writing = None;
        self.flows.asking = Some(Asking { id, fields });
        cx.notify();
    }

    /// «Empezar», with the words said.
    fn start_flow(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.flows.asking else { return };
        let Some((_, f)) = notebook_prefs::flows().into_iter().find(|(i, _)| *i == a.id) else { return };
        let said: Vec<(String, String)> = a.fields.iter().map(|(w, e, _)| (w.clone(), e.read(cx).value().to_string())).collect();
        if let Some((_, empty, _)) = a.fields.iter().find(|(_, e, _)| e.read(cx).value().trim().is_empty()) {
            empty.clone().update(cx, |f, cx| f.fail(cx));
            return;
        }
        self.run_flow(f.filled(&said), f.plan, cx);
    }

    fn run_flow(&mut self, prompt: String, plan: bool, cx: &mut Context<Self>) {
        if self.busy() || self.busy_elsewhere() {
            cx.emit(QuillEvent::Toast { message: tr!("quillui-chat-send-busy"), error: false });
            return;
        }
        self.flows_close();
        self.new_chat(cx);
        // the composer's own switch stays as it was
        let was = std::mem::replace(&mut self.compose.plan, plan);
        self.ask(prompt, Surface::Full, cx);
        self.compose.plan = was;
        cx.notify();
    }

    fn delete_flow(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some((_, f)) = notebook_prefs::flows().into_iter().find(|(i, _)| *i == id) {
            notebook_prefs::set_flow(&id, None);
            self.flows.gone = Some((id, f));
        }
        self.flows.asking = None;
        cx.notify();
    }

    pub(super) fn render_flows(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let list = notebook_prefs::flows();
        let mut col = div().flex().flex_col().gap(t.space_4).w_full().max_w(px(760.)).mx_auto().px(t.space_6).py(t.space_6).flex_none();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .child(div().flex_1().min_w_0().font_family(t.title_family()).text_size(t.text_title).text_color(t.text_strong).child(tr_static!("quillui-chat-flows")))
                .child(
                    Button::new("quill-flow-new", tr_static!("quillui-chat-flow-new"))
                        .outline()
                        .icon(IconName::Plus)
                        .on_click(cx.listener(|this, _, window, cx| this.write_flow(None, Flow { plan: true, ..Default::default() }, window, cx))),
                ),
        );
        if self.flows.writing.as_ref().is_some_and(|w| w.id.is_none()) {
            col = col.children(self.flow_form(&t, cx));
        }
        if let Some((id, f)) = self.flows.gone.clone() {
            col = col.child(fade_in(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(tr!("quillui-chat-flow-deleted", name = f.title()))
                    .child(Button::new("quill-flow-undo", tr_static!("quillui-ctx-undo")).sm().ghost().icon(IconName::Undo2).on_click(cx.listener(move |this, _, _, cx| {
                        notebook_prefs::set_flow(&id, Some(&f));
                        this.flows.gone = None;
                        cx.notify();
                    }))),
                "quill-flow-gone",
                &t,
            ));
        }
        if list.is_empty() {
            col = col.child(div().text_size(t.text_md).text_color(t.text_muted).child(tr_static!("quillui-chat-flows-none")));
            let mut card = card(&t);
            for (i, f) in examples().into_iter().enumerate() {
                let (title, prompt) = (f.title(), f.prompt.clone());
                card = card.child(
                    row(i, &t)
                        .child(Icon::new(IconName::Zap).size(t.icon_md).color(t.text_faint))
                        .child(words(&t, title, prompt))
                        .child(Button::new(("quill-flow-add", i), tr_static!("quillui-chat-flow-add")).sm().outline().on_click(cx.listener(move |_, _, _, cx| {
                            let made = super::context::now_ms();
                            notebook_prefs::set_flow(&folio_core::canvas::new_id(), Some(&Flow { made, ..f.clone() }));
                            cx.notify();
                        }))),
                );
            }
            col = col.child(card);
        } else {
            let mut card = card(&t);
            for (i, (id, f)) in list.into_iter().enumerate() {
                if self.flows.writing.as_ref().is_some_and(|w| w.id.as_deref() == Some(id.as_str())) {
                    card = card.child(div().p(t.space_2).children(self.flow_form(&t, cx)));
                    continue;
                }
                let group = SharedString::from(format!("quill-flow-{id}"));
                let (e_id, e_f, d_id, l_id, l_f) = (id.clone(), f.clone(), id.clone(), id.clone(), f.clone());
                let tools = folio_ui::touch::hidden(div().flex_none().flex().gap(t.space_0_5))
                    .group_hover(group.clone(), |s| s.visible())
                    .child(IconButton::new(("quill-flow-edit", i), IconName::Pencil).tooltip(tr_static!("quillui-chat-flow-edit")).on_click(cx.listener(move |this, _, window, cx| this.write_flow(Some(e_id.clone()), e_f.clone(), window, cx))))
                    .child(IconButton::new(("quill-flow-del", i), IconName::Trash2).tooltip(tr_static!("common-delete")).on_click(cx.listener(move |this, _, _, cx| this.delete_flow(d_id.clone(), cx))));
                let line = row(i, &t)
                    .group(group)
                    .child(Icon::new(IconName::Zap).size(t.icon_md).color(t.accent_text))
                    .child(words(&t, f.title(), f.prompt.clone()))
                    .child(tools)
                    .child(Button::new(("quill-flow-go", i), tr_static!("quillui-chat-flow-go")).sm().outline().on_click(cx.listener(move |this, _, window, cx| this.launch_flow(l_id.clone(), l_f.clone(), window, cx))));
                card = card.child(line);
                if let Some(a) = self.flows.asking.as_ref().filter(|a| a.id == id) {
                    let mut ask = div().flex().flex_wrap().items_end().gap(t.space_2).px(t.space_4).pb(t.space_3_5);
                    for (w, field, _) in &a.fields {
                        ask = ask.child(div().flex_1().min_w(px(160.)).flex().flex_col().gap(t.space_1).child(div().text_size(t.text_sm).text_color(t.text_muted).child(capital(w))).child(field.clone()));
                    }
                    ask = ask.child(Button::new("quill-flow-start", tr_static!("quillui-chat-flow-start")).primary().on_click(cx.listener(|this, _, _, cx| this.start_flow(cx))));
                    card = card.child(slide_in(ask, SharedString::from(format!("quill-flow-ask-{id}")), &t, folio_ui::motion::Edge::Top, px(6.), t.motion_slow));
                }
            }
            col = col.child(card);
        }
        let body = div().id("quill-flows").flex_1().min_h_0().w_full().overflow_y_scroll().bg(t.bg_content).flex().flex_col().child(col);
        fade_in(body, replay_id("quill-flows-in", self.flows.epoch), &t).into_any_element()
    }

    fn flow_form(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w = self.flows.writing.as_ref()?;
        let hub = cx.entity();
        let form = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_4)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(w.name.clone())
            .child(w.prompt.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_2)
                    .pt(t.space_1)
                    .child(Switch::new("quill-flow-plan", w.plan).on_change(move |on, _, cx| {
                        hub.update(cx, |this, cx| {
                            if let Some(w) = &mut this.flows.writing {
                                w.plan = on;
                            }
                            cx.notify();
                        })
                    }))
                    .child(div().flex_1().min_w(px(140.)).text_size(t.text_md).text_color(t.text).child(tr_static!("quillui-chat-flow-plan")))
                    .child(Button::new("quill-flow-cancel", tr_static!("common-cancel")).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                        this.flows.writing = None;
                        cx.notify();
                    })))
                    .child(Button::new("quill-flow-save", tr_static!("common-save")).primary().sm().on_click(cx.listener(|this, _, _, cx| this.save_flow(cx)))),
            );
        Some(slide_in(form, "quill-flow-form", t, folio_ui::motion::Edge::Top, px(6.), t.motion_slow).into_any_element())
    }
}

fn card(t: &Tokens) -> gpui::Div {
    div().flex().flex_col().rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface)
}

fn row(i: usize, t: &Tokens) -> gpui::Div {
    div().flex().items_center().gap(t.space_3).px(t.space_4).py(t.space_3).when(i > 0, |d| d.border_t_1().border_color(t.border_subtle))
}

fn words(t: &Tokens, title: String, prompt: String) -> gpui::Div {
    let line = |d: gpui::Div| d.min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(line(div()).text_size(t.text_md).text_color(t.text_strong).child(title))
        .child(line(div()).text_size(t.text_sm).text_color(t.text_muted).child(prompt.split_whitespace().collect::<Vec<_>>().join(" ")))
}
