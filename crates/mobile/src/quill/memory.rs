//! What Quill knows of the person in a notebook: the desktop's memory screen. The phone does not learn by itself: what is
//! switched on here, the computer does, with the model chosen there (one of its own, or in the cloud).

use std::collections::HashMap;

use folio_i18n::tr;
use folio_store::{MEMORY_SRC_CHAT, MEMORY_SRC_IMPORT, MEMORY_SRC_MANUAL, MEMORY_SRC_MEETING, MEMORY_SRC_PAGE, QuillMemory, QuillMemoryFilter, QuillNewMemory};
use serde_json::{Map, Value, json};

use super::chat::now_ms;
use crate::more::{prefs, set_prefs};
use crate::{Notebook, Result};

/// In the notebook's settings (the desktop's `MemoryPrefs`).
const FIELD: &str = "memory";
const RECENT_MS: i64 = 7 * 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MemoryGroup {
    Pinned,
    Recent,
    Older,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillFact {
    pub id: i64,
    pub text: String,
    /// «De “Casa”».
    pub origin: String,
    pub at_ms: i64,
    pub pinned: bool,
    /// The person corrected it.
    pub edited: bool,
    pub group: MemoryGroup,
    /// Where it came from, while it is there.
    pub page: Option<String>,
    pub block: Option<String>,
    pub chat: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillMemoryKind {
    /// `pinned`, or where it came from.
    pub id: String,
    pub name: String,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillMemoryLook {
    pub facts: Vec<QuillFact>,
    /// The filters that would find something.
    pub kinds: Vec<QuillMemoryKind>,
    pub total: u32,
}

/// What it learns from, in this notebook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QuillLearns {
    pub chats: bool,
    pub pages: bool,
    pub meetings: bool,
}

fn origin(m: &QuillMemory) -> String {
    let label = m.source_label.trim();
    match m.source_kind.as_str() {
        MEMORY_SRC_CHAT => tr!("quillui-memory-o-chat"),
        MEMORY_SRC_PAGE if !label.is_empty() => tr!("quillui-memory-o-page-named", label = label),
        MEMORY_SRC_PAGE => tr!("quillui-memory-o-page"),
        MEMORY_SRC_MEETING => tr!("quillui-memory-o-meeting"),
        MEMORY_SRC_IMPORT if !label.is_empty() => tr!("quillui-memory-o-import-named", label = label),
        MEMORY_SRC_IMPORT => tr!("quillui-memory-o-import"),
        _ => tr!("quillui-memory-o-manual"),
    }
}

fn learns(p: &Map<String, Value>) -> QuillLearns {
    let on = |k: &str| p.get(FIELD).and_then(|m| m.get(k)).and_then(Value::as_bool).unwrap_or(true);
    QuillLearns { chats: on("chats"), pages: on("pages"), meetings: on("meetings") }
}

#[uniffi::export]
impl Notebook {
    /// `kind`: one of [`QuillMemoryLook::kinds`], or all.
    pub fn quill_memory(&self, query: String, kind: Option<String>) -> Result<QuillMemoryLook> {
        self.read(|s| {
            let pinned_only = kind.as_deref() == Some("pinned");
            let f = QuillMemoryFilter { query: query.clone(), pinned_only, source_kind: kind.clone().filter(|_| !pinned_only), limit: 0 };
            let (now, list) = (now_ms(), s.quill_memory_list(&f)?);
            // A meeting is a block: its page is where it is read.
            let meetings: HashMap<String, String> = if list.iter().any(|m| m.source_kind == MEMORY_SRC_MEETING) { s.meeting_blocks()?.into_iter().map(|m| (m.block.id, m.page_id)).collect() } else { HashMap::new() };
            let mut facts = Vec::new();
            for m in list {
                let from = m.source_id.as_deref();
                let (mut page, mut block, mut chat) = (None, None, None);
                match (m.source_kind.as_str(), from) {
                    (MEMORY_SRC_CHAT, Some(c)) => chat = s.quill_conversation(c)?.map(|c| c.id),
                    (MEMORY_SRC_PAGE, Some(p)) => page = s.quill_page_source(p)?.filter(|p| !p.trashed).map(|p| p.id),
                    (MEMORY_SRC_MEETING, Some(b)) => {
                        page = meetings.get(b).cloned();
                        block = page.as_ref().map(|_| b.to_string());
                    }
                    _ => {}
                }
                facts.push(QuillFact {
                    id: m.id,
                    origin: origin(&m),
                    at_ms: m.updated_at,
                    pinned: m.pinned,
                    edited: m.edited,
                    group: match m.pinned {
                        true => MemoryGroup::Pinned,
                        false if now - m.updated_at < RECENT_MS => MemoryGroup::Recent,
                        false => MemoryGroup::Older,
                    },
                    text: m.text,
                    page,
                    block,
                    chat,
                });
            }
            let by = s.quill_memory_counts()?.0;
            let pinned = s.quill_memories_pinned()?.len();
            let name = |k: &str| match k {
                MEMORY_SRC_CHAT => tr!("quillui-memory-f-chat"),
                MEMORY_SRC_PAGE => tr!("quillui-memory-f-page"),
                MEMORY_SRC_MEETING => tr!("quillui-memory-f-meeting"),
                MEMORY_SRC_IMPORT => tr!("quillui-memory-f-import"),
                _ => tr!("quillui-memory-f-manual"),
            };
            let mut kinds = Vec::new();
            if pinned > 0 {
                kinds.push(QuillMemoryKind { id: "pinned".into(), name: tr!("quillui-memory-f-pinned"), count: pinned as u32 });
            }
            for k in [MEMORY_SRC_CHAT, MEMORY_SRC_PAGE, MEMORY_SRC_MEETING, MEMORY_SRC_MANUAL, MEMORY_SRC_IMPORT] {
                if let Some((_, n)) = by.iter().find(|(x, n)| x == k && *n > 0) {
                    kinds.push(QuillMemoryKind { id: k.into(), name: name(k), count: *n as u32 });
                }
            }
            Ok(QuillMemoryLook { facts, kinds, total: by.iter().map(|(_, n)| *n as u32).sum() })
        })
    }

    pub fn quill_memory_add(&self, text: String) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.write(|s| s.quill_memory_add(&QuillNewMemory { text, source_kind: MEMORY_SRC_MANUAL.into(), ..Default::default() }).map(|_| ()))
    }

    pub fn quill_memory_edit(&self, id: i64, text: String) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.write(|s| s.quill_memory_set_text(id, &text, true).map(|_| ()))
    }

    pub fn quill_memory_pin(&self, id: i64, on: bool) -> Result<()> {
        self.write(|s| s.quill_memory_set_pinned(id, on).map(|_| ()))
    }

    /// `back`: bring back one just deleted.
    pub fn quill_memory_delete(&self, id: i64, back: bool) -> Result<()> {
        self.write(|s| if back { s.quill_memory_undelete(id) } else { s.quill_memory_delete(id) }.map(|_| ()))
    }

    pub fn quill_learns(&self) -> Result<QuillLearns> {
        self.read(|s| Ok(learns(&prefs(s)?)))
    }

    pub fn set_quill_learns(&self, to: QuillLearns) -> Result<()> {
        self.write(|s| {
            let mut p = prefs(s)?;
            let m = p.entry(FIELD).or_insert_with(|| json!({}));
            for (k, v) in [("chats", to.chats), ("pages", to.pages), ("meetings", to.meetings)] {
                m[k] = json!(v);
            }
            set_prefs(s, &p)
        })
    }
}
