//! The `equation` (LaTeX) and `mermaid` blocks of a page.
//!
//! The source is the block's `text` (as in the old app) and is edited with the page's own editor in
//! code mode, so undo, history, saving and the caret behave as in a code block. The drawing comes
//! from `folio-formula` (RaTeX / mermaid-rs-renderer → SVG → resvg), always off the UI thread and
//! only for rows on screen; results are cached by source, theme colours, size and screen scale.
//!
//! Flow: a row that needs a drawing it does not have pushes a job (thread-local `CACHE`); the page's
//! list calls [`frame`] after laying out rows, which starts the jobs on the background executor
//! (Mermaid typed in the editor waits [`DEBOUNCE`] first) and, when one ends, re-measures the rows
//! of these blocks. Mermaid also has a full-screen view with zoom and panning ([`FullState`]).

use folio_i18n::tr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use web_time::Duration;

use gpui::{
    AnimationExt, AnyElement, App, Bounds, Context, FocusHandle, Hsla, IntoElement, MouseButton, ParentElement, Pixels,
    Point, RenderImage, SharedString, Styled, WeakEntity, Window, canvas, div, img, point, prelude::*, px,
};

use folio_formula::{Lang, Palette, Problem, ProblemKind, Rgba};
use folio_ui::{Icon, IconName};

use crate::blocks::RowCtx;
use crate::heights::{Metrics, Shape};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::theme::Theme;

/// Pause after the last keystroke before a Mermaid preview is redrawn (LaTeX is drawn at once).
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// Bitmaps kept (device pixels × 4 bytes), across pages; the least recently used go first.
const CACHE_BYTES: usize = 160 * 1024 * 1024;
/// Set on the `uid` of drawings asked for by views other than the page's own rows (equations inside
/// columns and template buttons): their jobs are started by that view, which is notified.
const INLINE_BIT: u64 = 1 << 63;
/// Height of the Mermaid block's header strip.
const HEADER_H: f32 = 32.;
/// Vertical padding of an equation in reading mode.
const EQ_PAD: f32 = 10.;
/// Seed of a new block (the old app's for the equation).
pub const EQUATION_SEED: &str = "E = mc^2";
/// The starting diagram of a new Mermaid block (its labels are content, in the current language).
pub fn mermaid_seed() -> String {
    tr!("editor-blocks-mermaid-seed")
}

// ------------------------------------------------------------------------------------------ kinds

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FKind {
    Equation,
    Mermaid,
}

impl FKind {
    pub fn of_name(name: &str) -> Option<FKind> {
        match name {
            "equation" => Some(FKind::Equation),
            "mermaid" => Some(FKind::Mermaid),
            _ => None,
        }
    }

    pub fn of(kind: &Kind) -> Option<FKind> {
        match kind {
            Kind::Other(n) => FKind::of_name(n),
            _ => None,
        }
    }

    fn lang(self) -> Lang {
        match self {
            FKind::Equation => Lang::Tex { display: true },
            FKind::Mermaid => Lang::Mermaid,
        }
    }

    fn label(self) -> &'static str {
        match self {
            FKind::Equation => folio_i18n::tr_static!("editor-formula-equation-label"),
            FKind::Mermaid => folio_i18n::tr_static!("editor-formula-mermaid-label"),
        }
    }
}

/// Is this a kind drawn by this module (edited as source text)?
pub fn is_source_kind(kind: &Kind) -> bool {
    FKind::of(kind).is_some()
}

/// The editor's code mode for these blocks: no highlighting language, lines wrap.
pub fn code_mode(kind: &Kind) -> Option<(String, bool, Option<gpui::ScrollHandle>)> {
    FKind::of(kind).map(|k| (match k { FKind::Equation => "latex", FKind::Mermaid => "mermaid" }.to_string(), true, None))
}

/// A paragraph whose text spells one of these blocks becomes it (typed or pasted):
/// `$$ ` at the start (an empty equation), `$$…$$` or a ```` ```math ```` fence (an equation with
/// that source), ```` ```mermaid ```` followed by a space (an empty diagram) or a whole
/// ```` ```mermaid ```` fence. Returns the kind and the source.
pub fn autoconvert(text: &str, typed_space: bool) -> Option<(FKind, String)> {
    let t = text.trim();
    if typed_space && text.starts_with("$$ ") && !text[3..].contains("$$") {
        return Some((FKind::Equation, text[3..].trim().to_string()));
    }
    if typed_space && (text == "```mermaid " || text == "~~~mermaid ") {
        return Some((FKind::Mermaid, String::new()));
    }
    if t.len() > 4 && t.starts_with("$$") && t.ends_with("$$") {
        let inner = t[2..t.len() - 2].trim();
        if !inner.is_empty() && !inner.contains("$$") {
            return Some((FKind::Equation, inner.to_string()));
        }
    }
    for (fence, kind) in [("```mermaid", FKind::Mermaid), ("~~~mermaid", FKind::Mermaid), ("```math", FKind::Equation), ("~~~math", FKind::Equation)] {
        if let Some(rest) = t.strip_prefix(fence)
            && rest.starts_with(['\n', '\r'])
        {
            let close = &fence[..3];
            if let Some(body) = rest.trim_end().strip_suffix(close) {
                return Some((kind, body.trim_matches(['\n', '\r']).to_string()));
            }
        }
    }
    None
}

impl PageView {
    /// After an edit of paragraph `ix`: turn it into an equation or a diagram when its text says so
    /// (see [`autoconvert`]). One undo step brings the typed text back.
    pub(crate) fn formula_autoconvert(&mut self, ix: usize, typed_space: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(b) = self.doc.blocks.get(ix) else { return false };
        if !matches!(b.kind, Kind::Paragraph) {
            return false;
        }
        let Some((kind, src)) = autoconvert(&b.source, typed_space) else { return false };
        let uid = b.uid;
        let before = crate::history::Caret { uid, sel: b.source.len()..b.source.len() };
        let name = match kind {
            FKind::Equation => "equation",
            FKind::Mermaid => "mermaid",
        };
        let end = src.len();
        self.structural(window, cx, move |doc, now| {
            doc.history.seal();
            doc.convert(ix, Kind::Other(name.into()), false, Some(src), before, crate::history::Caret { uid, sel: end..end }, now)
        })
    }
}

// ------------------------------------------------------------------------------------------ cache

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key {
    lang: Lang,
    src: u64,
    pal: u64,
    em: u32,
    scale: u32,
}

/// A finished drawing: the bitmap and its size in logical pixels.
#[derive(Clone)]
pub struct Drawn {
    pub image: Arc<RenderImage>,
    pub w: f32,
    pub h: f32,
    bytes: usize,
}

#[derive(Clone)]
enum Entry {
    Pending,
    Ready(Drawn),
    Failed(Problem),
}

struct Job {
    key: Key,
    uid: u64,
    src: String,
    em: f32,
    pal: Palette,
    scale: f32,
    delay: Duration,
}

#[derive(Default)]
struct Cache {
    map: HashMap<Key, (Entry, u64)>,
    tick: u64,
    bytes: usize,
    jobs: Vec<Job>,
    /// The newest key each block asked for (a debounced job that is no longer it is dropped).
    wanted: HashMap<u64, Key>,
    /// The last drawing each block showed: kept on screen while a new one is on its way or fails.
    last_good: HashMap<u64, (Key, Drawn)>,
    /// Bitmaps to release from the GPU atlas at the next frame.
    evicted: Vec<Arc<RenderImage>>,
    /// Window scale factor and motion settings, from the last frame.
    scale: f32,
    still: bool,
    motion: Duration,
    /// Whether each block was being edited at its last render, and how many times that changed
    /// (replays the enter/leave animation).
    edit_epoch: HashMap<u64, (bool, usize)>,
    /// Width of the content column, from the last frame of a Mermaid row (fit to width).
    width: f32,
    /// The block whose drawing was just copied as an image, until when its button says so, and
    /// whether the copy worked.
    copied: Option<(u64, web_time::Instant, bool)>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache { scale: 1., motion: Duration::from_millis(160), width: 0., ..Default::default() });
}

fn hash_of<T: Hash>(v: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

pub(crate) fn rgba(c: Hsla) -> Rgba {
    let c: gpui::Rgba = c.into();
    let u = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    Rgba::new(u(c.r), u(c.g), u(c.b), u(c.a))
}

/// The drawing palette of the current theme.
pub fn palette(theme: &Theme) -> Palette {
    let bg = rgba(theme.bg);
    let lum = 0.2126 * bg.r as f32 + 0.7152 * bg.g as f32 + 0.0722 * bg.b as f32;
    Palette {
        text: rgba(theme.text),
        muted: rgba(theme.text_muted),
        accent: rgba(theme.accent),
        background: bg,
        surface: rgba(theme.surface),
        border: rgba(theme.border),
        dark: lum < 128.,
    }
}

/// Font size of a display equation: KaTeX's 1.21 em of the body text.
fn em_for(theme: &Theme) -> f32 {
    f32::from(theme.body_size) * 1.21
}

fn quantize(v: f32) -> u32 {
    (v * 100.).round() as u32
}

fn key_for(kind: FKind, src: &str, pal: &Palette, em: f32, scale: f32) -> Key {
    Key { lang: kind.lang(), src: hash_of(&src), pal: hash_of(pal), em: quantize(em), scale: quantize(scale) }
}

impl Cache {
    fn touch(&mut self, key: &Key) -> Option<Entry> {
        self.tick += 1;
        let t = self.tick;
        self.map.get_mut(key).map(|e| {
            e.1 = t;
            e.0.clone()
        })
    }

    /// The entry for `key`, asking for it when missing.
    #[allow(clippy::too_many_arguments)]
    fn lookup(&mut self, key: Key, uid: u64, kind: FKind, src: &str, em: f32, pal: &Palette, scale: f32, delay: Duration) -> Entry {
        if uid != 0 {
            self.wanted.insert(uid, key);
        }
        if let Some(e) = self.touch(&key) {
            return e;
        }
        self.map.insert(key, (Entry::Pending, self.tick));
        self.jobs.push(Job { key, uid, src: src.to_string(), em, pal: pal.clone(), scale, delay: if kind == FKind::Mermaid { delay } else { Duration::ZERO } });
        Entry::Pending
    }

    fn insert(&mut self, key: Key, entry: Entry) {
        if let Entry::Ready(d) = &entry {
            self.bytes += d.bytes;
        }
        self.tick += 1;
        if let Some((Entry::Ready(old), _)) = self.map.insert(key, (entry, self.tick)) {
            self.bytes -= old.bytes;
            self.evicted.push(old.image);
        }
        self.evict();
    }

    fn evict(&mut self) {
        while self.bytes > CACHE_BYTES {
            let in_use: std::collections::HashSet<Key> = self.last_good.values().map(|(k, _)| *k).collect();
            let victim = self
                .map
                .iter()
                .filter(|(k, (e, _))| matches!(e, Entry::Ready(_)) && !in_use.contains(k))
                .min_by_key(|(_, (_, t))| *t)
                .map(|(k, _)| *k);
            let Some(k) = victim else { break };
            if let Some((Entry::Ready(d), _)) = self.map.remove(&k) {
                self.bytes -= d.bytes;
                self.evicted.push(d.image);
            }
        }
        // Errors and pending marks are small; keep their number bounded too.
        if self.map.len() > 4_000 {
            let mut old: Vec<(Key, u64)> = self.map.iter().filter(|(_, (e, _))| !matches!(e, Entry::Ready(_) | Entry::Pending)).map(|(k, (_, t))| (*k, *t)).collect();
            old.sort_by_key(|x| x.1);
            for (k, _) in old.into_iter().take(1_000) {
                self.map.remove(&k);
            }
        }
    }
}

/// The bitmap for gpui (straight BGRA). On a dark page the thin strokes of light glyphs read
/// fainter than gpui's own text, which boosts their contrast: the partly covered pixels get the
/// same kind of lift (coverage^0.8).
pub(crate) fn to_render_image(bmp: &folio_formula::Bitmap, dark: bool) -> Option<Arc<RenderImage>> {
    let mut px = bmp.to_bgra();
    if dark {
        let lift: [u8; 256] = std::array::from_fn(|a| ((a as f32 / 255.).powf(0.8) * 255.).round() as u8);
        for p in px.chunks_exact_mut(4) {
            p[3] = lift[p[3] as usize];
        }
    }
    let buf = image::RgbaImage::from_raw(bmp.width, bmp.height, px)?;
    let frame = image::Frame::new(buf);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

/// Called by the page's list after laying out its rows: notes the window's scale, releases evicted
/// bitmaps and starts the drawings rows asked for.
pub fn frame(page: &WeakEntity<PageView>, window: &mut Window, cx: &mut App) {
    let t = folio_ui::tokens(cx);
    let (still, motion) = (t.reduce_motion, t.motion_base);
    let (jobs, evicted) = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.scale = window.scale_factor();
        c.still = still;
        c.motion = motion;
        let (inline, jobs): (Vec<Job>, Vec<Job>) = std::mem::take(&mut c.jobs).into_iter().partition(|j| j.uid & INLINE_BIT != 0);
        c.jobs = inline;
        (jobs, std::mem::take(&mut c.evicted))
    });
    for img in evicted {
        let _ = window.drop_image(img);
    }
    for job in jobs {
        let page = page.clone();
        start(job, move |cx| {
            let _ = page.update(cx, |p, cx| {
                p.remeasure_formula_rows();
                cx.notify();
            });
        }, cx);
    }
}

/// The window's scale factor, before rows are laid out (drawings are asked for at this scale).
pub fn note_scale(scale: f32) {
    CACHE.with(|c| c.borrow_mut().scale = scale);
}

/// Is there drawing work queued (so the page's list should call [`frame`])?
pub fn has_work() -> bool {
    CACHE.with(|c| {
        let c = c.borrow();
        c.jobs.iter().any(|j| j.uid & INLINE_BIT == 0) || !c.evicted.is_empty()
    })
}

fn start(job: Job, notify: impl Fn(&mut App) + 'static, cx: &mut App) {
    let bg = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        if !job.delay.is_zero() {
            bg.timer(job.delay).await;
            let still_wanted = CACHE.with(|c| c.borrow().wanted.get(&job.uid) == Some(&job.key));
            if !still_wanted {
                CACHE.with(|c| {
                    let mut c = c.borrow_mut();
                    if matches!(c.map.get(&job.key), Some((Entry::Pending, _))) {
                        c.map.remove(&job.key);
                    }
                });
                return;
            }
        }
        let (key, uid) = (job.key, job.uid);
        let lang = job.key.lang;
        let started = web_time::Instant::now();
        let result = bg
            .spawn(async move {
                let dark = job.pal.dark;
                folio_formula::render(lang, &job.src, job.em, &job.pal, Some(job.scale)).and_then(|(r, b)| {
                    let b = b.ok_or_else(|| Problem::new(ProblemKind::Crashed, tr!("editor-blocks-no-image")))?;
                    let image = to_render_image(&b, dark).ok_or_else(|| Problem::new(ProblemKind::Crashed, tr!("editor-blocks-no-image")))?;
                    // Logical size: the SVG size (the bitmap may have been drawn at a lower scale).
                    Ok(Drawn { image, w: r.width, h: r.height, bytes: (b.width * b.height * 4) as usize })
                })
            })
            .await;
        stats::drawn(started.elapsed());
        let entry = match result {
            Ok(d) => Entry::Ready(d),
            Err(p) => Entry::Failed(p),
        };
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if let Entry::Ready(d) = &entry
                && c.wanted.get(&uid) == Some(&key)
            {
                c.last_good.insert(uid, (key, d.clone()));
            }
            c.insert(key, entry);
        });
        let _ = cx.update(|cx| notify(cx));
    })
    .detach();
}

impl PageView {
    /// New heights for the rows of equation and Mermaid blocks on screen (a drawing arrived).
    pub(crate) fn remeasure_formula_rows(&mut self) {
        for i in self.visible.clone() {
            if is_source_kind(&self.doc.blocks[i].kind) {
                self.remeasure_block(i);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------ height

/// Height model of the row (`gap2`: the block gap twice): the drawing's size when it is known.
pub fn shape(b: &DocBlock, m: &Metrics, gap2: f32) -> Shape {
    let Some(kind) = FKind::of(&b.kind) else { return Shape::Fixed(gap2) };
    let known = CACHE.with(|c| c.borrow().last_good.get(&b.uid).map(|(_, d)| (d.w, d.h)));
    let lines = b.source.lines().count().max(1) as f32;
    match kind {
        FKind::Equation => {
            let h = known.map(|k| k.1).unwrap_or(m.body_size * 2.4 * lines.min(6.));
            Shape::Fixed(gap2 + 8. + 2. * EQ_PAD + h)
        }
        FKind::Mermaid => {
            let h = known.map(|(w, h)| {
                let avail = CACHE.with(|c| c.borrow().width).max(200.);
                if w > avail { h * avail / w } else { h }
            });
            Shape::Fixed(gap2 + 8. + HEADER_H + 24. + h.unwrap_or(260.))
        }
    }
}

// ------------------------------------------------------------------------------------------ rows

/// The source line `line` (1-based) and a caret under column `col`, for pointing at an error.
pub fn error_pointer(src: &str, line: u32, col: u32) -> Option<(String, String)> {
    let text = src.lines().nth(line.saturating_sub(1) as usize)?;
    let shown: String = text.chars().take(160).collect();
    let pad: String = shown.chars().take(col.saturating_sub(1) as usize).map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    Some((shown, format!("{pad}^")))
}

/// Lines to show under an error: the source (at most [`SHOWN_LINES`] lines, around the faulty
/// one) with a caret line under the line and column of the error.
fn source_with_caret(src: &str, at: Option<(u32, u32)>) -> Vec<(String, bool)> {
    const SHOWN_LINES: usize = 12;
    let lines: Vec<&str> = src.lines().collect();
    let bad = at.map(|(l, _)| (l.max(1) as usize - 1).min(lines.len().saturating_sub(1)));
    let first = bad.map(|b| b.saturating_sub(SHOWN_LINES / 2)).unwrap_or(0).min(lines.len().saturating_sub(SHOWN_LINES));
    let mut out = Vec::new();
    if first > 0 {
        out.push(("…".to_string(), false));
    }
    for (i, l) in lines.iter().enumerate().skip(first).take(SHOWN_LINES) {
        out.push((l.chars().take(160).collect(), false));
        if Some(i) == bad
            && let Some((_, caret)) = at.and_then(|(line, col)| error_pointer(src, line, col))
        {
            out.push((caret, true));
        }
    }
    if first + SHOWN_LINES < lines.len() {
        out.push(("…".to_string(), false));
    }
    out
}

struct View<'a> {
    kind: FKind,
    block: &'a DocBlock,
    rc: &'a RowCtx<'a>,
    theme: &'a Theme,
    /// What to show: the current source's drawing, else the last good one.
    drawn: Option<Drawn>,
    /// The current source could not be drawn.
    problem: Option<Problem>,
    pending: bool,
    still: bool,
    motion: Duration,
}

/// The block as a row of the page (`editor`: the page's editor while the block is being edited).
pub fn render(name: &str, block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, editor: Option<AnyElement>) -> AnyElement {
    let Some(kind) = FKind::of_name(name) else { return div().into_any_element() };
    let _row = stats::Row::start();
    let pal = palette(theme);
    let em = em_for(theme);
    let editing = editor.is_some();
    let (drawn, problem, pending, still, motion, epoch) = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let scale = c.scale.max(1.);
        let src = folio_formula::clean_source(kind.lang(), &block.source).to_string();
        let key = key_for(kind, &src, &pal, em, scale);
        let delay = if editing { DEBOUNCE } else { Duration::ZERO };
        let entry = c.lookup(key, block.uid, kind, &src, em, &pal, scale, delay);
        let (still, motion) = (c.still, c.motion);
        let ep = c.edit_epoch.entry(block.uid).or_insert((editing, 0));
        if ep.0 != editing {
            *ep = (editing, ep.1 + 1);
        }
        let epoch = ep.1;
        let last = c.last_good.get(&block.uid).filter(|(k, _)| k.pal == key.pal && k.em == key.em).map(|(_, d)| d.clone());
        match entry {
            Entry::Ready(d) => {
                c.last_good.insert(block.uid, (key, d.clone()));
                (Some(d), None, false, still, motion, epoch)
            }
            Entry::Failed(p) => (last, Some(p), false, still, motion, epoch),
            Entry::Pending => (last, None, true, still, motion, epoch),
        }
    });
    let v = View { kind, block, rc, theme, drawn, problem, pending, still, motion };
    match (kind, editor) {
        (_, Some(ed)) => editing_view(&v, ed, epoch),
        (FKind::Equation, None) => equation_view(&v, epoch),
        (FKind::Mermaid, None) => mermaid_view(&v, epoch),
    }
}

/// `FOLIO_FORMULA_STATS=1` (debug builds): every two seconds of activity, on stderr, the frame
/// intervals while rows with equations or diagrams were being laid out, the time spent building
/// those rows on the UI thread and the drawings made in the background (queue wait included).
mod stats {
    use std::cell::RefCell;
    use std::sync::OnceLock;
    use web_time::{Duration, Instant};

    fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        cfg!(debug_assertions) && *ON.get_or_init(|| std::env::var_os("FOLIO_FORMULA_STATS").is_some())
    }

    #[derive(Default)]
    struct S {
        since: Option<Instant>,
        last_row: Option<Instant>,
        frame_start: Option<Instant>,
        gaps: Vec<Duration>,
        rows: u32,
        ui: Duration,
        drawn: Vec<Duration>,
    }

    thread_local! {
        static S: RefCell<S> = RefCell::new(S::default());
    }

    /// Times one row; a row more than 4 ms after the previous one starts a new frame.
    pub struct Row(Option<Instant>);

    impl Row {
        pub fn start() -> Row {
            if !on() {
                return Row(None);
            }
            let now = Instant::now();
            S.with(|s| {
                let mut s = s.borrow_mut();
                if s.last_row.is_none_or(|l| now - l > Duration::from_millis(4)) {
                    if let Some(f) = s.frame_start {
                        let gap = now - f;
                        // Longer pauses are idle time, not slow frames.
                        if gap < Duration::from_millis(250) {
                            s.gaps.push(gap);
                        }
                    }
                    s.frame_start = Some(now);
                }
                s.since.get_or_insert(now);
            });
            Row(Some(now))
        }
    }

    impl Drop for Row {
        fn drop(&mut self) {
            let Some(t) = self.0 else { return };
            let now = Instant::now();
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.rows += 1;
                s.ui += now - t;
                s.last_row = Some(now);
            });
            report(now);
        }
    }

    pub fn drawn(d: Duration) {
        if on() {
            S.with(|s| s.borrow_mut().drawn.push(d));
        }
    }

    fn pct(v: &mut [Duration], p: f32) -> f32 {
        if v.is_empty() {
            return 0.;
        }
        v.sort();
        v[((v.len() - 1) as f32 * p).round() as usize].as_secs_f32() * 1000.
    }

    fn report(now: Instant) {
        S.with(|s| {
            let mut s = s.borrow_mut();
            if s.since.is_none_or(|t| now - t < Duration::from_secs(2)) {
                return;
            }
            let mut gaps = std::mem::take(&mut s.gaps);
            let mut drawn = std::mem::take(&mut s.drawn);
            eprintln!(
                "[folio] formula stats: {} frames, interval p50 {:.1} ms p95 {:.1} ms max {:.1} ms; {} rows built in {:.1} ms (avg {:.3} ms); {} drawn, p50 {:.1} ms p95 {:.1} ms",
                gaps.len(),
                pct(&mut gaps, 0.5),
                pct(&mut gaps, 0.95),
                pct(&mut gaps, 1.),
                s.rows,
                s.ui.as_secs_f32() * 1000.,
                if s.rows > 0 { s.ui.as_secs_f32() * 1000. / s.rows as f32 } else { 0. },
                drawn.len(),
                pct(&mut drawn, 0.5),
                pct(&mut drawn, 0.95),
            );
            *s = S { last_row: s.last_row, frame_start: s.frame_start, since: Some(now), ..S::default() };
        });
    }
}

fn start_edit_handler(rc: &RowCtx<'_>, uid: u64) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let page = rc.page.clone();
    move |_, window, cx| {
        cx.stop_propagation();
        page.update(cx, |p, cx| p.start_editing_from_click(uid, None, window, cx)).ok();
    }
}

fn picture(d: &Drawn, max_w: Option<f32>) -> gpui::Div {
    let (w, h) = match max_w {
        Some(m) if d.w > m && m > 0. => (m, d.h * m / d.w),
        _ => (d.w, d.h),
    };
    div().flex_none().w(px(w)).h(px(h)).child(img(d.image.clone()).size_full())
}

/// The source in monospace with what is wrong under it (unsupported or invalid sources).
/// `whole`: the whole source (the block is not being edited); else only the faulty line, as the
/// editor above already shows the source.
fn source_with_problem(v: &View<'_>, p: &Problem, whole: bool) -> AnyElement {
    problem_block(v.kind, &v.block.source, v.theme, p, whole)
}

fn problem_block(kind: FKind, raw: &str, t: &Theme, p: &Problem, whole: bool) -> AnyElement {
    let src = folio_formula::clean_source(kind.lang(), raw);
    let mut col = div().flex().flex_col().gap(px(6.)).w_full();
    col = col.child(
        div()
            .flex()
            .items_start()
            .gap(px(6.))
            .text_size(t.small_size)
            .text_color(t.error)
            .child(Icon::new(IconName::TriangleAlert).size(t.icon_size * 0.85).color(t.error))
            .child(div().flex_1().min_w_0().child(SharedString::from(p.summary()))),
    );
    let mut code = div().font_family(t.mono.clone()).text_size(t.code_size).line_height(t.code_size * 1.4).text_color(t.text_muted);
    let lines = if whole {
        source_with_caret(src, p.line_col)
    } else {
        p.line_col.and_then(|(l, c)| error_pointer(src, l, c)).map(|(line, caret)| vec![(line, false), (caret, true)]).unwrap_or_default()
    };
    for (text, caret) in lines {
        code = code.child(if caret { div().text_color(t.error).child(SharedString::from(text)) } else { div().child(SharedString::from(text)) });
    }
    col.child(code).into_any_element()
}

fn equation_view(v: &View<'_>, epoch: usize) -> AnyElement {
    let t = v.theme;
    let (uid, ix) = (v.block.uid, v.rc.block_ix);
    let mut frame = div()
        .id(("equation", ix))
        .w_full()
        .my(px(4.))
        .py(px(EQ_PAD))
        .px(px(12.))
        .flex()
        .justify_center()
        .overflow_hidden()
        .rounded(t.radius)
        .cursor_pointer()
        .hover(|s| s.bg(t.surface))
        .on_mouse_down(MouseButton::Left, start_edit_handler(v.rc, uid));
    match (&v.drawn, &v.problem) {
        (_, Some(p)) if !matches!(p.kind, ProblemKind::Empty) || v.drawn.is_none() => {
            frame = frame.justify_start().bg(t.code_bg).border_1().border_color(t.border).child(if p.kind == ProblemKind::Empty {
                div().text_size(t.small_size).text_color(t.text_faint).child(tr!("editor-formula-equation-empty")).into_any_element()
            } else {
                source_with_problem(v, p, true)
            });
        }
        (Some(d), _) => {
            frame = frame.child(appear(picture(d, None), ("eq-in", uid as usize), epoch, v));
        }
        (None, _) => {
            // First frame of a new source: the drawing takes milliseconds; keep the room it needs.
            frame = frame.child(div().h(px(em_for(t) * 1.6)).text_size(t.small_size).text_color(t.text_faint).child(if v.pending { tr!("editor-formula-drawing") } else { String::new() }));
        }
    }
    frame.into_any_element()
}

/// Fade the drawing in when the block leaves edit mode (replayed by `epoch`).
fn appear(el: gpui::Div, id: (&'static str, usize), epoch: usize, v: &View<'_>) -> AnyElement {
    if epoch == 0 {
        return el.into_any_element();
    }
    let still = v.still;
    let d = if still { Duration::from_millis(90) } else { v.motion };
    el.with_animation(gpui::ElementId::NamedInteger(id.0.into(), ((id.1 as u64) << 16) ^ epoch as u64), gpui::Animation::new(d).with_easing(gpui::ease_out_quint()), move |e, p| e.opacity(0.35 + 0.65 * p))
        .into_any_element()
}

fn header_button(id: (&'static str, usize), icon: IconName, tip: &'static str, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(24.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(theme.radius_small)
        .cursor_pointer()
        .text_size(theme.small_size)
        .text_color(theme.text_muted)
        .hover(|s| s.bg(theme.divider).text_color(theme.text))
        .child(Icon::new(icon).size(theme.icon_size * if theme.phone { 1. } else { 0.85 }).color(theme.text_faint))
        .children((!theme.phone).then_some(tip))
}

fn mermaid_header(v: &View<'_>, editing: bool) -> gpui::Div {
    let t = v.theme;
    let (uid, ix) = (v.block.uid, v.rc.block_ix);
    let page = v.rc.page.clone();
    let page2 = v.rc.page.clone();
    let page3 = v.rc.page.clone();
    let mut row = div()
        .h(px(HEADER_H))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(4.))
        .border_b_1()
        .border_color(t.border)
        .child(Icon::new(IconName::GitBranch).size(t.icon_size * 0.85).color(t.accent))
        .child(div().flex_1().min_w_0().truncate().text_size(t.small_size).text_color(t.text_muted).child(v.kind.label()));
    if v.pending && editing {
        row = row.child(div().text_size(t.small_size).text_color(t.text_faint).child(tr!("editor-formula-updating")));
    }
    if !editing {
        row = row.child(header_button(("mm-edit", ix), IconName::Pencil, folio_i18n::tr_static!("editor-formula-edit"), t).on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            page.update(cx, |p, cx| p.start_editing_from_click(uid, None, window, cx)).ok();
        }));
    }
    row.child(header_button(("mm-copy", ix), copy_icon(uid), copy_label(uid), t).on_mouse_down(MouseButton::Left, move |_, window, cx| {
        cx.stop_propagation();
        window.prevent_default();
        page2.update(cx, |p, cx| p.copy_formula_image(uid, cx)).ok();
    }))
    .child(header_button(("mm-full", ix), IconName::Maximize2, folio_i18n::tr_static!("editor-formula-fullscreen"), t).on_mouse_down(MouseButton::Left, move |_, window, cx| {
        cx.stop_propagation();
        page3.update(cx, |p, cx| p.open_diagram_full(uid, window, cx)).ok();
    }))
}

/// Records the width of the content column (Mermaid diagrams fit to it).
fn width_probe() -> AnyElement {
    canvas(
        |b, _, _| {
            let w = f32::from(b.size.width);
            CACHE.with(|c| {
                let mut c = c.borrow_mut();
                if (c.width - w).abs() > 0.5 {
                    c.width = w;
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

fn mermaid_view(v: &View<'_>, epoch: usize) -> AnyElement {
    let t = v.theme;
    let (uid, ix) = (v.block.uid, v.rc.block_ix);
    let avail = CACHE.with(|c| c.borrow().width) - 24.;
    let mut body = div().relative().w_full().px(px(12.)).py(px(12.)).flex().justify_center().overflow_hidden().child(width_probe());
    body = match (&v.drawn, &v.problem) {
        (_, Some(p)) if v.drawn.is_none() || p.kind != ProblemKind::Empty => body.justify_start().child(source_with_problem(v, p, true)),
        (Some(d), _) => body.child(appear(picture(d, Some(avail.max(80.))), ("mm-in", uid as usize), epoch, v)),
        (None, _) => body.h(px(200.)).items_center().text_size(t.small_size).text_color(t.text_faint).child(tr!("editor-formula-drawing-diagram")),
    };
    let page = v.rc.page.clone();
    div()
        .id(("mermaid", ix))
        .w_full()
        .my(px(4.))
        .rounded(t.radius)
        .border_1()
        .border_color(t.border)
        .overflow_hidden()
        .child(mermaid_header(v, false))
        .child(
            div()
                .id(("mermaid-body", ix))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, start_edit_handler(v.rc, uid))
                .on_click(move |ev, window, cx| {
                    // A double click opens the diagram full screen.
                    if ev.click_count() >= 2 {
                        page.update(cx, |p, cx| p.open_diagram_full(uid, window, cx)).ok();
                    }
                })
                .child(body),
        )
        .into_any_element()
}

/// Editing: the source in the page's editor and the live preview (or what is wrong) under it.
fn editing_view(v: &View<'_>, editor: AnyElement, epoch: usize) -> AnyElement {
    let t = v.theme;
    let (uid, ix) = (v.block.uid, v.rc.block_ix);
    let avail = CACHE.with(|c| c.borrow().width) - 24.;
    let preview = {
        let mut p = div()
            .relative()
            .w_full()
            .px(px(12.))
            .py(px(10.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(t.border)
            .bg(t.bg)
            .child(width_probe())
            // Pressing on the preview keeps the editor focused (it does not end the edit).
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            });
        if let Some(d) = &v.drawn {
            let stale = v.problem.is_some();
            let pic = picture(d, Some(avail.max(80.))).when(stale, |e| e.opacity(0.35));
            p = p.child(fade_swap(pic, d, v));
        }
        match &v.problem {
            Some(prob) => p = p.child(div().w_full().child(source_problem_line(v, prob))),
            None if v.drawn.is_none() => p = p.child(div().h(px(28.)).text_size(t.small_size).text_color(t.text_faint).child(tr!("editor-formula-drawing"))),
            None => {}
        }
        p
    };
    let hint = match v.kind {
        FKind::Equation => folio_i18n::tr_static!("editor-formula-hint-latex"),
        FKind::Mermaid => folio_i18n::tr_static!("editor-formula-hint-mermaid"),
    };
    let header = match v.kind {
        FKind::Mermaid => mermaid_header(v, true),
        FKind::Equation => div()
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().text_size(t.small_size).text_color(t.accent).child("∑"))
            .child(div().flex_1().text_size(t.small_size).text_color(t.text_muted).child(v.kind.label()))
            .child(div().text_size(t.small_size).text_color(t.text_faint).child(hint)),
    };
    let card = div()
        .id(("formula-edit", ix))
        .w_full()
        .my(px(4.))
        .rounded(t.radius)
        .bg(t.code_bg)
        .border_1()
        .border_color(t.accent)
        .overflow_hidden()
        .child(header)
        .child(div().px(px(12.)).py(px(8.)).font_family(t.mono.clone()).text_size(t.code_size).line_height(t.code_size * 1.5).child(editor))
        .child(preview);
    if epoch == 0 {
        return card.into_any_element();
    }
    // Entering edit mode: the card settles in (fade and a short rise); reduced motion: fade only.
    let still = v.still;
    let d = if still { Duration::from_millis(90) } else { v.motion };
    card.with_animation(gpui::ElementId::NamedInteger("fm-edit".into(), ((uid as u64) << 16) ^ epoch as u64), gpui::Animation::new(d).with_easing(gpui::ease_out_quint()), move |e, p| {
        let e = e.opacity(0.4 + 0.6 * p);
        if still { e } else { e.mt(px(4. + 4. * (1. - p))) }
    })
    .into_any_element()
}

/// The preview fades in each time a new drawing replaces the previous one.
fn fade_swap(el: gpui::Div, d: &Drawn, v: &View<'_>) -> AnyElement {
    let d_ms = if v.still { Duration::from_millis(90) } else { v.motion };
    el.with_animation(gpui::ElementId::NamedInteger("fm-preview".into(), d.image.id.0 as u64), gpui::Animation::new(d_ms).with_easing(gpui::ease_out_quint()), |e, p| e.opacity(0.5 + 0.5 * p))
        .into_any_element()
}

fn source_problem_line(v: &View<'_>, p: &Problem) -> AnyElement {
    if p.kind == ProblemKind::Empty {
        return div().text_size(v.theme.small_size).text_color(v.theme.text_faint).child(SharedString::from(p.message.clone())).into_any_element();
    }
    source_with_problem(v, p, false)
}

// ------------------------------------------------------------------------------------------ copy

impl PageView {
    /// Copy block `uid`'s drawing as a PNG (light colours on white, ready to paste anywhere).
    pub(crate) fn copy_formula_image(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let b = &self.doc.blocks[ix];
        let Some(kind) = FKind::of(&b.kind) else { return };
        let src = folio_formula::clean_source(kind.lang(), &b.source).to_string();
        let theme = cx.global::<Theme>();
        let em = em_for(&theme);
        let task = cx.background_spawn(async move {
            let pal = Palette::light_default();
            let (_, bmp) = folio_formula::render(kind.lang(), &src, em, &pal, Some(2.))?;
            let bmp = bmp.ok_or_else(|| Problem::new(ProblemKind::Crashed, tr!("editor-blocks-no-image")))?;
            Ok::<_, Problem>(bmp.flatten(pal.background))
        });
        cx.spawn(async move |this, cx| {
            let ok = match task.await {
                Ok(bmp) => cx.update(|cx| put_image_on_clipboard(bmp, cx)),
                Err(p) => {
                    crate::diag::warn("clipboard: could not copy the drawing (equation or diagram)", &[("error", crate::diag::text(&p.message))]);
                    false
                }
            };
            let until = web_time::Instant::now() + COPIED_FOR;
            CACHE.with(|c| c.borrow_mut().copied = Some((uid, until, ok)));
            this.update(cx, |_, cx| cx.notify()).ok();
            cx.background_executor().timer(COPIED_FOR + Duration::from_millis(50)).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }
}

/// An equation or a diagram in a version of the page (history): its name and its source, which is
/// what changes between versions.
pub fn history_row(block: &DocBlock, theme: &Theme, struck: bool) -> AnyElement {
    let Some(kind) = FKind::of(&block.kind) else { return div().into_any_element() };
    let icon = match kind {
        FKind::Equation => div().text_color(theme.accent).child("∑").into_any_element(),
        FKind::Mermaid => Icon::new(IconName::GitBranch).size(theme.icon_size * 0.85).color(theme.accent).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(14.))
        .py(px(10.))
        .rounded(theme.radius)
        .bg(theme.code_bg)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(theme.small_size)
                .text_color(theme.text_muted)
                .child(icon)
                .child(kind.label()),
        )
        .child(
            div()
                .font_family(theme.mono.clone())
                .text_size(theme.code_size)
                .text_color(if struck { theme.text_faint } else { theme.text })
                .child(SharedString::from(block.source.to_string())),
        )
        .into_any_element()
}

/// How long «Copiar imagen» says «Imagen copiada» (or that it failed).
const COPIED_FOR: Duration = Duration::from_secs(2);

fn copy_state(uid: u64) -> Option<bool> {
    CACHE.with(|c| match c.borrow().copied {
        Some((u, until, ok)) if u == uid && web_time::Instant::now() < until => Some(ok),
        _ => None,
    })
}

fn copy_label(uid: u64) -> &'static str {
    match copy_state(uid) {
        Some(true) => folio_i18n::tr_static!("editor-formula-image-copied"),
        Some(false) => folio_i18n::tr_static!("editor-formula-copy-failed"),
        None => folio_i18n::tr_static!("editor-formula-copy-image"),
    }
}

fn copy_icon(uid: u64) -> IconName {
    match copy_state(uid) {
        Some(true) => IconName::Check,
        Some(false) => IconName::TriangleAlert,
        None => IconName::Copy,
    }
}

/// Put a PNG on the system clipboard. gpui 0.3.0 does it on Windows and macOS; on Linux it only
/// writes text (X11 and Wayland), so the image goes through arboard, kept alive so that it keeps
/// serving the selection until something else takes it.
#[cfg(not(target_os = "linux"))]
fn put_image_on_clipboard(bmp: folio_formula::Bitmap, cx: &mut App) -> bool {
    let Some(png) = bmp.to_png() else { return false };
    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::Png, png)));
    true
}

#[cfg(target_os = "linux")]
fn put_image_on_clipboard(bmp: folio_formula::Bitmap, _cx: &mut App) -> bool {
    use std::sync::Mutex;
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let data = arboard::ImageData { width: bmp.width as usize, height: bmp.height as usize, bytes: std::borrow::Cow::Owned(bmp.rgba) };
    let mut guard = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        match arboard::Clipboard::new() {
            Ok(c) => *guard = Some(c),
            Err(e) => {
                crate::diag::warn("clipboard: the system does not allow the image clipboard", &[("error", crate::diag::err(&e))]);
                return false;
            }
        }
    }
    match guard.as_mut().map(|c| c.set_image(data)) {
        Some(Ok(())) => true,
        Some(Err(e)) => {
            crate::diag::warn("clipboard: could not copy the image", &[("error", crate::diag::err(&e))]);
            false
        }
        None => false,
    }
}

// ------------------------------------------------------------------------------------------ full screen

/// The Mermaid diagram shown over the whole page area, with zoom and panning.
pub struct Full {
    uid: u64,
    /// Device-independent zoom (1 = the diagram's natural size); `None` until fitted to the area.
    zoom: Option<f32>,
    pan: Point<Pixels>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    focus: FocusHandle,
    area: Rc<std::cell::Cell<Bounds<Pixels>>>,
}

pub struct FullState {
    pub open: Option<Full>,
    pub presence: folio_ui::motion::Presence,
}

impl FullState {
    pub fn new() -> Self {
        FullState { open: None, presence: folio_ui::motion::Presence::new(false) }
    }
}

impl Default for FullState {
    fn default() -> Self {
        Self::new()
    }
}

const ZOOM_MIN: f32 = 0.1;
const ZOOM_MAX: f32 = 8.;

/// Zoom after `steps` wheel/key steps from `z` (each step ×1.2), within the limits.
pub fn zoom_step(z: f32, steps: f32) -> f32 {
    (z * 1.2f32.powf(steps)).clamp(ZOOM_MIN, ZOOM_MAX)
}

/// The zoom that fits a `w`×`h` drawing in `area` with a margin (never above 1: no blurry upscale
/// by default).
pub fn fit_zoom(w: f32, h: f32, area_w: f32, area_h: f32) -> f32 {
    if w <= 0. || h <= 0. || area_w <= 0. || area_h <= 0. {
        return 1.;
    }
    ((area_w - 64.) / w).min((area_h - 64.) / h).clamp(ZOOM_MIN, 1.)
}

/// Bitmap scale for a zoom (stepped so zooming does not redraw at every wheel notch).
fn zoom_bucket(z: f32) -> f32 {
    let steps = (z.max(0.25).ln() / 1.5f32.ln()).ceil();
    1.5f32.powf(steps).clamp(0.25, 6.)
}

impl PageView {
    pub(crate) fn open_diagram_full(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing == Some(uid) {
            self.end_editing(Some(window), cx);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.ext.fm.open = Some(Full { uid, zoom: None, pan: point(px(0.), px(0.)), drag: None, focus, area: Default::default() });
        let hold = folio_ui::tokens(cx).motion_base;
        self.ext.fm.presence.set(true, hold, cx);
        cx.notify();
    }

    pub(crate) fn close_diagram_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hold = folio_ui::tokens(cx).motion_base;
        self.ext.fm.presence.set(false, hold, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn full_zoom(&mut self, steps: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(f) = self.ext.fm.open.as_mut() else { return };
        let old = f.zoom.unwrap_or(1.);
        let new = zoom_step(old, steps);
        // Keep the point under the cursor where it is.
        if let Some(at) = at {
            let area = f.area.get();
            let c = area.center();
            let k = new / old;
            let rel = point(at.x - c.x - f.pan.x, at.y - c.y - f.pan.y);
            f.pan = point(f.pan.x - rel.x * (k - 1.), f.pan.y - rel.y * (k - 1.));
        }
        f.zoom = Some(new);
        cx.notify();
    }

    fn full_fit(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.ext.fm.open.as_mut() {
            f.zoom = None;
            f.pan = point(px(0.), px(0.));
        }
        cx.notify();
    }

    /// The full-screen layer (empty when closed).
    pub(crate) fn render_formula_full(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(uid) = self.ext.fm.open.as_ref().map(|f| f.uid) else { return Vec::new() };
        if !self.ext.fm.presence.mounted() {
            self.ext.fm.open = None;
            return Vec::new();
        }
        let Some(ix) = self.doc.index_of(uid) else {
            self.ext.fm.open = None;
            return Vec::new();
        };
        let theme = cx.global::<Theme>();
        let t = folio_ui::tokens(cx).clone();
        let b = &self.doc.blocks[ix];
        let Some(kind) = FKind::of(&b.kind) else { return Vec::new() };
        let pal = palette(&theme);
        let em = em_for(&theme);
        let src = folio_formula::clean_source(kind.lang(), &b.source).to_string();
        let f = self.ext.fm.open.as_mut().unwrap();
        let area = f.area.get();
        // The drawing at the screen's scale (shared with the block), and a sharper one for the zoom.
        let (base, sharp, problem) = CACHE.with(|c| {
            let mut c = c.borrow_mut();
            let s = c.scale.max(1.);
            let base = match c.lookup(key_for(kind, &src, &pal, em, s), 0, kind, &src, em, &pal, s, Duration::ZERO) {
                Entry::Ready(d) => Ok(Some(d)),
                Entry::Failed(p) => Err(p),
                Entry::Pending => Ok(None),
            };
            let z = f.zoom.unwrap_or(1.);
            let sharp = if z > 1.05 {
                let s2 = s * zoom_bucket(z);
                match c.lookup(key_for(kind, &src, &pal, em, s2), 0, kind, &src, em, &pal, s2, Duration::ZERO) {
                    Entry::Ready(d) => Some(d),
                    _ => None,
                }
            } else {
                None
            };
            match base {
                Ok(d) => (d, sharp, None),
                Err(p) => (None, None, Some(p)),
            }
        });
        let shown = sharp.or(base.clone());
        if f.zoom.is_none()
            && let Some(d) = &shown
            && area.size.width > px(0.)
        {
            f.zoom = Some(fit_zoom(d.w, d.h, f32::from(area.size.width), f32::from(area.size.height)));
        }
        let zoom = f.zoom.unwrap_or(1.);
        let pan = f.pan;
        let focus = f.focus.clone();
        let cell = f.area.clone();
        let opening = self.ext.fm.presence.is_open();
        let epoch = self.ext.fm.presence.epoch();

        let probe = canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full();
        let mut stage = div()
            .id("fm-full-stage")
            .relative()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .cursor_grab()
            .child(probe)
            .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, _, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                if dy.abs() > 0.01 {
                    this.full_zoom(dy / 60., Some(ev.position), cx);
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                if let Some(f) = this.ext.fm.open.as_mut() {
                    f.drag = Some((ev.position, f.pan));
                }
                cx.stop_propagation();
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if let Some(f) = this.ext.fm.open.as_mut()
                    && let Some((start, pan0)) = f.drag
                {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        f.drag = None;
                        return;
                    }
                    f.pan = point(pan0.x + ev.position.x - start.x, pan0.y + ev.position.y - start.y);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| {
                if let Some(f) = this.ext.fm.open.as_mut() {
                    f.drag = None;
                }
            }));
        match (&shown, &problem) {
            (Some(d), _) => {
                let (w, h) = (d.w * zoom, d.h * zoom);
                let left = area.size.width / 2. - px(w / 2.) + pan.x;
                let top = area.size.height / 2. - px(h / 2.) + pan.y;
                stage = stage.child(div().absolute().left(left).top(top).w(px(w)).h(px(h)).child(img(d.image.clone()).size_full()));
            }
            (None, Some(p)) => {
                stage = stage.child(div().p(px(24.)).text_color(theme.error).text_size(theme.small_size).child(SharedString::from(p.summary())));
            }
            (None, None) => {
                stage = stage.child(div().size_full().flex().items_center().justify_center().text_color(theme.text_faint).child(tr!("editor-formula-drawing-diagram")));
            }
        }

        let btn = |id: &'static str, icon: IconName, label: &'static str| header_button((id, 0), icon, label, &theme);
        let toolbar = div()
            .h(px(44.))
            .px(px(14.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(theme.border)
            .bg(t.bg_chrome)
            .child(Icon::new(IconName::GitBranch).size(theme.icon_size).color(theme.accent))
            .child(div().flex_1().text_size(theme.body_size).text_color(theme.text).child(tr!("editor-formula-mermaid-label")))
            .child(btn("fm-zoom-out", IconName::Minus, "").on_click(cx.listener(|this, _, _, cx| this.full_zoom(-1., None, cx))))
            .child(div().w(px(52.)).flex().justify_center().text_size(theme.small_size).text_color(theme.text_muted).child(SharedString::from(format!("{:.0} %", zoom * 100.))))
            .child(btn("fm-zoom-in", IconName::Plus, "").on_click(cx.listener(|this, _, _, cx| this.full_zoom(1., None, cx))))
            .child(btn("fm-fit", IconName::Target, folio_i18n::tr_static!("editor-formula-fit")).on_click(cx.listener(|this, _, _, cx| this.full_fit(cx))))
            .child(btn("fm-copy", copy_icon(uid), copy_label(uid)).on_click(cx.listener(move |this, _, _, cx| this.copy_formula_image(uid, cx))))
            .child(btn("fm-edit", IconName::Pencil, folio_i18n::tr_static!("editor-formula-edit")).on_click(cx.listener(move |this, _, window, cx| {
                this.close_diagram_full(window, cx);
                this.start_editing_from_click(uid, None, window, cx);
            })))
            .child(btn("fm-close", IconName::X, folio_i18n::tr_static!("editor-formula-close")).on_click(cx.listener(|this, _, window, cx| this.close_diagram_full(window, cx))));

        let still = t.reduce_motion;
        let panel = div()
            .id("fm-full")
            .track_focus(&focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .occlude()
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => this.close_diagram_full(window, cx),
                    "+" | "=" => this.full_zoom(1., None, cx),
                    "-" => this.full_zoom(-1., None, cx),
                    "0" => this.full_fit(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(toolbar)
            .child(stage)
            .with_animation(
                folio_ui::motion::replay_id("fm-full", epoch),
                folio_ui::motion::anim(&t, if opening { t.motion_slow } else { t.motion_base }, if opening { t.ease_out } else { t.ease_in }),
                move |e, v| {
                    let k = if opening { v } else { 1. - v };
                    let e = e.opacity(k);
                    if still { e } else { e.top(px(12. * (1. - k))) }
                },
            );
        vec![panel.into_any_element()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_and_pasted_sources_convert() {
        assert_eq!(autoconvert("$$ ", true), Some((FKind::Equation, String::new())));
        assert_eq!(autoconvert("$$ x", false), None);
        assert_eq!(autoconvert("$$E = mc^2$$", false), Some((FKind::Equation, "E = mc^2".into())));
        assert_eq!(autoconvert("$$", false), None);
        assert_eq!(autoconvert("cuesta $$5 y $$3", false), None);
        assert_eq!(autoconvert("```mermaid ", true), Some((FKind::Mermaid, String::new())));
        assert_eq!(autoconvert("```mermaid\ngraph TD\nA-->B\n```", false), Some((FKind::Mermaid, "graph TD\nA-->B".into())));
        assert_eq!(autoconvert("```math\nx^2\n```", false), Some((FKind::Equation, "x^2".into())));
        assert_eq!(autoconvert("```mermaid\ngraph TD", false), None);
        assert_eq!(autoconvert("```rust\nfn x(){}\n```", false), None);
    }

    #[test]
    fn errors_point_at_their_column() {
        let (line, caret) = error_pointer("a\nx + \\foo y", 2, 5).unwrap();
        assert_eq!(line, "x + \\foo y");
        assert_eq!(caret, "    ^");
        assert!(error_pointer("a", 3, 1).is_none());
        // The whole source is shown, the caret under the faulty line.
        let shown = source_with_caret("notADiagram\n A-->B", Some((1, 1)));
        assert_eq!(shown, vec![("notADiagram".to_string(), false), ("^".to_string(), true), (" A-->B".to_string(), false)]);
        let long: String = (1..=40).map(|i| format!("l{i}\n")).collect();
        let shown = source_with_caret(&long, Some((30, 2)));
        assert_eq!(shown.first().unwrap().0, "…");
        assert!(shown.iter().any(|(t, c)| *c && t == " ^"));
        assert!(shown.len() <= 15);
        assert_eq!(source_with_caret("a\nb", None).len(), 2);
    }

    #[test]
    fn zoom_steps_and_fit() {
        assert!((zoom_step(1., 1.) - 1.2).abs() < 1e-5);
        assert_eq!(zoom_step(7.9, 5.), ZOOM_MAX);
        assert_eq!(fit_zoom(100., 100., 1000., 800.), 1.);
        assert!((fit_zoom(2000., 500., 1064., 800.) - 0.5).abs() < 1e-3);
        assert!(zoom_bucket(1.1) >= 1.1 && zoom_bucket(3.) >= 3.);
    }

    #[test]
    fn kinds_and_cache_keys() {
        assert_eq!(FKind::of(&Kind::Other("equation".into())), Some(FKind::Equation));
        assert!(!is_source_kind(&Kind::Paragraph));
        let p = Palette::dark_default();
        assert_ne!(key_for(FKind::Equation, "x", &p, 18., 1.), key_for(FKind::Equation, "x", &p, 18., 2.));
        assert_ne!(key_for(FKind::Equation, "x", &p, 18., 1.), key_for(FKind::Equation, "x", &Palette::light_default(), 18., 1.));
        assert_eq!(key_for(FKind::Mermaid, "x", &p, 18., 1.), key_for(FKind::Mermaid, "x", &p, 18., 1.));
    }
}

// ------------------------------------------------------------------------- inside columns / templates

/// What an equation inside a column or a template button shows: see [`inline_draw`].
pub struct InlineDraw {
    pub drawn: Option<Drawn>,
    pub problem: Option<Problem>,
    pub pending: bool,
}

/// The drawing of LaTeX `src` for the current theme and window scale, asking for it when it is not
/// cached (the view then calls [`start_inline_jobs`] after building its elements). While a new
/// source is on its way, or when it fails, the last good drawing of `uid` stays in `drawn`.
/// Same cache, colours, size and scale as the equations of the page.
pub fn inline_draw(uid: u64, src: &str, theme: &Theme) -> InlineDraw {
    let pal = palette(theme);
    let em = em_for(theme);
    let uid = uid | INLINE_BIT;
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let scale = c.scale.max(1.);
        let clean = folio_formula::clean_source(Lang::Tex { display: true }, src).to_string();
        let key = key_for(FKind::Equation, &clean, &pal, em, scale);
        let entry = c.lookup(key, uid, FKind::Equation, &clean, em, &pal, scale, Duration::ZERO);
        let last = c.last_good.get(&uid).filter(|(k, _)| k.pal == key.pal && k.em == key.em).map(|(_, d)| d.clone());
        match entry {
            Entry::Ready(d) => {
                c.last_good.insert(uid, (key, d.clone()));
                InlineDraw { drawn: Some(d), problem: None, pending: false }
            }
            Entry::Failed(p) => InlineDraw { drawn: last, problem: Some(p), pending: false },
            Entry::Pending => InlineDraw { drawn: last, problem: None, pending: true },
        }
    })
}

/// Starts the drawings that [`inline_draw`] asked for (and releases evicted bitmaps); `notify` runs
/// on the UI thread when one arrives.
pub fn start_inline_jobs(window: &mut Window, cx: &mut App, notify: impl Fn(&mut App) + Clone + 'static) {
    let t = folio_ui::tokens(cx);
    let (still, motion, scale) = (t.reduce_motion, t.motion_base, window.scale_factor());
    let (jobs, evicted) = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.scale = scale;
        c.still = still;
        c.motion = motion;
        let (inline, rest): (Vec<Job>, Vec<Job>) = std::mem::take(&mut c.jobs).into_iter().partition(|j| j.uid & INLINE_BIT != 0);
        c.jobs = rest;
        (inline, std::mem::take(&mut c.evicted))
    });
    for img in evicted {
        let _ = window.drop_image(img);
    }
    for job in jobs {
        start(job, notify.clone(), cx);
    }
}

/// Is there an inline drawing waiting to be started?
pub fn has_inline_work() -> bool {
    CACHE.with(|c| c.borrow().jobs.iter().any(|j| j.uid & INLINE_BIT != 0))
}

/// An equation of a column, at rest: the drawing (or the error with its source, or a hint when
/// empty) as in the page, scrolling sideways when wider than the column. Plays a short fade when a
/// drawing replaces another (`uid` names the animation); reduced motion shortens it.
pub fn inline_view(uid: u64, src: &str, d: &InlineDraw, theme: &Theme, still: bool, motion: Duration) -> AnyElement {
    let t = theme;
    match (&d.drawn, &d.problem) {
        (_, Some(p)) if p.kind == ProblemKind::Empty => {
            div().text_size(t.small_size).text_color(t.text_faint).child(tr!("editor-formula-equation-empty")).into_any_element()
        }
        (_, Some(p)) => problem_block(FKind::Equation, src, t, p, true),
        (Some(dr), None) => fade_in(div().id(("inline-eq-scroll", uid as usize)).w_full().flex().map(folio_ui::touch::sideways).child(div().flex_none().mx_auto().child(picture(dr, None))), dr, uid, still, motion),
        (None, None) => div().h(px(em_for(t) * 1.6)).text_size(t.small_size).text_color(t.text_faint).child(if d.pending { "Dibujando…" } else { "" }).into_any_element(),
    }
}

/// The live preview under the editor of an equation of a column: the drawing, dimmed while the
/// source does not draw, plus the problem line.
pub fn inline_preview(uid: u64, src: &str, d: &InlineDraw, theme: &Theme, still: bool, motion: Duration) -> AnyElement {
    let t = theme;
    let mut p = div().w_full().px(px(10.)).py(px(8.)).flex().flex_col().items_center().gap(px(6.)).border_t_1().border_color(t.border).bg(t.bg);
    if let Some(dr) = &d.drawn {
        let stale = d.problem.is_some();
        let pic = fade_in(div().id(("inline-eq-prev", uid as usize)).max_w_full().flex().map(folio_ui::touch::sideways).child(div().flex_none().child(picture(dr, None))), dr, uid, still, motion);
        p = p.child(div().when(stale, |e| e.opacity(0.35)).child(pic));
    }
    match &d.problem {
        Some(pr) if pr.kind == ProblemKind::Empty => {
            p = p.child(div().w_full().text_size(t.small_size).text_color(t.text_faint).child(SharedString::from(pr.message.clone())))
        }
        Some(pr) => p = p.child(div().w_full().child(problem_block(FKind::Equation, src, t, pr, false))),
        None if d.drawn.is_none() => p = p.child(div().h(px(24.)).text_size(t.small_size).text_color(t.text_faint).child(tr!("editor-formula-drawing"))),
        None => {}
    }
    p.into_any_element()
}

/// Fades a drawing in each time a new bitmap replaces the previous one (the bitmap names the animation).
fn fade_in(el: gpui::Stateful<gpui::Div>, d: &Drawn, _uid: u64, still: bool, motion: Duration) -> AnyElement {
    let ms = if still { Duration::from_millis(90) } else { motion };
    el.with_animation(gpui::ElementId::NamedInteger("inline-eq-fade".into(), d.image.id.0 as u64), gpui::Animation::new(ms).with_easing(gpui::ease_out_quint()), |e, p| e.opacity(0.4 + 0.6 * p))
        .into_any_element()
}
