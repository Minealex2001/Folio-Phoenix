//! Quill inside a page (the desktop's `page_quill.rs` and `quill/inline.rs`): it proposes, and nothing is written
//! until it is accepted.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_i18n::tr;
use folio_llm::{CancelToken, ChatEvent, ChatRequest, ErrorKind, LlmError, ProviderKind};
use folio_quill::OpenPage;
use folio_quill::providers::error_word;
use folio_quill::retrieve::{RetrieveOptions, retrieve_pages};
use folio_quill::writer::{self, Action, MARK, MARK_AT, MARK_MODEL, Mode, Request};
use folio_store::{BlockPatch, SnapshotReason, Store};
use serde_json::Value;

use super::{Prefs, allowed, given, place_of, said, setup};
use crate::page::{self, TEXTS};
use crate::props::Named;
use crate::{Notebook, Problem, Result, lock};
use folio_quill::tasks::Task;

const LETTERS: Duration = Duration::from_millis(60);

/// What is asked for in a page.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum WriterWhat {
    Improve,
    Shorter,
    Translate { to: String },
    Tasks,
    Explain,
    /// Something else, about the words chosen.
    Custom { ask: String },
    /// Something new, where the cursor is.
    Write { ask: String },
    TranslatePage { to: String },
}

impl From<WriterWhat> for Action {
    fn from(w: WriterWhat) -> Action {
        match w {
            WriterWhat::Improve => Action::Improve,
            WriterWhat::Shorter => Action::Shorter,
            WriterWhat::Translate { to } => Action::Translate(to),
            WriterWhat::Tasks => Action::Tasks,
            WriterWhat::Explain => Action::Explain,
            WriterWhat::Custom { ask } => Action::Custom(ask),
            WriterWhat::Write { ask } => Action::Write(ask),
            WriterWhat::TranslatePage { to } => Action::TranslatePage(to),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WriterState {
    Working,
    Done,
    Failed,
    Stopped,
}

/// A proposal, as it is now.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WriterLook {
    pub state: WriterState,
    /// «Mejorar redacción».
    pub name: String,
    /// What it is doing, before there are words.
    pub doing: String,
    /// Markdown.
    pub text: String,
    /// What it is about, when it would take its place.
    pub old: Option<String>,
    pub why: Option<String>,
    /// «Mistral AI (UE)».
    pub by: String,
    pub local: bool,
    /// It was cut: the end may be missing.
    pub cut: bool,
}

/// Told, from another thread, of each change of a proposal.
#[uniffi::export(with_foreign)]
pub trait WriterInk: Send + Sync {
    fn look(&self, now: WriterLook);
}

struct Now {
    look: WriterLook,
    adjust: Option<(String, String)>,
    cancel: CancelToken,
}

#[derive(uniffi::Object)]
pub struct QuillWriter {
    notebook: Weak<Notebook>,
    page: String,
    blocks: Vec<String>,
    /// The words chosen in the only block, and where they start (UTF-8).
    words: Option<(usize, String)>,
    action: Action,
    /// The blocks a translation of the page is of.
    items: Mutex<Vec<String>>,
    now: Mutex<Now>,
    ink: Arc<dyn WriterInk>,
}

#[uniffi::export]
pub fn writer_languages() -> Vec<Named> {
    writer::LANGS.iter().map(|(id, _)| Named { id: id.to_string(), name: writer::lang_name(id) }).collect()
}

/// A block as one line of the page the model reads.
fn line(b: &Block) -> Option<String> {
    let (gap, t) = ("  ".repeat(b.depth.min(8) as usize), b.text.trim_end());
    Some(match b.kind.as_str() {
        "h1" => format!("# {t}"),
        "h2" => format!("## {t}"),
        "h3" => format!("### {t}"),
        "bullet" | "toggle" => format!("{gap}- {t}"),
        "numbered" => format!("{gap}1. {t}"),
        "todo" => format!("{gap}- [{}] {t}", if b.checked == Some(true) { "x" } else { " " }),
        "quote" | "callout" => format!("> {t}"),
        "paragraph" => format!("{gap}{t}"),
        "code" => format!("```\n{t}\n```"),
        "divider" => "---".into(),
        "task" => format!("{gap}- [ ] {}", words_of(b)),
        _ => return None,
    })
}

/// What is written in it.
fn words_of(b: &Block) -> String {
    if b.kind != "task" {
        return b.text.clone();
    }
    serde_json::from_str::<Value>(&b.text).ok().and_then(|v| Some(v["title"].as_str()?.to_string())).unwrap_or_default()
}

fn has_words(b: &Block) -> bool {
    TEXTS.contains(&b.kind.as_str()) && !b.text.trim().is_empty()
}

fn by_quill(b: &Block) -> bool {
    b.extra.get(MARK) == Some(&Value::Bool(true))
}

fn utf8_at(s: &str, units: u32) -> usize {
    let mut left = units as usize;
    s.char_indices().find_map(|(i, c)| if left == 0 { Some(i) } else { left = left.saturating_sub(c.len_utf16()); None }).unwrap_or(s.len())
}

#[uniffi::export]
impl Notebook {
    /// What could be asked for in an empty line of this page.
    pub fn writer_ideas(&self, page: String) -> Result<Vec<String>> {
        self.read(|s| {
            let text: Vec<String> = s.load_blocks(&page)?.into_iter().filter(has_words).map(|b| b.text).collect();
            let title = s.page_title(&page)?.unwrap_or_default();
            Ok(writer::chips(&text.join(" "), &title))
        })
    }

    /// Ask for it. `blocks`: what it is about, or the empty line to write in. `from`, `to`: the letters chosen in the
    /// only block (as Kotlin counts), or the same number twice. `None`: this notebook has not said yes to where it would go
    /// ([`Notebook::quill_allow`]), or Quill has nothing to answer with.
    pub fn quill_write(self: Arc<Self>, page: String, blocks: Vec<String>, from: u32, to: u32, what: WriterWhat, ink: Arc<dyn WriterInk>) -> Result<Option<Arc<QuillWriter>>> {
        let me = self.inner()?;
        let p = Prefs::read(&me).of(Task::Editor);
        if p.off {
            return Err(Problem::Other { text: p.nobody() });
        }
        if !self.quill_allowed_for(Task::Editor.id().into())? {
            return Ok(None);
        }
        let action = Action::from(what);
        let (words, old) = self.read(|s| {
            ensure!(s.may(folio_store::roles::Action::Edit), "only to read");
            let all: Vec<Block> = s.load_blocks(&page)?.into_iter().filter(|b| blocks.contains(&b.id)).collect();
            let words = all.first().filter(|_| all.len() == 1 && from < to).and_then(|b| {
                let t = words_of(b);
                let (a, z) = (utf8_at(&t, from), utf8_at(&t, to));
                Some((a, t.get(a..z)?.to_string()))
            });
            let old = words.as_ref().map(|w| w.1.clone()).unwrap_or_else(|| all.iter().map(words_of).collect::<Vec<_>>().join("\n"));
            Ok((words, old))
        })?;
        let w = Arc::new(QuillWriter {
            notebook: Arc::downgrade(&self),
            page,
            blocks,
            words,
            items: Mutex::default(),
            now: Mutex::new(Now {
                look: WriterLook { state: WriterState::Stopped, name: action.label(), doing: String::new(), text: String::new(), old: (action.mode() == Mode::Replace).then_some(old), why: None, by: String::new(), local: true, cut: false },
                adjust: None,
                cancel: CancelToken::new(),
            }),
            action,
            ink,
        });
        w.clone().again()?;
        Ok(Some(w))
    }
}

#[uniffi::export]
impl QuillWriter {
    /// Once more, from the beginning.
    pub fn again(self: Arc<Self>) -> Result<()> {
        let cancel = CancelToken::new();
        let look = {
            let mut n = lock(&self.now);
            n.cancel.cancel();
            n.cancel = cancel.clone();
            (n.look.state, n.look.why, n.look.cut) = (WriterState::Working, None, false);
            n.look.text.clear();
            n.look.doing = tr!("quillui-inline-step-page");
            n.look.clone()
        };
        self.ink.look(look);
        let run = move || {
            let t0 = Instant::now();
            let r = self.run(&cancel);
            if let Err((e, _)) = &r {
                folio_log::warn("phone: quill: nothing was proposed", &[("kind", error_word(e.kind).into()), ("detail", e.detail.as_deref().map(folio_log::text).into()), ("ms", folio_log::since(t0))]);
            }
            self.tell(&cancel, |l| match r {
                Ok(cut) => {
                    l.text = writer::clean(&l.text, self.action.mode());
                    (l.state, l.cut) = if l.text.trim().is_empty() { (WriterState::Failed, false) } else { (WriterState::Done, cut) };
                    if l.state == WriterState::Failed {
                        l.why = Some(tr!("quillui-inline-failed"));
                    }
                }
                Err((e, why)) => (l.state, l.why) = if e.kind == ErrorKind::Cancelled { (WriterState::Stopped, None) } else { (WriterState::Failed, Some(why)) },
            });
        };
        std::thread::Builder::new().name("folio-write".into()).spawn(run).map_err(anyhow::Error::from)?;
        Ok(())
    }

    /// The same with a change: «más corto».
    pub fn adjust(self: Arc<Self>, change: String) -> Result<()> {
        {
            let mut n = lock(&self.now);
            n.adjust = Some((n.look.text.clone(), change));
        }
        self.again()
    }

    pub fn stop(&self) {
        let look = {
            let mut n = lock(&self.now);
            n.cancel.cancel();
            if n.look.state != WriterState::Working {
                return;
            }
            n.look.state = WriterState::Stopped;
            n.look.clone()
        };
        self.ink.look(look);
    }

    /// It is written in the page, which keeps how it was. `below`: under what it is about, which stays.
    /// `false`: the words changed meanwhile, and nothing was written.
    pub fn accept(&self, below: bool) -> Result<bool> {
        let look = lock(&self.now).look.clone();
        let nb = self.notebook.upgrade().context("the notebook is closed")?;
        if look.state != WriterState::Done {
            return Ok(false);
        }
        let done = nb.change(&self.page, None, |s| {
            s.create_snapshot(&self.page, SnapshotReason::Quill, Some(&format!("Quill: {}", self.action.label())))?;
            self.put(s, &look, below)
        })?;
        folio_log::info("phone: quill: proposal accepted", &[("applied", done.into())]);
        Ok(done)
    }
}

impl QuillWriter {
    /// Change how it is, unless this is not what is being asked any more, and tell it.
    fn tell(&self, cancel: &CancelToken, f: impl FnOnce(&mut WriterLook)) {
        let look = {
            let mut n = lock(&self.now);
            if cancel.is_cancelled() {
                return;
            }
            f(&mut n.look);
            n.look.clone()
        };
        self.ink.look(look);
    }

    /// Whether it was cut. What failed goes with what is said of it.
    fn run(&self, cancel: &CancelToken) -> std::result::Result<bool, (LlmError, String)> {
        let plain = |e: LlmError| (e, tr!("quillui-inline-failed"));
        let lost = |_| plain(LlmError::new(ErrorKind::Server, "").with_detail("the notebook could not be read"));
        let nb = self.notebook.upgrade().ok_or_else(|| plain(LlmError::cancelled()))?;
        let me = nb.folio().ok_or_else(|| plain(LlmError::cancelled()))?;
        let p = Prefs::read(&me).of(Task::Editor);
        let named = |e: LlmError| {
            let kind = p.provider.unwrap_or(ProviderKind::Nano);
            let (title, body) = said(&e, kind, p.region(kind));
            (e, format!("{title}. {body}").trim().trim_end_matches(". ").to_string())
        };
        let set = setup(&me, Task::Editor, &nb.read(given).map_err(lost)?).map_err(named)?;
        let kind = set.kind;
        if !nb.read(|s| allowed(&me, s, kind)).map_err(lost)? {
            return Err(plain(LlmError::new(ErrorKind::BadRequest, "").with_detail("this notebook's words may not go there")));
        }
        self.tell(cancel, |l| (l.by, l.local) = (place_of(kind, set.region), !kind.is_cloud()));
        let mut req = nb.read(|s| self.request(s)).map_err(lost)?;
        req.adjust = lock(&self.now).adjust.clone();
        let mut sources = Vec::new();
        if let Action::Custom(ask) | Action::Write(ask) = &self.action
            && writer::needs_notebook(ask)
        {
            self.tell(cancel, |l| l.doing = tr!("quillui-inline-step-notebook"));
            let found = nb.read(|s| Ok(retrieve_pages(s, None, None, ask, None, &[], &RetrieveOptions::for_context(set.context), cancel).unwrap_or_default())).map_err(lost)?;
            sources = found.into_iter().filter(|s| s.page_id.as_ref() != Some(&self.page)).take(4).collect();
            folio_quill::renumber(&mut sources);
        }
        drop(nb);
        let mut told = Instant::now();
        let mut more = |t: &str| {
            if self.notebook.strong_count() == 0 {
                cancel.cancel();
            }
            if told.elapsed() >= LETTERS {
                told = Instant::now();
                self.tell(cancel, |l| l.text.push_str(t));
            } else if !cancel.is_cancelled() {
                lock(&self.now).look.text.push_str(t);
            }
        };
        if kind == ProviderKind::Fake && writer::fake_plays(&set.model) {
            more(&writer::fake_answer(&req));
            return Ok(false);
        }
        let ask = ChatRequest { messages: writer::build_messages(&req, &sources), max_tokens: writer::max_tokens(self.action.mode()), temperature: 0.3, ..Default::default() };
        let done = set.provider.chat(&ask, cancel, &mut |ev| {
            if let ChatEvent::Token(t) = ev {
                more(&t);
            }
        });
        let done = done.map_err(named)?;
        if let Some(who) = set.provider.answered_by() {
            self.tell(cancel, |l| l.by = who);
        }
        Ok(done.truncated)
    }

    fn request(&self, s: &Store) -> Res<Request> {
        let all = s.load_blocks(&self.page)?;
        let title = s.page_title(&self.page)?.unwrap_or_default();
        let mode = self.action.mode();
        let at = all.iter().position(|b| self.blocks.contains(&b.id));
        let mut items = Vec::new();
        if mode == Mode::Bilingual {
            let some: Vec<&Block> = all.iter().filter(|b| has_words(b) && !by_quill(b)).collect();
            items = some.iter().map(|b| b.text.clone()).collect();
            *lock(&self.items) = some.iter().map(|b| b.id.clone()).collect();
        }
        let target = self.words.as_ref().map(|w| w.1.clone()).unwrap_or_else(|| all.iter().filter(|b| self.blocks.contains(&b.id)).map(words_of).collect::<Vec<_>>().join("\n"));
        Ok(Request {
            action: Some(self.action.clone()),
            page: Some(OpenPage { page_id: self.page.clone(), title }),
            page_text: writer::page_text(all.iter().map(line).enumerate(), at, at.filter(|_| mode == Mode::At), writer::page_budget(mode)),
            target,
            items,
            adjust: None,
        })
    }

    fn mark(&self, b: &mut Block, by: &str) {
        b.extra.insert(MARK.into(), true.into());
        b.extra.insert(MARK_MODEL.into(), by.into());
        b.extra.insert(MARK_AT.into(), crate::notebook::now_ms().into());
    }

    fn put(&self, s: &mut Store, look: &WriterLook, below: bool) -> Res<bool> {
        let all = s.load_blocks(&self.page)?;
        let mode = self.action.mode();
        if mode == Mode::Bilingual {
            let mut some = false;
            for p in writer::parse_bilingual(&look.text).into_iter().filter(|p| !p.text.is_empty()) {
                let id = lock(&self.items).get(p.n.wrapping_sub(1)).cloned();
                let Some(b) = id.and_then(|id| all.iter().find(|b| b.id == id)) else { continue };
                let mut new = Block { id: folio_cloud_proto::Uuid::new_v4().to_string(), text: p.text, ..b.clone() };
                new.extra.remove(folio_store::SYNC_GROUP);
                self.mark(&mut new, &look.by);
                s.insert_block_between(&self.page, Some(&b.id), None, &new)?;
                some = true;
            }
            return Ok(some);
        }
        let ixs: Vec<usize> = all.iter().enumerate().filter(|(_, b)| self.blocks.contains(&b.id)).map(|(i, _)| i).collect();
        let (Some(&first), Some(&last)) = (ixs.first(), ixs.last()) else { return Ok(false) };
        let answer = writer::answer_blocks(&look.text);
        let b = &all[first];
        let replaces = mode == Mode::Replace && !below;
        if replaces && first == last {
            let text = words_of(b);
            let (at, old) = match &self.words {
                Some((at, old)) => (if text.get(*at..*at + old.len()) == Some(old) { Some(*at) } else { text.find(old.as_str()) }, old.clone()),
                // Whole, as long as nobody wrote in it meanwhile.
                None => (Some(0).filter(|_| look.old.as_deref() == Some(text.as_str())), text.clone()),
            };
            let Some(at) = at else { return Ok(false) };
            let whole = old.trim() == text.trim();
            if writer::is_inline(&answer) || !whole || b.kind == "task" {
                let core = answer.first().filter(|_| writer::is_inline(&answer)).map_or(look.text.as_str(), |a| a.text.as_str()).trim();
                // The spaces around what was chosen stay.
                let (lead, tail) = if old.trim().is_empty() { ("", "") } else { (&old[..old.len() - old.trim_start().len()], &old[old.trim_end().len()..]) };
                let new = format!("{}{lead}{core}{tail}{}", &text[..at], &text[at + old.len()..]);
                if b.kind == "task" {
                    page::write(s, &self.page, &b.id, &text, &new)?;
                    return Ok(true);
                }
                let mut b = b.clone();
                self.mark(&mut b, &look.by);
                s.update_block_fields(&self.page, &b.id, &BlockPatch { text: Some(new), extra: Some(b.extra), ..Default::default() })?;
                return Ok(true);
            }
        }
        // An empty line, or what it takes the place of, goes; the rest is put after it and what hangs from it.
        let goes = replaces || mode == Mode::At && first == last && b.text.trim().is_empty();
        let end = if goes { last } else { (last + 1..all.len()).take_while(|&i| all[i].depth > all[last].depth).last().unwrap_or(last) };
        let least = answer.first().map_or(0, |a| a.depth);
        let mut prev = all[end].id.clone();
        for mut new in answer {
            new.id = folio_cloud_proto::Uuid::new_v4().to_string();
            new.depth = (new.depth + b.depth).saturating_sub(least).min(8);
            self.mark(&mut new, &look.by);
            s.insert_block_between(&self.page, Some(&prev), None, &new)?;
            prev = new.id;
        }
        if goes {
            for b in &all[first..=last] {
                s.delete_block(&self.page, &b.id)?;
            }
        }
        Ok(true)
    }
}
