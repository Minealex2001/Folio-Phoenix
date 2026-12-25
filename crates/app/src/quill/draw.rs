//! Pictures in the chat (docs/QUILL_CLOUD.md, mockup `crates/ui/mockup/quill-voz/`): asked for from the «+» or with words (the
//! tool `create_image`), shown first here, and put in a page only with the button. What each one takes is said before.

use std::sync::Arc;

use folio_cloud_proto::ink::DrawShape;
use folio_i18n::{tr, tr_static};
use folio_llm::{CancelToken, ErrorKind, ProviderConfig, ProviderKind};
use folio_quill::cloud::{self, What};
use folio_quill::pictures::{self, By, Kept, Made};
use folio_ui::motion::{fade_in, pulse, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, ObjectFit, SharedString, div, px, relative};

use super::attachments::ChatImage;
use super::backend::{ProviderSetup, TurnSlot};
use super::service::{AfterConsent, QuillEvent, QuillHub, Surface, TurnState, UiTurn};

#[derive(Clone, Debug, PartialEq)]
pub enum DrawState {
    /// «¿Crear esta imagen?»
    Asking,
    Drawing,
    Done,
    Failed(ErrorKind, String),
}

/// A picture of a turn.
#[derive(Clone, Debug)]
pub struct Drawing {
    pub key: u64,
    pub what: String,
    pub shape: DrawShape,
    /// Its words are the model's: they are shown.
    pub proposed: bool,
    pub state: DrawState,
    pub image: Option<ChatImage>,
    pub by: String,
    pub drops: Option<i64>,
    /// The title of the page it was put in.
    pub put: Option<String>,
    stop: CancelToken,
}

impl Drawing {
    fn new(key: u64, what: String, shape: DrawShape, proposed: bool) -> Self {
        Self { key, what, shape, proposed, state: DrawState::Asking, image: None, by: String::new(), drops: None, put: None, stop: CancelToken::new() }
    }

    pub fn from_kept(key: u64, k: Kept, image: ChatImage) -> Self {
        Self { state: DrawState::Done, image: Some(image), by: k.by, drops: k.drops, put: k.put, ..Self::new(key, k.what, k.shape, false) }
    }

    pub fn kept(&self, hash: &str) -> Kept {
        let mime = self.image.as_ref().map(|i| i.mime.clone()).unwrap_or_default();
        Kept { hash: hash.into(), mime, what: self.what.clone(), shape: self.shape, by: self.by.clone(), drops: self.drops, put: self.put.clone() }
    }
}

/// What the model reads of a turn: its answer, and the pictures made in it.
pub fn answer_for_model(t: &UiTurn, answer: String) -> String {
    let made: Vec<&str> = t.drawn.iter().filter(|d| d.state == DrawState::Done).map(|d| d.what.as_str()).collect();
    if answer.trim().is_empty() && matches!(t.state, TurnState::Done { .. }) {
        pictures::for_model(&made)
    } else if made.is_empty() {
        answer
    } else {
        format!("{answer}\n\n{}", pictures::for_model(&made))
    }
}

/// Who draws, as Ajustes is now; the key is read off the window's thread.
#[derive(Clone)]
pub enum Painter {
    Cloud { eu: bool, given: Vec<String> },
    Own(Box<ProviderSetup>),
}

impl Painter {
    pub fn kind(&self) -> ProviderKind {
        match self {
            Self::Cloud { .. } => ProviderKind::Cloud,
            Self::Own(s) => s.kind,
        }
    }

    /// «46 gotas · quedan 1.412», «Con tu clave de OpenAI».
    pub fn cost(&self) -> String {
        match self {
            Self::Cloud { .. } => pictures::cost(),
            Self::Own(s) => tr!("quillui-draw-own-key", name = s.kind.label()),
        }
    }

    /// What stopping it takes, to be said next to «Parar».
    pub fn stopping(&self) -> Option<String> {
        match self {
            Self::Cloud { .. } => pictures::stopping(),
            Self::Own(_) => None,
        }
    }

    fn by(self) -> Result<By, folio_llm::LlmError> {
        match self {
            Self::Cloud { eu, given } => Ok(By::Cloud { eu, given }),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Own(s) => {
                let key = super::keys::load(&s.key).ok_or_else(|| folio_llm::LlmError::new(ErrorKind::Auth, tr!("quillset-backend-missing-key", name = s.kind.label())))?;
                let timeout = web_time::Duration::from_secs(60);
                Ok(By::Own(ProviderConfig { kind: s.kind, base_url: super::backend::test_wire_url(&s.base_url), model: String::new(), api_key: Some(key), timeout }))
            }
            #[cfg(target_arch = "wasm32")]
            Self::Own(_) => Err(folio_llm::LlmError::new(ErrorKind::ModelNotFound, tr!("quillcore-pictures-no-model"))),
        }
    }

    pub async fn draw(self, what: String, shape: DrawShape, stop: CancelToken) -> Result<Made, folio_llm::LlmError> {
        crate::threads::job_for("folio-quill-draw", move || async move { pictures::draw(&self.by()?, &what, shape, &stop).await }).await
    }
}

impl QuillHub {
    /// Who would draw; `None`: nobody can, and nothing about pictures is shown.
    pub fn painter(&self) -> Option<Painter> {
        let p = &self.prefs;
        if !p.enabled || self.nb.is_none() || self.locked {
            return None;
        }
        let far = cloud::now().is_some_and(|i| cloud::offers(&i, What::Picture, p.cloud_eu)).then(|| Painter::Cloud { eu: p.cloud_eu, given: p.consent.clone() });
        let own = || {
            let c = p.connections.iter().find(|c| c.kind == ProviderKind::OpenAi && c.url.trim().is_empty())?;
            Some(Painter::Own(Box::new(ProviderSetup::of_connection(p, c, "", false)?)))
        };
        // (in a browser OpenAI cannot be asked from here)
        let own = || if cfg!(target_arch = "wasm32") { None } else { own() };
        // The one the chat uses, if it can.
        if p.provider == Some(ProviderKind::OpenAi) { own().or(far) } else { far.or_else(own) }
    }

    /// Whether `by` may be sent what is asked. If not, it is asked, and `then` goes on.
    pub(crate) fn may_draw(&mut self, by: &Painter, then: DrawThen, cx: &mut Context<Self>) -> bool {
        let kind = by.kind();
        let may = self.allowed(by);
        if !may {
            let url = match by {
                Painter::Own(s) => Some(s.base_url.clone()),
                _ => None,
            };
            self.ask_consent_to(kind, url, AfterConsent::Picture(then), cx);
        }
        may
    }

    pub(crate) fn drawing_allowed(&self) -> bool {
        self.painter().is_some_and(|by| self.allowed(&by))
    }

    fn allowed(&self, by: &Painter) -> bool {
        match by {
            Painter::Cloud { eu, given } => cloud::now().is_none_or(|i| cloud::needed_of(&i, What::Picture, *eu, given).is_empty()),
            Painter::Own(_) => self.prefs.has_consent(by.kind()),
        }
    }

    pub(crate) fn start_drawing_mode(&mut self, surface: Surface, on: bool, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.compose.menu = None;
        self.compose.drawing = on;
        self.input(surface).clone().update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    /// What was written is a picture to make: its card, with nothing sent yet.
    pub(crate) fn ask_picture(&mut self, what: String, surface: Surface, cx: &mut Context<Self>) {
        self.compose.drawing = false;
        // (nothing of the page goes with it)
        let id = self.push_turn(what.clone(), surface, None, cx);
        let key = self.next_turn;
        self.next_turn += 1;
        if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == id) {
            t.state = TurnState::Done {
                citations: Vec::new(),
                unknown: false,
                egress: folio_llm::Egress::Local,
                region: None,
                via: None,
                provider: None,
                model: String::new(),
                truncated: false,
            };
            t.drawn.push(Drawing::new(key, what, DrawShape::Wide, false));
        }
        self.begin_store(id, cx);
        self.scroll_to_end();
        cx.notify();
    }

    /// The model proposes one.
    pub(crate) fn propose_picture(&mut self, turn: u64, what: String, shape: DrawShape) {
        let key = self.next_turn;
        self.next_turn += 1;
        if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) {
            t.drawn.push(Drawing::new(key, what, shape, true));
        }
    }

    /// The conversation on screen or the one in the background.
    fn turn_mut(&mut self, turn: u64) -> Option<&mut UiTurn> {
        self.chat.turns.iter_mut().chain(self.bg.iter_mut().flat_map(|c| c.turns.iter_mut())).find(|t| t.id == turn)
    }

    fn drawing_mut(&mut self, turn: u64, key: u64) -> Option<&mut Drawing> {
        self.turn_mut(turn)?.drawn.iter_mut().find(|d| d.key == key)
    }

    /// «Crear», and «Reintentar».
    pub(crate) fn draw_go(&mut self, turn: u64, key: u64, cx: &mut Context<Self>) {
        let Some(by) = self.painter() else {
            cx.emit(QuillEvent::Toast { message: tr!("quillui-draw-nobody"), error: true });
            return;
        };
        if !self.may_draw(&by, DrawThen::Chat(turn, key), cx) {
            return;
        }
        let Some(d) = self.drawing_mut(turn, key) else { return };
        if d.state == DrawState::Drawing {
            return;
        }
        d.state = DrawState::Drawing;
        d.stop = CancelToken::new();
        let (what, shape, stop) = (d.what.clone(), d.shape, d.stop.clone());
        crate::diag::info("quill: picture", &[("provider", by.kind().id().into()), ("chars", what.chars().count().into()), ("shape", pictures::shape_word(shape).into())]);
        let begun = web_time::Instant::now();
        let (mine, stopped) = (stop.clone(), stop.clone());
        let far = by.kind() == ProviderKind::Cloud;
        cx.spawn(async move |this, cx| {
            let got = by.draw(what, shape, stop).await;
            this.update(cx, |this, cx| {
                if far {
                    // what is left is another now
                    this.cloud_fresh(true, cx);
                }
                if mine.is_cancelled() {
                    return;
                }
                this.drew(turn, key, got, crate::diag::since(begun), cx);
            })
            .ok();
            if far && stopped.is_cancelled() {
                // the server lets go of what it had put aside a little later
                for secs in [3, 12, 30] {
                    cx.background_executor().timer(std::time::Duration::from_secs(secs)).await;
                    this.update(cx, |this, cx| this.cloud_fresh(true, cx)).ok();
                }
            }
        })
        .detach();
        self.scroll_to_end();
        cx.notify();
    }

    fn drew(&mut self, turn: u64, key: u64, got: Result<Made, folio_llm::LlmError>, ms: crate::diag::Value, cx: &mut Context<Self>) {
        let Some(d) = self.drawing_mut(turn, key) else { return };
        let got = got.map_err(|e| (e.kind, e.message.clone())).and_then(|m| {
            let img = ChatImage::stored(key, m.data, &m.mime, String::new(), &file_name(&m.mime)).ok_or_else(|| (ErrorKind::Server, tr!("quillui-draw-unreadable")))?;
            Ok((ChatImage { hash: None, ..img }, m.by, m.drops))
        });
        match got {
            Ok((img, by, drops)) => {
                crate::diag::info("quill: picture made", &[("ms", ms), ("bytes", img.data.len().into()), ("width", img.width.into()), ("height", img.height.into())]);
                d.state = DrawState::Done;
                (d.image, d.by, d.drops) = (Some(img), by, drops);
                self.look_finished(cx);
                self.keep_drawing(turn, key, cx);
            }
            Err((kind, message)) => {
                crate::diag::warn("quill: no picture", &[("ms", ms), ("kind", super::service::error_word(kind).into())]);
                d.state = DrawState::Failed(kind, message);
            }
        }
        self.scroll_to_end();
        cx.notify();
    }

    /// The picture goes with its answer into the notebook, or what is known of it now.
    fn keep_drawing(&mut self, turn: u64, key: u64, cx: &mut Context<Self>) {
        let temporary = if self.chat.turns.iter().any(|t| t.id == turn) { self.chat.temporary } else { self.bg.as_ref().is_some_and(|c| c.temporary) };
        let Some(nb) = self.nb.clone().filter(|_| !temporary) else { return };
        let Some(t) = self.turn_mut(turn) else { return };
        let slot: TurnSlot = t.slot.clone();
        let msg = t.acts.msg_id;
        let Some(d) = t.drawn.iter().find(|d| d.key == key).cloned() else { return };
        let task = cx.background_spawn(async move { super::backend::keep_picture(&nb.writer, slot, msg, d) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(hash) => {
                    if let Some(i) = this.drawing_mut(turn, key).and_then(|d| d.image.as_mut()) {
                        i.hash = Some(hash);
                    }
                }
                Err(e) => {
                    crate::diag::error("quill: could not keep the picture", &[("error", crate::diag::err(&e))]);
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-save-failed"), error: true });
                }
            })
            .ok();
        })
        .detach();
    }

    /// «Parar»: the card is there again.
    fn draw_stop(&mut self, turn: u64, key: u64, cx: &mut Context<Self>) {
        if let Some(d) = self.drawing_mut(turn, key) {
            d.stop.cancel();
            d.state = DrawState::Asking;
        }
        cx.notify();
    }

    fn draw_no(&mut self, turn: u64, key: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.turn_mut(turn) {
            t.drawn.retain(|d| d.key != key);
        }
        cx.notify();
    }

    /// «Otra»: the same, once more, under this one.
    fn draw_more(&mut self, turn: u64, key: u64, cx: &mut Context<Self>) {
        let new = self.next_turn;
        self.next_turn += 1;
        let Some(t) = self.turn_mut(turn) else { return };
        let Some(i) = t.drawn.iter().position(|d| d.key == key) else { return };
        let d = Drawing::new(new, t.drawn[i].what.clone(), t.drawn[i].shape, false);
        t.drawn.insert(i + 1, d);
        self.draw_go(turn, new, cx);
    }

    /// The page it would go in: the one the question was about, or the one being looked at.
    fn page_for(&self, turn: &UiTurn, surface: Surface) -> Option<folio_quill::OpenPage> {
        let asked = turn.open_page.as_ref().and_then(|id| turn.pages.iter().find(|p| &p.page_id == id).cloned());
        asked.or_else(|| self.context_page(surface)).or_else(|| self.page_offered(surface))
    }

    fn draw_put(&mut self, turn: u64, key: u64, page: folio_quill::OpenPage, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        let Some(d) = self.drawing_mut(turn, key) else { return };
        let (Some(img), None) = (d.image.clone(), &d.put) else { return };
        let title = if page.title.trim().is_empty() { tr!("common-untitled") } else { page.title.clone() };
        d.put = Some(title);
        let by = d.by.clone();
        let id = page.page_id.clone();
        let task = cx.background_spawn(async move { super::backend::put_picture(&nb.writer, id, img, by) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(()) => {
                    cx.emit(QuillEvent::Changed { page_id: Some(page.page_id), tree_changed: false });
                    this.keep_drawing(turn, key, cx);
                }
                Err(e) => {
                    crate::diag::warn("quill: could not put the picture in the page", &[("error", crate::diag::err(&e))]);
                    if let Some(d) = this.drawing_mut(turn, key) {
                        d.put = None;
                    }
                    cx.emit(QuillEvent::Toast { message: tr!("quillui-draw-put-failed"), error: true });
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// «Guardar…»
    fn draw_save(&mut self, img: &ChatImage, cx: &mut Context<Self>) {
        let name = file_name(&img.mime);
        let forced = super::service::debug_env("FOLIO_DEBUG_SAVE_DIR").map(std::path::PathBuf::from);
        let ask = forced.is_none().then(|| crate::picker::new_path(cx, &crate::kinds::dirs_home(), Some(&name)));
        let data = img.data.clone();
        cx.spawn(async move |this, cx| {
            let to = match (forced, ask) {
                (Some(d), _) => Some(d.join(name)),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(to) = to else { return };
            if let Err(e) = cx.background_spawn(async move { folio_store::fs::write(&to, &data[..]) }).await {
                crate::diag::warn("quill: could not save the picture", &[("error", crate::diag::text(e.to_string()))]);
                this.update(cx, |_, cx| cx.emit(QuillEvent::Toast { message: tr!("quillui-draw-save-failed"), error: true })).ok();
            }
        })
        .detach();
    }

    // -- drawing them ----------------------------------------------------------------------------

    pub(crate) fn render_drawings(&mut self, turn: &UiTurn, surface: Surface, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if turn.drawn.is_empty() {
            return None;
        }
        let mut col = div().flex().flex_col().gap(t.space_4);
        for d in &turn.drawn {
            col = col.child(self.render_drawing(turn, d, surface, t, cx));
        }
        Some(col.into_any_element())
    }

    fn render_drawing(&mut self, turn: &UiTurn, d: &Drawing, surface: Surface, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (id, key) = (turn.id, d.key);
        let n = key as usize;
        let shown = |s: &str, k: usize| replay_id(SharedString::from(format!("quill-draw-{key}-{s}")), k);
        match &d.state {
            DrawState::Asking => {
                let cost = self.painter().map(|p| p.cost()).unwrap_or_else(|| tr!("quillui-draw-nobody"));
                let words = div()
                    .flex_1()
                    .min_w(px(160.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("quillui-draw-ask")))
                    .children(d.proposed.then(|| div().text_size(t.text_sm).text_color(t.text_secondary).child(d.what.clone())))
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(cost));
                let card = frame(t)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_3)
                    .child(words)
                    .child(Button::new(("quill-draw-no", n), tr_static!("quillui-draw-no")).outline().sm().on_click(cx.listener(move |this, _, _, cx| this.draw_no(id, key, cx))))
                    .child(Button::new(("quill-draw-go", n), tr_static!("quillui-draw-create")).primary().sm().on_click(cx.listener(move |this, _, _, cx| this.draw_go(id, key, cx))));
                fade_in(card, shown("ask", 0), t).into_any_element()
            }
            DrawState::Drawing => {
                let line = div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(div().min_w_0().child(tr!("quillui-draw-drawing")).children(self.painter().and_then(|p| p.stopping()).map(|s| div().text_size(t.text_xs).text_color(t.text_faint).child(s))))
                    .child(Button::new(("quill-draw-stop", n), tr_static!("quillui-draw-stop")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| this.draw_stop(id, key, cx))));
                fade_in(div().flex().flex_col().gap(t.space_2).child(blank(d.shape, SharedString::from(format!("quill-draw-blank-{key}")), t)).child(line), shown("doing", 0), t).into_any_element()
            }
            DrawState::Failed(kind, message) => {
                let page = (*kind == ErrorKind::Ink).then(|| cloud::now().and_then(|i| i.ink).and_then(|i| i.page)).flatten();
                let more = match page {
                    Some(page) => Button::new(("quill-draw-buy", n), tr_static!("quillset-cloud-buy")).outline().sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, &page)),
                    None => Button::new(("quill-draw-again", n), tr_static!("common-retry")).outline().sm().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.draw_go(id, key, cx))),
                };
                let card = frame(t)
                    .border_color(t.warning_border)
                    .bg(t.warning_soft)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_3)
                    .child(Icon::new(IconName::TriangleAlert).size(t.icon_md).color(t.warning))
                    .child(div().flex_1().min_w(px(160.)).text_color(t.text_strong).child(message.clone()))
                    .child(more);
                fade_in(card, shown("failed", 0), t).into_any_element()
            }
            DrawState::Done => {
                let Some(img) = d.image.clone() else { return div().into_any_element() };
                let big = img.clone();
                let ratio = img.width.max(1) as f32 / img.height.max(1) as f32;
                let picture = folio_ui::tap(("quill-draw-img", n))
                    .relative()
                    .w_full()
                    .max_w(px(if ratio < 1. { 300. } else { 430. }))
                    .aspect_ratio(ratio)
                    .cursor_pointer()
                    .child(gpui::img(img.image.clone()).absolute().inset_0().size_full().rounded(t.radius_lg).object_fit(ObjectFit::Contain))
                    .child(badge(t))
                    .on_click(cx.listener(move |this, _, _, cx| this.view_image(Some(big.clone()), cx)));
                let mut row = div().flex().flex_wrap().gap(t.space_2);
                match (&d.put, self.page_for(turn, surface)) {
                    (Some(title), _) => {
                        row = row.child(fade_in(div().child(Button::new(("quill-draw-in", n), tr!("quillui-draw-put-in", title = title.as_str())).outline().sm().icon(IconName::Check).disabled(true)), shown("put", 1), t));
                    }
                    (None, Some(page)) => {
                        row = row.child(
                            Button::new(("quill-draw-put", n), tr_static!("quillui-draw-put"))
                                .primary()
                                .sm()
                                .tooltip(if page.title.trim().is_empty() { tr!("common-untitled") } else { page.title.clone() })
                                .on_click(cx.listener(move |this, _, _, cx| this.draw_put(id, key, page.clone(), cx))),
                        );
                    }
                    _ => {}
                }
                let more = self.painter().map(|p| p.cost());
                if let Some(cost) = more {
                    row = row.child(Button::new(("quill-draw-more", n), tr_static!("quillui-draw-more")).outline().sm().tooltip(cost).on_click(cx.listener(move |this, _, _, cx| this.draw_more(id, key, cx))));
                }
                row = row.child(Button::new(("quill-draw-save", n), tr_static!("quillui-draw-save")).outline().sm().on_click(cx.listener(move |this, _, _, cx| this.draw_save(&img, cx))));
                let left = div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-draw-left", who = pictures::made_by(&d.by, d.drops).as_str()));
                fade_in(div().flex().flex_col().gap(t.space_2_5).child(picture).child(row).child(left), shown("done", 0), t).into_any_element()
            }
        }
    }
}

/// What waits for the permission to send what is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawThen {
    /// A drawing of a turn.
    Chat(u64, u64),
    /// The page asks again by itself.
    Page,
}

fn frame(t: &Tokens) -> gpui::Div {
    div().w_full().px(t.space_4).py(t.space_3).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface)
}

/// Where the picture will be.
pub fn blank(shape: DrawShape, id: SharedString, t: &Tokens) -> AnyElement {
    let (w, ratio) = match shape {
        DrawShape::Wide => (430., 1.5),
        DrawShape::Square => (360., 1.),
        DrawShape::Tall => (300., 1. / 1.5),
    };
    let b = div().w_full().max_w(px(w)).aspect_ratio(ratio).rounded(t.radius_lg).bg(t.surface_hover).flex().items_center().justify_center().child(Icon::new(IconName::Image).size(t.icon_lg).color(t.text_faint));
    pulse(b, id, t, 0.45).into_any_element()
}

/// «Generado por IA», on the picture.
pub fn badge(t: &Tokens) -> impl IntoElement + use<> {
    div()
        .absolute()
        .left(t.space_2_5)
        .top(t.space_2_5)
        .px(t.space_2)
        .py(px(2.))
        .rounded(t.radius_sm)
        .bg(gpui::black().opacity(0.62))
        .text_size(t.text_xs)
        .line_height(relative(1.4))
        .text_color(gpui::white())
        .child(tr!("quillui-draw-badge"))
}

/// «imagen.webp»
pub fn file_name(mime: &str) -> String {
    let ext = match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        _ => "jpg",
    };
    format!("{}.{ext}", tr!("quillui-draw-file"))
}

/// The bytes of a picture ready to be shown, for the page.
pub fn shown(m: &Made) -> Option<(Arc<gpui::Image>, (u32, u32))> {
    let l = crate::attach::loaded_from_bytes(m.data.clone()).ok()?;
    Some((l.image, l.size?))
}

/// Whether anybody could draw, for the `/` menu.
pub fn offered(cx: &App) -> bool {
    super::inline_view::hub(cx).is_some_and(|h| h.read(cx).painter().is_some())
}
