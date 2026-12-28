//! «Conectar con Notion»: the permission, what to bring, the copy and the notebook made of it (mockup
//! `crates/ui/mockup/importar/`, approved by the owner, 2026-12-28).
//!
//! Notion lets 180 questions a minute, so a big workspace takes long: the copy goes on with the column closed (a pill
//! in the status bar) and, if Folio is closed, the next time it opens. For that the permission is in the system
//! keyring while it lasts, and only then; without a keyring it stays in memory and is asked for again.
//! What has been read is in `<data>/importing/notion` until the notebook is made.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::TryRecvError;

use folio_connect::notion::{API, Choice, Inventory, Notion, Run, Stop, begin, copy, left};
use folio_connect::Error;
use folio_interop::Progress;
use folio_ui::forms::{CheckRow, Segmented};
use folio_ui::overlays::DialogButton;
use folio_ui::prelude::*;
use folio_ui::primitives::ProgressBar;
use folio_ui::surfaces::{Callout, CalloutTone};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, SharedString, div, px};
use web_time::Duration;
use zeroize::Zeroizing;

use super::from::numbered;
use super::{ImpexEvent, ImpexView, Phase, import_lines, make_notebook};
use crate::acct_secrets::{KeyringState, keyring, probe_keyring};
use crate::field::TextField;

/// Where Notion makes permissions of one person, and takes them away.
const TOKENS: &str = "https://www.notion.so/developers/tokens";
/// The entry of the keyring.
const KEY: &str = "import/notion";
/// The notebook being made, by its id, inside the copy.
const MAKING: &str = "making";

pub(super) struct Far {
    pub(super) field: Entity<TextField>,
    pub(super) focus: bool,
    token: Option<Zeroizing<String>>,
    error: Option<String>,
    asking: bool,
    /// What the list has so far, while it is asked for.
    found: Arc<AtomicUsize>,
    space: String,
    inventory: Option<Inventory>,
    on: Vec<bool>,
    sections: bool,
    run: Arc<Run>,
    /// What a copy left halfway was bringing.
    half: Option<Choice>,
    /// The user stopped it: closing drops what was brought.
    stopped: bool,
    no_keyring: bool,
    /// Copying, or making the notebook.
    pub(super) busy: bool,
}

impl Far {
    pub(super) fn new(field: Entity<TextField>) -> Self {
        Self {
            field,
            focus: false,
            token: None,
            error: None,
            asking: false,
            found: Arc::default(),
            space: String::new(),
            inventory: None,
            on: Vec::new(),
            sections: true,
            run: Arc::default(),
            half: None,
            stopped: false,
            no_keyring: false,
            busy: false,
        }
    }
}

enum Msg {
    /// All of it is here.
    Copied,
    Stopped(Stop),
    /// Whether the permission is no longer in the keyring too.
    Made(Result<(folio_interop::ImportReport, String), String>, bool),
}

fn base() -> String {
    std::env::var("FOLIO_TEST_NOTION").ok().filter(|b| cfg!(debug_assertions) && b.starts_with("http://127.0.0.1:")).unwrap_or_else(|| API.into())
}

fn folder(data: &Path) -> PathBuf {
    data.join("importing").join("notion")
}

/// The permission leaves the keyring; `false` if it could not.
fn forget() -> bool {
    match keyring().map(|k| k.delete(KEY)) {
        None | Some(Ok(())) => true,
        Some(Err(e)) => {
            crate::diag::warn("notion: the permission is still in the keyring", &[("error", crate::diag::err(&e))]);
            false
        }
    }
}

fn drop_copy(dir: &Path) {
    if dir.exists()
        && let Err(e) = std::fs::remove_dir_all(dir)
    {
        crate::diag::warn("notion: could not delete the copy", &[("error", crate::diag::err(&e))]);
    }
}

/// The notebook a cut left half made: only if it has nothing.
fn drop_half_made(data: &Path, dir: &Path) {
    let Ok(id) = std::fs::read_to_string(dir.join(MAKING)) else { return };
    if let Some(n) = crate::notebooks::list(data).into_iter().find(|n| n.id == id.trim()) {
        let empty = !n.db.exists() || crate::opener::open_reader(&n.db).ok().and_then(|s| s.page_tree().ok()).is_some_and(|t| t.is_empty());
        if empty {
            let _ = std::fs::remove_dir_all(&n.dir);
        }
    }
    let _ = std::fs::remove_file(dir.join(MAKING));
}

/// A copy left halfway, and the permission to go on with it if the keyring has it.
pub(crate) fn halfway(data: &Path) -> Option<Option<Zeroizing<String>>> {
    left(&folder(data))?;
    probe_keyring();
    let token = keyring().and_then(|k| k.get(KEY).ok().flatten()).and_then(|b| String::from_utf8(b.to_vec()).ok()).map(Zeroizing::new);
    Some(token)
}

fn stop_text(s: &Stop) -> String {
    match s {
        Stop::Refused | Stop::Said(Error::Key) => folio_i18n::tr!("data-impex-notion-refused"),
        Stop::Offline | Stop::Said(Error::Network) => folio_i18n::tr!("data-impex-notion-offline"),
        Stop::Disk(e) => folio_i18n::tr!("data-impex-notion-disk", error = e.as_str()),
        Stop::Said(e) => folio_i18n::tr!("data-impex-notion-said", error = e.to_string()),
        Stop::Asked => String::new(),
    }
}

/// The permission as it was pasted: one word that can go in a header.
fn pasted(text: &str) -> Option<Zeroizing<String>> {
    let t = text.trim();
    (t.len() >= 4 && t.bytes().all(|b| b.is_ascii_graphic())).then(|| Zeroizing::new(t.to_string()))
}

impl ImpexView {
    fn far_dir(&self) -> Option<(PathBuf, PathBuf)> {
        self.data.as_ref().map(|d| (d.clone(), folder(d)))
    }

    pub(crate) fn open_connect(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Connect;
        self.source = super::Source::Notion;
        self.far.half = self.far_dir().and_then(|(_, d)| left(&d));
        self.far.focus = true;
        cx.notify();
        let probe = cx.background_spawn(async { probe_keyring() });
        cx.spawn(async move |this, cx| {
            let state = probe.await;
            this.update(cx, |this, cx| {
                this.far.no_keyring = state != KeyringState::Available;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The app opened with a copy left halfway and its permission: go on, out of the way.
    pub(crate) fn go_on(&mut self, token: Zeroizing<String>, cx: &mut Context<Self>) {
        self.source = super::Source::Notion;
        self.far.token = Some(token);
        self.start_copy(None, cx);
    }

    /// Back to nothing: the permission and what was brought (unless it is a copy to go on with).
    pub(super) fn far_leave(&mut self, keep_half: bool, cx: &mut Context<Self>) {
        let half = self.far.half.is_some() && !self.far.stopped && keep_half;
        self.far.token = None;
        self.far.inventory = None;
        self.far.error = None;
        self.far.field.update(cx, |f, cx| f.clear(cx));
        if half {
            return;
        }
        self.far.half = None;
        self.far.stopped = false;
        if let Some((_, dir)) = self.far_dir() {
            cx.background_spawn(async move {
                forget();
                drop_copy(&dir);
            })
            .detach();
        }
    }

    /// «Continuar»: does Notion take it, and what is there.
    pub(super) fn far_ask(&mut self, cx: &mut Context<Self>) {
        if self.far.asking {
            return;
        }
        let Some(token) = pasted(self.far.field.read(cx).value()) else {
            self.far.error = Some(folio_i18n::tr!("data-impex-notion-refused"));
            self.far.field.update(cx, |f, cx| f.fail(cx));
            return cx.notify();
        };
        self.far.asking = true;
        self.far.error = None;
        self.far.token = Some(token.clone());
        self.far.found = Arc::default();
        let (found, half, run) = (self.far.found.clone(), self.far.half.clone(), Arc::new(Run::default()));
        self.far.run = run.clone();
        cx.notify();
        let (tx, rx) = crate::threads::channel();
        let _ = crate::threads::Builder::new().name("notion-list".into()).spawn(move || {
            let notion = Notion::new(&base(), &token);
            let r = notion.who(&run).and_then(|space| {
                if half.is_some_and(|h| h.space == space) {
                    return Ok((space, None));
                }
                Ok((space, Some(notion.inventory(&run, &|n| found.store(n, Ordering::Relaxed))?)))
            });
            let _ = tx.send(r);
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = loop {
                match rx.try_recv() {
                    Ok(r) => break r,
                    Err(TryRecvError::Empty) => cx.background_executor().timer(Duration::from_millis(100)).await,
                    Err(TryRecvError::Disconnected) => break Err(Stop::Asked),
                }
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            };
            this.update(cx, |this, cx| {
                this.far.asking = false;
                match r {
                    Ok((_, None)) => this.start_copy(None, cx),
                    Ok((_, Some(i))) if i.top.is_empty() => this.far.error = Some(folio_i18n::tr!("data-impex-notion-nothing")),
                    Ok((space, Some(i))) => {
                        this.far.half = None;
                        this.far.space = space;
                        this.far.on = vec![true; i.top.len()];
                        this.far.inventory = Some(i);
                        this.phase = Phase::Pick;
                    }
                    Err(s) => {
                        this.far.error = Some(stop_text(&s));
                        this.far.field.update(cx, |f, cx| f.fail(cx));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn chosen_pages(&self) -> usize {
        self.far.inventory.iter().flat_map(|i| &i.top).zip(&self.far.on).filter(|(_, on)| **on).map(|(t, _)| t.pages).sum()
    }

    /// «Traer».
    pub(super) fn far_bring(&mut self, cx: &mut Context<Self>) {
        let Some(i) = &self.far.inventory else { return };
        let top: Vec<(String, bool)> = i.top.iter().zip(&self.far.on).filter(|(_, on)| **on).map(|(t, _)| (t.id.clone(), t.database)).collect();
        if top.is_empty() {
            return;
        }
        let c = Choice { space: self.far.space.clone(), all: top.len() == i.top.len(), top, sections: self.far.sections };
        self.start_copy(Some(c), cx);
    }

    /// Bring `fresh`, or go on with what is noted in the folder; then the notebook.
    fn start_copy(&mut self, fresh: Option<Choice>, cx: &mut Context<Self>) {
        let (Some((data, dir)), Some(token)) = (self.far_dir(), self.far.token.clone()) else { return };
        let run = Arc::new(Run::default());
        let progress = Arc::new(Progress::new());
        self.progress = progress.clone();
        self.far.run = run.clone();
        self.far.busy = true;
        self.far.stopped = false;
        self.phase = Phase::Copying;
        cx.notify();
        let (tx, rx) = crate::threads::channel();
        let _ = crate::threads::Builder::new().name("notion-copy".into()).spawn(move || {
            probe_keyring();
            if let Some(k) = keyring()
                && let Err(e) = k.put(KEY, token.as_bytes())
            {
                crate::diag::warn("notion: the permission stays in memory only", &[("error", crate::diag::err(&e))]);
            }
            let r = (|| {
                if let Some(c) = &fresh {
                    // (what another choice brought would come along)
                    if left(&dir).as_ref() != Some(c) {
                        drop_copy(&dir);
                    }
                    begin(&dir, c)?;
                }
                copy(&Notion::new(&base(), &token), &dir, &run)
            })();
            if let Err(s) = r {
                let _ = tx.send(Msg::Stopped(s));
                return;
            }
            let _ = tx.send(Msg::Copied);
            drop_half_made(&data, &dir);
            let c = left(&dir);
            let name = c.as_ref().map(|c| c.space.clone()).unwrap_or_else(|| "Notion".into());
            let made = make_notebook(&data, &name, |store, info| {
                std::fs::write(dir.join(MAKING), &info.id)?;
                folio_interop::notion_api::import(store, &dir, c.is_some_and(|c| c.sections), None, &progress)
            });
            let gone = forget();
            // A failure leaves the copy: only the permission has to be given again.
            if made.is_ok() || progress.is_cancelled() {
                let _ = std::fs::remove_file(dir.join(MAKING));
                drop_copy(&dir);
            }
            let _ = tx.send(Msg::Made(made.map_err(|e| format!("{e:#}")), gone));
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            loop {
                let msg = match rx.try_recv() {
                    Ok(m) => m,
                    Err(TryRecvError::Empty) => {
                        cx.background_executor().timer(Duration::from_millis(250)).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => Msg::Made(Err(folio_i18n::tr!("data-impex-writer-stopped")), true),
                };
                let last = !matches!(msg, Msg::Copied);
                this.update(cx, |this, cx| this.far_told(msg, cx)).ok();
                if last {
                    return;
                }
            }
        }));
    }

    fn far_told(&mut self, msg: Msg, cx: &mut Context<Self>) {
        match msg {
            Msg::Copied => self.phase = Phase::Running,
            Msg::Stopped(s) => {
                self.far.busy = false;
                self.far.half = self.far_dir().and_then(|(_, d)| left(&d));
                match s {
                    Stop::Asked => {
                        self.far.stopped = true;
                        cx.background_spawn(async { forget() }).detach();
                        if self.far.inventory.is_some() { self.phase = Phase::Pick } else { self.open_connect(cx) }
                    }
                    Stop::Refused => {
                        cx.background_spawn(async { forget() }).detach();
                        self.open_connect(cx);
                        self.far.error = Some(folio_i18n::tr!("data-impex-notion-expired"));
                    }
                    s => {
                        self.summary = Some((folio_i18n::tr!("data-impex-notion-halted"), vec![stop_text(&s), folio_i18n::tr!("data-impex-notion-halted-kept")], true));
                        self.phase = Phase::Done;
                    }
                }
                if !self.presence.is_open() && !self.far.stopped {
                    cx.emit(ImpexEvent::Ended { text: folio_i18n::tr!("data-impex-notion-halted"), made: false });
                }
            }
            Msg::Made(r, gone) => {
                self.far.busy = false;
                self.far.token = None;
                self.far.inventory = None;
                self.far.half = None;
                let cancelled = self.progress.is_cancelled();
                self.summary = Some(match r {
                    Ok((r, id)) => {
                        let mut lines = import_lines(&r);
                        lines.push(if gone { folio_i18n::tr!("data-impex-notion-forgotten") } else { folio_i18n::tr!("data-impex-notion-not-forgotten") });
                        self.open_notebook = Some(id);
                        if !self.presence.is_open() {
                            cx.emit(ImpexEvent::Ended { text: folio_i18n::tr!("data-impex-notion-ready", count = r.pages as i64), made: true });
                        }
                        (folio_i18n::tr!("data-impex-import-done"), lines, false)
                    }
                    Err(_) if cancelled => (folio_i18n::tr!("data-impex-import-cancelled"), vec![folio_i18n::tr!("data-impex-no-notebook-made")], true),
                    Err(e) => {
                        if !self.presence.is_open() {
                            cx.emit(ImpexEvent::Ended { text: folio_i18n::tr!("data-impex-import-failed"), made: false });
                        }
                        (folio_i18n::tr!("data-impex-import-failed"), vec![e, folio_i18n::tr!("data-impex-no-notebook-made"), folio_i18n::tr!("data-impex-notion-halted-kept")], true)
                    }
                });
                self.phase = Phase::Done;
            }
        }
        cx.notify();
    }

    /// «Detener».
    pub(super) fn far_stop(&mut self, cx: &mut Context<Self>) {
        self.far.run.stop.store(true, Ordering::Relaxed);
        cx.notify();
    }

    /// Something of Notion goes on, seen or not; it does not need the open notebook.
    pub fn is_bringing(&self) -> bool {
        self.far.busy
    }

    /// Open the notebook just made (from the notice).
    pub(crate) fn open_made(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.open_notebook.take() {
            cx.emit(ImpexEvent::NewNotebook(id));
        }
    }

    pub(super) fn far_half(&self) -> bool {
        self.far.half.is_some()
    }

    // -- screens ------------------------------------------------------------------------------

    pub(super) fn connect(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let open = Button::new("notion-open", folio_i18n::tr!("data-impex-notion-open")).trailing_icon(IconName::ArrowUpRight).on_click(|_, _, cx| crate::kinds::open_url(cx, TOKENS));
        let note = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s).into_any_element();
        let mut out = vec![
            self.heading(t, folio_i18n::tr!("data-impex-notion-connect"), folio_i18n::tr!("data-impex-notion-reads"), Some(Phase::NotionWays), cx),
            numbered(
                t,
                vec![
                    (folio_i18n::tr!("data-impex-notion-token-1"), Some(open.into_any_element())),
                    (folio_i18n::tr!("data-impex-notion-token-2"), None),
                    (folio_i18n::tr!("data-impex-notion-token-3"), None),
                ],
            ),
        ];
        let below = if self.far.asking {
            let n = self.far.found.load(Ordering::Relaxed);
            Some((if n > 0 { folio_i18n::tr!("data-impex-notion-listing", count = n as i64) } else { folio_i18n::tr!("data-impex-checking") }, t.text_muted))
        } else {
            self.far.error.clone().map(|e| (e, t.danger))
        };
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(t.space_1_5)
                .child(self.far.field.clone())
                .child(div().min_h(t.control_sm).text_size(t.text_sm).children(below.map(|(s, c)| div().text_color(c).child(s))))
                .into_any_element(),
        );
        if self.far.half.is_some() {
            out.push(Callout::new().tone(CalloutTone::Info).icon(IconName::History).text(folio_i18n::tr!("data-impex-notion-half")).into_any_element());
        }
        out.push(note(if self.far.no_keyring { folio_i18n::tr!("data-impex-notion-memory") } else { folio_i18n::tr!("data-impex-notion-keyring") }));
        out.push(note(folio_i18n::tr!("data-impex-notion-owner")));
        out
    }

    pub(super) fn pick(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut list = div().id("notion-top").flex().flex_col().gap(t.space_1).max_h(px(320.)).overflow_y_scroll();
        for (i, top) in self.far.inventory.iter().flat_map(|i| &i.top).enumerate() {
            let me = cx.entity().downgrade();
            let title = if top.title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { top.title.clone() };
            let title = top.icon.as_ref().map(|e| format!("{e} {title}")).unwrap_or(title);
            let detail = if top.database { folio_i18n::tr!("data-impex-n-databases", count = 1) } else { folio_i18n::tr!("data-impex-n-pages", count = top.pages as i64) };
            list = list.child(div().flex_none().child(CheckRow::new(SharedString::from(format!("nt-{i}")), self.far.on.get(i).copied().unwrap_or_default(), title).detail(detail).on_change(move |v, _, cx| {
                me.update(cx, |this, cx| {
                    if let Some(o) = this.far.on.get_mut(i) {
                        *o = v;
                    }
                    cx.notify();
                })
                .ok();
            })));
        }
        let me = cx.entity().downgrade();
        let kinds = vec![(folio_i18n::tr!("data-impex-notion-as-section").into(), None), (folio_i18n::tr!("data-impex-notion-as-page").into(), None)];
        let seg = Segmented::new("notion-as", kinds, usize::from(!self.far.sections)).on_select(move |i, _, cx| {
            me.update(cx, |this, cx| {
                this.far.sections = i == 0;
                cx.notify();
            })
            .ok();
        });
        vec![
            self.heading(t, folio_i18n::tr!("data-impex-notion-pick"), folio_i18n::tr!("data-impex-notion-pick-sub"), Some(Phase::Connect), cx),
            list.into_any_element(),
            div().flex().items_center().gap(t.space_3).pt(t.space_2).child(div().flex_1().min_w_0().child(folio_i18n::tr!("data-impex-notion-each"))).child(seg).into_any_element(),
            div()
                .text_size(t.text_sm)
                .text_color(t.text_muted)
                .child(format!("{} · {}", folio_i18n::tr!("data-impex-n-pages", count = self.chosen_pages() as i64), folio_i18n::tr!("data-impex-notion-new")))
                .into_any_element(),
        ]
    }

    /// How much of it, and what to say of it.
    fn far_state(&self) -> (f32, String) {
        if self.phase == Phase::Running {
            let (done, total, _) = self.progress.snapshot();
            return (if total > 0 { (done as f32 / total as f32).min(1.) } else { 0. }, folio_i18n::tr!("data-impex-notion-making"));
        }
        let s = self.far.run.seen();
        let done = s.pages + s.databases + s.closed;
        // (what a page links to is known only once it is read: the list says better at first)
        let known = self.far.inventory.as_ref().filter(|_| self.far.on.iter().all(|o| *o)).map_or(0, |i| i.pages + i.databases);
        let total = (done + s.left).max(known).max(1);
        (done as f32 / total as f32, folio_i18n::tr!("data-impex-notion-of", done = done as i64, total = total as i64))
    }

    pub(super) fn copying(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = self.far.run.seen();
        let (frac, count) = self.far_state();
        let side = if self.far.run.stop.load(Ordering::Relaxed) {
            folio_i18n::tr!("data-impex-notion-stopping")
        } else if s.offline {
            folio_i18n::tr!("data-impex-notion-waiting")
        } else {
            s.minutes().map(|m| folio_i18n::tr!("data-impex-notion-left", count = m as i64)).unwrap_or_default()
        };
        let sub = if self.over_app { folio_i18n::tr!("data-impex-notion-meanwhile") } else { folio_i18n::tr!("data-impex-notion-reads") };
        let mut out = vec![
            self.heading(t, folio_i18n::tr!("data-impex-notion-bringing"), sub, None, cx),
            div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .pt(t.space_4)
                .child(div().flex_1().min_w_0().text_color(t.text).child(count))
                .child(div().text_size(t.text_sm).text_color(if s.offline { t.warning } else { t.text_muted }).child(side))
                .into_any_element(),
            ProgressBar::new(frac).animated("notion-progress").into_any_element(),
        ];
        if s.files > 0 {
            out.push(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("data-impex-n-attachments", count = s.files as i64)).into_any_element());
        }
        out
    }

    /// «Quitarlo en Notion ↗», at the end.
    pub(super) fn far_revoke(&self) -> Option<DialogButton> {
        (self.source == super::Source::Notion && self.far.run.seen().pages > 0 && self.open_notebook.is_some())
            .then(|| DialogButton::new(folio_i18n::tr!("data-impex-notion-revoke")).on_click(|_, _, cx| crate::kinds::open_url(cx, TOKENS)))
    }

    /// Its place in the status bar while the column is closed.
    pub(crate) fn far_pill(&self, cx: &gpui::App) -> Option<gpui::Div> {
        if !self.far.busy || self.presence.is_open() {
            return None;
        }
        let t = tokens(cx);
        let (frac, count) = self.far_state();
        let text = if self.far.run.seen().offline { folio_i18n::tr!("data-impex-notion-waiting") } else { count };
        Some(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(gpui::img("services/notion.png").size(t.icon_sm).flex_none())
                .child(text)
                .child(div().w(px(90.)).child(ProgressBar::new(frac).animated("notion-pill"))),
        )
    }

}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_pasted_has_to_be_one_word() {
        assert_eq!(pasted(" ntn_abc \n").as_deref().map(String::as_str), Some("ntn_abc"));
        for bad in ["", "  ", "dos palabras", "ñandú", "a\nb"] {
            assert!(pasted(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_half_made_notebook_goes_only_if_it_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, dir) = (tmp.path(), folder(tmp.path()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, pages) in [("Vacía", 0), ("Con algo", 1)] {
            let info = crate::notebooks::create(data, name).unwrap();
            let mut s = super::super::new_store(&info.db).unwrap();
            for _ in 0..pages {
                s.create_page(None, "x").unwrap();
            }
            drop(s);
            std::fs::write(dir.join(MAKING), &info.id).unwrap();
            drop_half_made(data, &dir);
            assert_eq!(crate::notebooks::list(data).iter().any(|n| n.id == info.id), pages > 0, "{name}");
        }
        // With no job there is nothing to go on with.
        assert!(left(&dir).is_none());
    }
}
