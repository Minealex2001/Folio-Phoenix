//! What the people of a shared notebook say to each other: comments on a page (a bit of its text, answers, «resolved»)
//! and the chat of the notebook. Folio Cloud, `docs/FOLIO_CLOUD_CRIPTO.md`.
//!
//! **One CRDT document per member**, `talk:<member>`, that only that member writes ([`crdt::remote`](crate::crdt)
//! refuses changes of anyone else in it): nobody can put words in another's mouth, nor change or delete theirs. That a
//! thread is resolved is said by each in their own document too; the last one to say so counts.
//!
//! It is also why a reader, who may not change the notebook, may talk: their document travels apart from the outbox
//! ([`Store::talk_out`]), in batches that hold nothing else.
//!
//! In a document: `m`, message id → its JSON (`null`: deleted); `d`, thread → `[resolved, when]`. The tables `talk` and
//! `talk_done` say the same, for reading.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, bail};
use loro::{LoroDoc, LoroValue, ValueOrContainer};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::crdt::io::{self, Loaded};
use crate::roles::Action;
use crate::store::{LOCAL_MEMBER, Store, now_ms};

/// Characters of a message.
pub const TALK_MAX: usize = 4000;
/// Characters of the text a comment is about.
pub const QUOTE_MAX: usize = 300;

const PREFIX: &str = "talk:";
/// Until when this person has read (unix ms): the chat, and a page's comments (`…<page>`).
const KV_READ_CHAT: &str = "local.talk.chat";
const KV_READ_PAGE: &str = "local.talk.page.";
/// Read up to here everywhere when the notebook came to this device: what was said before is not news.
const KV_READ_ALL: &str = "local.talk.all";
/// The last entry of the outbox that left as a reader's ([`Store::talk_out`]).
const KV_SENT: &str = "local.sync.talk";

pub(crate) fn doc_id(member: &str) -> String {
    format!("{PREFIX}{member}")
}

/// Whose document it is.
pub(crate) fn member_of(doc: &str) -> Option<&str> {
    doc.strip_prefix(PREFIX).filter(|m| !m.is_empty())
}

/// What a message is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// The whole notebook.
    Chat,
    /// A bit of a page: the block, and the text it had. Both empty: the page itself.
    Page { page: String, block: String, quote: String },
    /// An answer to a comment.
    Answer { to: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub id: String,
    pub member: String,
    pub text: String,
    /// Unix ms, by its writer's clock.
    pub at: i64,
    pub edited: bool,
}

/// A comment and its answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub first: Said,
    pub page: String,
    pub block: String,
    pub quote: String,
    pub answers: Vec<Said>,
    pub done: bool,
}

impl Thread {
    pub fn last_at(&self) -> i64 {
        self.answers.iter().map(|a| a.at).max().unwrap_or(0).max(self.first.at)
    }
}

/// What this person has not read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    pub chat: usize,
    /// By page, in threads not resolved.
    pub pages: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
struct Msg {
    t: String,
    at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    e: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    p: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    b: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    q: String,
    /// The comment it answers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    r: String,
}

/// What others write is not trusted to be of any size.
fn cut(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).take(max).collect()
}

fn entries(doc: &LoroDoc, map: &str) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    doc.get_map(map).for_each(|k, v| {
        if let ValueOrContainer::Value(LoroValue::String(s)) = v {
            if let Ok(v) = serde_json::from_str(&s) {
                out.push((k.to_string(), v));
            }
        }
    });
    out
}

/// Make the rows of `member` say what their document says. Whether anything changed.
pub(crate) fn materialize(conn: &Connection, doc: &LoroDoc, member: &str) -> Result<bool> {
    let limit = now_ms() + crate::crdt::remote::MAX_CLOCK_AHEAD_MS as i64;
    let mut msgs: BTreeMap<String, Msg> = BTreeMap::new();
    for (id, v) in entries(doc, "m") {
        let Ok(m) = serde_json::from_value::<Msg>(v) else { continue };
        if id.len() > 64 || m.t.trim().is_empty() {
            continue;
        }
        msgs.insert(id, Msg { t: cut(&m.t, TALK_MAX), q: cut(&m.q, QUOTE_MAX), at: m.at.clamp(0, limit), ..m });
    }
    let done: BTreeMap<String, (bool, i64)> = entries(doc, "d")
        .into_iter()
        .filter(|(id, _)| id.len() <= 64)
        .filter_map(|(id, v)| Some((id, (v[0].as_bool()?, v[1].as_i64()?.clamp(0, limit)))))
        .collect();
    let (had, had_done) = (rows(conn, member)?, done_rows(conn, member)?);
    if had == msgs && had_done == done {
        return Ok(false);
    }
    conn.execute("DELETE FROM talk WHERE member = ?1", [member])?;
    conn.execute("DELETE FROM talk_done WHERE member = ?1", [member])?;
    let mut put = conn.prepare_cached("INSERT INTO talk(member, id, page, block, quote, root, text, at, edited) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")?;
    for (id, m) in &msgs {
        put.execute(params![member, id, m.p, m.b, m.q, m.r, m.t, m.at, m.e])?;
    }
    for (root, (on, at)) in &done {
        conn.prepare_cached("INSERT INTO talk_done(member, root, done, at) VALUES (?1, ?2, ?3, ?4)")?.execute(params![member, root, on, at])?;
    }
    Ok(true)
}

fn rows(conn: &Connection, member: &str) -> Result<BTreeMap<String, Msg>> {
    Ok(conn
        .prepare_cached("SELECT id, page, block, quote, root, text, at, edited FROM talk WHERE member = ?1")?
        .query_map([member], |r| Ok((r.get(0)?, Msg { p: r.get(1)?, b: r.get(2)?, q: r.get(3)?, r: r.get(4)?, t: r.get(5)?, at: r.get(6)?, e: r.get(7)? })))?
        .collect::<rusqlite::Result<_>>()?)
}

fn done_rows(conn: &Connection, member: &str) -> Result<BTreeMap<String, (bool, i64)>> {
    Ok(conn
        .prepare_cached("SELECT root, done, at FROM talk_done WHERE member = ?1")?
        .query_map([member], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The rows and the documents that say something else, for the checks.
pub(crate) fn differs(conn: &Connection) -> Result<Vec<String>> {
    let ids: Vec<String> = conn.prepare("SELECT doc_id FROM crdt_docs WHERE doc_id LIKE 'talk:%'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut bad = Vec::new();
    for id in ids {
        let (Some(m), Some(doc)) = (member_of(&id), io::load_plain(conn, &id)?) else { continue };
        if entries(&doc, "m").into_iter().filter(|(_, v)| !v.is_null()).count() != rows(conn, m)?.len() {
            bad.push(format!("{id}: differs"));
        }
    }
    Ok(bad)
}

/// What a document says, for comparing two devices.
pub(crate) fn describe(doc: &LoroDoc) -> String {
    let sorted = |m| entries(doc, m).into_iter().collect::<BTreeMap<_, _>>();
    format!("{:?}{:?}", sorted("m"), sorted("d"))
}

/// The notebook is of nobody's account any more: what was said stays to be read, and no longer travels.
pub(crate) fn unlink(conn: &Connection) -> Result<()> {
    let ids: Vec<String> = conn.prepare("SELECT doc_id FROM crdt_docs WHERE doc_id LIKE 'talk:%'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        io::drop_doc(conn, &id)?;
    }
    Ok(())
}

impl Store {
    /// Change this person's document, and their rows.
    fn talk_write<R>(&mut self, f: impl FnOnce(&LoroDoc) -> Result<R>) -> Result<R> {
        let me = self.actor.member.clone();
        if me == LOCAL_MEMBER {
            bail!("the notebook is not shared");
        }
        let id = doc_id(&me);
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.crdt.record_peer(&tx)?;
        let peer = self.crdt.peer;
        let mut l = match io::load(&tx, &mut self.crdt.cache, &id, peer)? {
            Some(l) => l,
            None => {
                let doc = io::new_doc();
                io::write_as(&tx, &id, &doc, peer)?;
                let vv_before = doc.oplog_vv();
                // (a notebook rescued from a damaged file has the rows and no document)
                for (id, m) in rows(&tx, &me)? {
                    doc.get_map("m").insert(&id, serde_json::to_string(&m)?)?;
                }
                for (id, (on, at)) in done_rows(&tx, &me)? {
                    doc.get_map("d").insert(&id, json!([on, at]).to_string())?;
                }
                Loaded { id: id.clone(), doc, generation: 0, new: true, vv_before }
            }
        };
        let out = f(&l.doc)?;
        io::save_local(&tx, &mut l)?;
        materialize(&tx, &l.doc, &me)?;
        tx.commit()?;
        self.crdt.install(vec![l]);
        Ok(out)
    }

    /// Say something. Its id.
    pub fn talk_say(&mut self, about: About, text: &str) -> Result<String> {
        self.require(Action::Comment)?;
        let text = cut(text.trim(), TALK_MAX);
        if text.is_empty() {
            bail!("nothing to say");
        }
        let mut m = Msg { t: text, at: now_ms(), ..Default::default() };
        match about {
            About::Chat => {}
            About::Page { page, block, quote } => (m.p, m.b, m.q) = (page, block, cut(quote.trim(), QUOTE_MAX)),
            About::Answer { to } => m.r = to,
        }
        // After the last it answers, whatever this clock says.
        let last: Option<i64> = match (m.p.is_empty(), m.r.is_empty()) {
            (true, true) => self.conn.query_row("SELECT MAX(at) FROM talk WHERE page = '' AND root = ''", [], |r| r.get(0))?,
            (true, false) => self.conn.query_row("SELECT MAX(at) FROM talk WHERE root = ?1 OR id = ?1", [&m.r], |r| r.get(0))?,
            _ => None,
        };
        m.at = m.at.max(last.unwrap_or(0) + 1);
        let id = uuid::Uuid::new_v4().to_string();
        let v = serde_json::to_string(&m)?;
        self.talk_write(|d| Ok(d.get_map("m").insert(&id, v)?))?;
        Ok(id)
    }

    /// Change one's own message. `false`: it is not one's own, or it is gone.
    pub fn talk_edit(&mut self, id: &str, text: &str) -> Result<bool> {
        self.require(Action::Comment)?;
        let text = cut(text.trim(), TALK_MAX);
        let Some(mut m) = rows(&self.conn, &self.actor.member)?.remove(id) else { return Ok(false) };
        if text.is_empty() || text == m.t {
            return Ok(false);
        }
        (m.t, m.e) = (text, true);
        let v = serde_json::to_string(&m)?;
        self.talk_write(|d| Ok(d.get_map("m").insert(id, v)?))?;
        Ok(true)
    }

    /// Delete one's own message; a comment, with its answers out of sight. What it was, for [`Store::talk_put_back`].
    pub fn talk_delete(&mut self, id: &str) -> Result<Option<String>> {
        self.require(Action::Comment)?;
        let Some(m) = rows(&self.conn, &self.actor.member)?.remove(id) else { return Ok(None) };
        self.talk_write(|d| Ok(d.get_map("m").insert(id, "null")?))?;
        Ok(Some(serde_json::to_string(&m)?))
    }

    /// The message that [`Store::talk_delete`] took away, as it was.
    pub fn talk_put_back(&mut self, id: &str, was: &str) -> Result<()> {
        self.require(Action::Comment)?;
        serde_json::from_str::<Msg>(was)?;
        self.talk_write(|d| Ok(d.get_map("m").insert(id, was)?))
    }

    /// A thread is resolved, or open again.
    pub fn talk_settle(&mut self, thread: &str, done: bool) -> Result<()> {
        self.require(Action::Comment)?;
        let last: Option<i64> = self.conn.query_row("SELECT MAX(at) FROM talk_done WHERE root = ?1", [thread], |r| r.get(0))?;
        let v = json!([done, now_ms().max(last.unwrap_or(0) + 1)]).to_string();
        self.talk_write(|d| Ok(d.get_map("d").insert(thread, v)?))
    }

    /// The last `n` messages of the chat, oldest first.
    pub fn talk_chat(&self, n: usize) -> Result<Vec<Said>> {
        let mut v: Vec<Said> = self
            .conn
            .prepare_cached("SELECT id, member, text, at, edited FROM talk WHERE page = '' AND root = '' ORDER BY at DESC, id DESC LIMIT ?1")?
            .query_map([n as i64], said)?
            .collect::<rusqlite::Result<_>>()?;
        v.reverse();
        Ok(v)
    }

    /// The comments of a page, oldest first, resolved ones included.
    pub fn talk_threads(&self, page: &str) -> Result<Vec<Thread>> {
        let mut out: Vec<Thread> = self
            .conn
            .prepare_cached("SELECT id, member, text, at, edited, page, block, quote FROM talk WHERE page = ?1 AND page <> '' AND root = '' ORDER BY at, id")?
            .query_map([page], |r| Ok(Thread { first: said(r)?, page: r.get(5)?, block: r.get(6)?, quote: r.get(7)?, answers: Vec::new(), done: false }))?
            .collect::<rusqlite::Result<_>>()?;
        for t in &mut out {
            t.answers = self.conn.prepare_cached("SELECT id, member, text, at, edited FROM talk WHERE root = ?1 ORDER BY at, id")?.query_map([&t.first.id], said)?.collect::<rusqlite::Result<_>>()?;
            t.done = self.talk_is_settled(&t.first.id)?;
        }
        Ok(out)
    }

    /// That comment is resolved.
    pub fn talk_is_settled(&self, thread: &str) -> Result<bool> {
        Ok(self.conn.prepare_cached("SELECT done FROM talk_done WHERE root = ?1 ORDER BY at DESC, member LIMIT 1")?.query_row([thread], |r| r.get(0)).optional()?.unwrap_or(false))
    }

    /// The comments and answers said after `at` in pages that are not in the bin: their id, and the page's id and title.
    pub fn talk_comments_since(&self, at: i64) -> Result<Vec<(String, String, String)>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT s.id, p.id, p.title FROM talk s JOIN talk t ON t.id = CASE s.root WHEN '' THEN s.id ELSE s.root END JOIN pages p ON p.id = t.page
                 WHERE s.at > ?1 AND p.trashed_at IS NULL ORDER BY s.at, s.id",
            )?
            .query_map([at], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The last thing somebody else said, and the page it is about (`None`: the chat).
    pub fn talk_last_of_others(&self) -> Result<Option<(Said, Option<String>)>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT s.id, s.member, s.text, s.at, s.edited, COALESCE(t.page, '') FROM talk s JOIN talk t ON t.id = CASE s.root WHEN '' THEN s.id ELSE s.root END
                 WHERE s.member <> ?1 ORDER BY s.at DESC, s.id DESC LIMIT 1",
            )?
            .query_row([&self.actor.member], |r| Ok((said(r)?, Some(r.get::<_, String>(5)?).filter(|p| !p.is_empty()))))
            .optional()?)
    }

    fn talk_read_at(&self, key: &str) -> Result<Option<i64>> {
        Ok(self.kv_get(key)?.and_then(|b| String::from_utf8(b).ok()?.parse().ok()))
    }

    /// What others said and this person has not read here.
    pub fn talk_unread(&self) -> Result<Unread> {
        let me = &self.actor.member;
        let from = self.talk_read_at(KV_READ_ALL)?.unwrap_or(0);
        let chat = self.talk_read_at(KV_READ_CHAT)?.unwrap_or(0).max(from);
        let mut u = Unread {
            chat: self.conn.query_row("SELECT COUNT(*) FROM talk WHERE page = '' AND root = '' AND member <> ?1 AND at > ?2", params![me, chat], |r| r.get::<_, i64>(0))? as usize,
            ..Default::default()
        };
        let mut read: HashMap<String, i64> = HashMap::new();
        let mut st = self.conn.prepare_cached(
            "SELECT t.page, s.at FROM talk s JOIN talk t ON t.root = '' AND t.page <> '' AND t.id = CASE s.root WHEN '' THEN s.id ELSE s.root END
             WHERE s.member <> ?1 AND s.at > ?2 
               AND NOT COALESCE((SELECT done FROM talk_done d WHERE d.root = t.id ORDER BY d.at DESC, d.member LIMIT 1), 0)
               AND EXISTS (SELECT 1 FROM pages p WHERE p.id = t.page AND p.trashed_at IS NULL)",
        )?;
        let all: Vec<(String, i64)> = st.query_map(params![me, from], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (page, at) in all {
            let seen = match read.get(&page) {
                Some(s) => *s,
                None => {
                    let s = self.talk_read_at(&format!("{KV_READ_PAGE}{page}"))?.unwrap_or(0);
                    read.insert(page.clone(), s);
                    s
                }
            };
            if at > seen {
                *u.pages.entry(page).or_default() += 1;
            }
        }
        Ok(u)
    }

    /// This person has the chat (`None`) or a page's comments in front of them.
    pub fn talk_mark_read(&mut self, page: Option<&str>) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let last: Option<i64> = match page {
            None => self.conn.query_row("SELECT MAX(at) FROM talk WHERE page = '' AND root = ''", [], |r| r.get(0))?,
            Some(p) => self.conn.query_row("SELECT MAX(at) FROM talk WHERE page = ?1 OR root IN (SELECT id FROM talk WHERE page = ?1)", [p], |r| r.get(0))?,
        };
        let key = page.map_or(KV_READ_CHAT.to_string(), |p| format!("{KV_READ_PAGE}{p}"));
        match last {
            Some(at) if self.talk_read_at(&key)?.is_none_or(|a| a < at) => self.kv_set(&key, at.to_string().as_bytes()),
            _ => Ok(()),
        }
    }

    /// The notebook has just come to this device: what was said before is not news.
    pub fn talk_mark_all_read(&mut self) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.kv_set(KV_READ_ALL, now_ms().to_string().as_bytes())
    }

    /// What this person said that has not left this device, as an envelope with nothing else of about `max` bytes, and what to
    /// tell [`Store::talk_out_acked`] then: how what a reader says travels. `None`: nothing.
    pub fn talk_out(&self, max: usize) -> Result<Option<(Vec<u8>, i64)>> {
        self.require(Action::Read)?;
        let id = doc_id(&self.actor.member);
        let from = self.talk_read_at(KV_SENT)?.unwrap_or(0);
        let mut st = self.conn.prepare_cached("SELECT seq, change FROM sync_outbox WHERE doc_id = ?1 AND seq > ?2 ORDER BY seq")?;
        let mut rows = st.query(params![id, from])?;
        let (mut docs, mut size, mut upto) = (Vec::new(), 0, 0);
        while let Some(r) = rows.next()? {
            let change: Vec<u8> = r.get(1)?;
            size += change.len();
            if !docs.is_empty() && size > max {
                break;
            }
            upto = r.get(0)?;
            docs.push((id.clone(), change));
        }
        if docs.is_empty() {
            return Ok(None);
        }
        Ok(Some((crate::crdt::remote::envelope(&self.conn, &self.actor.member, &self.actor.device, docs)?, upto)))
    }

    /// The server has it.
    pub fn talk_out_acked(&mut self, upto: i64) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.kv_set(KV_SENT, upto.to_string().as_bytes())
    }
}

fn said(r: &rusqlite::Row) -> rusqlite::Result<Said> {
    Ok(Said { id: r.get(0)?, member: r.get(1)?, text: r.get(2)?, at: r.get(3)?, edited: r.get(4)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImportAuth, Role, RosterEntry, StoreOptions, Synchronous};
    use loro::ExportMode;
    use std::collections::HashSet;

    fn store(dir: &tempfile::TempDir, name: &str, me: &str) -> Store {
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some(name.into()), ..Default::default() };
        let mut s = Store::create(dir.path().join(format!("{name}.db")), o).unwrap();
        let r = |m: &str, role| RosterEntry { member: m.into(), role };
        s.sync_apply_roster(me, &[r("ana", Role::Owner), r("eva", Role::Editor), r("leo", Role::Reader)]).unwrap();
        s
    }

    fn give(from: &mut Store, to: &mut Store) -> crate::CrdtImportReport {
        let r = to.crdt_import(&from.crdt_export_all().unwrap()).unwrap();
        assert!(r.rejected.is_empty(), "{:?}", r.rejected);
        r
    }

    fn texts(v: &[Said]) -> Vec<&str> {
        v.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn they_talk_and_a_thread_is_settled_by_whoever_says_so_last() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut e) = (store(&dir, "a", "ana"), store(&dir, "e", "eva"));
        let p = a.create_page(None, "P").unwrap().id;
        let c = a.talk_say(About::Page { page: p.clone(), block: "b".into(), quote: "The train".into() }, " Is it at nine? ").unwrap();
        a.talk_say(About::Chat, "Hello").unwrap();
        assert!(give(&mut a, &mut e).talk);
        assert!(!give(&mut a, &mut e).talk, "nothing new");
        let u = e.talk_unread().unwrap();
        assert_eq!((u.chat, u.pages.get(&p).copied()), (1, Some(1)));
        e.talk_mark_read(None).unwrap();
        e.talk_say(About::Answer { to: c.clone() }, "Yes").unwrap();
        e.talk_settle(&c, true).unwrap();
        assert_eq!(e.talk_unread().unwrap(), Unread::default(), "a settled one is not waiting");
        give(&mut e, &mut a);
        let t = a.talk_threads(&p).unwrap();
        assert_eq!((t.len(), t[0].first.text.as_str(), t[0].quote.as_str(), texts(&t[0].answers), t[0].done), (1, "Is it at nine?", "The train", vec!["Yes"], true));
        a.talk_settle(&c, false).unwrap();
        give(&mut a, &mut e);
        assert!(!e.talk_threads(&p).unwrap()[0].done);
        assert_eq!(a.crdt_digest().unwrap(), e.crdt_digest().unwrap());
        assert!(a.check_crdt_consistency().unwrap().is_empty() && e.check_crdt_consistency().unwrap().is_empty());
        // Only one's own is changed or deleted.
        let m = e.talk_chat(9).unwrap()[0].id.clone();
        assert!(!e.talk_edit(&m, "Bye").unwrap() && e.talk_delete(&m).unwrap().is_none());
        assert!(a.talk_edit(&m, "Hello all").unwrap());
        let was = a.talk_delete(&c).unwrap().unwrap();
        give(&mut a, &mut e);
        assert!(e.talk_threads(&p).unwrap().is_empty() && e.talk_chat(9).unwrap()[0].edited);
        a.talk_put_back(&c, &was).unwrap();
        give(&mut a, &mut e);
        assert_eq!(e.talk_threads(&p).unwrap().len(), 1);
        assert!(e.check_crdt_consistency().unwrap().is_empty());
    }

    #[test]
    fn a_reader_talks_and_does_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut l) = (store(&dir, "a", "ana"), store(&dir, "l", "leo"));
        give(&mut a, &mut l);
        assert!(l.create_page(None, "no").is_err());
        l.talk_say(About::Chat, "one").unwrap();
        let (env, n) = l.talk_out(9999).unwrap().unwrap();
        l.talk_out_acked(n).unwrap();
        assert!(l.talk_out(9999).unwrap().is_none());
        let r = a.crdt_import_with(&env, ImportAuth::Talk("leo")).unwrap();
        assert!(r.talk && r.rejected.is_empty());
        assert_eq!(texts(&a.talk_chat(9).unwrap()), ["one"]);
        l.talk_say(About::Chat, "two").unwrap();
        let (env, _) = l.talk_out(9999).unwrap().unwrap();
        a.crdt_import_with(&env, ImportAuth::Talk("leo")).unwrap();
        assert_eq!(texts(&a.talk_chat(9).unwrap()), ["one", "two"]);
        // Anything else in such a batch is refused.
        let all = store(&dir, "x", "leo").crdt_export_all().unwrap();
        let r = a.crdt_import_with(&all, ImportAuth::Talk("leo")).unwrap();
        assert!(r.docs == 0 && !r.rejected.is_empty());
    }

    /// A document `talk:<whose>` written by `by`, claiming to be of `claims`.
    fn forged(dir: &tempfile::TempDir, n: &str, by: &str, whose: &str, claims: &str) -> Vec<u8> {
        let s = store(dir, n, by);
        let doc = io::new_doc();
        doc.set_peer_id(s.crdt.peer).unwrap();
        doc.get_map("m").insert("x", r#"{"t":"forged","at":1}"#).unwrap();
        doc.commit();
        io::record_peer(&s.conn, s.crdt.peer, claims, n).unwrap();
        crate::crdt::remote::envelope(&s.conn, by, n, vec![(doc_id(whose), doc.export(ExportMode::all_updates()).unwrap())]).unwrap()
    }

    #[test]
    fn nobody_speaks_for_another() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", "ana");
        let everyone: HashSet<String> = ["ana", "eva", "leo"].map(String::from).into();
        let writers: HashSet<String> = ["ana", "eva"].map(String::from).into();
        let only = |m: &str| HashSet::from([m.to_string()]);
        for (n, by, claims) in [("f1", "eva", "eva"), ("f2", "eva", "leo")] {
            let env = forged(&dir, n, by, "leo", claims);
            let r = a.crdt_import_with(&env, ImportAuth::Shared { writers: &writers, speakers: &only(by) }).unwrap();
            assert_eq!(r.rejected, ["talk:leo"], "{n}");
        }
        let env = forged(&dir, "f3", "leo", "ana", "ana");
        assert_eq!(a.crdt_import_with(&env, ImportAuth::Talk("leo")).unwrap().rejected, ["talk:ana"]);
        let env = forged(&dir, "f4", "leo", "leo", "leo");
        let r = a.crdt_import_with(&env, ImportAuth::Shared { writers: &writers, speakers: &everyone }).unwrap();
        assert!(r.talk && r.rejected.is_empty(), "in a snapshot, everyone's");
    }

    #[test]
    fn what_makes_no_sense_is_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let a = store(&dir, "a", "ana");
        let doc = io::new_doc();
        let m = doc.get_map("m");
        m.insert("long", json!({"t": "x".repeat(99_999), "at": i64::MAX}).to_string()).unwrap();
        m.insert("empty", r#"{"t":" ","at":1}"#).unwrap();
        m.insert("other", "7").unwrap();
        m.insert("k".repeat(500).as_str(), r#"{"t":"a","at":1}"#).unwrap();
        doc.get_map("d").insert("long", r#""yes""#).unwrap();
        doc.commit();
        materialize(&a.conn, &doc, "eva").unwrap();
        let v = a.talk_chat(9).unwrap();
        assert_eq!((v.len(), v[0].text.len()), (1, TALK_MAX));
        assert!(v[0].at < now_ms() + 100 * 86_400_000);
    }

    #[test]
    fn leaving_the_cloud_keeps_what_was_said() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", "ana");
        a.talk_say(About::Chat, "one").unwrap();
        a.sync_unlink().unwrap();
        assert_eq!(texts(&a.talk_chat(9).unwrap()), ["one"]);
        assert!(!a.crdt_doc_ids().unwrap().iter().any(|d| d.starts_with(PREFIX)));
        assert!(a.talk_say(About::Chat, "two").is_err());
    }
}
