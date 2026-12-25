//! Quill inside the editor, as a third `impl PageView` (mockup `crates/ui/mockup/quill/editor.html`):
//!
//! - **On a selection** (the toolbar's Quill button or Ctrl+J / ⌘J): a menu with a free field and quick actions.
//!   Those that change the text propose a replacement (old text struck through, new one marked); «Convertir en
//!   tareas» and «Explicar» propose blocks under it.
//! - **On an empty line**: the hint «Escribe, «/» para bloques o espacio para Quill»; Space (or `/quill`) opens a
//!   prompt bar inside the page with chips from the page. `/quill-translate-page` asks for a language and puts
//!   each block's translation under it.
//! - **The proposal** streams inside the page (drawn under its block, never saved) with the pen at its end; then
//!   Aceptar (Enter), Descartar (Esc), Reintentar, Ajustar… and the chat's egress icon. Esc while writing
//!   cancels; if its place is deleted, it goes away.
//! - **Accepting** is one splice of the document (one Ctrl+Z), a page-history snapshot taken just before (reason
//!   `quill`, «Quill: <acción>»), a short glow, and a mark in the margin of each new block (`aiGenerated: true`
//!   like the old app, plus `aiModel` and `aiGeneratedAt`), which `Doc::edit_text` drops on the first edit by hand.
//!
//! Permission: the proposal is the question and «Aceptar» is «Permitir una vez» (no three-button card for the
//! open page). The model, provider and consent are Quill's (`quill/inline_view.rs`).

use std::ops::Range;
use web_time::Duration;

use folio_core::Block;
use folio_i18n::tr;
use folio_llm::{CancelToken, ErrorKind, ProviderKind};
use folio_ui::motion::{Edge, Presence, leave, pop_in, replay_id, slide_in};
use folio_ui::primitives::{Button, Kbd};
use folio_ui::{Icon, IconName, tokens};
use futures::StreamExt as _;
use gpui::{
    Anchor, AnimationExt as _, AnyElement, App, Context, Edges, Entity, KeyBinding, MouseButton, Pixels, Point, Subscription,
    Task, Window, actions, anchored, deferred, div, point, prelude::*, px,
};
use serde_json::Value;

use crate::doc::Edited;
use crate::editor::EditorEvent;
use crate::field::{FieldEvent, TextField};
use crate::history::{Caret, Class};
use crate::model::{DocBlock, Kind, prepare_blocks};
use crate::page::PageView;
use crate::quill::inline::{self, Action, Finished, Mode, Msg, Request};
use crate::quill::inline_view::{self as iv, Blocked, SentWith, Status};

actions!(folio_page_quill, [QuillInline]);

/// Ctrl+J (⌘J on macOS): Quill on the selection or the line.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(crate::keys::cmd!("j"), QuillInline, Some("FolioPage"))]);
}

/// The hint of an empty text block while Quill is on.
pub fn hint() -> String {
    folio_i18n::tr!("quillui-inline-hint")
}

/// The fields of a block Quill wrote (the first one is the old app's).
pub const MARK: &str = "aiGenerated";
pub const MARK_MODEL: &str = "aiModel";
pub const MARK_AT: &str = "aiGeneratedAt";

// ---------------------------------------------------------------- state

/// What a request is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Part of one block's text (byte range, and the text it had).
    Text { uid: u64, range: Range<usize>, old: String },
    /// Whole blocks (a block selection, or Ctrl+J with the caret in a block and nothing selected).
    Blocks { uids: Vec<u64>, old: String },
    /// An empty line: the prompt bar.
    Line { uid: u64 },
    /// The whole page («Quill: traducir la página»).
    Page,
}

impl Target {
    /// The block the menu, the bar or the proposal hangs from.
    fn uid(&self) -> Option<u64> {
        match self {
            Target::Text { uid, .. } | Target::Line { uid } => Some(*uid),
            Target::Blocks { uids, .. } => uids.last().copied(),
            Target::Page => None,
        }
    }
    fn old(&self) -> &str {
        match self {
            Target::Text { old, .. } | Target::Blocks { old, .. } => old,
            _ => "",
        }
    }
}

/// The menu on a selection (or of «traducir la página»: languages only).
pub struct QMenu {
    target: Target,
    pos: Point<Pixels>,
    /// Highlighted entry (keyboard).
    hl: usize,
    /// Showing the languages of «Traducir a…».
    langs: bool,
    /// The page translation's language picker (no field, no actions).
    page: bool,
}

/// A proposal being written or waiting for an answer.
pub struct Prop {
    target: Target,
    action: Action,
    req: Request,
    /// The answer as streamed so far.
    text: String,
    state: PState,
    cancel: Option<CancelToken>,
    _task: Option<Task<()>>,
    fin: Option<Finished>,
    place: iv::Place,
    sent: SentWith,
    /// The «Ajustar…» field is shown in the action row.
    adjusting: bool,
    /// Page translation: the block of each numbered item.
    items: Vec<u64>,
    /// Bumped on every (re)start: replays the entrance.
    epoch: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum PState {
    Working(String),
    Streaming,
    Done,
    Failed(String),
    /// The consent sheet of this cloud provider is up.
    Consent(ProviderKind),
}

impl InlineState {
    /// Quill has something of its own up (menu, prompt bar or a proposal): the floating format bar steps aside.
    pub(crate) fn busy(&self) -> bool {
        self.menu_presence.is_open() || self.bar.is_some() || self.prop.is_some() || self.draw.is_some()
    }
}

/// Quill's state in one page.
pub struct InlineState {
    /// Quill is on (cached for the `/` menu, which filters without a context).
    pub on: bool,
    menu: Option<QMenu>,
    menu_presence: Presence,
    /// The empty line with the prompt bar.
    bar: Option<u64>,
    bar_epoch: usize,
    prop: Option<Prop>,
    /// A picture being asked for on an empty line (`page_draw.rs`).
    pub(crate) draw: Option<crate::page_draw::PageDraw>,
    /// Somebody could draw it (cached like `on`).
    pub draws: bool,
    epoch: usize,
    /// The field of the menu, the bar or «Ajustar…» (one at a time).
    field: Option<(Entity<TextField>, Subscription)>,
    /// Blocks that glow after being accepted, and the replay epoch.
    flash: Option<(Vec<u64>, usize)>,
    flash_epoch: usize,
    /// Waiting for the consent sheet (re-checked when the hub changes).
    consent: Option<Subscription>,
}

impl Default for InlineState {
    fn default() -> Self {
        Self {
            on: false,
            menu: None,
            menu_presence: Presence::new(false),
            bar: None,
            bar_epoch: 0,
            prop: None,
            draw: None,
            draws: false,
            epoch: 0,
            field: None,
            flash: None,
            flash_epoch: 0,
            consent: None,
        }
    }
}

/// Quick actions of the menu, in order (the first is highlighted: Enter runs it).
fn quick() -> [(IconName, String); 5] {
    use folio_i18n::tr;
    [
        (IconName::Wand, tr!("quillui-inline-improve")),
        (IconName::AlignLeft, tr!("quillui-inline-shorter")),
        (IconName::Languages, tr!("quillui-inline-translate")),
        (IconName::ListChecks, tr!("quillui-inline-tasks")),
        (IconName::Info, tr!("quillui-inline-explain")),
    ]
}

fn quick_action(i: usize) -> Option<Action> {
    Some(match i {
        0 => Action::Improve,
        1 => Action::Shorter,
        3 => Action::Tasks,
        4 => Action::Explain,
        _ => return None,
    })
}

pub(crate) fn wall_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// «hace un momento», «hace 5 min», «hace 2 h», «hace 3 días» (or “just now”, “5 min ago”…).
pub fn ago(then_ms: i64, now_ms: i64) -> String {
    let s = (now_ms - then_ms).max(0) / 1000;
    match s {
        0..=59 => folio_i18n::tr!("quillui-inline-ago-now"),
        60..=3599 => folio_i18n::tr!("quillui-inline-ago-min", n = s / 60),
        3600..=86_399 => folio_i18n::tr!("quillui-inline-ago-hour", n = s / 3600),
        _ => folio_i18n::tr!("quillui-inline-ago-day", count = s / 86_400),
    }
}

/// The block as one line of the page text given to the model.
fn block_line(b: &DocBlock) -> Option<String> {
    let indent = "  ".repeat(b.depth.min(8) as usize);
    let t = b.source.trim_end();
    let line = match &b.kind {
        Kind::H1 => format!("# {t}"),
        Kind::H2 => format!("## {t}"),
        Kind::H3 => format!("### {t}"),
        Kind::Bullet | Kind::Toggle => format!("{indent}- {t}"),
        Kind::Numbered(n) => format!("{indent}{n}. {t}"),
        Kind::Todo => format!("{indent}- [{}] {t}", if b.checked { "x" } else { " " }),
        Kind::Quote | Kind::Callout { .. } => format!("> {t}"),
        Kind::Paragraph => format!("{indent}{t}"),
        Kind::Code { .. } => format!("```\n{t}\n```"),
        Kind::Divider => "---".into(),
        k if crate::task_view::is_task(k) => format!("{indent}- [ ] {}", t.lines().next().unwrap_or("")),
        _ => return None,
    };
    Some(line)
}

/// The page as text (at most `budget` characters, around block `around`), with `<here/>` at block `here`.
pub(crate) fn page_text(blocks: &[DocBlock], around: Option<usize>, here: Option<usize>, budget: usize) -> String {
    let lines: Vec<(usize, String)> = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| if Some(i) == here { Some((i, inline::HERE.to_string())) } else { block_line(b).map(|l| (i, l.replace(inline::HERE, ""))) })
        .collect();
    let total: usize = lines.iter().map(|(_, l)| l.len() + 1).sum();
    if total <= budget {
        return lines.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n");
    }
    // too long: the lines nearest the block it is about
    let centre = around.and_then(|a| lines.iter().position(|(i, _)| *i >= a)).unwrap_or(0);
    let (mut lo, mut hi, mut used) = (centre, centre, 0usize);
    while used < budget && (lo > 0 || hi < lines.len()) {
        if hi < lines.len() {
            used += lines[hi].1.len() + 1;
            hi += 1;
        }
        if lo > 0 && used < budget {
            lo -= 1;
            used += lines[lo].1.len() + 1;
        }
    }
    let mut out = String::new();
    if lo > 0 {
        out.push_str("[…]\n");
    }
    out.push_str(&lines[lo..hi].iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>().join("\n"));
    if hi < lines.len() {
        out.push_str("\n[…]");
    }
    out
}

/// Chips of the prompt bar, from what the page has (no model, no notebook read).
pub fn chips(blocks: &[DocBlock], title: &str) -> Vec<String> {
    let text: String = blocks.iter().filter(|b| b.kind.is_text()).map(|b| b.source.as_str()).collect::<Vec<_>>().join(" ");
    let words = text.split_whitespace().count();
    let f = crate::slash::fold(&format!("{title} {text}"));
    let mut out = Vec::new();
    let actiony = [
        "pendiente", "hay que", "revisar", "tarea", "quedo", "falta", "hacer", "enviar", "llamar", "preparar", "todo", "to do", "need to", "review", "task", "send", "call", "prepare", "follow up",
    ]
    .iter()
    .any(|w| f.contains(w));
    if words >= 8 && actiony {
        out.push(tr!("quillui-inline-chip-tasks"));
    }
    if words >= 3 {
        out.push(tr!("quillui-inline-chip-continue"));
    }
    if words >= 40 {
        out.push(tr!("quillui-inline-chip-summarize"));
    }
    if f.contains("reunion") || f.contains("meeting") {
        out.push(tr!("quillui-inline-chip-agenda"));
    }
    if words < 3 {
        let t = title.trim();
        if !t.is_empty() {
            out.push(tr!("quillui-inline-chip-draft", title = inline::short(t, 40)));
        }
        out.push(tr!("quillui-inline-chip-outline"));
    }
    if words >= 8 && !actiony {
        out.push(tr!("quillui-inline-chip-tasks"));
    }
    out.truncate(4);
    out
}

/// Fresh copies (new ids and uids, marked as Quill's) of `blocks`, the first at `depth`.
fn fresh(doc: &mut crate::doc::Doc, blocks: Vec<Block>, depth: u32, mark: &Value) -> Vec<DocBlock> {
    let base = blocks.first().map(|b| b.depth).unwrap_or(0);
    let mut out = prepare_blocks(blocks);
    for b in &mut out {
        let f = doc.new_block(Kind::Paragraph, 0, String::new());
        b.uid = f.uid;
        b.id = f.id;
        b.depth = (b.depth as i64 + depth as i64 - base as i64).clamp(0, 8) as u32;
        b.extra.remove("syncGroupId");
        mark_block(b, mark);
    }
    out
}

/// The mark fields of one accepted answer.
fn mark_of(fin: Option<&Finished>) -> Value {
    serde_json::json!({ "model": fin.map(iv::model_name).unwrap_or_default(), "at": wall_ms() })
}

fn mark_block(b: &mut DocBlock, mark: &Value) {
    b.extra.insert(MARK.into(), Value::Bool(true));
    if let Some(m) = mark.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        b.extra.insert(MARK_MODEL.into(), Value::from(m));
    }
    if let Some(at) = mark.get("at").and_then(Value::as_i64) {
        b.extra.insert(MARK_AT.into(), Value::from(at));
    }
    b.refresh();
}

/// The answer as blocks (Markdown → Folio, the same converter as Quill's `anadir_bloques`).
fn answer_blocks(text: &str) -> Vec<Block> {
    folio_quill::actions::markdown_blocks(text).into_iter().filter(|b| !(b.kind == "paragraph" && b.text.trim().is_empty())).collect()
}

/// Is `blocks` just text that fits in a line of the block it replaces (no list, no second paragraph)?
fn is_inline(blocks: &[Block]) -> bool {
    blocks.len() <= 1 && blocks.first().is_none_or(|b| b.kind == "paragraph")
}

// ---------------------------------------------------------------- the page

impl PageView {
    /// Refresh the cached state of Quill (called where the page has a context: editing, the `/` menu).
    pub(crate) fn quill_refresh_on(&mut self, cx: &App) -> Status {
        let st = iv::status(cx);
        self.quill.on = st.on();
        self.quill.draws = crate::quill::draw::offered(cx);
        st
    }

    /// The editor's hint and Space hook for the block just loaded (`start_editing`).
    pub(crate) fn quill_hint_for(&mut self, ix: usize, cx: &mut Context<Self>) {
        let on = self.quill_refresh_on(cx).on();
        let para = self.doc.blocks.get(ix).is_some_and(|b| matches!(b.kind, Kind::Paragraph));
        if let Some((e, _)) = &self.editor {
            e.update(cx, |e, _| e.set_hint(if on && para { Some(hint().into()) } else { None }, on && para));
        }
    }

    /// The editor must stay loaded while the menu's field has the focus.
    pub(crate) fn quill_holds_editor(&self) -> bool {
        self.quill.menu.is_some()
    }

    /// Ctrl+J and the toolbar button.
    pub(crate) fn on_quill_inline(&mut self, _: &QuillInline, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting() && self.editing_ix().is_none() {
            return cx.propagate(); // nothing to work on: the window opens the chat
        }
        self.quill_invoke(window, cx);
    }

    /// Open Quill on the selection, the selected blocks or the current line.
    pub fn quill_invoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.quill_refresh_on(cx) {
            Status::Off => return,
            Status::Setup => {
                iv::open_setup(cx);
                return;
            }
            Status::Ready { .. } => {}
        }
        if self.quill.prop.as_ref().is_some_and(|p| matches!(p.state, PState::Working(_) | PState::Streaming)) {
            return; // one at a time
        }
        // selected blocks: whole blocks (a run without gaps)
        if self.selecting() {
            let Some(text) = self.quill_sel_blocks() else { return };
            let old = text.iter().filter_map(|&i| block_line(&self.doc.blocks[i])).collect::<Vec<_>>().join("\n");
            let uids: Vec<u64> = text.iter().map(|&i| self.doc.blocks[i].uid).collect();
            let pos = self.quill_anchor_below(*text.last().unwrap_or(&0));
            self.quill_open_menu(Target::Blocks { uids, old }, pos, false, window, cx);
            return;
        }
        let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else { return };
        let b = &self.doc.blocks[ix];
        if !b.kind.is_text() {
            return;
        }
        let uid = b.uid;
        if sel.is_empty() && text.trim().is_empty() {
            self.quill_open_bar(uid, window, cx);
            return;
        }
        let target = if sel.is_empty() {
            Target::Blocks { uids: vec![uid], old: text.clone() }
        } else {
            let r = crate::text::clamp_char(&text, sel.start)..crate::text::clamp_char(&text, sel.end);
            Target::Text { uid, old: text[r.clone()].to_string(), range: r }
        };
        let pos = self
            .editor
            .as_ref()
            .and_then(|(e, _)| e.read(cx).caret_bounds())
            .map(|b| point(b.left(), b.bottom() + px(6.)))
            .unwrap_or_else(|| self.quill_anchor_below(ix));
        self.quill_open_menu(target, pos, false, window, cx);
    }

    /// The selected blocks Quill can work on: a run of text blocks without gaps (None otherwise).
    pub(crate) fn quill_sel_blocks(&self) -> Option<Vec<usize>> {
        let picked: Vec<usize> = self.visible.iter().copied().filter(|&i| self.is_selected(i)).collect();
        let contiguous = picked.windows(2).all(|w| self.visible_pos(w[1]) == self.visible_pos(w[0]).map(|p| p + 1));
        (!picked.is_empty() && contiguous && picked.iter().all(|&i| self.doc.blocks[i].kind.is_text())).then_some(picked)
    }

    /// Window position under block `ix` (where a menu opens when there is no caret).
    fn quill_anchor_below(&self, ix: usize) -> Point<Pixels> {
        self.row_for_block(ix)
            .and_then(|r| self.list_state.bounds_for_item(r))
            .map(|b| point(b.left() + px(48.), b.bottom() + px(4.)))
            .unwrap_or(self.ext.slash_anchor)
    }

    fn quill_field(&mut self, id: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextField> {
        let field = cx.new(|cx| TextField::plain(id, placeholder, cx).icon(IconName::Quill).max_chars(inline_limit()));
        let sub = cx.subscribe_in(&field, window, |this, _, ev: &FieldEvent, window, cx| this.quill_field_event(ev, window, cx));
        self.quill.field = Some((field.clone(), sub));
        field
    }

    fn quill_open_menu(&mut self, target: Target, pos: Point<Pixels>, page: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_slash(cx);
        self.quill.bar = None;
        self.quill.menu = Some(QMenu { target, pos, hl: 0, langs: page, page });
        let hold = tokens(cx).motion_fast;
        self.quill.menu_presence.set(true, hold, cx);
        let field = self.quill_field("quill-inline-menu", &if page { tr!("quillui-inline-ph-lang") } else { tr!("quillui-inline-ph-selection") }, window, cx);
        field.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    /// Close the menu; `restore`: put the caret back on the selection it was opened on.
    fn quill_close_menu(&mut self, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.quill.menu.take() else { return };
        self.quill.field = None;
        let hold = tokens(cx).motion_fast;
        self.quill.menu_presence.set(false, hold, cx);
        if restore {
            match m.target {
                Target::Text { uid, range, .. } => self.start_editing(uid, range, false, false, window, cx),
                Target::Blocks { uids, .. } if uids.len() == 1 => {
                    let len = self.doc.index_of(uids[0]).map(|i| self.doc.blocks[i].source.len()).unwrap_or(0);
                    self.start_editing(uids[0], len..len, false, false, window, cx);
                }
                // (the page translation: back to the line it was asked from, so Enter and Esc reach the proposal)
                _ => match self.editing.and_then(|u| Some((u, self.doc.index_of(u)?))) {
                    Some((uid, ix)) => {
                        let len = self.doc.blocks[ix].source.len();
                        self.start_editing(uid, len..len, false, false, window, cx);
                    }
                    None => self.focus(window, cx),
                },
            }
        }
        cx.notify();
    }

    /// The prompt bar on the empty line `uid` (Space, `/quill`, Ctrl+J there).
    pub(crate) fn quill_open_bar(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.quill_refresh_on(cx).on() {
            return;
        }
        if matches!(iv::status(cx), Status::Setup) {
            iv::open_setup(cx);
            return;
        }
        if self.quill.prop.as_ref().is_some_and(|p| matches!(p.state, PState::Working(_) | PState::Streaming)) {
            return;
        }
        self.close_slash(cx);
        self.quill.menu = None;
        self.quill.bar = Some(uid);
        self.quill.bar_epoch += 1;
        let field = self.quill_field("quill-inline-bar", &tr!("quillui-inline-ph-write"), window, cx);
        // the empty line stays as it is: the bar takes the focus
        if self.editing.is_some() {
            self.end_editing(None, cx);
        }
        field.update(cx, |f, cx| f.focus(window, cx));
        self.remeasure_uid(uid);
        cx.notify();
    }

    fn quill_close_bar(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.quill.bar.take() else { return };
        self.quill.field = None;
        self.remeasure_uid(uid);
        if refocus && self.doc.index_of(uid).is_some() {
            self.start_editing(uid, 0..0, false, false, window, cx);
        }
        cx.notify();
    }

    fn quill_field_event(&mut self, ev: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((field, _)) = &self.quill.field else { return };
        let value = field.read(cx).value().trim().to_string();
        match ev {
            FieldEvent::Changed => cx.notify(),
            FieldEvent::Escape => {
                if self.quill.menu.is_some() {
                    let langs = self.quill.menu.as_ref().is_some_and(|m| m.langs && !m.page);
                    if langs {
                        if let Some(m) = self.quill.menu.as_mut() {
                            m.langs = false;
                            m.hl = 2;
                        }
                        cx.notify();
                    } else {
                        self.quill_close_menu(true, window, cx);
                    }
                } else if self.quill.bar.is_some() {
                    self.quill_close_bar(true, window, cx);
                } else if let Some(p) = self.quill.prop.as_mut() {
                    p.adjusting = false;
                    self.quill.field = None;
                    self.quill_focus_back(window, cx);
                    cx.notify();
                }
            }
            FieldEvent::Submit => {
                if let Some(m) = self.quill.menu.as_ref() {
                    let (hl, langs, page) = (m.hl, m.langs, m.page);
                    if !value.is_empty() {
                        let target = m.target.clone();
                        let action = if page {
                            Action::TranslatePage(lang_from(&value))
                        } else if langs {
                            Action::Translate(lang_from(&value))
                        } else {
                            Action::Custom(value)
                        };
                        self.quill_close_menu(true, window, cx);
                        self.quill_run(target, action, window, cx);
                    } else {
                        self.quill_menu_pick(hl, window, cx);
                        let _ = (langs, page);
                    }
                } else if let Some(uid) = self.quill.bar {
                    if value.is_empty() {
                        return;
                    }
                    self.quill.bar = None;
                    self.quill.field = None;
                    self.quill_run(Target::Line { uid }, Action::Write(value), window, cx);
                } else if self.quill.prop.as_ref().is_some_and(|p| p.adjusting) {
                    if value.is_empty() {
                        return;
                    }
                    self.quill_adjust(value, window, cx);
                }
            }
        }
    }

    /// Run the highlighted (or clicked) entry of the menu.
    fn quill_menu_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.quill.menu.as_mut() else { return };
        if m.langs {
            let Some((id, _)) = inline::LANGS.get(i) else { return };
            let target = m.target.clone();
            let action = if m.page { Action::TranslatePage(id.to_string()) } else { Action::Translate(id.to_string()) };
            self.quill_close_menu(true, window, cx);
            self.quill_run(target, action, window, cx);
            return;
        }
        if i == 2 {
            m.langs = true;
            m.hl = 0;
            cx.notify();
            return;
        }
        let Some(action) = quick_action(i) else { return };
        let target = m.target.clone();
        self.quill_close_menu(true, window, cx);
        self.quill_run(target, action, window, cx);
    }

    /// `/quill` and «/Quill: traducir la página» (the typed `/query` is removed first).
    pub(crate) fn quill_slash(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let action = crate::slash::SlashAction::of_id(id);
        let (Some(ix), Some((text, sel)), Some(s)) = (self.editing_ix(), self.editor_state(cx), self.ext.slash.as_ref()) else {
            self.close_slash(cx);
            return;
        };
        let start = s.start.min(text.len());
        // where the menu opens: at the caret, read now (after the edit below the editor has no layout yet)
        let pos = self.editor.as_ref().and_then(|(e, _)| e.read(cx).caret_bounds()).map(|b| point(b.left(), b.bottom() + px(6.)));
        self.close_slash(cx);
        *self.ext.slash_recent.entry(id.to_string()).or_insert(0) += 1;
        let end = sel.end.clamp(start, text.len());
        let rest = format!("{}{}", &text[..start], &text[end..]);
        let uid = self.doc.blocks[ix].uid;
        // drop the `/quill` typed (one undo step of its own, like any other command)
        self.structural(window, cx, move |doc, now| {
            doc.edit_text(ix, &rest, sel, start..start, false, now);
            Some(Edited { caret: Caret { uid, sel: start..start } })
        });
        match action {
            Some(crate::slash::SlashAction::QuillTranslatePage) => {
                let pos = pos.unwrap_or_else(|| self.quill_anchor_below(ix));
                if matches!(self.quill_refresh_on(cx), Status::Setup) {
                    iv::open_setup(cx);
                    return;
                }
                self.quill_open_menu(Target::Page, pos, true, window, cx);
            }
            _ => {
                let empty = self.doc.index_of(uid).is_some_and(|i| self.doc.blocks[i].source.trim().is_empty());
                let open = if action == Some(crate::slash::SlashAction::QuillImage) { Self::draw_open } else { Self::quill_open_bar };
                if empty {
                    open(self, uid, window, cx);
                } else {
                    // text before the `/`: write on a new line under it
                    let made = std::rc::Rc::new(std::cell::Cell::new(None));
                    let sink = made.clone();
                    self.structural(window, cx, move |doc, now| {
                        let ix = doc.index_of(uid)?;
                        let depth = doc.blocks[ix].depth;
                        let b = doc.new_block(Kind::Paragraph, depth, String::new());
                        sink.set(Some(b.uid));
                        doc.insert_after(Some(ix), b, now)
                    });
                    if let Some(n) = made.get() {
                        open(self, n, window, cx);
                    }
                }
            }
        }
    }

    // -- running ------------------------------------------------------------------------------

    fn quill_request(&self, target: &Target, action: &Action) -> (Request, Vec<u64>) {
        let page = self.page_id.clone().map(|id| folio_quill::OpenPage { page_id: id, title: self.title.to_string() });
        let ix = target.uid().and_then(|u| self.doc.index_of(u));
        let here = match target {
            Target::Line { uid } => self.doc.index_of(*uid),
            _ => None,
        };
        let mut items = Vec::new();
        let mut texts = Vec::new();
        if matches!(target, Target::Page) {
            for &i in &self.visible {
                let b = &self.doc.blocks[i];
                if b.kind.is_text() && !b.source.trim().is_empty() && b.extra.get(MARK) != Some(&Value::Bool(true)) {
                    items.push(b.uid);
                    texts.push(b.source.clone());
                }
            }
        }
        let budget = if matches!(target, Target::Page) { 2000 } else { 12_000 };
        let req = Request {
            action: Some(action.clone()),
            page,
            page_text: page_text(&self.doc.blocks, ix, here, budget),
            target: target.old().to_string(),
            items: texts,
            adjust: None,
        };
        (req, items)
    }

    /// Start a request on `target`; the proposal shows under its block.
    pub(crate) fn quill_run(&mut self, target: Target, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let (req, items) = self.quill_request(&target, &action);
        if matches!(target, Target::Page) && items.is_empty() {
            return;
        }
        let sent = SentWith {
            selection: matches!(target, Target::Text { .. } | Target::Blocks { .. }),
            page_title: Some(self.title.to_string()),
            blocks: items.len(),
        };
        self.quill_discard(cx);
        self.quill.epoch += 1;
        self.quill.prop = Some(Prop {
            target,
            action,
            req,
            text: String::new(),
            state: PState::Working(tr!("quillui-inline-writing")),
            cancel: None,
            _task: None,
            fin: None,
            place: Default::default(),
            sent,
            adjusting: false,
            items,
            epoch: self.quill.epoch,
        });
        self.quill_start(window, cx);
        // (from the bar or the page menu nothing is being edited: Enter and Esc must reach the page)
        if self.editing.is_none() {
            self.focus(window, cx);
        }
    }

    /// (Re)send the proposal's request.
    fn quill_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.quill.prop.as_mut() else { return };
        p.text.clear();
        p.fin = None;
        p.state = PState::Working(if matches!(p.target, Target::Page) { tr!("quillui-inline-translating") } else { tr!("quillui-inline-writing") });
        let req = p.req.clone();
        self.quill.consent = None;
        match iv::start(req, cx) {
            Ok(started) => {
                let mut rx = started.rx;
                let epoch = self.quill.epoch;
                let task = cx.spawn_in(window, async move |this, cx| {
                    while let Some(msg) = rx.next().await {
                        let go_on = this.update(cx, |this, cx| this.quill_msg(epoch, msg, cx)).unwrap_or(false);
                        if !go_on {
                            break;
                        }
                    }
                });
                if let Some(p) = self.quill.prop.as_mut() {
                    p.cancel = Some(started.cancel);
                    p._task = Some(task);
                    p.place = started.place;
                }
            }
            Err(Blocked::Consent(kind)) => {
                if let Some(p) = self.quill.prop.as_mut() {
                    p.state = PState::Consent(kind);
                }
                // sent as soon as the sheet is accepted
                if let Some(hub) = iv::hub(cx) {
                    let sub = cx.observe_in(&hub, window, move |this, _, window, cx| {
                        let waiting = this.quill.prop.as_ref().is_some_and(|p| p.state == PState::Consent(kind));
                        if waiting && iv::has_consent(kind, cx) {
                            this.quill_start(window, cx);
                        }
                    });
                    self.quill.consent = Some(sub);
                }
            }
            Err(Blocked::Setup) | Err(Blocked::Off) => {
                self.quill.prop = None;
            }
        }
        self.quill_remeasure();
        cx.notify();
    }

    /// One message of the running request. Returns false once it is over.
    fn quill_msg(&mut self, epoch: usize, msg: Msg, cx: &mut Context<Self>) -> bool {
        if self.quill.epoch != epoch {
            return false;
        }
        let Some(p) = self.quill.prop.as_mut() else { return false };
        let over = match msg {
            Msg::Step(s) => {
                if !matches!(p.state, PState::Streaming) {
                    p.state = PState::Working(s);
                }
                false
            }
            Msg::Token(t) => {
                p.text.push_str(&t);
                p.state = PState::Streaming;
                false
            }
            Msg::Done(fin) => {
                p.state = PState::Done;
                p.fin = Some(fin);
                iv::touched(cx);
                crate::diag::debug("quill: editor: proposal ready on the page", &[("chars", p.text.chars().count().into())]);
                true
            }
            Msg::Failed(e) if e.kind == ErrorKind::Cancelled => {
                self.quill.prop = None;
                true
            }
            Msg::Failed(e) => {
                crate::diag::debug("quill: editor: showing the failure on the page", &[("kind", crate::quill::service::error_word(e.kind).into())]);
                p.state = PState::Failed(if e.message.trim().is_empty() { tr!("quillui-inline-failed") } else { e.message.clone() });
                true
            }
        };
        self.quill_remeasure();
        cx.notify();
        !over
    }

    fn quill_remeasure(&self) {
        let Some(p) = self.quill.prop.as_ref() else { return };
        let mut uids: Vec<u64> = p.target.uid().into_iter().collect();
        uids.extend(p.items.iter().copied());
        for u in uids {
            self.remeasure_uid(u);
        }
    }

    /// Stop and forget the proposal (nothing was written).
    pub(crate) fn quill_discard(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.quill.prop.take() else { return };
        if let Some(c) = &p.cancel {
            c.cancel();
        }
        self.quill.consent = None;
        if p.adjusting {
            self.quill.field = None;
        }
        let mut uids: Vec<u64> = p.target.uid().into_iter().collect();
        uids.extend(p.items.iter().copied());
        for u in uids {
            self.remeasure_uid(u);
        }
        cx.notify();
    }

    /// A new page is shown: nothing of Quill's stays.
    pub(crate) fn quill_reset(&mut self, cx: &mut Context<Self>) {
        self.quill_discard(cx);
        self.draw_drop();
        self.quill.menu = None;
        self.quill.bar = None;
        self.quill.field = None;
        self.quill.flash = None;
    }

    /// After any change of the page: a proposal whose place was deleted goes away.
    pub(crate) fn quill_check(&mut self, cx: &mut Context<Self>) {
        if self.quill.draw.as_ref().is_some_and(|d| self.doc.index_of(d.uid()).is_none()) {
            self.draw_drop();
        }
        if let Some(uid) = self.quill.bar
            && self.doc.index_of(uid).is_none()
        {
            self.quill.bar = None;
            self.quill.field = None;
        }
        let gone = match self.quill.prop.as_ref().map(|p| &p.target) {
            Some(Target::Text { uid, .. }) | Some(Target::Line { uid }) => self.doc.index_of(*uid).is_none(),
            Some(Target::Blocks { uids, .. }) => uids.iter().any(|u| self.doc.index_of(*u).is_none()),
            Some(Target::Page) => self.quill.prop.as_ref().is_some_and(|p| p.items.iter().all(|u| self.doc.index_of(*u).is_none())),
            None => false,
        };
        if gone {
            self.quill_discard(cx);
        }
    }

    fn quill_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.quill.prop.as_mut() else { return };
        if let Some(c) = p.cancel.take() {
            c.cancel();
        }
        p.adjusting = false;
        self.quill.field = None;
        self.quill.epoch += 1;
        if let Some(p) = self.quill.prop.as_mut() {
            p.epoch = self.quill.epoch;
        }
        self.quill_start(window, cx);
    }

    fn quill_open_adjust(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.quill.prop.as_mut() else { return };
        if p.state != PState::Done {
            return;
        }
        p.adjusting = true;
        let field = self.quill_field("quill-inline-adjust", &tr!("quillui-inline-ph-adjust"), window, cx);
        field.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    fn quill_adjust(&mut self, change: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.quill.prop.as_mut() else { return };
        let prev = inline::clean(&p.text, p.action.mode());
        p.req.adjust = Some((prev, change));
        p.adjusting = false;
        self.quill.field = None;
        self.quill.epoch += 1;
        if let Some(p) = self.quill.prop.as_mut() {
            p.epoch = self.quill.epoch;
        }
        self.quill_start(window, cx);
        self.quill_focus_back(window, cx);
    }

    /// Give the keyboard back to where the request came from (so Enter and Esc reach the proposal).
    fn quill_focus_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.quill.prop.as_ref().map(|p| p.target.clone()) {
            Some(Target::Text { uid, range, .. }) if self.doc.index_of(uid).is_some() => self.start_editing(uid, range.end..range.end, false, false, window, cx),
            _ => {
                if self.editing.is_some() {
                    self.end_editing(Some(window), cx);
                } else {
                    self.focus(window, cx);
                }
            }
        }
    }

    // -- keys ---------------------------------------------------------------------------------

    /// Enter / Esc typed in the editor: for the proposal when the caret is on its block. True if used.
    pub(crate) fn quill_editor_key(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.quill.prop.as_ref() else { return false };
        let here = match &p.target {
            Target::Text { uid, .. } | Target::Line { uid } => self.editing == Some(*uid),
            Target::Blocks { uids, .. } => self.editing.is_some_and(|e| uids.contains(&e)),
            Target::Page => true,
        };
        match ev {
            EditorEvent::Enter if here && p.state == PState::Done => {
                self.quill_accept(false, window, cx);
                true
            }
            EditorEvent::Escape if here => {
                self.quill_discard(cx);
                true
            }
            _ => false,
        }
    }

    /// Enter / Esc with the page focused (nothing being edited).
    pub(crate) fn quill_key_down(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // (in the editor Enter and Esc arrive as editor events: `quill_editor_key`)
        if self.quill.field.is_some() || self.editor_focused(window, cx) {
            return;
        }
        let Some(p) = self.quill.prop.as_ref() else { return };
        let m = ev.keystroke.modifiers;
        if m.control || m.platform || m.alt || m.shift {
            return;
        }
        match ev.keystroke.key.as_str() {
            "enter" if p.state == PState::Done => {
                cx.stop_propagation();
                self.quill_accept(false, window, cx);
            }
            "escape" => {
                cx.stop_propagation();
                self.quill_discard(cx);
            }
            _ => {}
        }
    }

    fn editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|(e, _)| gpui::Focusable::focus_handle(e.read(cx), cx).is_focused(window))
    }

    // -- accepting -----------------------------------------------------------------------------

    /// Apply the proposal: one change of the document (one Ctrl+Z), after a history snapshot. `below`: «Insertar
    /// debajo» instead of replacing the selection.
    fn quill_accept(&mut self, below: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.quill.prop.take() else { return };
        if p.state != PState::Done {
            self.quill.prop = Some(p);
            return;
        }
        self.quill.field = None;
        self.quill.consent = None;
        let mode = p.action.mode();
        let answer = inline::clean(&p.text, mode);
        let mark = mark_of(p.fin.as_ref());
        let label = format!("Quill: {}", p.action.label());
        if answer.trim().is_empty() {
            self.quill_remeasure_target(&p);
            cx.notify();
            return;
        }
        // the page as it was, in its history (reason «quill»), before the change goes to the writer
        if let (Some(w), Some(page)) = (self.writer.clone(), self.page_id.clone()) {
            let l = label.clone();
            let _ = w.run_job("quill-inline-snapshot", move |s| s.create_snapshot(&page, folio_store::SnapshotReason::Quill, Some(&l)).map(|_| ()));
        }
        let made = std::rc::Rc::new(std::cell::RefCell::new(Vec::<u64>::new()));
        let sink = made.clone();
        let target = p.target.clone();
        let items = p.items.clone();
        let pieces = if mode == Mode::Bilingual { inline::parse_bilingual(&p.text) } else { Vec::new() };
        let ok = self.structural(window, cx, move |doc, now| {
            let push = |v: &[DocBlock]| sink.borrow_mut().extend(v.iter().map(|b| b.uid));
            match (&target, mode) {
                (Target::Page, _) => {
                    let ixs: Vec<usize> = items.iter().filter_map(|u| doc.index_of(*u)).collect();
                    let (&first, &last) = (ixs.iter().min()?, ixs.iter().max()?);
                    let mut out = Vec::new();
                    let mut news = Vec::new();
                    for ix in first..=last {
                        let orig = doc.blocks[ix].clone();
                        out.push(orig.clone());
                        let Some(n) = items.iter().position(|u| *u == orig.uid) else { continue };
                        let Some(piece) = pieces.iter().find(|pc| pc.n == n + 1 && !pc.text.is_empty()) else { continue };
                        let f = doc.new_block(Kind::Paragraph, 0, String::new());
                        let mut tb = orig.clone();
                        tb.uid = f.uid;
                        tb.id = f.id;
                        tb.source = piece.text.clone();
                        tb.extra.remove("syncGroupId");
                        mark_block(&mut tb, &mark);
                        news.push(tb.clone());
                        out.push(tb);
                    }
                    if news.is_empty() {
                        return None;
                    }
                    push(&news);
                    let before = Caret { uid: doc.blocks[first].uid, sel: 0..0 };
                    let lastb = news.last()?;
                    let after = Caret { uid: lastb.uid, sel: lastb.source.len()..lastb.source.len() };
                    doc.splice(first, last + 1 - first, out, before, after.clone(), Class::Discrete, now);
                    Some(Edited { caret: after })
                }
                (Target::Text { uid, range, old }, Mode::Replace) if !below => {
                    let ix = doc.index_of(*uid)?;
                    let src = doc.blocks[ix].source.clone();
                    let r = if src.get(range.clone()) == Some(old.as_str()) {
                        range.clone()
                    } else {
                        let at = src.find(old.as_str())?;
                        at..at + old.len()
                    };
                    let blocks = answer_blocks(&answer);
                    let whole = src[..r.start].trim().is_empty() && src[r.end..].trim().is_empty();
                    if whole && !is_inline(&blocks) {
                        let depth = doc.blocks[ix].depth;
                        let new = fresh(doc, blocks, depth, &mark);
                        return replace_blocks(doc, ix, 1, new, push, now);
                    }
                    let core = blocks.first().map(|b| b.text.clone()).unwrap_or_else(|| answer.clone());
                    // the spaces around the selection stay (a selection ending in a space must not glue two words)
                    let sel = &src[r.clone()];
                    let (lead, trail) = if sel.trim().is_empty() { ("", "") } else { (&sel[..sel.len() - sel.trim_start().len()], &sel[sel.trim_end().len()..]) };
                    let text = format!("{lead}{}{trail}", core.trim());
                    let mut nb = doc.blocks[ix].clone();
                    nb.source = format!("{}{}{}", &src[..r.start], text, &src[r.end..]);
                    mark_block(&mut nb, &mark);
                    push(std::slice::from_ref(&nb));
                    let end = r.start + text.len();
                    let before = Caret { uid: *uid, sel: r.clone() };
                    let after = Caret { uid: *uid, sel: end..end };
                    doc.splice(ix, 1, vec![nb], before, after.clone(), Class::Discrete, now);
                    Some(Edited { caret: after })
                }
                (Target::Blocks { uids, .. }, Mode::Replace) if !below => {
                    let ixs: Vec<usize> = uids.iter().filter_map(|u| doc.index_of(*u)).collect();
                    let (&first, &last) = (ixs.iter().min()?, ixs.iter().max()?);
                    let blocks = answer_blocks(&answer);
                    let depth = doc.blocks[first].depth;
                    if is_inline(&blocks) && first == last {
                        let mut nb = doc.blocks[first].clone();
                        nb.source = blocks.first().map(|b| b.text.clone()).unwrap_or_else(|| answer.clone());
                        mark_block(&mut nb, &mark);
                        push(std::slice::from_ref(&nb));
                        let end = nb.source.len();
                        let caret = Caret { uid: nb.uid, sel: end..end };
                        doc.splice(first, 1, vec![nb], Caret { uid: uids[0], sel: 0..0 }, caret.clone(), Class::Discrete, now);
                        return Some(Edited { caret });
                    }
                    let new = fresh(doc, blocks, depth, &mark);
                    replace_blocks(doc, first, last + 1 - first, new, push, now)
                }
                (Target::Line { uid }, _) => {
                    let ix = doc.index_of(*uid)?;
                    let depth = doc.blocks[ix].depth;
                    let new = fresh(doc, answer_blocks(&answer), depth, &mark);
                    if doc.blocks[ix].source.trim().is_empty() {
                        replace_blocks(doc, ix, 1, new, push, now)
                    } else {
                        let at = doc.subtree_end(ix);
                        replace_blocks(doc, at, 0, new, push, now)
                    }
                }
                // «Convertir en tareas», «Explicar», «Insertar debajo»: under the block (after its children)
                (t, _) => {
                    let uid = t.uid()?;
                    let ix = doc.index_of(uid)?;
                    let depth = doc.blocks[ix].depth;
                    let new = fresh(doc, answer_blocks(&answer), depth, &mark);
                    let at = doc.subtree_end(ix);
                    replace_blocks(doc, at, 0, new, push, now)
                }
            }
        });
        self.quill_remeasure_target(&p);
        if ok {
            self.quill.flash_epoch += 1;
            self.quill.flash = Some((made.borrow().clone(), self.quill.flash_epoch));
            crate::diag::info("quill: editor: proposal accepted", &[]);
        } else {
            // its text changed meanwhile: nothing is applied, and it says so in place
            crate::diag::info("quill: editor: proposal not applied because the text changed while Quill was writing", &[]);
            let mut p = p;
            p.state = PState::Failed(tr!("quillui-inline-changed"));
            self.quill.prop = Some(p);
        }
        cx.notify();
    }

    fn quill_remeasure_target(&self, p: &Prop) {
        let mut uids: Vec<u64> = p.target.uid().into_iter().collect();
        uids.extend(p.items.iter().copied());
        for u in uids {
            self.remeasure_uid(u);
        }
    }

    // -- drawing ----------------------------------------------------------------------------------

    /// A block row with what Quill adds to it: the bar or the proposal under it, its margin mark, the glow.
    pub(crate) fn quill_row(&self, block: &DocBlock, el: AnyElement, weak: &gpui::WeakEntity<Self>, cx: &App) -> AnyElement {
        let t = tokens(cx).clone();
        let theme = cx.global::<crate::theme::Theme>();
        let pad = theme.content_pad_x;
        let uid = block.uid;
        let mut el = el;
        // the margin mark of a block Quill wrote
        if block.extra.get(MARK) == Some(&Value::Bool(true)) && self.quill.on {
            let model = block.extra.get(MARK_MODEL).and_then(Value::as_str).unwrap_or("").to_string();
            let when = block.extra.get(MARK_AT).and_then(Value::as_i64).map(|at| ago(at, wall_ms()));
            let mut tip = if matches!(block.kind, Kind::Image) { tr!("quillui-draw-badge") } else { tr!("quillui-inline-written-by") };
            if !model.is_empty() {
                tip.push_str(&format!(" · {model}"));
            }
            if let Some(w) = when {
                tip.push_str(&format!(" · {w}"));
            }
            let mark = div()
                .id(("quill-mark", uid as usize))
                .absolute()
                .left(pad - px(40.))
                .top(px(6.))
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .opacity(0.8)
                .hover(|s| s.opacity(1.).bg(t.surface_hover))
                .child(Icon::new(IconName::Quill).size(t.icon_xs).color(t.accent))
                .tooltip(folio_ui::primitives::Tooltip::text(tip));
            el = div().relative().w_full().child(el).child(mark).into_any_element();
        }
        // the glow of the blocks just accepted
        if let Some((uids, epoch)) = &self.quill.flash
            && uids.contains(&uid)
        {
            el = flash(el, uid, *epoch, &t);
        }
        let mut col: Vec<AnyElement> = Vec::new();
        let bar_here = self.quill.bar == Some(uid);
        let prop_here = self.quill.prop.as_ref().filter(|p| match &p.target {
            Target::Page => p.items.last() == Some(&uid) || p.items.contains(&uid),
            t => t.uid() == Some(uid),
        });
        // an empty line with the bar (or its proposal) shows only that
        let draw_here = self.quill.draw.as_ref().filter(|d| d.uid() == uid);
        let line_only = (bar_here || draw_here.is_some() || prop_here.is_some_and(|p| matches!(p.target, Target::Line { .. }))) && block.source.trim().is_empty();
        if !line_only {
            col.push(el);
        }
        if bar_here {
            col.push(self.quill_bar_el(&t, weak, cx));
        }
        if let Some(d) = draw_here {
            col.push(self.draw_el(d, weak, cx));
        }
        if let Some(p) = prop_here {
            col.push(self.quill_prop_el(p, uid, &t, weak, cx));
        }
        if col.len() == 1 {
            return col.pop().unwrap_or_else(|| div().into_any_element());
        }
        div().w_full().flex().flex_col().children(col).into_any_element()
    }

    fn quill_bar_el(&self, t: &folio_ui::Tokens, weak: &gpui::WeakEntity<Self>, cx: &App) -> AnyElement {
        let theme = cx.global::<crate::theme::Theme>();
        let weak = weak.clone();
        let field = self.quill.field.as_ref().map(|(f, _)| f.clone());
        let page_chips = chips(&self.doc.blocks, &self.title);
        let mut chip_row = div().flex().flex_wrap().gap(t.space_1_5).pt(t.space_1_5).pl(t.space_1);
        for (i, c) in page_chips.into_iter().enumerate() {
            let w = weak.clone();
            let prompt = c.clone();
            chip_row = chip_row.child(
                folio_ui::tap(("quill-chip", i))
                    .px(t.space_2_5)
                    .py(px(3.))
                    .rounded(t.radius_full)
                    .border_1()
                    .border_color(t.border_strong)
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent_border).text_color(t.text))
                    .child(c)
                    .on_click(move |_, window, cx| {
                        let prompt = prompt.clone();
                        w.update(cx, |p, cx| {
                            if let Some(uid) = p.quill.bar.take() {
                                p.quill.field = None;
                                p.quill_run(Target::Line { uid }, Action::Write(prompt), window, cx);
                            }
                        })
                        .ok();
                    }),
            );
        }
        let send = {
            let w = weak.clone();
            div()
                .id("quill-bar-send")
                .size(px(28.))
                .flex_none()
                .rounded(t.radius_md)
                .bg(t.accent)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(Icon::new(IconName::ArrowUp).size(t.icon_sm).color(t.on_accent))
                .on_click(move |_, window, cx| {
                    w.update(cx, |p, cx| {
                        let v = p.quill.field.as_ref().map(|(f, _)| f.read(cx).value().trim().to_string()).unwrap_or_default();
                        if let (Some(uid), false) = (p.quill.bar, v.is_empty()) {
                            p.quill.bar = None;
                            p.quill.field = None;
                            p.quill_run(Target::Line { uid }, Action::Write(v), window, cx);
                        }
                    })
                    .ok();
                })
        };
        let bar = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .children(field.map(|f| div().flex_1().min_w_0().child(f)))
            .child(send);
        let body = div()
            .w_full()
            .px(theme.content_pad_x)
            .py(t.space_1)
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(bar)
            .child(chip_row);
        slide_in(body, replay_id("quill-bar", self.quill.bar_epoch), t, Edge::Top, px(6.), t.motion_slow).into_any_element()
    }

    fn quill_prop_el(&self, p: &Prop, uid: u64, t: &folio_ui::Tokens, weak: &gpui::WeakEntity<Self>, cx: &App) -> AnyElement {
        let theme = cx.global::<crate::theme::Theme>();
        let weak = weak.clone();
        let mode = p.action.mode();
        let writing = matches!(p.state, PState::Working(_) | PState::Streaming);
        // translations: the piece of this block only; the controls go under the last one
        if mode == Mode::Bilingual {
            let n = p.items.iter().position(|u| *u == uid).map(|n| n + 1);
            let pieces = inline::parse_bilingual(&p.text);
            let piece = n.and_then(|n| pieces.into_iter().find(|pc| pc.n == n));
            let last = p.items.last() == Some(&uid);
            let mut boxed = proposal_box(t);
            let mut any = false;
            if let Some(pc) = piece {
                any = true;
                boxed = boxed.child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_end()
                        .flex_wrap()
                        .child(div().min_w_0().flex_shrink(1.).rounded(t.radius_xs).bg(t.accent_soft).px(px(2.)).child(pc.text.clone()))
                        .when(!pc.done && writing, |d| d.child(pen(("quill-pen", uid as usize), t))),
                );
            }
            if last {
                any = true;
                if !matches!(p.state, PState::Streaming) || p.text.is_empty() {
                    boxed = boxed.children(self.quill_status_el(p, t, weak.clone()));
                }
                boxed = boxed.children(self.quill_actions_el(p, t, weak, cx));
            }
            if !any {
                return div().into_any_element();
            }
            let el = div().w_full().px(theme.content_pad_x).py(px(2.)).child(boxed);
            return slide_in(el, replay_id(format!("quill-prop-{uid}"), p.epoch), t, Edge::Top, px(6.), t.motion_slow).into_any_element();
        }
        let mut boxed = proposal_box(t);
        if mode == Mode::Replace && !p.target.old().is_empty() {
            boxed = boxed.child(div().min_w_0().text_color(t.text_faint).line_through().child(inline::short(p.target.old(), 600)));
        }
        let text = inline::clean(&p.text, mode);
        if !text.is_empty() {
            let mut lines = div().flex().flex_col().gap(px(2.));
            let all: Vec<&str> = text.lines().collect();
            let n = all.len();
            for (i, l) in all.into_iter().enumerate() {
                let (glyph, body) = line_glyph(l);
                let mut row = div().flex().items_start().gap(t.space_1_5);
                if let Some(g) = glyph {
                    row = row.child(div().flex_none().pt(px(4.)).child(g.render(t)));
                }
                let mut tx = div().flex_1().min_w_0().flex().flex_wrap().items_end().child(div().min_w_0().flex_shrink(1.).rounded(t.radius_xs).bg(t.accent_soft).px(px(2.)).child(body.to_string()));
                if i + 1 == n && writing {
                    tx = tx.child(pen(("quill-pen", uid as usize), t));
                }
                row = row.child(tx);
                lines = lines.child(row);
            }
            boxed = boxed.child(lines);
        }
        if !matches!(p.state, PState::Streaming) || text.is_empty() {
            boxed = boxed.children(self.quill_status_el(p, t, weak.clone()));
        }
        boxed = boxed.children(self.quill_actions_el(p, t, weak, cx));
        let el = div().w_full().px(theme.content_pad_x).py(px(2.)).child(boxed);
        slide_in(el, replay_id(format!("quill-prop-{uid}"), p.epoch), t, Edge::Top, px(6.), t.motion_slow).into_any_element()
    }

    /// «Quill está escribiendo…», an error, or the consent wait.
    fn quill_status_el(&self, p: &Prop, t: &folio_ui::Tokens, weak: gpui::WeakEntity<Self>) -> Option<AnyElement> {
        match &p.state {
            PState::Working(s) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent).spin(!t.reduce_motion))
                    .child(s.clone())
                    .into_any_element(),
            ),
            PState::Streaming | PState::Done => None,
            PState::Failed(msg) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.danger_text)
                    .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger))
                    .child(msg.clone())
                    .into_any_element(),
            ),
            PState::Consent(kind) => {
                let kind = *kind;
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .text_size(t.text_sm)
                        .text_color(t.text_muted)
                        .child(Icon::new(IconName::Cloud).size(t.icon_sm).color(t.warning))
                        .child(tr!("quillui-inline-consent", provider = kind.label()))
                        .child(Button::new("quill-consent-again", tr!("quillui-inline-consent-see")).sm().ghost().on_click(move |_, window, cx| {
                            weak.update(cx, |p, cx| p.quill_start(window, cx)).ok();
                        }))
                        .into_any_element(),
                )
            }
        }
    }

    /// The action row: while writing «Detener (Esc)»; once done Aceptar / Descartar / Reintentar / Ajustar… and the
    /// egress icon.
    fn quill_actions_el(&self, p: &Prop, t: &folio_ui::Tokens, weak: gpui::WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space_1_5)
                .mt(t.space_1_5)
                .pt(t.space_1_5)
                .border_t_1()
                .border_color(t.accent_border)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
        };
        let w = weak.clone();
        let discard = move |label: String| {
            let w = w.clone();
            Button::new("quill-discard", label).sm().icon(IconName::X).on_click(move |_, _, cx| {
                w.update(cx, |p, cx| p.quill_discard(cx)).ok();
            })
        };
        match &p.state {
            PState::Working(_) | PState::Streaming => Some(row().child(discard(tr!("quillui-inline-stop"))).child(Kbd::new("Esc")).into_any_element()),
            PState::Consent(_) => Some(row().child(discard(tr!("quillui-inline-discard"))).into_any_element()),
            PState::Failed(_) => {
                let w = weak.clone();
                Some(
                    row()
                        .child(Button::new("quill-retry", tr!("quillui-inline-retry")).sm().icon(IconName::RefreshCw).on_click(move |_, window, cx| {
                            w.update(cx, |p, cx| p.quill_retry(window, cx)).ok();
                        }))
                        .child(discard(tr!("quillui-inline-discard")))
                        .into_any_element(),
                )
            }
            PState::Done if p.adjusting => {
                let field = self.quill.field.as_ref().map(|(f, _)| f.clone());
                let (w1, w2) = (weak.clone(), weak.clone());
                Some(
                    row()
                        .children(field.map(|f| div().w(px(260.)).child(f)))
                        .child(Button::new("quill-adjust-go", tr!("quillui-inline-redo")).sm().primary().icon(IconName::ArrowUp).on_click(move |_, window, cx| {
                            w1.update(cx, |p, cx| {
                                let v = p.quill.field.as_ref().map(|(f, _)| f.read(cx).value().trim().to_string()).unwrap_or_default();
                                if !v.is_empty() {
                                    p.quill_adjust(v, window, cx);
                                }
                            })
                            .ok();
                        }))
                        .child(Button::new("quill-adjust-cancel", tr!("common-cancel")).sm().ghost().on_click(move |_, window, cx| {
                            w2.update(cx, |p, cx| {
                                if let Some(pr) = p.quill.prop.as_mut() {
                                    pr.adjusting = false;
                                }
                                p.quill.field = None;
                                p.quill_focus_back(window, cx);
                                cx.notify();
                            })
                            .ok();
                        }))
                        .into_any_element(),
                )
            }
            PState::Done => {
                let mode = p.action.mode();
                let accept_label = match (mode, &p.target) {
                    (Mode::Replace, _) => tr!("quillui-inline-replace"),
                    (Mode::Bilingual, _) => tr!("quillui-inline-insert-translations"),
                    _ => {
                        let n = answer_blocks(&inline::clean(&p.text, mode)).len();
                        let tasks = answer_blocks(&inline::clean(&p.text, mode)).iter().all(|b| b.kind == "todo");
                        match (n, tasks) {
                            (n, true) if n >= 1 => tr!("quillui-inline-insert-tasks", count = n),
                            _ => tr!("quillui-inline-accept"),
                        }
                    }
                };
                let (w1, w2, w3, w4) = (weak.clone(), weak.clone(), weak.clone(), weak.clone());
                let mut r = row().child(
                    Button::new("quill-accept", accept_label).sm().primary().icon(IconName::Check).on_click(move |_, window, cx| {
                        w1.update(cx, |p, cx| p.quill_accept(false, window, cx)).ok();
                    }),
                );
                r = r.child(Kbd::new("Enter"));
                if mode == Mode::Replace {
                    r = r.child(Button::new("quill-below", tr!("quillui-inline-insert-below")).sm().ghost().on_click(move |_, window, cx| {
                        w4.update(cx, |p, cx| p.quill_accept(true, window, cx)).ok();
                    }));
                }
                r = r
                    .child(discard(tr!("quillui-inline-discard")))
                    .child(Button::new("quill-retry", tr!("quillui-inline-retry")).sm().ghost().icon(IconName::RefreshCw).on_click(move |_, window, cx| {
                        w2.update(cx, |p, cx| p.quill_retry(window, cx)).ok();
                    }))
                    .child(Button::new("quill-adjust", tr!("quillui-inline-adjust")).sm().ghost().icon(IconName::SlidersHorizontal).on_click(move |_, window, cx| {
                        w3.update(cx, |p, cx| p.quill_open_adjust(window, cx)).ok();
                    }))
                    .child(div().flex_1());
                if p.fin.as_ref().is_some_and(|f| f.truncated) {
                    r = r.child(div().child(tr!("quillui-inline-cut")));
                }
                if let Some(fin) = &p.fin {
                    r = r.child(iv::egress_icon(format!("quill-inline-egress-{}", p.epoch), fin, &p.place, &p.sent, cx));
                }
                Some(r.into_any_element())
            }
        }
    }

    /// The menu over the page (selection) or the language picker of «traducir la página».
    pub(crate) fn render_quill_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.quill.menu_presence.mounted() {
            return None;
        }
        let m = self.quill.menu.as_ref()?;
        let t = tokens(cx).clone();
        let weak = cx.entity().downgrade();
        let status = iv::status(cx);
        let item = |i: usize, icon: IconName, label: String, hl: bool, trailing: Option<&'static str>| {
            let w = weak.clone();
            div()
                .id(("quill-menu-item", i))
                .flex()
                .items_center()
                .gap(t.space_2_5)
                .px(t.space_3)
                .py(px(6.))
                .text_size(t.text_sm)
                .text_color(if hl { t.text } else { t.text_secondary })
                .when(hl, |d| d.bg(t.surface_hover))
                .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                .cursor_pointer()
                .child(Icon::new(icon).size(t.icon_sm).color(if hl { t.accent } else { t.text_muted }))
                .child(div().flex_1().child(label))
                .children(trailing.map(|k| div().text_xs().text_color(t.text_faint).child(k)))
                .on_click(move |_, window, cx| {
                    w.update(cx, |p, cx| p.quill_menu_pick(i, window, cx)).ok();
                })
        };
        let group = |label: &str| div().px(t.space_3).pt(t.space_1_5).pb(px(2.)).text_size(t.text_2xs).text_color(t.text_faint).child(label.to_uppercase());
        let mut body = div().flex().flex_col().py(t.space_1_5);
        if m.langs {
            let w = weak.clone();
            if !m.page {
                body = body.child(
                    folio_ui::tap("quill-menu-back")
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .px(t.space_3)
                        .py(px(4.))
                        .text_size(t.text_xs)
                        .text_color(t.text_muted)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text))
                        .child(Icon::new(IconName::ChevronLeft).size(t.icon_xs))
                        .child(tr!("quillui-inline-translate"))
                        .on_click(move |_, _, cx| {
                            w.update(cx, |p, cx| {
                                if let Some(m) = p.quill.menu.as_mut() {
                                    m.langs = false;
                                    m.hl = 2;
                                }
                                cx.notify();
                            })
                            .ok();
                        }),
                );
            } else {
                body = body.child(group(&tr!("quillui-inline-translate-page-to")));
            }
            for (i, (id, _)) in inline::LANGS.iter().enumerate() {
                let mut label = inline::lang_name(id);
                if let Some(first) = label.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                body = body.child(item(i, IconName::Languages, label, i == m.hl, None));
            }
        } else {
            body = body.child(group(&tr!("quillui-inline-group-change")));
            for (i, (icon, label)) in quick().iter().enumerate() {
                if i == 3 {
                    body = body.child(group(&tr!("quillui-inline-group-add")));
                }
                let trailing = match i {
                    0 => Some("Enter"),
                    2 => Some("›"),
                    _ => None,
                };
                body = body.child(item(i, *icon, label.to_string(), i == m.hl, trailing));
            }
        }
        let foot = match &status {
            Status::Ready { model, local } => if *local { tr!("quillui-inline-foot-local", model = model.as_str()) } else { tr!("quillui-inline-foot-remote", model = model.as_str()) },
            _ => String::new(),
        };
        let field = self.quill.field.as_ref().map(|(f, _)| f.clone());
        let w = weak.clone();
        let menu = div()
            .w(px(340.))
            .flex()
            .flex_col()
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .overflow_hidden()
            .font_family(t.sans.clone())
            .children(field.map(|f| div().p(t.space_2).border_b_1().border_color(t.border).child(f)))
            .child(div().id("quill-menu-body").max_h(px(320.)).overflow_y_scroll().child(body))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .px(t.space_3)
                    .py(px(7.))
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(t.text_2xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::Quill).size(t.icon_xs).color(t.text_faint))
                    .child(foot)
                    .child(div().flex_1())
                    .child(Kbd::new(crate::wording::shortcut("Mod+J"))),
            );
        let wrapper = div()
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(move |_, window, cx| {
                w.update(cx, |p, cx| p.quill_close_menu(true, window, cx)).ok();
            })
            .capture_key_down({
                let w = weak.clone();
                move |ev, _, cx| {
                    let key = ev.keystroke.key.as_str();
                    if key != "up" && key != "down" {
                        return;
                    }
                    cx.stop_propagation();
                    let up = key == "up";
                    w.update(cx, |p, cx| {
                        if let Some(m) = p.quill.menu.as_mut() {
                            let n = if m.langs { inline::LANGS.len() } else { 5 };
                            m.hl = if up { (m.hl + n - 1) % n } else { (m.hl + 1) % n };
                            cx.notify();
                        }
                    })
                    .ok();
                }
            })
            .child(menu);
        let epoch = self.quill.menu_presence.epoch();
        let body = if self.quill.menu_presence.is_open() {
            pop_in(wrapper, replay_id("quill-menu-in", epoch), &t).into_any_element()
        } else {
            leave(wrapper, replay_id("quill-menu-out", epoch), &t, Edge::Bottom, px(6.)).into_any_element()
        };
        Some(
            deferred(anchored().position(m.pos).anchor(Anchor::TopLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body))
                .with_priority(2)
                .into_any_element(),
        )
    }
}

/// Replace `remove` blocks at `at` with `new` (one splice); the caret goes to the end of the last new block.
fn replace_blocks(doc: &mut crate::doc::Doc, at: usize, remove: usize, new: Vec<DocBlock>, push: impl Fn(&[DocBlock]), now: u64) -> Option<Edited> {
    let last = new.last()?;
    let after = Caret { uid: last.uid, sel: last.source.len()..last.source.len() };
    let before = Caret { uid: doc.blocks.get(at.min(doc.blocks.len().saturating_sub(1))).map_or(last.uid, |b| b.uid), sel: 0..0 };
    push(&new);
    doc.splice(at, remove, new, before, after.clone(), Class::Discrete, now);
    Some(Edited { caret: after })
}

/// The longest text the menu and the bar accept.
fn inline_limit() -> usize {
    600
}

/// A typed language: a code or a Spanish name of [`inline::LANGS`], else the text itself.
fn lang_from(s: &str) -> String {
    let f = crate::slash::fold(s.trim());
    inline::LANGS
        .iter()
        .find(|(id, name)| {
            let en = folio_i18n::tr_in(folio_i18n::Lang::En, &format!("quillui-inline-lang-{id}"), None);
            *id == f || [*name, en.as_str()].iter().any(|n| crate::slash::fold(n) == f || crate::slash::fold(n).starts_with(&f))
        })
        .map(|(id, _)| id.to_string())
        .unwrap_or_else(|| s.trim().to_string())
}

/// The framed box of a proposal (accent line on the left, soft accent background).
fn proposal_box(t: &folio_ui::Tokens) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .pl(t.space_3_5)
        .pr(t.space_3)
        .py(t.space_1_5)
        .border_l_2()
        .border_color(t.accent)
        .rounded_r(t.radius_md)
        .bg(t.accent_faint)
        .text_color(t.text)
}

/// The pen at the end of the text being written (bobs; still with «Reducir movimiento»).
fn pen(id: (&'static str, usize), t: &folio_ui::Tokens) -> AnyElement {
    let icon = div().relative().ml(px(3.)).child(Icon::new(IconName::Feather).size(t.icon_sm).color(t.accent));
    if t.reduce_motion {
        return icon.into_any_element();
    }
    icon.with_animation(
        gpui::ElementId::NamedInteger(id.0.into(), id.1 as u64),
        gpui::Animation::new(Duration::from_millis(900)).repeat(),
        |d, v| {
            let s = (v * std::f32::consts::TAU).sin();
            d.top(px(-1.5 * s.abs())).left(px(s))
        },
    )
    .into_any_element()
}

/// The glow of a block just accepted (fades out; with «Reducir movimiento» a still mark that goes at once).
fn flash(el: AnyElement, uid: u64, epoch: usize, t: &folio_ui::Tokens) -> AnyElement {
    let glow = t.accent_soft;
    if t.reduce_motion {
        return el;
    }
    let clear = gpui::Hsla { a: 0., ..glow };
    div()
        .rounded(t.radius_md)
        .bg(glow)
        .child(el)
        .with_animation(
            replay_id(format!("quill-flash{uid}"), epoch),
            gpui::Animation::new(Duration::from_millis(1200)).with_easing(folio_ui::motion::Ease::Out.func()),
            move |d, v| d.bg(folio_ui::motion::blend(glow, clear, v)),
        )
        .into_any_element()
}

/// A line's list glyph in the proposal (task box, bullet) and its text without the marker.
enum Glyph {
    Task(bool),
    Bullet,
}

impl Glyph {
    fn render(&self, t: &folio_ui::Tokens) -> AnyElement {
        match self {
            Glyph::Task(done) => div()
                .size(px(13.))
                .rounded(px(3.))
                .border_1()
                .border_color(t.text_muted)
                .when(*done, |d| d.bg(t.accent).border_color(t.accent))
                .into_any_element(),
            Glyph::Bullet => div().mt(px(3.)).size(px(5.)).rounded_full().bg(t.text_muted).into_any_element(),
        }
    }
}

fn line_glyph(l: &str) -> (Option<Glyph>, &str) {
    let s = l.trim_start();
    for (p, g) in [("- [ ] ", Glyph::Task(false)), ("- [x] ", Glyph::Task(true)), ("* [ ] ", Glyph::Task(false))] {
        if let Some(rest) = s.strip_prefix(p) {
            return (Some(g), rest);
        }
    }
    if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
        return (Some(Glyph::Bullet), rest);
    }
    (None, l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::prepare_blocks;

    fn blocks(items: &[(&str, &str)]) -> Vec<DocBlock> {
        prepare_blocks(items.iter().enumerate().map(|(i, (k, t))| Block { id: format!("b{i}"), kind: k.to_string(), text: t.to_string(), depth: 0, checked: None, extra: Default::default() }).collect())
    }

    #[test]
    fn page_text_marks_the_line_and_keeps_kinds() {
        let b = blocks(&[("h1", "Plan"), ("todo", "Revisar"), ("paragraph", ""), ("bullet", "uno")]);
        let s = page_text(&b, Some(2), Some(2), 10_000);
        assert_eq!(s, "# Plan\n- [ ] Revisar\n\u{E000}\n- uno");
    }

    #[test]
    fn page_text_keeps_the_lines_around_the_block_when_long() {
        let items: Vec<(&str, String)> = (0..200).map(|i| ("paragraph", format!("línea número {i}"))).collect();
        let refs: Vec<(&str, &str)> = items.iter().map(|(k, t)| (*k, t.as_str())).collect();
        let b = blocks(&refs);
        let s = page_text(&b, Some(150), None, 400);
        assert!(s.contains("línea número 150"));
        assert!(s.starts_with("[…]") && s.ends_with("[…]"));
        assert!(s.len() < 600);
    }

    #[test]
    fn chips_follow_the_page() {
        let empty = blocks(&[("paragraph", "")]);
        assert!(chips(&empty, "Reunión con diseño").iter().any(|c| c.contains("borrador")));
        let notes = blocks(&[("paragraph", "Hablamos del panel derecho y de la mascota de Quill."), ("paragraph", "Quedó pendiente revisar los iconos y el tema claro.")]);
        let c = chips(&notes, "Reunión con diseño");
        assert_eq!(c[0], "Saca las tareas de esta nota");
        assert!(c.contains(&"Prepara el orden del día".to_string()));
        assert!(c.len() <= 4);
    }

    #[test]
    fn answers_become_blocks_and_inline_text_stays_inline() {
        assert!(is_inline(&answer_blocks("Una frase mejorada.")));
        let t = answer_blocks("- [ ] Uno\n- [ ] Dos");
        assert_eq!(t.len(), 2);
        assert!(t.iter().all(|b| b.kind == "todo"));
        assert!(!is_inline(&t));
    }

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(ago(0, 30_000), "hace un momento");
        assert_eq!(ago(0, 5 * 60_000), "hace 5 min");
        assert_eq!(ago(0, 2 * 3_600_000), "hace 2 h");
        assert_eq!(ago(0, 86_400_000), "hace 1 día");
        assert_eq!(ago(0, 3 * 86_400_000), "hace 3 días");
    }

    #[test]
    fn typed_languages() {
        assert_eq!(lang_from("francés"), "fr");
        assert_eq!(lang_from("ingl"), "en");
        assert_eq!(lang_from("de"), "de");
        assert_eq!(lang_from("klingon"), "klingon");
    }
}
