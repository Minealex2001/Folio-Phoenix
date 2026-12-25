//! Pictures Quill draws, in the chat (the desktop's `quill/draw.rs`): the same cards, kept the same way.

use std::sync::Arc;
use std::time::{Duration, Instant};

use folio_cloud_proto::ink::DrawShape;
use folio_i18n::tr;
use folio_llm::{CancelToken, ErrorKind, LlmError, ProviderConfig, ProviderKind};
use folio_quill::cloud::{self, What};
use folio_quill::pictures::{self, By, Kept, Made};
use folio_quill::providers::error_word;
use serde_json::json;

use super::chat::{End, QuillChat, Turn, now_ms};
use super::{CONSENT, Prefs, QuillWho, base_url, given, key_of};
use crate::{Folio, Inner, Notebook, Problem, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DrawLook {
    /// «¿Crear esta imagen?»
    Asking,
    Drawing,
    Done,
    Failed,
}

/// A picture of a turn. What it looks like is asked for by `key` ([`QuillChat::picture`]).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillDraw {
    pub key: u64,
    /// The model's words, to be read before it is drawn. `None`: they are the question.
    pub what: Option<String>,
    pub look: DrawLook,
    /// Width over height.
    pub ratio: f32,
    /// «OpenAI · 46 gotas»
    pub by: String,
    /// The title of the page it was put in.
    pub put: Option<String>,
    pub why: Option<String>,
}

/// Who would draw.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillPainter {
    pub name: String,
    /// «46 gotas · quedan 1.412»
    pub cost: String,
    /// What stopping one takes.
    pub stopping: Option<String>,
    pub cloud: bool,
    /// The companies of Quill Cloud, to be said before the first one.
    pub who: Vec<QuillWho>,
}

pub(super) struct Drawn {
    pub key: u64,
    pub proposed: bool,
    pub kept: Kept,
    pub data: Option<Arc<Vec<u8>>>,
    pub look: DrawLook,
    pub why: Option<String>,
    pub stop: CancelToken,
}

impl Drawn {
    pub fn new(key: u64, what: String, shape: DrawShape, proposed: bool) -> Self {
        Self { key, proposed, kept: Kept { what, shape, ..Default::default() }, data: None, look: DrawLook::Asking, why: None, stop: CancelToken::new() }
    }

    pub fn from_kept(key: u64, kept: Kept) -> Self {
        Self { kept, look: DrawLook::Done, ..Self::new(key, String::new(), DrawShape::Wide, false) }
    }

    pub fn view(&self) -> QuillDraw {
        QuillDraw {
            key: self.key,
            what: self.proposed.then(|| self.kept.what.clone()),
            look: self.look,
            ratio: match self.kept.shape {
                DrawShape::Wide => 1.5,
                DrawShape::Square => 1.,
                DrawShape::Tall => 1. / 1.5,
            },
            by: pictures::made_by(&self.kept.by, self.kept.drops),
            put: self.kept.put.clone(),
            why: self.why.clone(),
        }
    }
}

/// What the model reads of a turn: its answer and what was drawn in it.
pub(super) fn answer_for_model(t: &Turn, answer: String) -> String {
    let made: Vec<&str> = t.draws.iter().filter(|d| d.look == DrawLook::Done).map(|d| d.kept.what.as_str()).collect();
    match (answer.trim().is_empty(), made.is_empty()) {
        (true, _) if matches!(t.end, End::Done) => pictures::for_model(&made),
        (_, true) => answer,
        _ => format!("{answer}\n\n{}", pictures::for_model(&made)),
    }
}

fn file_name(mime: &str) -> String {
    let ext = match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        _ => "jpg",
    };
    format!("{}.{ext}", tr!("quillui-draw-file"))
}

enum Painter {
    Cloud { eu: bool },
    Own,
}

/// The one the chat uses, if it can; then Quill Cloud; then a key of OpenAI.
fn painter(me: &Inner) -> Option<Painter> {
    let p = Prefs::read(me);
    let own = || {
        let theirs = p.conn(ProviderKind::OpenAi).and_then(|id| p.conns.get(id)?["url"].as_str()).is_some_and(|u| !u.trim().is_empty());
        (!theirs && key_of(me, ProviderKind::OpenAi).is_some()).then_some(Painter::Own)
    };
    let far = || cloud::now().is_some_and(|i| cloud::offers(&i, What::Picture, !p.cloud_far)).then_some(Painter::Cloud { eu: !p.cloud_far });
    if p.provider == Some(ProviderKind::OpenAi) { own().or_else(far) } else { far().or_else(own) }
}

pub(super) fn offered(me: &Inner) -> bool {
    painter(me).is_some()
}

fn may(by: &Painter, given: &[String]) -> bool {
    match by {
        Painter::Cloud { eu } => cloud::now().is_none_or(|i| cloud::needed_of(&i, What::Picture, *eu, given).is_empty()),
        Painter::Own => given.iter().any(|g| g == ProviderKind::OpenAi.id()),
    }
}

fn by(me: &Inner, p: Painter, given: Vec<String>) -> std::result::Result<By, LlmError> {
    Ok(match p {
        Painter::Cloud { eu } => By::Cloud { eu, given },
        Painter::Own => {
            let kind = ProviderKind::OpenAi;
            let key = key_of(me, kind).ok_or_else(|| LlmError::new(ErrorKind::Auth, tr!("quillset-backend-missing-key", name = kind.label())))?;
            let p = Prefs::read(me);
            By::Own(ProviderConfig { kind, base_url: base_url(&p, kind, p.region(kind)), model: String::new(), api_key: Some(key), timeout: Duration::from_secs(60) })
        }
    })
}

#[uniffi::export]
impl Folio {
    /// `None`: nobody can draw, and nothing about pictures is shown.
    pub fn quill_painter(&self) -> Option<QuillPainter> {
        Some(match painter(&self.0)? {
            Painter::Cloud { eu } => {
                let i = cloud::now().unwrap_or_default();
                let who = cloud::companies_of(&i, What::Picture, eu).into_iter().map(|w| QuillWho { name: w.name.clone(), about: cloud::about(w) }).collect();
                QuillPainter { name: ProviderKind::Cloud.label().into(), cost: pictures::cost(), stopping: pictures::stopping(), cloud: true, who }
            }
            Painter::Own => {
                let name = ProviderKind::OpenAi.label();
                QuillPainter { name: name.into(), cost: tr!("quillui-draw-own-key", name = name), stopping: None, cloud: false, who: Vec::new() }
            }
        })
    }
}

#[uniffi::export]
impl Notebook {
    /// What is asked may be sent to whoever draws.
    pub fn quill_allow_draw(&self) -> Result<()> {
        let Some(me) = self.folio() else { return Ok(()) };
        let Some(by) = painter(&me) else { return Ok(()) };
        self.write(|s| {
            let mut list = given(s)?;
            if may(&by, &list) {
                return Ok(());
            }
            match by {
                Painter::Cloud { eu } => cloud::agree_to(What::Picture, eu, &mut list),
                Painter::Own => list.push(ProviderKind::OpenAi.id().into()),
            }
            let mut p = crate::more::prefs(s)?;
            p.insert(CONSENT.into(), json!(list));
            crate::more::set_prefs(s, &p)
        })
    }
}

impl QuillChat {
    fn drawing<T>(&self, key: u64, f: impl FnOnce(&mut Drawn) -> T) -> Option<T> {
        let at = self.turn_of(key)?;
        self.turn(at, |t| t.draws.iter_mut().find(|d| d.key == key).map(f))?
    }

    /// The model proposes one.
    pub(super) fn propose(&self, at: usize, what: String, shape: DrawShape) {
        let key = self.key();
        self.turn(at, |t| t.draws.push(Drawn::new(key, what, shape, true)));
    }

    fn drew(&self, key: u64, got: std::result::Result<Made, LlmError>, t0: Instant) {
        match got {
            Ok(m) => {
                folio_log::info("phone: quill: picture made", &[("bytes", m.data.len().into()), ("ms", folio_log::since(t0))]);
                let data = Arc::new(m.data);
                self.drawing(key, |d| {
                    (d.look, d.data) = (DrawLook::Done, Some(data));
                    (d.kept.mime, d.kept.by, d.kept.drops) = (m.mime, m.by, m.drops);
                });
                self.keep(key);
            }
            Err(e) => {
                folio_log::warn("phone: quill: no picture", &[("kind", error_word(e.kind).into()), ("detail", e.detail.as_deref().map(folio_log::text).into()), ("ms", folio_log::since(t0))]);
                self.drawing(key, |d| (d.look, d.why) = (DrawLook::Failed, Some(e.message)));
            }
        }
    }

    /// The picture, or what changed of it, goes with its answer into the notebook.
    fn keep(&self, key: u64) {
        if self.temporary {
            return;
        }
        let Some(at) = self.turn_of(key) else { return };
        let Some(Some((msg, mut kept, data))) = self.quietly(at, |t| t.draws.iter().find(|d| d.key == key).and_then(|d| Some((t.msg?, d.kept.clone(), d.data.clone())))) else { return };
        let Ok(nb) = self.notebook() else { return };
        let r = nb.write(|s| {
            let Some(m) = s.quill_message(msg)? else { return Ok(None) };
            if kept.hash.is_empty() {
                let Some(d) = &data else { return Ok(None) };
                kept.hash = s.quill_add_chat_image(&m.conversation_id, d, &kept.mime)?.hash;
            }
            let mut extra = m.extra;
            pictures::keep(&mut extra, &kept);
            let images = extra.get("images").cloned();
            s.quill_update_message(msg, &folio_store::QuillMessagePatch { extra: Some(extra), ..Default::default() })?;
            Ok(images)
        });
        match r {
            Ok(Some(images)) => {
                self.quietly(at, |t| {
                    t.extra.insert("images".into(), images);
                    if let Some(d) = t.draws.iter_mut().find(|d| d.key == key) {
                        d.kept.hash = kept.hash;
                    }
                });
            }
            Ok(None) => {}
            Err(_) => folio_log::warn("phone: quill: the picture was not kept", &[]),
        }
    }
}

#[uniffi::export]
impl QuillChat {
    /// A picture asked for: its card, with nothing sent yet. `false`: it is still answering.
    pub fn ask_picture(&self, what: String) -> Result<bool> {
        let what = what.trim().to_string();
        if what.is_empty() || self.answering() {
            return Ok(false);
        }
        let key = self.key();
        let mut t = Turn::new(what.clone(), None, Vec::new());
        t.end = End::Done;
        t.draws.push(Drawn::new(key, what, DrawShape::Wide, false));
        let at = self.push(t);
        self.begin(at)?;
        self.finish(at)?;
        self.turn(at, |_| ());
        Ok(true)
    }

    /// Draw it. `false`: the notebook has not said yes to it ([`Notebook::quill_allow_draw`]).
    pub fn draw(self: Arc<Self>, key: u64) -> Result<bool> {
        let nb = self.notebook()?;
        let Some(me) = nb.folio() else { return Ok(false) };
        let Some(who) = painter(&me) else { return Err(Problem::Other { text: tr!("quillui-draw-nobody") }) };
        let given = nb.read(given)?;
        if !may(&who, &given) {
            return Ok(false);
        }
        drop(nb);
        let stop = CancelToken::new();
        let mine = stop.clone();
        let asked = self.drawing(key, |d| {
            if d.look == DrawLook::Drawing {
                return None;
            }
            (d.look, d.why, d.stop) = (DrawLook::Drawing, None, mine);
            Some((d.kept.what.clone(), d.kept.shape))
        });
        let Some(Some((what, shape))) = asked else { return Ok(true) };
        let on = self.clone();
        let run = move || {
            let t0 = Instant::now();
            let got = by(&me, who, given).and_then(|by| folio_llm::now(pictures::draw(&by, &what, shape, &stop)));
            if !stop.is_cancelled() {
                on.drew(key, got, t0);
            }
        };
        std::thread::Builder::new().name("folio-draw".into()).spawn(run).map_err(anyhow::Error::from)?;
        Ok(true)
    }

    /// «Parar»: the card is there again.
    pub fn draw_stop(&self, key: u64) {
        self.drawing(key, |d| {
            d.stop.cancel();
            if d.look == DrawLook::Drawing {
                d.look = DrawLook::Asking;
            }
        });
    }

    pub fn draw_no(&self, key: u64) {
        if let Some(at) = self.turn_of(key) {
            self.turn(at, |t| t.draws.retain(|d| d.key != key));
        }
    }

    /// «Otra»: the same once more, under it. Its key.
    pub fn draw_more(&self, key: u64) -> Option<u64> {
        let (new, at) = (self.key(), self.turn_of(key)?);
        self.turn(at, |t| {
            let i = t.draws.iter().position(|d| d.key == key)?;
            let d = Drawn::new(new, t.draws[i].kept.what.clone(), t.draws[i].kept.shape, false);
            t.draws.insert(i + 1, d);
            Some(new)
        })?
    }

    /// The picture itself.
    pub fn picture(&self, key: u64) -> Option<Vec<u8>> {
        let (hash, data) = self.quietly(self.turn_of(key)?, |t| t.draws.iter().find(|d| d.key == key).map(|d| (d.kept.hash.clone(), d.data.clone())))??;
        match data {
            Some(d) => Some(d.to_vec()),
            None => self.notebook().ok()?.read(|s| s.read_attachment(&hash)).ok(),
        }
    }

    /// What it is called as a file.
    pub fn picture_name(&self, key: u64) -> String {
        let mime = self.turn_of(key).and_then(|at| self.quietly(at, |t| t.draws.iter().find(|d| d.key == key).map(|d| d.kept.mime.clone()))?);
        file_name(&mime.unwrap_or_default())
    }

    /// At the end of a page, marked as Quill's.
    pub fn draw_put(&self, key: u64, page: String) -> Result<()> {
        let Some(bytes) = self.picture(key) else { return Err(Problem::Other { text: tr!("quillui-draw-put-failed") }) };
        let name = self.picture_name(key);
        let Some(by) = self.drawing(key, |d| d.kept.by.clone()) else { return Ok(()) };
        let nb = self.notebook()?;
        let title = nb.change(&page, None, |s| {
            let path = crate::more::store_picture(s, &bytes, &name)?;
            let b = pictures::block(&path, &by, now_ms());
            crate::page::put_with(s, &page, None, &b.kind, &b.text, &folio_cloud_proto::Uuid::new_v4().to_string(), b.extra)?;
            Ok(s.quill_page_source(&page)?.map(|p| p.title).unwrap_or_default())
        })?;
        self.drawing(key, |d| d.kept.put = Some(folio_quill::permits::title_or(&title)));
        self.keep(key);
        if let Some(f) = nb.folio() {
            f.listener.changed(vec![page], false);
        }
        Ok(())
    }
}
