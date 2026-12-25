//! Folio in a browser: what the page needs instead of `main`. The rest of the app does not know where it runs; here is
//! the start (the storage, the letters, the notebooks' folder) and the timer of whoever has no window.
//!
//! The page (`crates/app/web/index.html`) calls [`start`] and gets back why it could not, if so.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use folio_store::fs;
use futures::channel::oneshot::{Receiver, channel};
use gpui::{App, ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, FileDropEvent, Image, ImageFormat, PathPromptOptions, PlatformInput, point, px};
use wasm_bindgen::prelude::*;
use web_time::Duration;

/// Folio's data, in the browser's storage of this site.
pub const DATA: &str = "folio";

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(f: &JsValue, ms: i32) -> JsValue;
    #[wasm_bindgen(js_namespace = console, js_name = log)]
    fn console(s: &str);
}

/// Run `f` once this turn of the browser's loop is over and `d` has gone by.
pub fn after(d: Duration, f: impl FnOnce() + 'static) {
    set_timeout(&Closure::once_into_js(f), i32::try_from(d.as_millis()).unwrap_or(i32::MAX));
}

/// The Folio Cloud this page came from (`https://host:port`). `None`: it came from Folio's website, which is only files
/// (`tools/web/build.sh … site`).
pub fn own_server() -> Option<String> {
    let w = web_sys::window()?;
    let here = w.document()?.document_element()?.get_attribute("data-server").is_some_and(|v| v == "here");
    if here { w.location().origin().ok() } else { None }
}

/// The published page this one was opened to duplicate (`#copy=<link>`), once.
pub fn to_copy() -> Option<String> {
    let at = web_sys::window()?.location();
    let link = js_sys::decode_uri_component(at.hash().ok()?.strip_prefix("#copy=")?).ok()?;
    let _ = at.set_hash("");
    Some(link.into())
}

/// What this device is called in the list of the account.
pub fn browser() -> Option<String> {
    let agent = web_sys::window()?.navigator().user_agent().ok()?;
    let known = [("Edg/", "Edge"), ("OPR/", "Opera"), ("Firefox/", "Firefox"), ("Chrome/", "Chrome"), ("Safari/", "Safari")];
    known.iter().find(|(k, _)| agent.contains(k)).map(|(_, n)| (*n).to_string())
}

/// Whether this is a Mac (or an iPhone or an iPad, that say so too).
pub fn apple() -> bool {
    web_sys::window().and_then(|w| w.navigator().user_agent().ok()).is_some_and(|a| a.contains("Mac"))
}

/// The first language of the browser (`es-ES`).
pub fn language() -> Option<String> {
    web_sys::window()?.navigator().language()
}

/// The page's title, icon and spinner go away once the first window is painted.
pub fn painted() {
    if let Some(e) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("wait")) {
        e.remove();
    }
}

// ------------------------------------------------------------------ files and clipboard

#[wasm_bindgen(module = "/src/web.js")]
extern "C" {
    /// `[name, bytes]` of each file chosen; empty if none was.
    #[wasm_bindgen(catch)]
    async fn choose(folder: bool, many: bool) -> Result<JsValue, JsValue>;
    fn give(name: &str, bytes: &[u8]);
    /// So that the finger feels that it has lifted something (an iPhone does not let a page do it).
    pub fn vibrate();
    fn frame(top: &str, bottom: &str);
    fn away(asks: &Closure<dyn Fn() -> bool>);
    /// The session to end when the page goes away; none with nothing.
    fn ends(url: &str, token: &str);
    /// Load the page again.
    pub fn again();
}

/// Where the chosen files are copied and the ones to download are written.
fn passing() -> PathBuf {
    PathBuf::from(DATA).join("passing")
}

pub fn paths(_: &App, options: PathPromptOptions) -> Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    let (tx, rx) = channel();
    let chosen = choose(options.directories && !options.files, options.multiple);
    wasm_bindgen_futures::spawn_local(async move {
        let kept = async {
            let files = chosen.await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let out = keep_files(&files)?;
            anyhow::Ok((!out.is_empty()).then_some(out))
        };
        let _ = tx.send(kept.await);
    });
    rx
}

pub fn new_path(_: &App, _: &Path, name: Option<&str>) -> Receiver<anyhow::Result<Option<PathBuf>>> {
    let (tx, rx) = channel();
    let p = passing().join(format!("{:x}", js_sys::Date::now() as u64)).join(name.unwrap_or("Folio"));
    let made = fs::create_dir_all(p.parent().unwrap_or(&p));
    let _ = tx.send(made.map(|()| Some(p.clone())).map_err(Into::into));
    wait_for(p, 0, 0);
    rx
}

/// The file is given to the browser once it is there and has stopped growing. If ten minutes go by, nobody wrote it.
fn wait_for(p: PathBuf, size: u64, times: u32) {
    after(Duration::from_millis(400), move || {
        let now = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        if now > 0 && now == size {
            if let Ok(b) = fs::read(&p) {
                give(&p.file_name().unwrap_or_default().to_string_lossy(), &b);
            }
            let _ = fs::remove_dir_all(p.parent().unwrap_or(&p));
        } else if times < 1500 {
            wait_for(p, now, times + 1);
        }
    });
}

thread_local! {
    /// Files are being dragged over the page.
    static DRAGGED: Cell<bool> = const { Cell::new(false) };
    /// What was last copied here, with what only Folio understands of it.
    static COPIED: RefCell<Option<ClipboardItem>> = const { RefCell::new(None) };
    /// What the browser gave with the last Ctrl+V.
    static PASTED: RefCell<Option<ClipboardItem>> = const { RefCell::new(None) };
}

pub fn copied(item: &ClipboardItem) {
    COPIED.set(Some(item.clone()));
}

/// Files dragged over the page: `over`, where they are; without it they left. What they are is only known when they are
/// let go.
#[wasm_bindgen]
pub fn dragged(over: bool, x: f32, y: f32) {
    let at = point(px(x), px(y));
    let events = match (over, DRAGGED.replace(over)) {
        (true, true) => vec![FileDropEvent::Pending { position: at }],
        (true, false) => vec![FileDropEvent::Entered { position: at, paths: ExternalPaths::default() }],
        (false, true) => vec![FileDropEvent::Exited],
        (false, false) => return,
    };
    drop_events(events);
}

/// The files (`[name, bytes]`; a folder is its files, with their path in it) were let go there.
#[wasm_bindgen]
pub fn dropped(files: JsValue, x: f32, y: f32) {
    dragged(false, x, y);
    let position = point(px(x), px(y));
    match keep_files(&files) {
        Ok(paths) if paths.is_empty() => {}
        Ok(paths) => {
            let paths = ExternalPaths(paths.into_iter().collect());
            drop_events(vec![FileDropEvent::Entered { position, paths }, FileDropEvent::Submit { position }, FileDropEvent::Ended]);
        }
        Err(e) => folio_log::warn("web: could not take the files", &[("error", folio_log::err(&e))]),
    }
}

fn drop_events(events: Vec<FileDropEvent>) {
    tell(|_, window, cx| {
        window.defer(cx, move |window, cx| {
            for e in events {
                window.dispatch_event(PlatformInput::FileDrop(e), cx);
            }
        })
    });
}

/// Copy what the browser gave into Folio's files. Each file or folder at its top.
fn keep_files(files: &JsValue) -> anyhow::Result<Vec<PathBuf>> {
    let to = passing().join(format!("{:x}-{:x}", js_sys::Date::now() as u64, (js_sys::Math::random() * 1e9) as u64));
    let mut top = Vec::new();
    for f in js_sys::Array::from(files).iter() {
        let f = js_sys::Array::from(&f);
        let name = f.get(0).as_string().unwrap_or_default();
        let parts: Vec<&str> = name.split('/').filter(|c| !matches!(*c, "" | "." | "..")).collect();
        let Some(first) = parts.first().map(|c| to.join(c)) else { continue };
        let p = parts.iter().fold(to.clone(), |p, c| p.join(c));
        fs::create_dir_all(p.parent().unwrap_or(&to))?;
        fs::write(&p, js_sys::Uint8Array::new(&f.get(1)).to_vec())?;
        if !top.contains(&first) {
            top.push(first);
        }
    }
    Ok(top)
}

/// From the page, just before it lets Folio know of the Ctrl+V.
#[wasm_bindgen]
pub fn pasted(text: Option<String>, kind: Option<String>, image: Option<Vec<u8>>, files: JsValue) {
    let mut entries = Vec::new();
    match keep_files(&files) {
        Ok(paths) if paths.is_empty() => {}
        Ok(paths) => entries.push(ClipboardEntry::ExternalPaths(ExternalPaths(paths.into_iter().collect()))),
        Err(e) => folio_log::warn("web: could not take the files", &[("error", folio_log::err(&e))]),
    }
    if let Some(t) = text.filter(|t| !t.is_empty()) {
        entries.push(ClipboardEntry::String(ClipboardString::new(t)));
    }
    if let (Some(f), Some(b)) = (kind.as_deref().and_then(ImageFormat::from_mime_type), image) {
        entries.push(ClipboardEntry::Image(Image::from_bytes(f, b)));
    }
    PASTED.set(Some(ClipboardItem { entries }));
}

/// The browser said what is in the clipboard when it was asked.
pub fn fetched(item: ClipboardItem) {
    PASTED.set(Some(item));
}

/// The colours at the top and at the bottom of what is on the screen.
pub fn bars(top: gpui::Hsla, bottom: gpui::Hsla) {
    let hex = |c: gpui::Hsla| format!("#{:06x}", u32::from(c.to_rgb()) >> 8);
    frame(&hex(top), &hex(bottom));
}

/// The browser (or who uses it) said no: what was copied in Folio is still there, and if there is none, say so.
pub fn unread() {
    PASTED.set(None);
    if COPIED.with_borrow(Option::is_none) {
        tell(|app, _, cx| app.toast_info(folio_i18n::tr_static!("shell-phone-no-paste"), cx));
    }
}

pub fn clipboard(_: &App) -> Option<ClipboardItem> {
    let text = |i: &ClipboardItem| i.text().map(|t| t.replace("\r\n", "\n"));
    let pasted = PASTED.with_borrow(Clone::clone);
    let mine = COPIED.with_borrow(Clone::clone);
    match (pasted, mine) {
        (Some(p), Some(m)) if text(&p) == text(&m) => Some(m),
        (Some(p), _) => Some(p),
        (None, m) => m,
    }
}

/// What the page leaves here when this browser can install it.
pub fn installer() -> Option<js_sys::Function> {
    use wasm_bindgen::JsCast;
    js_sys::Reflect::get(&js_sys::global(), &"folioInstall".into()).ok()?.dyn_into().ok()
}

// ------------------------------------------------------------------ a phone's gestures

thread_local! {
    static SHOWN: RefCell<Option<(gpui::AsyncApp, gpui::WindowHandle<crate::app::FolioApp>)>> = const { RefCell::new(None) };
}

/// Folio's window, for what the browser says outside it.
pub fn shown(window: gpui::WindowHandle<crate::app::FolioApp>, cx: &App) {
    SHOWN.set(Some((cx.to_async(), window)));
}

fn tell<R>(f: impl FnOnce(&mut crate::app::FolioApp, &mut gpui::Window, &mut gpui::Context<crate::app::FolioApp>) -> R) -> Option<R> {
    let (mut cx, window) = SHOWN.with_borrow(Clone::clone)?;
    window.update(&mut cx, f).ok()
}

/// Two fingers around `x`, `y`: `by` farther apart (0.1 is a tenth), and moved `dx`, `dy`.
#[wasm_bindgen]
pub fn pinched(x: f32, y: f32, by: f32, dx: f32, dy: f32) {
    tell(|_, window, cx| window.defer(cx, move |window, cx| folio_ui::touch::pinch(point(px(x), px(y)), by, point(px(dx), px(dy)), window, cx)));
}

/// There is a pen.
#[wasm_bindgen]
pub fn pen() {
    folio_ui::touch::saw_pen();
}

/// The browser's «back». `false`: there is nowhere to go back to in Folio.
#[wasm_bindgen]
pub fn back() -> bool {
    tell(|app, window, cx| app.phone_back(window, cx)).unwrap_or(false)
}

// ------------------------------------------------------------------ somebody else's computer

thread_local! {
    static AWAY: Cell<bool> = const { Cell::new(false) };
}

/// Nothing is kept in this browser ([`leave_nothing`]).
pub fn is_away() -> bool {
    AWAY.get()
}

/// This is somebody else's computer: nothing stays in it, and `token`, the session on the server `base`, ends with the tab.
pub fn leave_nothing(base: &str, token: &str) {
    ends(&format!("{base}/auth/logout"), token);
    if AWAY.replace(true) {
        return;
    }
    let asks = Closure::<dyn Fn() -> bool>::new(|| tell(|app, _, cx| app.cloud_would_lose(cx)).unwrap_or(false));
    away(&asks);
    asks.forget();
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = folio_store::web::forget().await {
            folio_log::error("web: the browser's storage could not be emptied", &[("error", folio_log::err(&e))]);
            tell(|app, _, cx| app.toast_error(folio_i18n::tr_static!("cloud-acct-away-failed"), cx));
        }
    });
}

/// The session is over already.
pub fn ended() {
    ends("", "");
}

// ------------------------------------------------------------------ the start

/// `"tab"`: Folio is open in another tab. Anything else: what went wrong, in English, for the console.
#[wasm_bindgen]
pub async fn start() -> Result<(), String> {
    gpui_platform::web_init();
    folio_log::init_console(console);
    if let Err(e) = folio_store::web::start(DATA).await {
        return Err(if e.is::<folio_store::web::Taken>() { "tab".into() } else { format!("{e:#}") });
    }
    // What was left half way through.
    let _ = fs::remove_dir_all(passing());
    fs::create_dir_all(DATA).map_err(|e| e.to_string())?;
    crate::run_app();
    Ok(())
}
