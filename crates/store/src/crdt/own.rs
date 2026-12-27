//! What a notebook keeps of each person: Quill's conversations and memory, the calendar accounts and subscriptions, and
//! the known voices, as CRDT documents that only that person can read (Folio Cloud C3e).
//!
//! The members of a notebook share its key, so everything in it can be read by all of them. These documents
//! travel with the rest (every device keeps them and passes them on), but **each value is sealed** with a key made
//! from its owner's account key ([`Store::sync_own`] gives it to the store the engine writes with; it is never
//! written down). Others see that there are values, not what they say. Values are padded to 64 bytes.
//!
//! - `q:<member>:m`: the memory (`memory`) and what each source already taught (`learnt`, so that two computers do not
//!   learn the same page twice).
//! - `q:<member>:<conversation>`: one conversation and its messages.
//! - `q:<member>:c` and `q:<member>:v` (`own/things.rs`): calendar accounts (never their password or token) and subscriptions;
//!   voices and the speakers of each meeting. A deleted one may come back («Deshacer», a meeting processed again): its
//!   mark is then set to false. What each calendar brought is a file on the server (`calendar/shared.rs`): the document says which.
//!
//! As in `rec.rs`, a document is a flat Loro map with an entry per field (kind, id and field joined by U+001F). A message is
//! one field, written once its answer ends. **Deleting is final** here, unlike there: a conversation deleted on one
//! device goes everywhere, with what another was writing in it; an entry with no field name marks it, and its other
//! entries go.
//!
//! The pictures of the conversations are attachments of their own on the server, sealed with the same key. Their ids there go
//! in the document unsealed (`file`), so that the other members' devices tell the server they are in use.
//!
//! The other handles of the notebook (the app's writer) have no key: they leave marks (`crdt_dirty_own`) and the
//! engine's handle turns them into changes. Not synced: vectors (made again here), undoing (`quill_changes`).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, anyhow};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use loro::{LoroDoc, LoroValue, ValueOrContainer, VersionVector};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::io::{self, Loaded};
use super::{CrdtState, remote::CrdtImportReport};
use crate::roles::{Action, Role};
use crate::store::{LOCAL_MEMBER, Store};

mod things;

const SEP: char = '\u{1f}';
const MEMORY: &str = "m";
pub(crate) const CALENDARS: &str = "c";
pub(crate) const VOICES: &str = "v";
/// kv: the key (its fingerprint) every document here was last read and written with.
const KV_OWN: &str = "local.sync.own";
const PAD: usize = 64;

/// What a person's values are sealed with, and what they were before the account changed its key (another of its devices
/// was taken out). Those only open. The names made with a key (`entry_id`, `file_id`) are the first one's for good:
/// the documents would say everything twice otherwise.
#[derive(Clone)]
pub(crate) struct Key {
    now: Zeroizing<[u8; 32]>,
    /// The newest first.
    before: Vec<Zeroizing<[u8; 32]>>,
}

impl Key {
    fn names(&self) -> &Zeroizing<[u8; 32]> {
        self.before.last().unwrap_or(&self.now)
    }
}

fn doc_id(member: &str, conversation: Option<&str>) -> String {
    format!("q:{member}:{}", conversation.unwrap_or(MEMORY))
}

/// The conversation of one of `member`'s documents (`None` inside: the memory).
fn parse<'a>(id: &'a str, member: &str) -> Option<Option<&'a str>> {
    let c = id.strip_prefix("q:")?.strip_prefix(member)?.strip_prefix(':')?;
    (!c.is_empty()).then_some((c != MEMORY).then_some(c))
}

// ------------------------------------------------------------------ values

fn ad(doc: &str, entry: &str) -> Vec<u8> {
    [b"folio-cloud/own-value/v1\0".as_slice(), doc.as_bytes(), b"\0", entry.as_bytes()].concat()
}

fn seal(key: &Key, doc: &str, entry: &str, v: &Value) -> Result<Vec<u8>> {
    // JSON does not mind spaces after it.
    let mut plain = Zeroizing::new(serde_json::to_vec(v)?);
    let n = plain.len().div_ceil(PAD).max(1) * PAD;
    plain.resize(n, b' ');
    seal_bytes(key, &ad(doc, entry), &plain)
}

fn open(key: &Key, doc: &str, entry: &str, b: &[u8]) -> Option<Value> {
    serde_json::from_slice(&open_bytes(key, &ad(doc, entry), b)?).ok()
}

fn seal_bytes(key: &Key, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; 24] = crate::crypto::random_bytes();
    let ct = XChaCha20Poly1305::new((&*key.now).into()).encrypt(&XNonce::from(nonce), Payload { msg: plain, aad }).map_err(|_| anyhow!("sealing a value"))?;
    Ok([&[1u8][..], &nonce, &ct].concat())
}

fn open_bytes(key: &Key, aad: &[u8], b: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, ct) = b.strip_prefix(&[1u8])?.split_at_checked(24)?;
    let nonce: [u8; 24] = nonce.try_into().ok()?;
    let open = |k: &Zeroizing<[u8; 32]>| XChaCha20Poly1305::new((&**k).into()).decrypt(&XNonce::from(nonce), Payload { msg: ct, aad }).ok().map(Zeroizing::new);
    std::iter::once(&key.now).chain(&key.before).find_map(open)
}

/// The id on the server of a picture of a conversation (as long as any other attachment's).
fn file_id(key: &Key, hash: &str) -> String {
    let mut out = [0u8; 32];
    hkdf::Hkdf::<sha2::Sha256>::new(Some(b"folio-cloud/own-file/v1"), &**key.names()).expand(hash.as_bytes(), &mut out).expect("32 bytes");
    out.iter().map(|b| format!("{b:02x}")).collect()
}

fn file_ad(id: &str) -> Vec<u8> {
    [b"folio-cloud/own-file/v1\0".as_slice(), id.as_bytes()].concat()
}

/// Can this handle read and write what the notebook keeps of its person?
pub(crate) fn has_key(st: &CrdtState) -> bool {
    st.own.is_some() && st.member != LOCAL_MEMBER
}

/// The id on the server of what a calendar brought (`calendar/shared.rs`).
pub(crate) fn events_file(st: &CrdtState, digest: &str) -> Result<String> {
    Ok(file_id(st.own.as_ref().context("no key")?, digest))
}

/// One of `me`'s documents, open.
struct Own<'a> {
    conn: &'a Connection,
    doc: &'a LoroDoc,
    id: &'a str,
    key: &'a Key,
    me: &'a str,
}

type Fields = BTreeMap<String, Value>;

#[derive(Default, Debug)]
struct Rec {
    fields: Fields,
    dead: bool,
}

impl Own<'_> {
    /// The value of an entry, if it was written by its owner (another member could put an old one back).
    fn get(&self, entry: &str) -> Option<Value> {
        let map = self.doc.get_map("r");
        let ValueOrContainer::Value(LoroValue::Binary(b)) = map.get(entry)? else { return None };
        let by = io::peer_member(self.conn, map.get_last_editor(entry)?).ok()??;
        if by.0 != self.me {
            return None;
        }
        open(self.key, self.id, entry, &b)
    }

    fn set(&self, entry: &str, v: &Value) -> Result<()> {
        if self.get(entry).as_ref() != Some(v) {
            self.doc.get_map("r").insert(entry, LoroValue::Binary(seal(self.key, self.id, entry, v)?.into()))?;
        }
        Ok(())
    }

    fn entries(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.doc.get_map("r").for_each(|k, _| out.push(k.to_string()));
        out
    }

    fn read(&self) -> BTreeMap<(String, String), Rec> {
        let mut out: BTreeMap<(String, String), Rec> = BTreeMap::new();
        for e in self.entries() {
            let mut p = e.splitn(3, SEP);
            let (Some(kind), Some(id), Some(field)) = (p.next(), p.next(), p.next()) else { continue };
            let Some(v) = self.get(&e) else { continue };
            let r = out.entry((kind.to_string(), id.to_string())).or_default();
            if field.is_empty() {
                r.dead = v == json!(true);
            } else {
                r.fields.insert(field.to_string(), v);
            }
        }
        out
    }

    fn write(&self, kind: &str, id: &str, f: &Fields) -> Result<()> {
        match self.get(&entry(kind, id, "")) {
            Some(Value::Bool(true)) if things::comes_back(kind) => self.set(&entry(kind, id, ""), &json!(false))?,
            Some(Value::Bool(false)) | None => {}
            Some(_) => return Ok(()),
        }
        for (k, v) in f {
            self.set(&entry(kind, id, k), v)?;
        }
        Ok(())
    }

    /// Take away what a record said, or, with `all` (a conversation), everything in the document. A mark stays
    /// except for what may come back as it was (`learnt`).
    fn delete(&self, kind: &str, id: &str, all: bool) -> Result<()> {
        let prefix = entry(kind, id, "");
        let map = self.doc.get_map("r");
        for e in self.entries() {
            if (all || e.starts_with(&prefix)) && e != prefix {
                map.delete(&e)?;
            }
        }
        if kind != "learnt" {
            self.set(&prefix, &json!(true))?;
        }
        Ok(())
    }
}

/// The id of a record in its document. A learnt source is a page or a meeting, and a speaker is of a meeting: which
/// ones, nobody else should see.
fn entry_id(key: &Key, kind: &str, id: &str) -> String {
    if !matches!(kind, "learnt" | "speaker") {
        return id.to_string();
    }
    let k: Zeroizing<String> = Zeroizing::new(key.names().iter().map(|b| format!("{b:02x}")).collect());
    io::hash_hex(&format!("{kind} {} {id}", *k))
}

fn entry(kind: &str, id: &str, field: &str) -> String {
    format!("{kind}{SEP}{id}{SEP}{field}")
}

// ------------------------------------------------------------------ rows

enum Row {
    Gone,
    /// Not for the document yet: an answer still being written (it goes when it ends).
    NotYet,
    /// Only for this computer: taken out of the document if it was there, and kept here.
    Private,
    Is(Fields),
}

fn text_json(s: Option<String>) -> Value {
    s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

fn row(conn: &Connection, kind: &str, id: &str) -> Result<Row> {
    let f = match kind {
        "conversation" => conn
            .prepare_cached("SELECT title, created_at, updated_at, kind, context_page_id, extra FROM quill_conversations WHERE id = ?1")?
            .query_row([id], |r| {
                Ok(Fields::from([
                    ("title".into(), json!(r.get::<_, String>(0)?)),
                    ("made".into(), json!([r.get::<_, i64>(1)?, r.get::<_, String>(3)?])),
                    ("updated".into(), json!(r.get::<_, i64>(2)?)),
                    ("page".into(), json!(r.get::<_, Option<String>>(4)?)),
                    ("extra".into(), text_json(r.get(5)?)),
                ]))
            })
            .optional()?,
        "message" => {
            let m = conn
                .prepare_cached("SELECT role, text, citations, egress, provider, model, status, created_at, extra, pos FROM quill_messages WHERE uid = ?1")?
                .query_row([id], |r| {
                    Ok(json!({
                        "role": r.get::<_, String>(0)?,
                        "text": r.get::<_, String>(1)?,
                        "citations": text_json(r.get(2)?),
                        "egress": text_json(r.get(3)?),
                        "provider": r.get::<_, Option<String>>(4)?,
                        "model": r.get::<_, Option<String>>(5)?,
                        "status": r.get::<_, String>(6)?,
                        "created": r.get::<_, i64>(7)?,
                        "extra": text_json(r.get(8)?),
                        "pos": r.get::<_, String>(9)?,
                    }))
                })
                .optional()?;
            if m.as_ref().is_some_and(|m| m["status"] == crate::QUILL_MSG_STREAMING) {
                return Ok(Row::NotYet);
            }
            m.map(|m| Fields::from([("is".into(), m)]))
        }
        "memory" => conn
            .prepare_cached(
                "SELECT text, edited, updated_at, provider, model, pinned, deleted_at, source_kind, source_id, source_label, created_at, extra FROM quill_memories WHERE uid = ?1",
            )?
            .query_row([id], |r| {
                Ok(Fields::from([
                    ("text".into(), json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0, r.get::<_, i64>(2)?])),
                    ("by".into(), json!([r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?])),
                    ("pinned".into(), json!(r.get::<_, i64>(5)? != 0)),
                    ("deleted".into(), json!(r.get::<_, Option<i64>>(6)?)),
                    ("from".into(), json!([r.get::<_, String>(7)?, r.get::<_, Option<String>>(8)?, r.get::<_, String>(9)?, r.get::<_, i64>(10)?])),
                    ("extra".into(), text_json(r.get(11)?)),
                ]))
            })
            .optional()?,
        "learnt" => {
            let (k, i) = id.split_once('/').context("a learnt source")?;
            conn.prepare_cached("SELECT hash, learnt_at FROM quill_learnt WHERE source_kind = ?1 AND source_id = ?2")?
                .query_row([k, i], |r| Ok(Fields::from([("is".into(), json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?, id]))])))
                .optional()?
        }
        _ => return things::row(conn, kind, id),
    };
    Ok(f.map_or(Row::Gone, Row::Is))
}

// ------------------------------------------------------------------ local changes

/// Are there marks this handle can turn into changes? (It has the key, and its member may write.)
pub(crate) fn pending(conn: &Connection, st: &CrdtState) -> Result<bool> {
    if st.own.is_none() || st.member == LOCAL_MEMBER {
        return Ok(false);
    }
    Ok(conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM crdt_dirty_own)")?.query_row([], |r| r.get::<_, bool>(0))?
        && matches!(crate::members::role_of(conn, &st.member)?, Some(Role::Owner | Role::Editor)))
}

/// Take off the marks the rows written by [`materialize`] left. Conversations deleted while another device wrote in
/// them get one, so that the next flush takes away what it wrote.
pub(crate) fn clear(conn: &Connection, st: &CrdtState, rep: &CrdtImportReport) -> Result<()> {
    if st.own.is_some() && matches!(crate::members::role_of(conn, &st.member)?, Some(Role::Owner | Role::Editor)) {
        conn.prepare_cached("DELETE FROM crdt_dirty_own")?.execute([])?;
        for c in &rep.leftovers {
            conn.prepare_cached("INSERT INTO crdt_dirty_own VALUES (?1, 'conversation', ?1)")?.execute([c])?;
        }
    }
    Ok(())
}

pub(crate) fn flush(conn: &Connection, st: &mut CrdtState, done: &mut Vec<Loaded>) -> Result<()> {
    let Some(key) = st.own.clone() else { return Ok(()) };
    let me = st.member.clone();
    let marks: Vec<(String, String, String)> = conn
        .prepare_cached("SELECT conversation, kind, id FROM crdt_dirty_own ORDER BY conversation, kind, id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut by_doc: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (conv, kind, id) in marks {
        by_doc.entry(doc_id(&me, (!conv.is_empty()).then_some(conv.as_str()))).or_default().push((kind, id));
    }
    for (id, marks) in by_doc {
        let loaded = io::load(conn, &mut st.cache, &id, st.peer)?;
        let mut l = match loaded {
            Some(l) => l,
            None => {
                let doc = io::new_doc();
                io::write_as(conn, &id, &doc, st.peer)?;
                Loaded { id: id.clone(), doc, generation: 0, new: true, vv_before: VersionVector::default() }
            }
        };
        {
            let own = Own { conn, doc: &l.doc, id: &id, key: &key, me: &me };
            for (kind, rid) in &marks {
                let eid = entry_id(&key, kind, rid);
                match row(conn, kind, rid)? {
                    Row::Is(f) => {
                        own.write(kind, &eid, &f)?;
                        for h in f.get("is").filter(|_| kind == "message").into_iter().flat_map(pictures_of) {
                            let e = entry("file", &file_id(&key, &h), "");
                            if l.doc.get_map("r").get(&e).is_none() {
                                l.doc.get_map("r").insert(&e, true)?;
                            }
                        }
                    }
                    Row::NotYet => {}
                    Row::Private => {
                        if own.read().get(&(kind.clone(), eid.clone())).is_some_and(|r| !r.dead) {
                            own.delete(kind, &eid, false)?;
                        }
                    }
                    // Made and deleted before it ever went out.
                    Row::Gone if l.new => {}
                    // Messages go with their conversation.
                    Row::Gone if kind == "message" => {}
                    Row::Gone => own.delete(kind, &eid, kind == "conversation")?,
                }
            }
            if id == doc_id(&me, Some(CALENDARS)) {
                things::name_files(&own)?;
            }
        }
        l.doc.commit();
        if l.new && l.doc.len_ops() == 0 {
            continue;
        }
        io::save_local(conn, &mut l)?;
        done.push(l);
    }
    conn.prepare_cached("DELETE FROM crdt_dirty_own")?.execute([])?;
    Ok(())
}

// ------------------------------------------------------------------ remote changes

fn str_of(v: &Value) -> Option<&str> {
    v.as_str()
}

fn put_conversation(conn: &Connection, id: &str, f: &Fields) -> Result<bool> {
    let g = |k: &str| f.get(k).unwrap_or(&Value::Null);
    let (Some(title), Some(made), Some(kind)) = (g("title").as_str(), g("made")[0].as_i64(), g("made")[1].as_str()) else { return Ok(false) };
    conn.prepare_cached(
        "INSERT INTO quill_conversations(id, title, created_at, updated_at, kind, context_page_id, extra) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET title = ?2, created_at = ?3, updated_at = ?4, kind = ?5, context_page_id = ?6, extra = ?7",
    )?
    .execute(params![id, title, made, g("updated").as_i64().unwrap_or(made), kind, str_of(g("page")), object(g("extra"))])?;
    Ok(true)
}

fn object(v: &Value) -> String {
    if v.is_object() { v.to_string() } else { "{}".into() }
}

fn put_message(conn: &Connection, conv: &str, uid: &str, m: &Value) -> Result<bool> {
    let (Some(role @ ("user" | "assistant")), Some(text), Some(pos)) = (m["role"].as_str(), m["text"].as_str(), m["pos"].as_str()) else { return Ok(false) };
    let status = match m["status"].as_str() {
        Some(s @ (crate::QUILL_MSG_DONE | crate::QUILL_MSG_CANCELLED)) => s,
        _ => crate::QUILL_MSG_FAILED,
    };
    let citations = if m["citations"].is_array() { m["citations"].to_string() } else { "[]".into() };
    let egress = (!m["egress"].is_null()).then(|| m["egress"].to_string());
    // Its place comes after (`order`).
    conn.prepare_cached(
        "INSERT INTO quill_messages(conversation_id, seq, role, text, citations, egress, provider, model, status, created_at, extra, uid, pos)
         VALUES (?1, (SELECT COALESCE(MAX(seq) + 1, 0) FROM quill_messages WHERE conversation_id = ?1), ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(uid) DO UPDATE SET role = ?2, text = ?3, citations = ?4, egress = ?5, provider = ?6, model = ?7, status = ?8, created_at = ?9, extra = ?10, pos = ?12",
    )?
    .execute(params![conv, role, text, citations, egress, str_of(&m["provider"]), str_of(&m["model"]), status, m["created"].as_i64().unwrap_or(0), object(&m["extra"]), uid, pos])?;
    Ok(true)
}

/// Number the messages of a conversation by their place.
fn order(conn: &Connection, conv: &str) -> Result<()> {
    let rows: Vec<(i64, i64)> = conn
        .prepare_cached("SELECT id, seq FROM quill_messages WHERE conversation_id = ?1 ORDER BY pos, uid")?
        .query_map([conv], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if rows.iter().enumerate().all(|(i, r)| r.1 == i as i64) {
        return Ok(());
    }
    conn.prepare_cached("UPDATE quill_messages SET seq = -1 - seq WHERE conversation_id = ?1")?.execute([conv])?;
    for (i, (id, _)) in rows.iter().enumerate() {
        conn.prepare_cached("UPDATE quill_messages SET seq = ?2 WHERE id = ?1")?.execute(params![id, i as i64])?;
    }
    Ok(())
}

fn put_memory(conn: &Connection, uid: &str, f: &Fields) -> Result<bool> {
    let g = |k: &str| f.get(k).unwrap_or(&Value::Null);
    let (t, by, from) = (g("text"), g("by"), g("from"));
    let (Some(text), Some(kind)) = (t[0].as_str(), from[0].as_str()) else { return Ok(false) };
    let created = from[3].as_i64().unwrap_or(0);
    conn.prepare_cached(
        "INSERT INTO quill_memories(uid, text, edited, updated_at, provider, model, pinned, deleted_at, source_kind, source_id, source_label, created_at, extra)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(uid) DO UPDATE SET
           vec_model = CASE WHEN text = ?2 THEN vec_model END, vec = CASE WHEN text = ?2 THEN vec END,
           text = ?2, edited = ?3, updated_at = ?4, provider = ?5, model = ?6, pinned = ?7, deleted_at = ?8,
           source_kind = ?9, source_id = ?10, source_label = ?11, created_at = ?12, extra = ?13",
    )?
    .execute(params![
        uid,
        text,
        t[1].as_bool().unwrap_or(false) as i64,
        t[2].as_i64().unwrap_or(created),
        str_of(&by[0]),
        str_of(&by[1]),
        g("pinned").as_bool().unwrap_or(false) as i64,
        g("deleted").as_i64(),
        kind,
        str_of(&from[1]),
        str_of(&from[2]).unwrap_or_default(),
        created,
        object(g("extra"))
    ])?;
    Ok(true)
}

/// Make the rows say what one of this person's documents says. Any other document is left alone.
pub(crate) fn materialize(conn: &Connection, st: &CrdtState, doc: &LoroDoc, id: &str, rep: &mut CrdtImportReport) -> Result<()> {
    let Some(conv) = parse(id, &st.member).filter(|_| st.member != LOCAL_MEMBER) else { return Ok(()) };
    let Some(key) = &st.own else {
        // The next handle with the key reads it.
        conn.prepare_cached("DELETE FROM kv WHERE key = ?1")?.execute([KV_OWN])?;
        return Ok(());
    };
    let recs = Own { conn, doc, id, key, me: &st.member }.read();
    let mut n = 0;
    if let Some(part @ (CALENDARS | VOICES)) = conv {
        n = things::materialize(conn, key, part, &recs, rep)?;
    } else if let Some(conv) = conv {
        let Some(c) = recs.get(&("conversation".to_string(), conv.to_string())) else { return Ok(()) };
        if c.dead {
            if recs.len() > 1 || !c.fields.is_empty() {
                rep.leftovers.insert(conv.to_string());
            }
            if delete_conversation(conn, conv)? {
                n += 1;
            }
        } else {
            let mut there = true;
            match row(conn, "conversation", conv)? {
                Row::Is(f) if f == c.fields => {}
                _ => {
                    there = put_conversation(conn, conv, &c.fields)?;
                    n += usize::from(there);
                }
            }
            let mut placed = false;
            for ((kind, uid), r) in recs.iter().filter(|((k, _), _)| there && k == "message") {
                let Some(m) = r.fields.get("is") else { continue };
                match row(conn, kind, uid)? {
                    Row::Is(f) if f == r.fields => continue,
                    // Asked again here, and being answered.
                    Row::NotYet => continue,
                    _ => {}
                }
                placed |= put_message(conn, conv, uid, m)?;
            }
            if placed {
                order(conn, conv)?;
                n += 1;
            }
        }
        if n > 0 {
            rep.chats.insert(conv.to_string());
        }
    } else {
        for ((kind, uid), r) in &recs {
            let uid = match (kind.as_str(), r.fields.get("is")) {
                ("learnt", Some(v)) => v[2].as_str().filter(|i| i.contains('/')).unwrap_or_default(),
                _ => uid.as_str(),
            };
            let have = row(conn, kind, uid);
            match (kind.as_str(), have) {
                (_, Err(_)) => {} // a kind of a newer version
                ("memory", Ok(h)) if r.dead => {
                    if !matches!(h, Row::Gone) {
                        n += conn.prepare_cached("DELETE FROM quill_memories WHERE uid = ?1")?.execute([uid])?;
                    }
                }
                (_, Ok(Row::Is(f))) if f == r.fields => {}
                ("memory", Ok(_)) => n += usize::from(put_memory(conn, uid, &r.fields)?),
                ("learnt", Ok(_)) => {
                    let (Some((k, i)), Some(v)) = (uid.split_once('/'), r.fields.get("is")) else { continue };
                    let (Some(hash), Some(at)) = (v[0].as_str(), v[1].as_i64()) else { continue };
                    conn.prepare_cached("INSERT OR REPLACE INTO quill_learnt(source_kind, source_id, hash, learnt_at) VALUES (?1, ?2, ?3, ?4)")?.execute(params![k, i, hash, at])?;
                }
                _ => {}
            }
        }
        rep.memory |= n > 0;
    }
    rep.rows_changed += n;
    Ok(())
}

/// The notebook is no longer synced: these documents say nothing the rows do not, and other people's cannot be read.
pub(crate) fn unlink(conn: &Connection) -> Result<()> {
    let ids: Vec<String> = conn.prepare("SELECT doc_id FROM crdt_docs WHERE doc_id LIKE 'q:%'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        io::drop_doc(conn, &id)?;
    }
    // Which files there were: they were of that notebook on the server.
    conn.execute("DELETE FROM cal_shared", [])?;
    Ok(())
}

/// Delete a conversation's rows. Was it there?
pub(crate) fn delete_conversation(conn: &Connection, id: &str) -> Result<bool> {
    conn.prepare_cached("DELETE FROM attachment_refs WHERE page_id = ?1")?.execute([crate::quill::quill_ref_page(id)])?;
    conn.prepare_cached("DELETE FROM quill_messages WHERE conversation_id = ?1")?.execute([id])?;
    Ok(conn.prepare_cached("DELETE FROM quill_conversations WHERE id = ?1")?.execute([id])? > 0)
}

/// The hashes of the pictures of the conversations.
pub(crate) fn pictures(conn: &Connection) -> Result<Vec<String>> {
    let mut out = BTreeSet::new();
    let mut st = conn.prepare_cached("SELECT extra FROM quill_messages WHERE extra LIKE '%\"images\"%'")?;
    for extra in st.query_map([], |r| r.get::<_, String>(0))? {
        let v: Value = serde_json::from_str(&extra?).unwrap_or_default();
        out.extend(pictures_of(&json!({ "extra": v })));
    }
    Ok(out.into_iter().collect())
}

/// Those of a message.
fn pictures_of(m: &Value) -> Vec<String> {
    let list = m["extra"]["images"].as_array().into_iter().flatten();
    list.filter_map(|i| i["hash"].as_str()).filter(|h| crate::attachments::valid_hash(h)).map(str::to_string).collect()
}

impl Store {
    /// The pictures of this person's conversations: hash and id on the server. None without the key.
    pub fn sync_own_pictures(&self) -> Result<Vec<(String, String)>> {
        self.require(Action::Read)?;
        let Some(key) = self.crdt.own.as_ref().filter(|_| self.crdt.member != LOCAL_MEMBER) else { return Ok(Vec::new()) };
        Ok(pictures(&self.conn)?.into_iter().map(|h| (h.clone(), file_id(key, &h))).collect())
    }

    /// The ids on the server of the pictures of everyone's conversations.
    pub fn sync_own_files(&self) -> Result<Vec<String>> {
        self.require(Action::Read)?;
        let mut out = BTreeSet::new();
        let ids: Vec<String> = self.conn.prepare("SELECT doc_id FROM crdt_docs WHERE doc_id LIKE 'q:%'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for id in ids {
            let Some(doc) = io::load_plain(&self.conn, &id)? else { continue };
            doc.get_map("r").for_each(|k, _| {
                if let Some(f) = k.strip_prefix("file").and_then(|k| k.strip_prefix(SEP)?.strip_suffix(SEP)).filter(|f| crate::attachments::valid_hash(f)) {
                    out.insert(f.to_string());
                }
            });
        }
        Ok(out.into_iter().collect())
    }

    /// Seal a picture for its owner, under its id on the server, and open it.
    pub fn sync_seal_own(&self, id: &str, plain: &[u8]) -> Result<Vec<u8>> {
        self.require(Action::Read)?;
        seal_bytes(self.crdt.own.as_ref().context("no key")?, &file_ad(id), plain)
    }

    pub fn sync_open_own(&self, id: &str, sealed: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.require(Action::Read)?;
        Ok(open_bytes(self.crdt.own.as_ref().context("no key")?, &file_ad(id), sealed))
    }

    /// Give this handle the key of what the notebook keeps of its person (made from the account key, and of this
    /// notebook only). The first time with a key, everything there is of that person is read from the documents and
    /// written to them. Returns what that changed here.
    pub fn sync_own(&mut self, key: [u8; 32]) -> Result<CrdtImportReport> {
        self.sync_own_after(key, Vec::new())
    }

    /// [`Store::sync_own`] of an account that had other keys (`before`, the newest first): what they sealed is read, and
    /// what is written from now on is sealed with `key`.
    pub fn sync_own_after(&mut self, key: [u8; 32], before: Vec<Zeroizing<[u8; 32]>>) -> Result<CrdtImportReport> {
        self.require(Action::Read)?;
        let key = Key { now: Zeroizing::new(key), before };
        let mut rep = CrdtImportReport::default();
        self.crdt.own = Some(key.clone());
        let me = self.crdt.member.clone();
        if me == LOCAL_MEMBER {
            return Ok(rep);
        }
        let mark = io::hash_hex(&format!("own {me} {}", io::hash_hex(&key.now.iter().map(|b| format!("{b:02x}")).collect::<String>())));
        if self.kv_get(KV_OWN)?.is_some_and(|v| v == mark.as_bytes()) {
            return Ok(rep);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Changes made here first; then what the documents say; then what they lack.
        super::flush(&tx, &mut self.crdt)?;
        self.crdt.cache.clear();
        let ids: Vec<String> = tx.prepare("SELECT doc_id FROM crdt_docs ORDER BY doc_id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for id in ids.iter().filter(|id| parse(id, &me).is_some()) {
            if let Some(doc) = io::load_plain(&tx, id)? {
                materialize(&tx, &self.crdt, &doc, id, &mut rep)?;
            }
        }
        let writes = matches!(crate::members::role_of(&tx, &me)?, Some(Role::Owner | Role::Editor));
        // With another key, the files of the calendars have other names.
        tx.execute("UPDATE cal_shared SET sent = NULL", [])?;
        if writes {
            tx.execute_batch(
                "INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT id, 'conversation', id FROM quill_conversations WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT conversation_id, 'message', uid FROM quill_messages WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT '', 'memory', uid FROM quill_memories WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT '', 'learnt', source_kind || '/' || source_id FROM quill_learnt WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT 'c', 'account', id FROM cal_accounts WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT 'c', 'source', id FROM cal_sources WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT 'c', 'events', source_id FROM cal_shared WHERE digest IS NOT NULL ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT 'v', 'voice', uid FROM voices WHERE true ON CONFLICT DO NOTHING;
                 INSERT INTO crdt_dirty_own(conversation, kind, id) SELECT 'v', 'speaker', meeting || '/' || speaker FROM voice_meeting WHERE true ON CONFLICT DO NOTHING;",
            )?;
            tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_OWN, mark.as_bytes()])?;
        }
        let done = super::flush(&tx, &mut self.crdt)?;
        tx.commit()?;
        folio_log::info("crdt: this person's documents ready", &[("read", rep.rows_changed.into()), ("written", done.len().into())]);
        self.crdt.install(done);
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{QUILL_MSG_DONE, QUILL_MSG_STREAMING, QuillMemoryFilter, QuillMessagePatch, QuillNewMemory, QuillNewMessage, RosterEntry, StoreOptions, Synchronous};

    pub(super) const ANA: [u8; 32] = [1; 32];
    pub(super) const BEA: [u8; 32] = [2; 32];

    fn only(k: [u8; 32]) -> Key {
        Key { now: Zeroizing::new(k), before: Vec::new() }
    }

    fn open_at(path: &std::path::Path, device: &str, member: &str) -> Store {
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some(device.into()), ..Default::default() };
        let mut s = if path.exists() { Store::open(path, o).unwrap() } else { Store::create(path, o).unwrap() };
        s.sync_apply_roster(member, &["ana", "bea"].map(|m| RosterEntry { member: m.into(), role: if m == "ana" { Role::Owner } else { Role::Editor } })).unwrap();
        s
    }

    pub(super) fn device(dir: &tempfile::TempDir, name: &str, member: &str, key: [u8; 32]) -> Store {
        let mut s = open_at(&dir.path().join(format!("{name}.db")), name, member);
        s.sync_own(key).unwrap();
        s
    }

    pub(super) fn give(from: &mut Store, to: &mut Store) -> CrdtImportReport {
        let r = to.crdt_import(&from.crdt_export_all().unwrap()).unwrap();
        assert!(r.rejected.is_empty(), "{:?}", r.rejected);
        r
    }

    #[test]
    fn a_whole_notebook_in_parts_is_the_same() {
        let dir = tempfile::TempDir::new().unwrap();
        let key = [9; 32];
        let mut a = device(&dir, "a", "ana", key);
        let block = |id: String, kind: &str, text: String| folio_core::Block { id, kind: kind.into(), text, depth: 0, checked: None, extra: Default::default() };
        let mut parent = None;
        for i in 0..30 {
            let p = a.create_page(parent.as_deref().filter(|_| i % 3 > 0), &format!("P{i}")).unwrap().id;
            let mut db = folio_core::database::Database::empty();
            db.rows = vec![folio_core::database::Row::new("r1")];
            a.insert_block(&p, None, None, &block(format!("t{i}"), "paragraph", format!("text {i} ").repeat(40))).unwrap();
            a.insert_block(&p, None, None, &block(format!("d{i}"), "database", db.encode())).unwrap();
            parent = Some(p);
        }
        let c = a.quill_create_conversation("one", "chat", None, &Default::default()).unwrap();
        ask(&mut a, &c.id, "hello");
        a.trash_page(parent.as_deref().unwrap()).unwrap();
        let whole = a.crdt_export_all().unwrap();
        let parts = crate::crdt_envelope_parts(&whole, 2_000).unwrap();
        assert!(parts.len() > 10, "{}", parts.len());
        let mut b = device(&dir, "b", "ana", key);
        let mut c = device(&dir, "c", "ana", key);
        let docs = b.crdt_import(&whole).unwrap().docs;
        let mut in_parts = 0;
        for p in &parts {
            let r = c.crdt_import(p).unwrap();
            assert!(r.rejected.is_empty() && !r.pending);
            in_parts += r.docs;
        }
        assert_eq!(in_parts, docs);
        assert_eq!(b.crdt_digest().unwrap(), c.crdt_digest().unwrap());
        assert!(c.check_crdt_consistency().unwrap().is_empty());
        for e in b.page_tree().unwrap() {
            assert_eq!(b.load_blocks(&e.meta.id).unwrap(), c.load_blocks(&e.meta.id).unwrap());
        }
        assert_eq!(b.page_tree().unwrap().len(), c.page_tree().unwrap().len());
    }

    /// The account changed its key: what the one before sealed is read, and nothing new opens with it.
    #[test]
    fn another_key_reads_what_the_one_before_sealed() {
        let dir = tempfile::TempDir::new().unwrap();
        let (one, two, three) = ([1; 32], [2; 32], [3; 32]);
        let mut a = device(&dir, "a", "ana", one);
        let c = a.quill_create_conversation("first", "chat", None, &Default::default()).unwrap();
        ask(&mut a, &c.id, "hello");
        let mut gone = device(&dir, "gone", "ana", one);
        give(&mut a, &mut gone);
        let sealed = a.sync_seal_own("f", b"a picture").unwrap();
        let name = file_id(&only(one), &"ab".repeat(32));

        let before = |k: &[[u8; 32]]| k.iter().map(|k| Zeroizing::new(*k)).collect::<Vec<_>>();
        a.sync_own_after(two, before(&[one])).unwrap();
        a.sync_own_after(three, before(&[two, one])).unwrap();
        ask(&mut a, &c.id, "after");
        let new = a.sync_seal_own("f", b"another").unwrap();
        // One that comes later has all of it; the files keep their names.
        let mut b = device(&dir, "b", "ana", three);
        b.sync_own_after(three, before(&[two, one])).unwrap();
        give(&mut a, &mut b);
        assert_eq!(texts(&b, &c.id), ["hello", "hello!", "after", "after!"]);
        assert_eq!(**b.sync_open_own("f", &sealed).unwrap().unwrap(), *b"a picture");
        assert_eq!(file_id(b.crdt.own.as_ref().unwrap(), &"ab".repeat(32)), name);
        // The one that stayed with the first key gets the documents and reads nothing new.
        gone.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert!(!texts(&gone, &c.id).iter().any(|t| t.starts_with("after")));
        assert!(gone.sync_open_own("f", &new).unwrap().is_none());
        assert!(b.check_crdt_consistency().unwrap().is_empty());
    }

    fn msg(role: &str, text: &str, status: &str) -> QuillNewMessage {
        QuillNewMessage { role: role.into(), text: text.into(), status: status.into(), ..Default::default() }
    }

    fn ask(s: &mut Store, conv: &str, q: &str) {
        s.quill_append_message(conv, &msg("user", q, QUILL_MSG_DONE)).unwrap();
        s.quill_append_message(conv, &msg("assistant", &format!("{q}!"), QUILL_MSG_DONE)).unwrap();
    }

    fn texts(s: &Store, conv: &str) -> Vec<String> {
        let m = s.quill_messages(conv).unwrap();
        assert!(m.iter().enumerate().all(|(i, m)| m.seq == i as i64));
        m.into_iter().map(|m| m.text).collect()
    }

    fn memories(s: &Store) -> Vec<String> {
        let mut v: Vec<String> = s.quill_memory_list(&QuillMemoryFilter::default()).unwrap().into_iter().map(|m| m.text).collect();
        v.sort();
        v
    }

    fn remember(s: &mut Store, t: &str) -> i64 {
        s.quill_memory_add(&QuillNewMemory { text: t.into(), source_kind: "manual".into(), ..Default::default() }).unwrap().id
    }

    pub(super) fn has(hay: &[u8], needle: &str) -> bool {
        hay.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    #[test]
    fn values_open_only_in_their_place() {
        let k = only(ANA);
        let b = seal(&k, "q:ana:m", "memory", &json!("x")).unwrap();
        assert_eq!(open(&k, "q:ana:m", "memory", &b), Some(json!("x")));
        assert_eq!(open(&k, "q:ana:c", "memory", &b), None);
        assert_eq!(open(&k, "q:ana:m", "other", &b), None);
        assert_eq!(open(&only(BEA), "q:ana:m", "memory", &b), None);
        // The length says little.
        assert_eq!(b.len(), seal(&k, "q:ana:m", "memory", &json!("a longer one")).unwrap().len());
        for n in 0..b.len() {
            assert_eq!(open(&k, "q:ana:m", "memory", &b[..n]), None);
        }
    }

    #[test]
    fn conversations_and_memory_reach_the_persons_other_devices_and_nobody_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = device(&dir, "a", "ana", ANA);
        let conv = a.quill_create_conversation("Secret title", "chat", None, &Default::default()).unwrap().id;
        ask(&mut a, &conv, "Secret question");
        remember(&mut a, "Secret memory");
        a.quill_learnt_set("page", "secret-page", "h1").unwrap();
        let mut bea = device(&dir, "bea", "bea", BEA);
        remember(&mut bea, "Bea's own");
        // Bea's copy keeps them, unread, and passes them on.
        let r = give(&mut a, &mut bea);
        assert!(!r.memory && r.chats.is_empty());
        assert!(bea.quill_list_conversations(None, 10).unwrap().is_empty());
        assert_eq!(memories(&bea), ["Bea's own"]);
        let sent = bea.crdt_export_all().unwrap();
        for s in ["Secret", "secret-page", "Bea's own"] {
            assert!(!has(&sent, s), "{s}");
        }
        let mut a2 = device(&dir, "a2", "ana", ANA);
        let r = give(&mut bea, &mut a2);
        assert!(r.memory && r.chats.contains(&conv));
        assert_eq!(texts(&a2, &conv), ["Secret question", "Secret question!"]);
        assert_eq!(a2.quill_list_conversations(None, 10).unwrap(), a.quill_list_conversations(None, 10).unwrap());
        assert_eq!(memories(&a2), ["Secret memory"]);
        assert_eq!(a2.quill_learnt_get("page", "secret-page").unwrap().as_deref(), Some("h1"));
        // Nothing to say again.
        assert_eq!(a2.sync_build_missing().unwrap(), 0);
        assert!(!pending(&a2.conn, &a2.crdt).unwrap());
        give(&mut a2, &mut a);
        assert_eq!(a.crdt_digest().unwrap(), a2.crdt_digest().unwrap());
        assert_eq!(a2.check_crdt_consistency().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn what_another_member_writes_there_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = device(&dir, "a", "ana", ANA);
        let id = remember(&mut a, "First");
        // Bea has the documents, and, as if she had got the key, writes over one.
        let mut bea = device(&dir, "bea", "bea", BEA);
        give(&mut a, &mut bea);
        a.quill_memory_set_text(id, "Second", true).unwrap();
        let doc = io::load_plain(&bea.conn, "q:ana:m").unwrap().unwrap();
        doc.set_peer_id(bea.crdt.peer).unwrap();
        let mut e = String::new();
        doc.get_map("r").for_each(|k, _| {
            if k.ends_with("text") {
                e = k.to_string();
            }
        });
        let vv = doc.oplog_vv();
        for i in 0..20 {
            doc.get_map("r").insert(&e, LoroValue::Binary(seal(&only(ANA), "q:ana:m", &e, &json!([format!("Bea {i}"), true, 1])).unwrap().into())).unwrap();
        }
        doc.commit();
        let mut l = Loaded { id: "q:ana:m".into(), doc, generation: 0, new: false, vv_before: vv };
        io::save_local(&bea.conn, &mut l).unwrap();
        give(&mut bea, &mut a);
        assert_eq!(memories(&a), ["Second"]);
    }

    #[test]
    fn answers_travel_when_they_end_and_messages_from_two_devices_are_put_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (device(&dir, "a", "ana", ANA), device(&dir, "b", "ana", ANA));
        let conv = a.quill_create_conversation("T", "chat", None, &Default::default()).unwrap().id;
        ask(&mut a, &conv, "1");
        give(&mut a, &mut b);
        a.quill_append_message(&conv, &msg("user", "2", QUILL_MSG_DONE)).unwrap();
        let m = a.quill_append_message(&conv, &msg("assistant", "", QUILL_MSG_STREAMING)).unwrap().id;
        give(&mut a, &mut b);
        assert_eq!(texts(&b, &conv), ["1", "1!", "2"]);
        std::thread::sleep(Duration::from_millis(3));
        ask(&mut b, &conv, "3");
        // It arrives while the answer is being written: its place is after it, and the answer is not lost.
        give(&mut b, &mut a);
        assert_eq!(texts(&a, &conv), ["1", "1!", "2", "", "3", "3!"]);
        a.quill_update_message(m, &QuillMessagePatch { text: Some("2!".into()), status: Some(QUILL_MSG_DONE.into()), ..Default::default() }).unwrap();
        give(&mut a, &mut b);
        for s in [&a, &b] {
            assert_eq!(texts(s, &conv), ["1", "1!", "2", "2!", "3", "3!"]);
        }
        // Asked again: what comes meanwhile does not put the old answer back.
        a.quill_update_message(m, &QuillMessagePatch { text: Some(String::new()), status: Some(QUILL_MSG_STREAMING.into()), ..Default::default() }).unwrap();
        b.quill_rename_conversation(&conv, "Named").unwrap();
        give(&mut b, &mut a);
        assert_eq!(texts(&a, &conv)[3], "");
        assert_eq!(a.quill_list_conversations(None, 1).unwrap()[0].title, "Named");
        a.quill_update_message(m, &QuillMessagePatch { text: Some("2?".into()), status: Some(QUILL_MSG_DONE.into()), ..Default::default() }).unwrap();
        give(&mut a, &mut b);
        assert_eq!(texts(&b, &conv)[3], "2?");
    }

    #[test]
    fn deleting_a_conversation_or_a_memory_is_final() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (device(&dir, "a", "ana", ANA), device(&dir, "b", "ana", ANA));
        let conv = a.quill_create_conversation("T", "chat", None, &Default::default()).unwrap().id;
        ask(&mut a, &conv, "1");
        let m = remember(&mut a, "One");
        remember(&mut a, "Two");
        give(&mut a, &mut b);
        let vec = |s: &Store| -> i64 { s.conn.query_row("SELECT COUNT(*) FROM quill_memories WHERE vec IS NOT NULL", [], |r| r.get(0)).unwrap() };
        b.conn.execute("UPDATE quill_memories SET vec = x'00', vec_model = 'm'", []).unwrap();
        // Deleted here, written in there.
        a.quill_delete_conversation(&conv).unwrap();
        a.quill_memory_delete(m).unwrap();
        ask(&mut b, &conv, "2");
        let r = give(&mut a, &mut b);
        assert!(r.chats.contains(&conv) && r.memory);
        give(&mut b, &mut a);
        for s in [&a, &b] {
            assert!(s.quill_list_conversations(None, 10).unwrap().is_empty() && s.quill_messages(&conv).unwrap().is_empty());
            assert_eq!(memories(s), ["Two"]);
        }
        // A memory deleted can still be brought back, until it goes for good. Its text did not change: its vector stays.
        assert_eq!(vec(&b), 2);
        a.quill_memory_undelete(m).unwrap();
        give(&mut a, &mut b);
        assert_eq!(memories(&b), ["One", "Two"]);
        a.quill_memory_delete(m).unwrap();
        a.quill_memory_purge_deleted(crate::store::now_ms() + 2 * crate::MEMORY_DELETED_KEEP_MS).unwrap();
        give(&mut a, &mut b);
        assert_eq!(b.conn.query_row("SELECT COUNT(*) FROM quill_memories", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        // What was said is gone from the document, though not from its history until it is compacted.
        let doc = io::load_plain(&b.conn, &doc_id("ana", Some(&conv))).unwrap().unwrap();
        assert_eq!(doc.get_map("r").len(), 1);
        assert!(!pending(&b.conn, &b.crdt).unwrap());
    }

    #[test]
    fn the_app_writes_without_the_key_and_the_engine_seals_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        // From before it was synced.
        let mut app = open_at(&path, "a", "ana");
        remember(&mut app, "Before");
        let mut engine = open_at(&path, "a", "ana");
        assert!(!pending(&engine.conn, &engine.crdt).unwrap());
        engine.sync_own(ANA).unwrap();
        remember(&mut app, "After");
        assert!(pending(&engine.conn, &engine.crdt).unwrap() && !pending(&app.conn, &app.crdt).unwrap());
        engine.sync_build_missing().unwrap();
        let mut b = device(&dir, "b", "ana", ANA);
        give(&mut engine, &mut b);
        assert_eq!(memories(&b), ["After", "Before"]);
        // Taken in by a handle without the key: read by the next one that has it.
        remember(&mut b, "From b");
        give(&mut b, &mut app);
        assert_eq!(memories(&app), ["After", "Before"]);
        let mut again = open_at(&path, "a", "ana");
        assert!(again.sync_own(ANA).unwrap().memory);
        assert_eq!(memories(&app), ["After", "Before", "From b"]);
        // No longer synced: only the rows stay.
        drop(app);
        again.sync_unlink().unwrap();
        assert_eq!(memories(&again), ["After", "Before", "From b"]);
        assert!(!has(&again.crdt_export_all().unwrap(), "q:ana"));
        // Published again, all of it goes.
        again.sync_apply_roster("ana", &[RosterEntry { member: "ana".into(), role: Role::Owner }]).unwrap();
        again.sync_own(BEA).unwrap();
        let mut c = device(&dir, "c", "ana", BEA);
        give(&mut again, &mut c);
        assert_eq!(memories(&c), ["After", "Before", "From b"]);
    }

    #[test]
    fn pictures_of_chats_are_sent_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (device(&dir, "a", "ana", ANA), device(&dir, "b", "ana", ANA));
        let conv = a.quill_create_conversation("T", "chat", None, &Default::default()).unwrap().id;
        let h = a.quill_add_chat_image(&conv, b"picture", "image/png").unwrap().hash;
        let mut m = msg("user", "Look", QUILL_MSG_DONE);
        m.extra.insert("images".into(), json!([{ "hash": h, "mime": "image/png" }]));
        a.quill_append_message(&conv, &m).unwrap();
        give(&mut a, &mut b);
        for s in [&a, &b] {
            // Not as the attachments everyone can open.
            assert!(s.sync_attachments_referenced().unwrap().is_empty());
            let p = s.sync_own_pictures().unwrap();
            assert_eq!(p[0].0, h);
            assert_eq!(s.sync_own_files().unwrap(), [p[0].1.clone()]);
        }
        let mut bea = device(&dir, "bea", "bea", BEA);
        give(&mut a, &mut bea);
        let id = a.sync_own_files().unwrap().remove(0);
        assert!(id.len() == 64 && id != h && bea.sync_own_files().unwrap() == [id.clone()] && bea.sync_own_pictures().unwrap().is_empty());
        let sealed = a.sync_seal_own(&id, b"picture").unwrap();
        assert_eq!(b.sync_open_own(&id, &sealed).unwrap().unwrap().as_slice(), b"picture");
        assert!(bea.sync_open_own(&id, &sealed).unwrap().is_none() && b.sync_open_own(&h, &sealed).unwrap().is_none());
        b.add_attachment_bytes(b"picture", None, Some("image/png")).unwrap();
        b.add_attachment_bytes(b"another", None, Some("image/png")).unwrap();
        assert_eq!(b.gc_attachments_at(i64::MAX, Duration::ZERO).unwrap().removed, 1);
        assert!(b.read_attachment(&h).is_ok());
        a.quill_delete_conversation(&conv).unwrap();
        give(&mut a, &mut b);
        assert_eq!(b.gc_attachments_at(i64::MAX, Duration::ZERO).unwrap().removed, 1);
        assert!(b.sync_own_files().unwrap().is_empty());
    }

    #[test]
    fn a_long_conversation_and_a_big_memory_are_quick() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (device(&dir, "a", "ana", ANA), device(&dir, "b", "ana", ANA));
        let conv = a.quill_create_conversation("T", "chat", None, &Default::default()).unwrap().id;
        for i in 0..100 {
            ask(&mut a, &conv, &format!("{i} {}", "word ".repeat(200)));
        }
        for i in 0..1000 {
            remember(&mut a, &format!("memory number {i}"));
        }
        let t = web_time::Instant::now();
        let id = remember(&mut a, "one more");
        let one = t.elapsed();
        let t = web_time::Instant::now();
        give(&mut a, &mut b);
        let all = t.elapsed();
        a.quill_memory_set_text(id, "changed", true).unwrap();
        let t = web_time::Instant::now();
        give(&mut a, &mut b);
        println!("one memory {one:?}, all {all:?}, one more {:?}", t.elapsed());
        assert_eq!(memories(&b).len(), 1001);
        assert!(one < Duration::from_secs(1) && all < Duration::from_secs(10));
    }
}
