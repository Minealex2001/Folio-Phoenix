//! What goes with a question besides its text (mockup `crates/ui/mockup/quill/adjuntos.html`): pictures and pages.
//!
//! - **Pictures**: from the «+» menu (native picker; debug hook `FOLIO_DEBUG_PICK_FILE`, paths joined like `PATH`),
//!   pasted (Ctrl+V with a picture or picture files in the clipboard, read only when the user pastes) or dropped
//!   on the composer. Each one is decoded, made smaller (at most [`MAX_SIDE`] px on its long side) and encoded as
//!   JPEG (PNG when it has transparency) off the UI thread; at most [`MAX_IMAGES`] per question and
//!   [`MAX_INPUT_BYTES`] per file. They go with that question only, are kept with the conversation (inside the
//!   notebook, encrypted with it: `Store::quill_add_chat_image`) and shown above its bubble. A model that does not
//!   see pictures says so before anything is sent ([`Vision`]).
//! - **Pages**: «Página…» in the «+» menu or typing «@» opens a list of the notebook's pages under the caret (↑↓,
//!   Intro, Esc); the mention stays highlighted in the text and the page becomes a card. Attached pages stay for
//!   the whole conversation (stored in it, back when it is reopened) until removed; each is given to the model
//!   like the open page (its text first, within an even share of the budget, marked `adjunta="sí"`).
//! - The open page keeps its own switch (`Chat::page_off`): a solid card «Abierta» while it is the context, a
//!   dashed «ghost» card to add it back once removed (never re-added by itself).

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use folio_i18n::tr;
use folio_llm::{ImagePart, ProviderKind};
use folio_quill::OpenPage;
use folio_ui::tokens;
use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::service::{QuillEvent, QuillHub, Surface};
use crate::textarea::{AreaKey, AreaPaste, TextArea};

/// Pictures per question (Mistral takes 8, the others more: 4 keeps requests small).
pub const MAX_IMAGES: usize = 4;
/// Largest picture file accepted (before it is made smaller).
pub const MAX_INPUT_BYTES: usize = 20 * 1024 * 1024;
/// Long side after making it smaller: Anthropic's recommended size (it scales larger ones down itself), under
/// Mistral's 1540 px, plenty for OpenAI and Gemini.
pub const MAX_SIDE: u32 = 1536;
/// Pages attached to one conversation.
pub const MAX_PAGES: usize = 8;

/// A picture ready to send: the encoded bytes (JPEG or PNG) and the same bytes for GPUI to draw.
#[derive(Clone)]
pub struct ChatImage {
    pub key: u64,
    pub mime: String,
    pub data: Arc<Vec<u8>>,
    pub image: Arc<gpui::Image>,
    pub width: u32,
    pub height: u32,
    /// The attachment it is stored as, once stored with the conversation.
    pub hash: Option<String>,
    /// What the preview says under it: «tablero.png · 340 KB», «Pegada · imagen.png».
    pub label: String,
}

impl std::fmt::Debug for ChatImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChatImage({}, {}x{}, {} bytes)", self.mime, self.width, self.height, self.data.len())
    }
}

impl ChatImage {
    /// The file name shown under the picture («tablero.png»; «imagen.png» for a pasted one).
    pub fn name(&self) -> String {
        self.label.split(" · ").find(|s| *s != "Pegada" && *s != "Pasted" && !s.ends_with(" KB") && !s.ends_with(" MB")).unwrap_or("").to_string()
    }

    pub fn part(&self) -> ImagePart {
        ImagePart { mime: self.mime.clone(), data: self.data.clone() }
    }

    /// A stored picture (already prepared when it was sent).
    pub fn stored(key: u64, bytes: Vec<u8>, mime: &str, hash: String, name: &str) -> Option<Self> {
        let format = match mime {
            "image/png" => gpui::ImageFormat::Png,
            "image/webp" => gpui::ImageFormat::Webp,
            _ => gpui::ImageFormat::Jpeg,
        };
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        let data = Arc::new(bytes);
        let label = if name.is_empty() { size_label(data.len()) } else { format!("{name} · {}", size_label(data.len())) };
        Some(Self { key, mime: mime.to_string(), image: Arc::new(gpui::Image::from_bytes(format, data.to_vec())), data, width, height, hash: Some(hash), label })
    }
}

/// «340 KB», «1,2 MB».
pub fn size_label(bytes: usize) -> String {
    if bytes >= 1_000_000 { format!("{} MB", folio_i18n::decimal(bytes as f64 / 1e6, 1)) } else { format!("{} KB", (bytes / 1000).max(1)) }
}

/// Decode, make smaller and encode a picture for sending. Errors are short Spanish sentences.
pub fn prepare(bytes: &[u8]) -> Result<(String, Vec<u8>, u32, u32), String> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(tr!("quillui-ctx-img-too-big", mb = MAX_INPUT_BYTES / (1024 * 1024)));
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| tr!("quillui-ctx-img-unreadable"))?;
    let format = reader.format();
    if !matches!(format, Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP | image::ImageFormat::Gif | image::ImageFormat::Bmp)) {
        return Err(tr!("quillui-ctx-img-bad-format"));
    }
    let img = reader.decode().map_err(|_| tr!("quillui-ctx-img-unreadable"))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(tr!("quillui-ctx-img-empty"));
    }
    // Small JPEG and PNG files go as they are (WebP, GIF and BMP are converted: llama-server reads none of them).
    if w.max(h) <= MAX_SIDE && bytes.len() <= 1_500_000 {
        match format {
            Some(image::ImageFormat::Jpeg) => return Ok(("image/jpeg".into(), bytes.to_vec(), w, h)),
            Some(image::ImageFormat::Png) => return Ok(("image/png".into(), bytes.to_vec(), w, h)),
            _ => {}
        }
    }
    let img = if w.max(h) > MAX_SIDE { img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle) } else { img };
    let (w, h) = (img.width(), img.height());
    let mut out = Vec::new();
    if img.color().has_alpha() {
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|_| tr!("quillui-ctx-img-prepare"))?;
        if out.len() <= 4_000_000 {
            return Ok(("image/png".into(), out, w, h));
        }
        out.clear();
    }
    let rgb = image::DynamicImage::ImageRgb8(img.to_rgb8());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&rgb).map_err(|_| tr!("quillui-ctx-img-prepare"))?;
    Ok(("image/jpeg".into(), out, w, h))
}

/// A page of the notebook for the «@» list.
#[derive(Clone, Debug, PartialEq)]
pub struct PageHit {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
    /// «Proyectos › 2027» (its parents), empty at the top.
    pub path: String,
    /// A meeting's page (its card shows the video icon).
    pub meeting: bool,
}

/// Every live page with its path, in tree order.
pub fn load_pages(db: &std::path::Path) -> anyhow::Result<Vec<PageHit>> {
    let store = crate::opener::open_reader(db)?;
    let meetings: std::collections::HashSet<String> = store.meeting_blocks().map(|v| v.into_iter().map(|m| m.page_id).collect()).unwrap_or_default();
    let mut stack: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for e in store.page_tree()? {
        stack.truncate(e.depth as usize);
        let title = if e.meta.title.trim().is_empty() { tr!("common-untitled") } else { e.meta.title.clone() };
        out.push(PageHit { id: e.meta.id.clone(), title: title.clone(), emoji: e.meta.emoji.clone().filter(|s| !s.trim().is_empty()), path: stack.join(" › "), meeting: meetings.contains(&e.meta.id) });
        stack.push(title);
    }
    Ok(out)
}

fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// The pages matching `query` (accents and case ignored): titles that start with it first, then titles that
/// contain it, then paths; at most `limit`.
pub fn filter_pages(pages: &[PageHit], query: &str, limit: usize) -> Vec<PageHit> {
    let q = fold(query.trim());
    let mut scored: Vec<(u8, usize, &PageHit)> = pages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            if q.is_empty() {
                return Some((1, i, p));
            }
            let t = fold(&p.title);
            let rank = if t.starts_with(&q) {
                0
            } else if t.contains(&q) {
                1
            } else if fold(&p.path).contains(&q) {
                2
            } else {
                return None;
            };
            Some((rank, i, p))
        })
        .collect();
    scored.sort_by_key(|(r, i, _)| (*r, *i));
    scored.into_iter().take(limit).map(|(_, _, p)| p.clone()).collect()
}

/// The «@…» being typed at `caret`: the byte offset of its «@» and the query after it. Only an «@» at the
/// start or after a space, with no line break or second «@» before the caret, and at most 40 characters.
pub fn mention_at(text: &str, caret: usize) -> Option<(usize, String)> {
    let before = text.get(..caret)?;
    let at = before.rfind('@')?;
    if at > 0 && !before[..at].ends_with(char::is_whitespace) {
        return None;
    }
    let q = &before[at + 1..];
    if q.contains('\n') || q.chars().count() > 40 || q.starts_with(' ') {
        return None;
    }
    Some((at, q.to_string()))
}

/// Where «@<title>» of each page appears in `text` (the highlighted mentions).
pub fn mention_ranges(text: &str, titles: &[String]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for t in titles {
        let needle = format!("@{t}");
        let mut from = 0;
        while let Some(i) = text[from..].find(&needle) {
            let s = from + i;
            out.push(s..s + needle.len());
            from = s + needle.len();
        }
    }
    out.sort_by_key(|r| r.start);
    out.dedup_by(|b, a| b.start < a.end);
    out
}

/// A picture of the composer: being prepared, or ready.
#[derive(Clone, Debug)]
pub enum DraftImage {
    Loading { key: u64 },
    Ready(ChatImage),
}

impl DraftImage {
    pub fn key(&self) -> u64 {
        match self {
            Self::Loading { key } => *key,
            Self::Ready(i) => i.key,
        }
    }
}

/// The «@» list: open on a surface, at the «@» typed at `at`, `sel` highlighted.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub surface: Surface,
    pub at: usize,
    pub query: String,
    pub sel: usize,
}

/// Whether the model chosen sees pictures.
#[derive(Clone, Debug, PartialEq)]
pub enum Vision {
    Yes,
    /// «<modelo> no ve imágenes».
    No(String),
    /// Folio's engine: the model sees them with its vision part, not downloaded yet (id, MB).
    NeedsPart { id: String, mb: u32 },
}

/// The composer's attachments and lists (one for both surfaces: the panel and the full screen share the chat).
pub struct Compose {
    pub images: Vec<DraftImage>,
    /// Pictures and pages on their way out (their leave animation plays, then they go).
    pub leaving_images: Vec<DraftImage>,
    pub leaving_pages: Vec<OpenPage>,
    next_key: u64,
    /// What is written is a picture to make (`draw.rs`).
    pub drawing: bool,
    /// «Plan»: the questions ask for the steps first (`plan_view.rs`). It stays on until it is turned off.
    pub plan: bool,
    /// The «+» menu, open on this surface.
    pub menu: Option<Surface>,
    pub picker: Option<Picker>,
    pub pages: Option<Arc<Vec<PageHit>>>,
    pages_loading: bool,
    /// A short note above the composer («Este modelo no ve imágenes», a picture that could not be read…).
    pub notice: Option<String>,
    /// A picture is being dragged over the composer.
    pub drag_over: bool,
    /// The larger view of a picture (a click on a preview).
    pub viewing: Option<ChatImage>,
    /// The larger view takes the keyboard (Esc closes it).
    pub viewer_focus: Option<gpui::FocusHandle>,
    /// When a click outside closed the «+» menu or the «@» list (the click on their own button then
    /// does not open them again).
    closed_at: Option<web_time::Instant>,
}

impl Default for Compose {
    fn default() -> Self {
        Self { images: Vec::new(), leaving_images: Vec::new(), leaving_pages: Vec::new(), next_key: 1, drawing: false, plan: false, menu: None, picker: None, pages: None, pages_loading: false, notice: None, drag_over: false, viewing: None, viewer_focus: None, closed_at: None }
    }
}

impl Compose {
    pub fn ready_images(&self) -> Vec<ChatImage> {
        self.images.iter().filter_map(|i| if let DraftImage::Ready(c) = i { Some(c.clone()) } else { None }).collect()
    }
    pub fn loading(&self) -> bool {
        self.images.iter().any(|i| matches!(i, DraftImage::Loading { .. }))
    }
}

/// The composer's text areas tell the hub about pasted pictures and the keys of the «@» list.
pub fn subscribe(panel: &Entity<TextArea>, full: &Entity<TextArea>, cx: &mut Context<QuillHub>) -> Vec<Subscription> {
    let mut v = Vec::new();
    for (area, surface) in [(panel, Surface::Panel), (full, Surface::Full)] {
        v.push(cx.subscribe(area, move |this, _, ev: &AreaPaste, cx| this.on_paste(surface, ev.0.clone(), cx)));
        v.push(cx.subscribe(area, move |this, _, ev: &AreaKey, cx| this.picker_key(surface, ev.0, cx)));
    }
    v
}

impl QuillHub {
    // -- vision ------------------------------------------------------------------------------------

    /// Whether the model of the conversation sees pictures (asked before attaching and before sending).
    pub(crate) fn vision(&self) -> Vision {
        // the conversation's model: the chat's, or the one of «Preguntas sobre una reunión»
        let surface = if self.full { super::service::Surface::Full } else { super::service::Surface::Panel };
        let Some(setup) = super::backend::ProviderSetup::for_task(&self.prefs, self.chat_task(surface)) else { return Vision::No(tr!("quillui-ctx-no-model")) };
        let kind = setup.kind;
        let shown = if kind == ProviderKind::Fake { super::backend::fake_as().unwrap_or(kind) } else { kind };
        let model = if kind == ProviderKind::Fake { self.prefs.model_for(kind) } else { setup.model };
        let name = if model.is_empty() { shown.label().to_string() } else { super::service::model_display(shown, &model) };
        match shown {
            ProviderKind::Embedded => match super::engine_impl::vision(&model) {
                Some((_, true)) => Vision::Yes,
                Some((p, false)) => Vision::NeedsPart { id: p.id.to_string(), mb: p.size_mb() },
                None => Vision::No(tr!("quillui-ctx-no-vision", name = name.as_str())),
            },
            ProviderKind::Cloud if !folio_quill::cloud::sees(&model) => Vision::No(tr!("quillui-ctx-no-vision", name = name.as_str())),
            k if !k.sees_images() => Vision::No(tr!("quillui-ctx-no-vision", name = name.as_str())),
            _ => Vision::Yes,
        }
    }

    // -- pictures ----------------------------------------------------------------------------------

    /// «Imagen…»: the native picker (`FOLIO_DEBUG_PICK_FILE` in debug builds: paths joined like `PATH`, no dialog).
    pub(crate) fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compose.menu = None;
        if cfg!(debug_assertions) {
            if let Some(p) = std::env::var_os("FOLIO_DEBUG_PICK_FILE") {
                let paths: Vec<PathBuf> = std::env::split_paths(&p).collect();
                self.add_image_paths(paths, cx);
                return;
            }
        }
        let rx = crate::picker::paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(tr!("quillui-ctx-pick-attach").into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = rx.await.ok().and_then(|r| r.ok()).flatten() else { return };
            this.update(cx, |t, cx| t.add_image_paths(paths, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// Room for more pictures, or the note that says why not.
    fn image_room(&mut self, cx: &mut Context<Self>) -> usize {
        match self.vision() {
            Vision::Yes => {}
            Vision::No(why) => {
                self.compose.notice = Some(tr!("quillui-ctx-notice-pick-other", why = why.as_str()));
                cx.notify();
                return 0;
            }
            Vision::NeedsPart { mb, .. } => {
                self.compose.notice = Some(tr!("quillui-ctx-notice-needs-part", mb = mb));
                cx.notify();
                return 0;
            }
        }
        let room = MAX_IMAGES.saturating_sub(self.compose.images.len());
        if room == 0 {
            self.compose.notice = Some(tr!("quillui-ctx-notice-max-images", max = MAX_IMAGES));
            cx.notify();
        }
        room
    }

    pub(crate) fn add_image_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let room = self.image_room(cx);
        let images: Vec<PathBuf> = paths.into_iter().filter(|p| crate::image::is_image_name(&p.to_string_lossy())).collect();
        if images.is_empty() {
            if room > 0 {
                self.compose.notice = Some(tr!("quillui-ctx-notice-not-image"));
                cx.notify();
            }
            return;
        }
        if images.len() > room && room > 0 {
            self.compose.notice = Some(tr!("quillui-ctx-notice-max-images-first", max = MAX_IMAGES));
        }
        for p in images.into_iter().take(room) {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr!("quillui-ctx-image-default-name"));
            self.add_image_job(name, false, move || folio_store::fs::read(&p).map_err(|_| tr!("quillui-ctx-img-open")), cx);
        }
    }

    fn add_image_job(&mut self, name: String, pasted: bool, read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static, cx: &mut Context<Self>) {
        let key = self.compose.next_key;
        self.compose.next_key += 1;
        self.compose.images.push(DraftImage::Loading { key });
        let task = cx.background_spawn(async move {
            let bytes = read()?;
            let size = bytes.len();
            prepare(&bytes).map(|p| (p, size))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                let Some(pos) = this.compose.images.iter().position(|i| i.key() == key) else { return };
                match res {
                    Ok(((mime, data, width, height), size)) => {
                        let format = if mime == "image/png" { gpui::ImageFormat::Png } else { gpui::ImageFormat::Jpeg };
                        let image = Arc::new(gpui::Image::from_bytes(format, data.clone()));
                        let label = if pasted { format!("{} · {name}", tr!("quillui-ctx-pasted")) } else { format!("{name} · {}", size_label(size)) };
                        this.compose.images[pos] = DraftImage::Ready(ChatImage { key, mime, data: Arc::new(data), image, width, height, hash: None, label });
                    }
                    Err(e) => {
                        this.compose.images.remove(pos);
                        this.compose.notice = Some(e);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Ctrl+V with pictures or files: the pictures (files that are pictures) are attached.
    pub(crate) fn on_paste(&mut self, _surface: Surface, entries: Vec<gpui::ClipboardEntry>, cx: &mut Context<Self>) {
        let mut paths = Vec::new();
        let mut images = Vec::new();
        for e in entries {
            match e {
                gpui::ClipboardEntry::Image(i) => images.push(i),
                gpui::ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().cloned()),
                gpui::ClipboardEntry::String(_) => {}
            }
        }
        if !paths.is_empty() {
            self.add_image_paths(paths, cx);
        }
        let room = if images.is_empty() { 0 } else { self.image_room(cx) };
        for i in images.into_iter().take(room) {
            let ext = match i.format() {
                gpui::ImageFormat::Jpeg => "jpg",
                gpui::ImageFormat::Webp => "webp",
                gpui::ImageFormat::Gif => "gif",
                gpui::ImageFormat::Bmp => "bmp",
                _ => "png",
            };
            let bytes = i.bytes().to_vec();
            self.add_image_job(format!("imagen.{ext}"), true, move || Ok(bytes), cx);
        }
    }

    /// Files dropped on the composer.
    pub(crate) fn on_drop_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.compose.drag_over = false;
        self.add_image_paths(paths, cx);
    }

    pub(crate) fn remove_image(&mut self, key: u64, cx: &mut Context<Self>) {
        let Some(pos) = self.compose.images.iter().position(|i| i.key() == key) else { return };
        let item = self.compose.images.remove(pos);
        self.compose.notice = None;
        self.compose.leaving_images.push(item);
        self.after_leave(cx, move |this| this.compose.leaving_images.retain(|i| i.key() != key));
    }

    /// Drop what left once its leave animation played.
    fn after_leave(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Self) + 'static) {
        let d = tokens(cx).motion_base;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(d).await;
            this.update(cx, |this, cx| {
                f(this);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The pictures of the question being sent (taken out of the composer).
    pub(crate) fn take_images(&mut self) -> Vec<ChatImage> {
        let ready = self.compose.ready_images();
        self.compose.images.retain(|i| matches!(i, DraftImage::Loading { .. }));
        self.compose.notice = None;
        ready
    }

    /// Before sending: pictures still being prepared, or a model that would not see them, stop the question.
    pub(crate) fn images_block_send(&mut self, cx: &mut Context<Self>) -> bool {
        if self.compose.images.is_empty() {
            return false;
        }
        if self.compose.loading() {
            self.compose.notice = Some(tr!("quillui-ctx-notice-wait-images"));
            cx.notify();
            return true;
        }
        match self.vision() {
            Vision::Yes => false,
            Vision::No(why) => {
                self.compose.notice = Some(tr!("quillui-ctx-notice-remove-images", why = why.as_str()));
                cx.notify();
                true
            }
            Vision::NeedsPart { mb, .. } => {
                self.compose.notice = Some(tr!("quillui-ctx-notice-download-part", mb = mb));
                cx.notify();
                true
            }
        }
    }

    /// Folio's engine: download the vision part of the chosen model (the same download as the models).
    pub(crate) fn download_vision(&mut self, cx: &mut Context<Self>) {
        if let Vision::NeedsPart { id, .. } = self.vision() {
            super::engine_impl::download(&id);
            self.compose.notice = None;
            // repaint while it downloads
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(web_time::Duration::from_millis(400)).await;
                    let go = this.update(cx, |this, cx| {
                        cx.notify();
                        matches!(this.vision(), Vision::NeedsPart { .. }) && super::engine_impl::any_downloading()
                    });
                    if !go.unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    // -- the «+» menu --------------------------------------------------------------------------------

    pub(crate) fn toggle_attach_menu(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.just_closed() {
            return;
        }
        self.compose.menu = if self.compose.menu == Some(surface) { None } else { Some(surface) };
        self.compose.picker = None;
        cx.notify();
    }

    pub(crate) fn close_attach_menu(&mut self, cx: &mut Context<Self>) {
        if self.compose.menu.take().is_some() {
            self.compose.closed_at = Some(web_time::Instant::now());
            cx.notify();
        }
    }

    fn just_closed(&mut self) -> bool {
        self.compose.closed_at.take().is_some_and(|t| t.elapsed() < web_time::Duration::from_millis(250))
    }

    /// The «@» button: open the list (or close it when open).
    pub(crate) fn toggle_mention(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        if self.just_closed() {
            return;
        }
        if self.compose.picker.as_ref().is_some_and(|p| p.surface == surface) {
            self.close_picker(surface, cx);
        } else {
            self.start_mention(surface, window, cx);
        }
    }

    /// A click outside the «@» list closes it (the «@» stays in the text as typed).
    pub(crate) fn picker_click_out(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.compose.picker.as_ref().is_some_and(|p| p.surface == surface) {
            self.compose.closed_at = Some(web_time::Instant::now());
            self.close_picker(surface, cx);
        }
    }

    // -- pages ---------------------------------------------------------------------------------------

    /// «Página…» or the «@» button: write «@» at the caret (after a space) and open the list there.
    pub(crate) fn start_mention(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        self.compose.menu = None;
        let area = self.input(surface).clone();
        area.update(cx, |a, cx| {
            let caret = a.caret();
            let needs_space = a.value()[..caret].chars().last().is_some_and(|c| !c.is_whitespace());
            a.insert_at_caret(if needs_space { " @" } else { "@" }, cx);
        });
        area.update(cx, |a, cx| a.focus(window, cx));
        self.composer_changed(surface, cx);
    }

    fn ensure_pages(&mut self, cx: &mut Context<Self>) {
        if self.compose.pages.is_some() || self.compose.pages_loading {
            return;
        }
        let Some(nb) = self.nb.clone() else { return };
        self.compose.pages_loading = true;
        let task = cx.background_spawn(async move { load_pages(&nb.db) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                this.compose.pages_loading = false;
                match res {
                    Ok(p) => this.compose.pages = Some(Arc::new(p)),
                    Err(e) => crate::diag::warn("quill: could not list pages to attach", &[("error", crate::diag::err(&e))]),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The text of a composer changed: follow an «@» being typed, and keep the mentions highlighted.
    pub(crate) fn composer_changed(&mut self, surface: Surface, cx: &mut Context<Self>) {
        let area = self.input(surface).clone();
        let (text, caret) = { let a = area.read(cx); (a.value().to_string(), a.caret()) };
        let titles: Vec<String> = self.chat.pages.iter().map(|p| p.title.clone()).collect();
        let ranges = mention_ranges(&text, &titles);
        // a finished mention («@Título» of an attached page) is not a search any more
        let typing = mention_at(&text, caret).filter(|(at, _)| !ranges.iter().any(|r| r.start == *at && caret >= r.end));
        match typing {
            Some((at, query)) => {
                self.ensure_pages(cx);
                let sel = match &self.compose.picker {
                    Some(p) if p.surface == surface && p.at == at && p.query == query => p.sel,
                    _ => 0,
                };
                self.compose.picker = Some(Picker { surface, at, query, sel });
                self.compose.menu = None;
            }
            None => {
                if self.compose.picker.as_ref().is_some_and(|p| p.surface == surface) {
                    self.compose.picker = None;
                }
            }
        }
        let open = self.compose.picker.as_ref().is_some_and(|p| p.surface == surface);
        let mut ranges = ranges;
        // the «@…» being typed is highlighted too
        if let Some(p) = self.compose.picker.as_ref().filter(|p| p.surface == surface) {
            ranges.push(p.at..caret.max(p.at + 1));
            ranges.sort_by_key(|r| r.start);
        }
        area.update(cx, |a, cx| {
            a.set_owner_keys(open);
            a.set_highlights(ranges, cx);
        });
        cx.notify();
    }

    /// The pages the «@» list shows now.
    pub(crate) fn picker_hits(&self) -> Vec<PageHit> {
        let (Some(p), Some(pages)) = (&self.compose.picker, &self.compose.pages) else { return Vec::new() };
        filter_pages(pages, &p.query, 6)
    }

    fn picker_key(&mut self, surface: Surface, key: &str, cx: &mut Context<Self>) {
        let Some(p) = self.compose.picker.clone().filter(|p| p.surface == surface) else {
            self.input(surface).update(cx, |a, _| a.set_owner_keys(false));
            return;
        };
        let n = self.picker_hits().len();
        match key {
            "up" if n > 0 => self.compose.picker.as_mut().unwrap().sel = (p.sel + n - 1) % n,
            "down" if n > 0 => self.compose.picker.as_mut().unwrap().sel = (p.sel + 1) % n,
            "enter" | "tab" => {
                if let Some(hit) = self.picker_hits().get(p.sel).cloned() {
                    self.choose_page(surface, hit, cx);
                } else {
                    self.close_picker(surface, cx);
                }
            }
            "escape" => self.close_picker(surface, cx),
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn close_picker(&mut self, surface: Surface, cx: &mut Context<Self>) {
        self.compose.picker = None;
        self.input(surface).update(cx, |a, _| a.set_owner_keys(false));
        cx.notify();
    }

    /// A page chosen in the «@» list: «@query» becomes «@Título » and the page is attached.
    pub(crate) fn choose_page(&mut self, surface: Surface, hit: PageHit, cx: &mut Context<Self>) {
        let Some(p) = self.compose.picker.take() else { return };
        let area = self.input(surface).clone();
        area.update(cx, |a, cx| {
            let end = (p.at + 1 + p.query.len()).min(a.value().len());
            a.set_owner_keys(false);
            a.replace_range(p.at..end, &format!("@{} ", hit.title), cx);
        });
        self.add_page(OpenPage { page_id: hit.id, title: hit.title }, cx);
        self.composer_changed(surface, cx);
    }

    /// Attach a page to the conversation (kept with it).
    pub(crate) fn add_page(&mut self, page: OpenPage, cx: &mut Context<Self>) {
        if self.chat.pages.iter().any(|p| p.page_id == page.page_id) {
            return;
        }
        // the open page has its own switch: «adding» it turns that back on
        let open = [Surface::Panel, Surface::Full].into_iter().filter_map(|s| self.page_offered(s)).any(|o| o.page_id == page.page_id);
        if open {
            self.set_page_off(false, cx);
            return;
        }
        if self.chat.pages.len() >= MAX_PAGES {
            self.compose.notice = Some(tr!("quillui-ctx-notice-max-pages", max = MAX_PAGES));
            cx.notify();
            return;
        }
        self.chat.pages.push(page);
        self.save_chat_pages(cx);
        cx.notify();
    }

    pub(crate) fn remove_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        let Some(pos) = self.chat.pages.iter().position(|p| p.page_id == page_id) else { return };
        let page = self.chat.pages.remove(pos);
        let id = page.page_id.clone();
        self.compose.leaving_pages.push(page);
        self.save_chat_pages(cx);
        for s in [Surface::Panel, Surface::Full] {
            self.composer_changed(s, cx);
        }
        self.after_leave(cx, move |this| this.compose.leaving_pages.retain(|p| p.page_id != id));
    }

    /// Keep the conversation's pages in the notebook (stored conversations only).
    fn save_chat_pages(&mut self, cx: &mut Context<Self>) {
        let (Some(nb), Some(conv)) = (self.nb.clone(), self.chat.conv_id.clone()) else { return };
        if self.chat.temporary {
            return;
        }
        let pages = self.chat.pages.clone();
        let task = cx.background_spawn(async move { super::backend::set_conversation_pages(&nb.writer, &conv, &pages) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                crate::diag::error("quill: could not save the chat pages", &[("error", crate::diag::err(&e))]);
                this.update(cx, |_, cx| cx.emit(QuillEvent::Toast { message: tr!("quillui-ctx-toast-pages-not-saved"), error: true })).ok();
            }
        })
        .detach();
    }

    /// The larger view of a picture, or none.
    pub(crate) fn view_image(&mut self, img: Option<ChatImage>, cx: &mut Context<Self>) {
        self.compose.viewing = img;
        cx.notify();
    }

    /// Open a page of a card.
    pub(crate) fn open_page_card(&mut self, page_id: &str, cx: &mut Context<Self>) {
        cx.emit(QuillEvent::OpenBlock { page_id: page_id.to_string(), block_id: None });
    }

    /// Path and icon of a page, when the list of pages is known.
    pub(crate) fn page_info(&self, page_id: &str) -> Option<&PageHit> {
        self.compose.pages.as_ref()?.iter().find(|p| p.id == page_id)
    }

    /// The pages list is needed for the cards' paths: load it once there are cards.
    pub(crate) fn want_page_info(&mut self, cx: &mut Context<Self>) {
        if !self.chat.pages.is_empty() || self.open_page.is_some() {
            self.ensure_pages(cx);
        }
    }

    /// Forget the cached list (pages were created, renamed or moved; the next «@» reads them again).
    pub(crate) fn pages_changed(&mut self) {
        self.compose.pages = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, alpha: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let img = if alpha {
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 128])))
        } else {
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([10, 200, 30])))
        };
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn small_pictures_go_as_they_are_and_big_ones_shrink() {
        let small = png(40, 30, false);
        let (mime, data, w, h) = prepare(&small).unwrap();
        assert_eq!((mime.as_str(), w, h), ("image/png", 40, 30));
        assert_eq!(data, small);
        // big: the long side becomes MAX_SIDE, JPEG without transparency
        let big = png(4000, 1000, false);
        let (mime, data, w, h) = prepare(&big).unwrap();
        assert_eq!((mime.as_str(), w), ("image/jpeg", MAX_SIDE));
        assert_eq!(h, MAX_SIDE / 4);
        assert!(data.starts_with(&[0xff, 0xd8]));
        // transparency stays PNG
        let (mime, _, w, _) = prepare(&png(3000, 3000, true)).unwrap();
        assert_eq!((mime.as_str(), w), ("image/png", MAX_SIDE));
        assert!(prepare(b"not a picture").is_err());
        assert!(prepare(&vec![0u8; MAX_INPUT_BYTES + 1]).unwrap_err().contains("MB"));
    }

    #[test]
    fn webp_is_converted() {
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(20, 20, image::Rgb([1, 2, 3]))).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::WebP).unwrap();
        let (mime, data, ..) = prepare(&out).unwrap();
        assert_eq!(mime, "image/jpeg");
        assert!(data.starts_with(&[0xff, 0xd8]));
    }

    #[test]
    fn mentions_are_found_where_typed() {
        assert_eq!(mention_at("hola @pre", 9), Some((5, "pre".into())));
        assert_eq!(mention_at("@", 1), Some((0, String::new())));
        assert_eq!(mention_at("correo@dominio", 14), None, "inside a word");
        assert_eq!(mention_at("hola @pre\nmás", 13), None);
        assert_eq!(mention_at("hola @ x", 8), None);
        let r = mention_ranges("Mira @Plan y @Presupuesto 2027 y @Plan", &["Plan".into(), "Presupuesto 2027".into()]);
        assert_eq!(r, vec![5..10, 13..30, 33..38]);
    }

    #[test]
    fn pages_are_filtered_without_accents() {
        let p = |t: &str, path: &str| PageHit { id: t.into(), title: t.into(), emoji: None, path: path.into(), meeting: false };
        let pages = vec![p("Reunión de ventas", "Reuniones"), p("Presupuesto", "Finanzas"), p("Plan de presupuesto", ""), p("Otra", "Presupuestos")];
        let t: Vec<String> = filter_pages(&pages, "PRESU", 10).into_iter().map(|h| h.title).collect();
        assert_eq!(t, vec!["Presupuesto", "Plan de presupuesto", "Otra"]);
        assert_eq!(filter_pages(&pages, "reunion", 10)[0].title, "Reunión de ventas");
        assert_eq!(filter_pages(&pages, "", 2).len(), 2);
    }
}
