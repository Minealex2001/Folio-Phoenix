//! When Quill learns, and from what: the part of the automatic memory that is the same on a computer, in a browser and
//! on a phone (docs/QUILL_ARQUITECTURA.md, «Quién aprende»). Who asks the model, and how it waits, is of each.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use folio_llm::{ErrorKind, LlmError, ProviderKind};
use folio_store::Store;
use serde_json::{Value, json};

use crate::memory::{LearnSource, MemorySourceKind};

/// The daily limits offered for a cloud model (0: none, as it comes). The user decides (owner, 2026-12-30).
pub const DAILY_LIMITS: [u32; 5] = [0, 25, 50, 100, 250];
/// After a cloud provider failed, how long nothing is asked of it.
pub const CLOUD_HOLD: Duration = Duration::from_secs(30 * 60);
/// A page shorter than this has nothing to learn.
const MIN_PAGE_CHARS: usize = 40;
/// Sources learnt at most in one look (the rest wait for the next one).
pub const MAX_PER_LOOK: usize = 4;

/// The memory switches of Ajustes › Quill and Quill › Memoria (kept in `quill.json`, key `memory`).
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryPrefs {
    /// Learn from chats. With a cloud provider it also needs that provider in `cloud_chats`.
    pub chats: bool,
    /// Learn from notes. With a cloud provider it also needs that provider in `cloud_pages`.
    pub pages: bool,
    /// Learn from meetings. With a cloud provider it also needs that provider in `cloud_meetings`.
    pub meetings: bool,
    /// Cloud providers (ids) the user accepted to send chats to, after the warning.
    pub cloud_chats: Vec<String>,
    /// The same for notes.
    pub cloud_pages: Vec<String>,
    /// The same for meeting transcripts.
    pub cloud_meetings: Vec<String>,
    /// Sources a cloud model learns at most in a day. 0: no limit.
    pub cloud_per_day: u32,
}

pub const SOURCES: [MemorySourceKind; 3] = [MemorySourceKind::Chat, MemorySourceKind::Page, MemorySourceKind::Meeting];

impl Default for MemoryPrefs {
    fn default() -> Self {
        Self { chats: true, pages: true, meetings: true, cloud_chats: Vec::new(), cloud_pages: Vec::new(), cloud_meetings: Vec::new(), cloud_per_day: 0 }
    }
}

impl MemoryPrefs {
    pub fn from_json(v: Option<&Value>) -> Self {
        let d = Self::default();
        let Some(v) = v else { return d };
        let b = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        let list = |k: &str| v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        Self { chats: b("chats", d.chats), pages: b("pages", d.pages), meetings: b("meetings", d.meetings), cloud_chats: list("cloudChats"), cloud_pages: list("cloudPages"), cloud_meetings: list("cloudMeetings"), cloud_per_day: v.get("cloudPerDay").and_then(Value::as_u64).map_or(0, |n| n.min(u32::MAX as u64) as u32) }
    }

    pub fn to_json(&self) -> Value {
        json!({"chats": self.chats, "pages": self.pages, "meetings": self.meetings, "cloudChats": self.cloud_chats, "cloudPages": self.cloud_pages, "cloudMeetings": self.cloud_meetings, "cloudPerDay": self.cloud_per_day})
    }

    fn cloud_list(&self, kind: MemorySourceKind) -> &Vec<String> {
        match kind {
            MemorySourceKind::Chat => &self.cloud_chats,
            MemorySourceKind::Page => &self.cloud_pages,
            MemorySourceKind::Meeting => &self.cloud_meetings,
        }
    }

    /// The switch as the user left it (whatever the provider).
    pub fn wanted(&self, kind: MemorySourceKind) -> bool {
        match kind {
            MemorySourceKind::Chat => self.chats,
            MemorySourceKind::Page => self.pages,
            MemorySourceKind::Meeting => self.meetings,
        }
    }

    /// Whether Quill learns from `kind` with `provider` (the effective one; `None`: no model, never).
    pub fn source_on(&self, kind: MemorySourceKind, provider: Option<ProviderKind>) -> bool {
        let Some(p) = provider else { return false };
        self.wanted(kind) && !self.needs_warning(kind, Some(p))
    }

    /// Turning `kind` on with `provider` first needs the «sale del equipo» warning.
    pub fn needs_warning(&self, kind: MemorySourceKind, provider: Option<ProviderKind>) -> bool {
        provider.is_some_and(|p| !is_local(p) && !self.cloud_list(kind).iter().any(|x| x == p.id()))
    }

    /// The sources Quill learns from with `provider`.
    pub fn sources(&self, provider: ProviderKind) -> impl Iterator<Item = MemorySourceKind> + '_ {
        SOURCES.into_iter().filter(move |k| self.source_on(*k, Some(provider)))
    }

    /// Switch `kind` on or off with `provider`. On with a cloud provider records that it was accepted (call it
    /// after the warning); off forgets that acceptance.
    pub fn set(&mut self, kind: MemorySourceKind, on: bool, provider: Option<ProviderKind>) {
        match kind {
            MemorySourceKind::Chat => self.chats = on,
            MemorySourceKind::Page => self.pages = on,
            MemorySourceKind::Meeting => self.meetings = on,
        }
        let cloud = provider.filter(|p| !is_local(*p));
        let list = match kind {
            MemorySourceKind::Chat => &mut self.cloud_chats,
            MemorySourceKind::Page => &mut self.cloud_pages,
            MemorySourceKind::Meeting => &mut self.cloud_meetings,
        };
        if let Some(p) = cloud {
            list.retain(|x| x != p.id());
            if on {
                list.push(p.id().to_string());
            }
        }
    }
}

impl MemoryPrefs {
    /// `provider` may no longer have any source.
    pub fn withdraw(&mut self, provider: ProviderKind) {
        for list in [&mut self.cloud_chats, &mut self.cloud_pages, &mut self.cloud_meetings] {
            list.retain(|x| x != provider.id());
        }
    }
}

/// «Tus chats, tus notas y tus reuniones».
pub fn learnt_from(kinds: &[MemorySourceKind]) -> String {
    let has = |k| kinds.contains(&k);
    match (has(MemorySourceKind::Chat), has(MemorySourceKind::Page), has(MemorySourceKind::Meeting)) {
        (true, true, true) => folio_i18n::tr!("quillset-learn-of-all"),
        (true, true, false) => folio_i18n::tr!("quillset-learn-of-chats-notes"),
        (true, false, true) => folio_i18n::tr!("quillset-learn-of-chats-meetings"),
        (false, true, true) => folio_i18n::tr!("quillset-learn-of-notes-meetings"),
        (false, true, false) => folio_i18n::tr!("quillset-learn-of-notes"),
        (false, false, true) => folio_i18n::tr!("quillset-learn-of-meetings"),
        _ => folio_i18n::tr!("quillset-learn-of-chats"),
    }
}

/// A provider that sends nothing out of the device.
pub fn is_local(kind: ProviderKind) -> bool {
    !kind.is_cloud()
}

/// After this failure of a cloud model nothing else is asked for [`CLOUD_HOLD`]: the next source would fail too, and may
/// cost. What a text itself caused (too long, refused) says nothing of the next one.
pub fn stops_all(e: &LlmError) -> bool {
    !matches!(e.kind, ErrorKind::ContextTooLong | ErrorKind::BadRequest)
}

/// How many sources more a cloud model may learn today, with the limit the user chose (0: none).
pub fn left_today(store: &Store, now: i64, limit: u32) -> usize {
    if limit == 0 {
        return usize::MAX;
    }
    (limit as usize).saturating_sub(store.quill_learnt_since(now - 86_400_000).unwrap_or(usize::MAX))
}

// ------------------------------------------------------------------ timing

/// The waits of the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub chat_idle_ms: i64,
    pub page_idle_ms: i64,
    pub meeting_settle_ms: i64,
    /// A source changed on another device waits this long here.
    pub elsewhere_ms: i64,
    pub tick: Duration,
}

impl Timing {
    pub const NORMAL: Timing = Timing { chat_idle_ms: 5 * 60_000, page_idle_ms: 10 * 60_000, meeting_settle_ms: 2 * 60_000, elsewhere_ms: 30 * 60_000, tick: Duration::from_secs(30) };
    /// With a cloud model a note is sent whole each time it is learnt: wait until it is really finished.
    pub const CLOUD: Timing = Timing { page_idle_ms: 30 * 60_000, ..Self::NORMAL };
    pub const FAST: Timing = Timing { chat_idle_ms: 5_000, page_idle_ms: 10_000, meeting_settle_ms: 2_000, elsewhere_ms: 30_000, tick: Duration::from_secs(2) };
}

/// A source that may be learnt: its kind, id, title and the time of its last change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub kind: MemorySourceKind,
    pub id: String,
    pub label: String,
    pub stamp: i64,
    /// The page a meeting is in.
    pub page: Option<String>,
}

/// Whether a source changed at `stamp` is ready at `now`. `left`: the user left that conversation.
pub fn is_due(kind: MemorySourceKind, stamp: i64, now: i64, left: bool, t: &Timing) -> bool {
    let quiet = now - stamp;
    match kind {
        MemorySourceKind::Chat => left || quiet >= t.chat_idle_ms,
        MemorySourceKind::Page => quiet >= t.page_idle_ms,
        MemorySourceKind::Meeting => quiet >= t.meeting_settle_ms,
    }
}

/// What the scheduler remembers between looks (in memory only: `quill_learnt` is the lasting record).
#[derive(Default, Debug)]
pub struct Sched {
    /// The stamp each source had when it was last tried.
    attempted: HashMap<(MemorySourceKind, String), i64>,
    /// Conversations the user left since the last look.
    left: HashSet<String>,
    /// Sources another device changed, and until when they wait: that device learns them first, and what it learnt
    /// comes too.
    elsewhere: HashMap<String, i64>,
}

impl Sched {
    /// Changed on another device (page or conversation ids), seen now.
    pub fn changed_elsewhere(&mut self, ids: impl IntoIterator<Item = String>, now: i64, t: &Timing) {
        self.elsewhere.retain(|_, until| *until > now);
        self.elsewhere.extend(ids.into_iter().map(|id| (id, now + t.elsewhere_ms)));
    }

    pub fn leave(&mut self, conv: String) {
        self.left.insert(conv);
    }

    /// The candidates to learn now, newest change first: due, switched on, and not tried at this stamp.
    pub fn pick(&self, cands: Vec<Candidate>, now: i64, t: &Timing, on: impl Fn(MemorySourceKind) -> bool) -> Vec<Candidate> {
        let mut v: Vec<Candidate> = cands
            .into_iter()
            .filter(|c| on(c.kind))
            .filter(|c| self.attempted.get(&(c.kind, c.id.clone())) != Some(&c.stamp))
            .filter(|c| ![Some(&c.id), c.page.as_ref()].into_iter().flatten().any(|id| self.elsewhere.get(id).is_some_and(|until| *until > now)))
            .filter(|c| is_due(c.kind, c.stamp, now, c.kind == MemorySourceKind::Chat && self.left.contains(&c.id), t))
            .collect();
        v.sort_by_key(|c| std::cmp::Reverse(c.stamp));
        v
    }

    pub fn tried(&mut self, c: &Candidate) {
        self.attempted.insert((c.kind, c.id.clone()), c.stamp);
        if c.kind == MemorySourceKind::Chat {
            self.left.remove(&c.id);
        }
    }

    /// Try it again next time (the attempt was cancelled).
    pub fn untry(&mut self, c: &Candidate) {
        self.attempted.remove(&(c.kind, c.id.clone()));
    }
}

// ------------------------------------------------------------------ sources

/// A finished meeting: transcript written and its length known.
pub fn meeting_finished(b: &folio_core::Block) -> bool {
    b.extra.get("meetingNoteDurationMs").is_some_and(|v| !v.is_null()) && !b.text.trim().is_empty()
}

/// Clocks of two devices may differ this much: what changed just before it was learnt is looked at again (its hash says
/// whether there is something new).
const SLACK_MS: i64 = 5 * 60_000;

/// What the notebook has to learn: all that never was, however old, and what changed since.
pub fn scan(store: &Store) -> anyhow::Result<Vec<Candidate>> {
    let mut out = Vec::new();
    let chats = store.quill_learnt_at(MemorySourceKind::Chat.id())?;
    for c in store.quill_list_conversations(Some("chat"), 100_000)? {
        if chats.get(&c.id).is_none_or(|at| c.updated_at > at - SLACK_MS) {
            out.push(Candidate { kind: MemorySourceKind::Chat, id: c.id, label: c.title, stamp: c.updated_at, page: None });
        }
    }
    for (id, label, stamp) in store.quill_pages_to_learn(SLACK_MS, MIN_PAGE_CHARS)? {
        out.push(Candidate { kind: MemorySourceKind::Page, id, label, stamp, page: None });
    }
    let meetings = store.quill_learnt_at(MemorySourceKind::Meeting.id())?;
    for m in store.meeting_blocks()? {
        let stamp = m.page_edited_ms.unwrap_or(0);
        if meeting_finished(&m.block) && meetings.get(&m.block.id).is_none_or(|at| stamp > at - SLACK_MS) {
            let title = m.block.extra.get("meetingNoteTitle").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string).unwrap_or(m.page_title);
            out.push(Candidate { kind: MemorySourceKind::Meeting, id: m.block.id, label: title, stamp, page: Some(m.page_id) });
        }
    }
    Ok(out)
}

/// The conversation as `User: …` / `Quill: …` lines. `None` when it is empty.
pub fn chat_text(msgs: &[folio_store::QuillMessage]) -> Option<String> {
    // Answers grounded with Google Search may only stay in the user's chat history (Gemini API terms): neither
    // they nor their question are learnt.
    let grounded = |m: &folio_store::QuillMessage| m.extra.get("acts").and_then(|a| a.get("web")).and_then(|w| w.get("grounded")).and_then(serde_json::Value::as_bool).unwrap_or(false);
    let skip: Vec<bool> = (0..msgs.len()).map(|i| grounded(&msgs[i]) || (msgs[i].role == "user" && msgs.get(i + 1).is_some_and(grounded))).collect();
    let mut out = String::new();
    for m in msgs.iter().enumerate().filter(|(i, m)| m.status == folio_store::QUILL_MSG_DONE && !skip[*i]).map(|(_, m)| m) {
        // labels for the model (English, like the prompt); the messages keep their own language
        let who = if m.role == "user" { "User" } else { "Quill" };
        out.push_str(&format!("{who}: {}\n", m.text.trim()));
    }
    (!out.trim().is_empty()).then_some(out)
}

/// What is to be read of `c` now. `None`: it has nothing to learn.
pub fn source_for(store: &Store, c: &Candidate) -> anyhow::Result<Option<LearnSource>> {
    let text = match c.kind {
        MemorySourceKind::Chat => chat_text(&store.quill_messages(&c.id)?),
        MemorySourceKind::Page => store.quill_page_source(&c.id)?.filter(|p| !p.trashed).and_then(|p| {
            let body: Vec<String> =
                p.blocks.iter().filter(|b| b.kind != "meeting_note").map(crate::read_tools::block_readable).filter(|s| !s.trim().is_empty()).collect();
            let text = format!("{}\n{}", p.title.trim(), body.join("\n"));
            (text.trim().chars().count() >= MIN_PAGE_CHARS).then_some(text)
        }),
        MemorySourceKind::Meeting => store.meeting_blocks()?.into_iter().find(|m| m.block.id == c.id).map(|m| m.block.text),
    };
    Ok(text.map(|text| LearnSource { kind: c.kind, id: c.id.clone(), label: c.label.clone(), text }))
}


#[cfg(test)]
mod tests {
    use super::*;

    fn cand(kind: MemorySourceKind, id: &str, stamp: i64) -> Candidate {
        Candidate { kind, id: id.into(), label: String::new(), stamp, page: None }
    }

    #[test]
    fn waits_per_source() {
        let t = Timing::NORMAL;
        let now = 1_000_000_000_000;
        let min = 60_000;
        assert!(!is_due(MemorySourceKind::Chat, now - 4 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Chat, now - 5 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Chat, now - 10_000, now, true, &t), "a chat the user left is learnt at once");
        assert!(!is_due(MemorySourceKind::Page, now - 9 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Page, now - 10 * min, now, false, &t));
        assert!(!is_due(MemorySourceKind::Page, now - 10_000, now, true, &t), "leaving only concerns chats");
        assert!(!is_due(MemorySourceKind::Meeting, now - min, now, false, &t));
        assert!(is_due(MemorySourceKind::Meeting, now - 2 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Page, now - 400 * 86_400_000, now, false, &t), "an old one never learnt");
    }

    #[test]
    fn all_that_was_never_learnt_is_looked_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.folio"), folio_store::StoreOptions::default()).unwrap();
        let page = s.create_page(None, "El proyecto Faro lo lleva Lucía desde el mes de marzo").unwrap();
        s.create_page(None, "Corta").unwrap();
        let ids = |s: &Store| scan(s).unwrap().into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(&s), [page.id.clone()], "the short one has nothing to learn");
        // (years later, as with a notebook imported with the dates it had)
        let edited = s.page_last_edit_ms(&page.id).unwrap().unwrap();
        assert_eq!(Sched::default().pick(scan(&s).unwrap(), edited + 1000 * 86_400_000, &Timing::CLOUD, |_| true).len(), 1);
        s.quill_learnt_set_at("page", &page.id, "h", edited + 2 * SLACK_MS).unwrap();
        assert!(ids(&s).is_empty(), "learnt and not changed since");
        s.quill_learnt_set_at("page", &page.id, "h", edited - 1).unwrap();
        assert_eq!(ids(&s), [page.id.clone()], "edited while it was being learnt");
    }

    #[test]
    fn the_user_decides_the_daily_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.folio"), folio_store::StoreOptions::default()).unwrap();
        for i in 0..30 {
            s.quill_learnt_set_at("page", &format!("p{i}"), "h", 1_000).unwrap();
        }
        assert_eq!(left_today(&s, 2_000, 0), usize::MAX, "none, as it comes");
        assert_eq!((left_today(&s, 2_000, 50), left_today(&s, 2_000, 25)), (20, 0));
        assert_eq!(left_today(&s, 2 * 86_400_000, 25), 25, "another day");
    }

    #[test]
    fn each_change_is_tried_once() {
        let t = Timing::NORMAL;
        let now = 1_000_000_000_000;
        let mut s = Sched::default();
        let old = now - 20 * 60_000;
        let cands = vec![cand(MemorySourceKind::Page, "b", old + 1), cand(MemorySourceKind::Page, "a", old), cand(MemorySourceKind::Chat, "c", now - 1000)];
        let p = s.pick(cands.clone(), now, &t, |_| true);
        assert_eq!(p.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["b", "a"], "newest first; the fresh chat waits");
        s.tried(&p[0]);
        assert_eq!(s.pick(cands.clone(), now, &t, |_| true).len(), 1);
        // a new edit of «a» makes it due again (once quiet)
        let edited = vec![cand(MemorySourceKind::Page, "a", old + 5)];
        assert_eq!(s.pick(edited, now, &t, |_| true).len(), 1);
        // leaving the chat
        s.leave("c".into());
        assert_eq!(s.pick(cands.clone(), now, &t, |_| true).iter().filter(|c| c.id == "c").count(), 1);
        let c = cands[2].clone();
        s.tried(&c);
        assert!(s.pick(vec![c.clone()], now, &t, |_| true).is_empty());
        s.untry(&c);
        // switched off
        assert!(s.pick(cands, now, &t, |k| k != MemorySourceKind::Page).iter().all(|c| c.kind != MemorySourceKind::Page));
    }

    #[test]
    fn switches_and_cloud_providers() {
        let mut m = MemoryPrefs::default();
        let local = Some(ProviderKind::Ollama);
        let cloud = Some(ProviderKind::OpenAi);
        // on this computer: everything on by default
        for k in [MemorySourceKind::Chat, MemorySourceKind::Page, MemorySourceKind::Meeting] {
            assert!(m.source_on(k, local));
        }
        // a cloud provider: nothing until each source is accepted
        assert!(!m.source_on(MemorySourceKind::Chat, cloud) && m.sources(ProviderKind::OpenAi).next().is_none());
        assert!(!m.source_on(MemorySourceKind::Page, cloud) && m.needs_warning(MemorySourceKind::Page, cloud));
        assert!(!m.source_on(MemorySourceKind::Meeting, cloud));
        m.set(MemorySourceKind::Page, true, cloud);
        assert!(m.source_on(MemorySourceKind::Page, cloud) && !m.source_on(MemorySourceKind::Chat, cloud));
        assert_eq!(m.sources(ProviderKind::OpenAi).collect::<Vec<_>>(), vec![MemorySourceKind::Page]);
        assert!(!m.source_on(MemorySourceKind::Page, Some(ProviderKind::Anthropic)), "accepted per provider");
        assert!(!m.source_on(MemorySourceKind::Meeting, cloud));
        m.set(MemorySourceKind::Page, false, cloud);
        assert!(!m.source_on(MemorySourceKind::Page, cloud) && !m.source_on(MemorySourceKind::Page, local));
        assert!(m.cloud_pages.is_empty());
        assert!(!m.source_on(MemorySourceKind::Chat, None), "no model, nothing learnt");
        let back = MemoryPrefs::from_json(Some(&m.to_json()));
        assert_eq!(back, m);
        m.cloud_per_day = 50;
        assert_eq!(MemoryPrefs::from_json(Some(&m.to_json())).cloud_per_day, 50);
        assert_eq!(MemoryPrefs::from_json(None), MemoryPrefs::default());
        assert_eq!(MemoryPrefs::default().cloud_per_day, 0, "no limit unless the user sets one");
    }

    #[test]
    fn chats_as_the_model_reads_them() {
        let msg = |role: &str, text: &str, provider: Option<&str>| folio_store::QuillMessage {
            id: 0,
            conversation_id: "c".into(),
            seq: 0,
            role: role.into(),
            text: text.into(),
            citations: Value::Null,
            egress: None,
            provider: provider.map(str::to_string),
            model: None,
            status: folio_store::QUILL_MSG_DONE.into(),
            created_at: 0,
            extra: Default::default(),
        };
        let msgs = vec![msg("user", "¿Quién lleva Faro?", None), msg("assistant", "Lucía.", Some("ollama"))];
        assert_eq!(chat_text(&msgs).as_deref(), Some("User: ¿Quién lleva Faro?\nQuill: Lucía.\n"));
        let mut g = msgs.clone();
        g[1].extra.insert("acts".into(), serde_json::json!({"web": {"grounded": true}}));
        let text = chat_text(&g).unwrap_or_default();
        assert!(!text.contains(g[1].text.trim()) && !text.contains(g[0].text.trim()), "a grounded answer and its question are not learnt");
    }
}
