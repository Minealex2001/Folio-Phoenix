//! What a notebook holds besides its pages, as CRDT documents (Folio Cloud C3e): the own calendars and their
//! events (document `cal`), each person's «Solo esta libreta» settings (document `prefs`) and the page templates
//! (document `tpl`, `templates.rs`).
//!
//! **Shape.** A document is one flat Loro map (`r`) with an entry per field: `kind`, record id and field joined by
//! U+001F. Fields merge one by one, last writer wins; what only makes sense together is one field (`when`: the
//! start, end and repetition of an event). Flat on purpose: two devices that build the same record, each from
//! its own rows, set the same entries, where two nested maps would hide one another.
//!
//! **Deleting** keeps the fields and adds an entry with no field name: the fingerprint of what the deleter saw. A
//! record whose fields no longer match it was changed elsewhere meanwhile: it is back, for everyone, and nothing
//! is asked. A calendar with a live event is live. Writing a record again removes the mark.
//!
//! **Settings** are of a person, not of the notebook: the record is named after the member, and a field counts only
//! if that member wrote it, so nobody who may edit can, say, accept a cloud provider in someone else's name. They
//! enter the document once the notebook has an account (kv `settings.notebook` until then). What refers to this
//! computer ([`LOCAL_PREFS`]) stays here.
//!
//! **Calendars people show** to the others (`calendar/joint.rs`), in `cal`: one counts only if the person it names wrote it.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, bail};
use folio_core::calendar::{ItemData, When};
use loro::{LoroDoc, LoroValue, ValueOrContainer};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

use super::CrdtState;
use super::io::{self, Loaded};
use crate::store::LOCAL_MEMBER;

pub(crate) const CAL: &str = "cal";
pub(crate) const PREFS: &str = "prefs";
pub(crate) const TPL: &str = "tpl";
/// All of them.
pub(crate) const DOCS: [&str; 3] = [CAL, PREFS, TPL];

pub(crate) const KV_PREFS: &str = "settings.notebook";
pub(crate) const KV_SEEDED: &str = "cal.seeded";

/// Settings that name things of this computer: Quill's external servers are configured on each.
const LOCAL_PREFS: [&str; 1] = ["extEnabled"];

const SEP: char = '\u{1f}';
/// The fields of an event that go as one.
const WHEN: [&str; 4] = ["start", "end", "rrule", "exdates"];
/// The other fields an event may lack (one that is gone is written as null).
const OPTIONAL: [&str; 7] = ["notes", "location", "url", "alarms", "attendees", "raw", "title"];

type Fields = BTreeMap<String, Value>;

/// Is `id` one of these documents?
pub(crate) fn is(id: &str) -> bool {
    DOCS.contains(&id)
}

/// The document of a kind of record (`crdt_dirty_recs.kind`).
fn doc_of(kind: &str) -> Result<&'static str> {
    Ok(match kind {
        "calendar" | "event" | "flag" | "joint" => CAL,
        "pref" => PREFS,
        "template" => TPL,
        _ => bail!("unknown kind of record"),
    })
}

#[derive(Debug, Default)]
struct Rec {
    fields: Fields,
    deleted: Option<String>,
}

impl Rec {
    fn live(&self) -> bool {
        !self.fields.is_empty() && self.deleted.as_ref().is_none_or(|d| *d != fingerprint(&self.fields))
    }
}

fn fingerprint(f: &Fields) -> String {
    let set: Vec<(&String, &Value)> = f.iter().filter(|(_, v)| !v.is_null()).collect();
    io::hash_hex(&serde_json::to_string(&set).unwrap_or_default())
}

fn key(kind: &str, id: &str, field: &str) -> String {
    format!("{kind}{SEP}{id}{SEP}{field}")
}

fn split(k: &str) -> Option<(&str, &str, &str)> {
    let (kind, rest) = k.split_once(SEP)?;
    let (id, field) = rest.rsplit_once(SEP)?;
    Some((kind, id, field))
}

/// Values are kept as JSON text: what comes back is what was written, numbers included.
fn get(doc: &LoroDoc, k: &str) -> Option<Value> {
    match doc.get_map("r").get(k)? {
        ValueOrContainer::Value(LoroValue::String(s)) => serde_json::from_str(&s).ok(),
        _ => None,
    }
}

fn set(doc: &LoroDoc, k: &str, v: &Value) -> Result<()> {
    let old = get(doc, k);
    if old.as_ref() == Some(v) || (old.is_none() && v.is_null()) {
        return Ok(());
    }
    doc.get_map("r").insert(k, v.to_string())?;
    Ok(())
}

fn read(doc: &LoroDoc) -> BTreeMap<(String, String), Rec> {
    let mut out: BTreeMap<(String, String), Rec> = BTreeMap::new();
    doc.get_map("r").for_each(|k, v| {
        let (Some((kind, id, field)), ValueOrContainer::Value(LoroValue::String(s))) = (split(k), v) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&s) else { return };
        let r = out.entry((kind.to_string(), id.to_string())).or_default();
        if field.is_empty() {
            r.deleted = v.as_str().map(str::to_string);
        } else {
            r.fields.insert(field.to_string(), v);
        }
    });
    out
}

/// What the document says, for comparing two devices.
pub(crate) fn describe(doc: &LoroDoc) -> String {
    format!("{:?}", read(doc))
}

// ------------------------------------------------------------------ rows

fn kv(conn: &Connection, key: &str) -> Result<Option<Vec<u8>>> {
    Ok(conn.prepare_cached("SELECT value FROM kv WHERE key = ?1")?.query_row([key], |r| r.get(0)).optional()?)
}

fn stored_prefs(conn: &Connection) -> Result<Option<Map<String, Value>>> {
    Ok(kv(conn, KV_PREFS)?.and_then(|b| serde_json::from_slice::<Map<String, Value>>(&b).ok()))
}

fn event_fields(calendar: String, data: &str) -> Option<Fields> {
    let mut o: Map<String, Value> = serde_json::from_str(data).ok()?;
    let when: Map<String, Value> = WHEN.iter().filter_map(|k| Some((k.to_string(), o.remove(*k)?))).collect();
    let mut f: Fields = OPTIONAL.iter().map(|k| (k.to_string(), Value::Null)).collect();
    f.extend(o);
    f.insert("when".into(), Value::Object(when));
    f.insert("calendar".into(), Value::String(calendar));
    Some(f)
}

fn row(conn: &Connection, kind: &str, id: &str) -> Result<Option<Fields>> {
    Ok(match kind {
        "calendar" => conn
            .prepare_cached("SELECT name, color, visible, sort, created_at FROM cal_calendars WHERE id = ?1")?
            .query_row([id], |r| {
                Ok(Fields::from([
                    ("name".into(), json!(r.get::<_, String>(0)?)),
                    ("color".into(), json!(r.get::<_, String>(1)?)),
                    ("visible".into(), json!(r.get::<_, i64>(2)? != 0)),
                    ("sort".into(), json!(r.get::<_, i64>(3)?)),
                    ("created".into(), json!(r.get::<_, i64>(4)?)),
                ]))
            })
            .optional()?,
        "event" => {
            let r: Option<(String, String)> = conn
                .prepare_cached("SELECT calendar_id, data FROM cal_events WHERE id = ?1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            r.and_then(|(c, d)| event_fields(c, &d))
        }
        "joint" => conn
            .prepare_cached("SELECT member, name, color, digest, at FROM cal_joint WHERE id = ?1")?
            .query_row([id], |r| {
                Ok(Fields::from([
                    ("member".into(), json!(r.get::<_, String>(0)?)),
                    ("name".into(), json!(r.get::<_, String>(1)?)),
                    ("color".into(), json!(r.get::<_, String>(2)?)),
                    // (one without the other says nothing)
                    ("is".into(), json!([r.get::<_, String>(3)?, r.get::<_, i64>(4)?])),
                ]))
            })
            .optional()?,
        "template" => conn
            .prepare_cached("SELECT name, emoji, category, description, created_at, body FROM templates WHERE id = ?1")?
            .query_row([id], |r| {
                Ok(Fields::from([
                    ("name".into(), json!(r.get::<_, String>(0)?)),
                    ("emoji".into(), json!(r.get::<_, String>(1)?)),
                    ("category".into(), json!(r.get::<_, String>(2)?)),
                    ("description".into(), json!(r.get::<_, String>(3)?)),
                    ("created".into(), json!(r.get::<_, i64>(4)?)),
                    ("body".into(), json!(r.get::<_, String>(5)?)),
                ]))
            })
            .optional()?,
        "flag" => kv(conn, id)?.map(|_| Fields::from([("on".into(), json!(true))])),
        "pref" => stored_prefs(conn)?.map(|o| o.into_iter().filter(|(k, _)| !LOCAL_PREFS.contains(&k.as_str())).collect()),
        _ => None,
    })
}

/// Every record of a document that has a row.
fn rows(conn: &Connection, doc: &str, me: &str) -> Result<Vec<(&'static str, String)>> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    if doc == PREFS {
        if me != LOCAL_MEMBER && stored_prefs(conn)?.is_some() {
            out.push(("pref", me.to_string()));
        }
        return Ok(out);
    }
    if doc == TPL {
        for id in conn.prepare_cached("SELECT id FROM templates ORDER BY id")?.query_map([], |r| r.get::<_, String>(0))? {
            out.push(("template", id?));
        }
        return Ok(out);
    }
    for (kind, sql) in [("calendar", "SELECT id FROM cal_calendars ORDER BY id"), ("event", "SELECT id FROM cal_events ORDER BY id"), ("joint", "SELECT id FROM cal_joint ORDER BY id")] {
        for id in conn.prepare_cached(sql)?.query_map([], |r| r.get::<_, String>(0))? {
            out.push((kind, id?));
        }
    }
    if kv(conn, KV_SEEDED)?.is_some() {
        out.push(("flag", KV_SEEDED.to_string()));
    }
    Ok(out)
}

// ------------------------------------------------------------------ local changes

fn write(doc: &LoroDoc, kind: &str, id: &str, f: &Fields) -> Result<()> {
    set(doc, &key(kind, id, ""), &Value::Null)?;
    for (k, v) in f.iter().filter(|(k, _)| !k.is_empty() && !k.contains(SEP)) {
        set(doc, &key(kind, id, k), v)?;
    }
    Ok(())
}

pub(crate) fn has_dirty(conn: &Connection) -> Result<bool> {
    Ok(conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM crdt_dirty_recs)")?.query_row([], |r| r.get(0))?)
}

/// Turn the touched rows into changes of their documents. The caller has recorded this device's peer.
pub(crate) fn flush(conn: &Connection, st: &mut CrdtState, done: &mut Vec<Loaded>) -> Result<()> {
    let marks: Vec<(String, String)> = conn
        .prepare_cached("SELECT kind, id FROM crdt_dirty_recs ORDER BY kind, id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut by_doc: BTreeMap<&'static str, Vec<(String, String)>> = BTreeMap::new();
    for (kind, id) in marks {
        if kind != "pref" {
            by_doc.entry(doc_of(&kind)?).or_default().push((kind, id));
        } else if st.member != LOCAL_MEMBER {
            by_doc.entry(PREFS).or_default().push((kind, st.member.clone()));
        }
    }
    for (id, marks) in by_doc {
        let l = match io::load(conn, &mut st.cache, id, st.peer)? {
            None => build(conn, st, id)?,
            Some(mut l) => {
                let mut before = None;
                for (kind, rid) in &marks {
                    match row(conn, kind, rid)? {
                        Some(f) => write(&l.doc, kind, rid, &f)?,
                        // Settings are never deleted: a file without them has not got them yet.
                        None if kind == "pref" => {}
                        None => {
                            let recs = before.get_or_insert_with(|| read(&l.doc));
                            if let Some(r) = recs.get(&(kind.clone(), rid.clone())) {
                                set(&l.doc, &key(kind, rid, ""), &Value::String(fingerprint(&r.fields)))?;
                            }
                        }
                    }
                }
                io::save_local(conn, &mut l)?;
                Some(l)
            }
        };
        done.extend(l);
    }
    conn.prepare_cached("DELETE FROM crdt_dirty_recs")?.execute([])?;
    Ok(())
}

/// Build a document from the rows there are, and save it. `None`: there is nothing to put in it.
fn build(conn: &Connection, st: &CrdtState, id: &str) -> Result<Option<Loaded>> {
    let recs = rows(conn, id, &st.member)?;
    if recs.is_empty() {
        return Ok(None);
    }
    let doc = io::new_doc();
    io::write_as(conn, id, &doc, st.peer)?;
    let vv_before = doc.oplog_vv();
    for (kind, rid) in recs {
        if let Some(f) = row(conn, kind, &rid)? {
            write(&doc, kind, &rid, &f)?;
        }
    }
    let mut l = Loaded { id: id.to_string(), doc, generation: 0, new: true, vv_before };
    io::save_local(conn, &mut l)?;
    Ok(Some(l))
}

/// Is there something to put in any of `docs`, not built yet?
pub(crate) fn missing(conn: &Connection, docs: &[&str], me: &str) -> Result<bool> {
    for d in docs {
        if !rows(conn, d, me)?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Load one of these documents, or build it ([`super::ensure`]).
pub(crate) fn ensure(conn: &Connection, st: &mut CrdtState, id: &str) -> Result<Option<Loaded>> {
    if let Some(l) = io::load(conn, &mut st.cache, id, st.peer)? {
        return Ok(Some(l));
    }
    st.record_peer(conn)?;
    build(conn, st, id)
}

// ------------------------------------------------------------------ remote changes

/// What the rows need to say what the document says.
#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    Calendar { id: String, f: Fields },
    Event { id: String, calendar: String, data: Box<ItemData> },
    Joint { id: String, f: Fields },
    Template { id: String, f: Fields },
    Delete { kind: &'static str, id: String },
    Seeded,
    Prefs(Map<String, Value>),
}

/// Days a date may be from 1970 (some 27,000 years): what others write is not trusted to be near any limit.
const MAX_DAY: i64 = 10_000_000;

/// Can the dates of an item written by somebody else be worked with?
pub(crate) fn sane_item(d: &ItemData) -> bool {
    sane(&d.start) && d.end.as_ref().is_none_or(sane) && d.exdates.iter().all(sane)
}

fn sane(w: &When) -> bool {
    let day = match w {
        When::Date(d) => *d,
        When::Floating(w) => {
            if !(0..=24 * 60).contains(&i64::from(w.min)) {
                return false;
            }
            w.day
        }
        When::Instant(ms) => ms / 86_400_000,
    };
    (-MAX_DAY..=MAX_DAY).contains(&day)
}

/// The event a record describes, if it does (one of a newer version, or damaged, is left alone).
fn event(f: &Fields) -> Option<(String, ItemData)> {
    let calendar = f.get("calendar")?.as_str()?.to_string();
    let mut o = f.get("when")?.as_object()?.clone();
    o.extend(f.iter().filter(|(k, v)| !v.is_null() && *k != "calendar" && *k != "when").map(|(k, v)| (k.clone(), v.clone())));
    let d: ItemData = serde_json::from_value(Value::Object(o)).ok()?;
    sane_item(&d).then_some((calendar, d))
}

impl Change {
    /// Which record it is (never what it says).
    pub(crate) fn name(&self) -> String {
        match self {
            Change::Calendar { id, .. } => format!("calendar {id}"),
            Change::Event { id, .. } => format!("event {id}"),
            Change::Joint { id, .. } => format!("joint {id}"),
            Change::Template { id, .. } => format!("template {id}"),
            Change::Delete { kind, id } => format!("{kind} {id} (deleted)"),
            Change::Seeded => KV_SEEDED.into(),
            Change::Prefs(_) => KV_PREFS.into(),
        }
    }
}

/// What is missing in the rows for them to say what document `id` says. `me`: the member of this device.
pub(crate) fn plan(conn: &Connection, doc: &LoroDoc, id: &str, me: &str) -> Result<Vec<Change>> {
    let recs = read(doc);
    let mut out = Vec::new();
    if id == PREFS {
        let Some(r) = recs.get(&("pref".to_string(), me.to_string())).filter(|_| me != LOCAL_MEMBER) else { return Ok(out) };
        let map = doc.get_map("r");
        let had = stored_prefs(conn)?.unwrap_or_default();
        let mut now = had.clone();
        for (k, v) in r.fields.iter().filter(|(k, _)| !LOCAL_PREFS.contains(&k.as_str())) {
            let by = map.get_last_editor(&key("pref", me, k)).map(|p| io::peer_member(conn, p)).transpose()?.flatten();
            if by.is_some_and(|(m, _)| m == me) {
                now.insert(k.clone(), v.clone());
            }
        }
        if now != had {
            out.push(Change::Prefs(now));
        }
        return Ok(out);
    }
    let used: HashMap<&str, ()> =
        recs.iter().filter(|((k, _), r)| k == "event" && r.live()).filter_map(|(_, r)| Some((r.fields.get("calendar")?.as_str()?, ()))).collect();
    for ((kind, rid), r) in &recs {
        let live = r.live() || (kind == "calendar" && !r.fields.is_empty() && used.contains_key(rid.as_str()));
        let have = row(conn, kind, rid)?;
        let same = have.as_ref().is_some_and(|h| h.iter().all(|(k, v)| r.fields.get(k).unwrap_or(&Value::Null) == v));
        match kind.as_str() {
            "calendar" | "event" | "joint" | "template" if !live => {
                if have.is_some() {
                    let kind = ["event", "joint", "template"].into_iter().find(|k| k == kind).unwrap_or("calendar");
                    out.push(Change::Delete { kind, id: rid.clone() });
                }
            }
            _ if same => {}
            "calendar" => {
                if r.fields.get("name").is_some_and(Value::is_string) {
                    out.push(Change::Calendar { id: rid.clone(), f: r.fields.clone() });
                }
            }
            "event" => {
                if let Some((calendar, data)) = event(&r.fields) {
                    out.push(Change::Event { id: rid.clone(), calendar, data: Box::new(data) });
                }
            }
            "joint" => {
                let by = doc.get_map("r").get_last_editor(&key(kind, rid, "is")).map(|p| io::peer_member(conn, p)).transpose()?.flatten();
                let who = r.fields.get("member").and_then(Value::as_str);
                if rid == crate::calendar::JOINT_ALLOWED || by.is_some_and(|(m, _)| Some(m.as_str()) == who) {
                    out.push(Change::Joint { id: rid.clone(), f: r.fields.clone() });
                }
            }
            "template" => {
                if ["name", "body"].iter().all(|k| r.fields.get(*k).is_some_and(Value::is_string)) {
                    out.push(Change::Template { id: rid.clone(), f: r.fields.clone() });
                }
            }
            "flag" if rid == KV_SEEDED && have.is_none() => out.push(Change::Seeded),
            _ => {}
        }
    }
    Ok(out)
}

/// Make the rows say what document `id` says. Returns how many changed. The caller clears the dirty marks this
/// leaves.
pub(crate) fn materialize(conn: &Connection, doc: &LoroDoc, id: &str, me: &str) -> Result<usize> {
    let todo = plan(conn, doc, id, me)?;
    for c in &todo {
        match c {
            Change::Calendar { id, f } => {
                let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or_default();
                conn.prepare_cached(
                    "INSERT INTO cal_calendars(id, name, color, visible, sort, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(id) DO UPDATE SET name = ?2, color = ?3, visible = ?4, sort = ?5, created_at = ?6",
                )?
                .execute(params![
                    id,
                    text("name"),
                    text("color"),
                    i64::from(f.get("visible").and_then(Value::as_bool).unwrap_or(true)),
                    f.get("sort").and_then(Value::as_i64).unwrap_or(0),
                    f.get("created").and_then(Value::as_i64).unwrap_or(0)
                ])?;
            }
            Change::Event { id, calendar, data } => crate::calendar::write_event(conn, id, calendar, data)?,
            Change::Delete { kind, id } => {
                let sql = match *kind {
                    "event" => "DELETE FROM cal_events WHERE id = ?1",
                    "joint" => "DELETE FROM cal_joint WHERE id = ?1",
                    "template" => "DELETE FROM templates WHERE id = ?1",
                    _ => "DELETE FROM cal_calendars WHERE id = ?1",
                };
                conn.execute(sql, [id])?;
            }
            Change::Joint { id, f } => {
                let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or_default();
                let is = f.get("is").unwrap_or(&Value::Null);
                conn.prepare_cached(
                    "INSERT INTO cal_joint(id, member, name, color, digest, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(id) DO UPDATE SET member = ?2, name = ?3, color = ?4, digest = ?5, at = ?6",
                )?
                .execute(params![id, text("member"), text("name"), text("color"), is[0].as_str().unwrap_or_default(), is[1].as_i64().unwrap_or(0)])?;
            }
            Change::Template { id, f } => {
                let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or_default();
                conn.prepare_cached(
                    "INSERT INTO templates(id, name, emoji, category, description, created_at, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(id) DO UPDATE SET name = ?2, emoji = ?3, category = ?4, description = ?5, created_at = ?6, body = ?7",
                )?
                .execute(params![id, text("name"), text("emoji"), text("category"), text("description"), f.get("created").and_then(Value::as_i64).unwrap_or(0), text("body")])?;
            }
            Change::Seeded => {
                conn.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_SEEDED, b"1".as_slice()])?;
            }
            Change::Prefs(o) => {
                conn.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_PREFS, serde_json::to_vec(o)?])?;
            }
        }
    }
    if todo.iter().any(|c| matches!(c, Change::Joint { .. } | Change::Delete { kind: "joint", .. })) {
        crate::calendar::settle_joint(conn, me)?;
    }
    if !todo.is_empty() {
        folio_log::debug("crdt: records changed", &[("doc", folio_log::text(id)), ("records", todo.len().into())]);
    }
    Ok(todo.len())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use folio_core::calendar::{Calendar, OwnEvent, Wall};
    use loro::ToJson as _;

    use super::*;
    use crate::crdt::remote::envelope;
    use crate::roles::Role;
    use crate::{ImportAuth, RosterEntry, Store, StoreOptions, Synchronous};

    fn store(dir: &tempfile::TempDir, name: &str) -> Store {
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some(name.into()), ..Default::default() };
        Store::create(dir.path().join(format!("{name}.db")), o).unwrap()
    }

    fn ev(id: &str, cal: &str, title: &str) -> OwnEvent {
        OwnEvent { id: id.into(), calendar_id: cal.into(), data: ItemData::new(title, When::Floating(Wall::new(100, 600)), Some(When::Floating(Wall::new(100, 660)))) }
    }

    fn give(from: &mut Store, to: &mut Store) -> crate::CrdtImportReport {
        let r = to.crdt_import(&from.crdt_export_all().unwrap()).unwrap();
        assert!(r.rejected.is_empty(), "{:?}", r.rejected);
        r
    }

    /// Both have everything of the other, say the same, and their rows follow.
    fn meet(a: &mut Store, b: &mut Store) {
        give(a, b);
        give(b, a);
        assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
        assert_eq!(a.cal_all_events().unwrap(), b.cal_all_events().unwrap());
        assert_eq!(a.cal_calendars().unwrap(), b.cal_calendars().unwrap());
        for s in [a, b] {
            assert_eq!(s.check_crdt_consistency().unwrap(), Vec::<String>::new());
        }
    }

    fn titles(s: &Store) -> Vec<String> {
        s.cal_all_events().unwrap().into_iter().map(|e| e.data.title).collect()
    }

    #[test]
    fn calendars_and_events_reach_the_other_device_and_merge_by_field() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&dir, "a"), store(&dir, "b"));
        a.cal_ensure_defaults().unwrap();
        a.cal_delete_calendar("cal_trabajo").unwrap();
        let mut e = ev("e1", "cal_personal", "Dentist");
        e.data.alarms = vec![10];
        a.cal_put_event(&e).unwrap();
        let r = give(&mut a, &mut b);
        assert!(r.calendar && !r.settings);
        assert_eq!(b.cal_get_event("e1").unwrap().unwrap(), e);
        // The calendar deleted before stays so where the defaults were never made.
        b.cal_ensure_defaults().unwrap();
        assert_eq!(b.cal_calendars().unwrap().len(), 1);
        // One moves it, the other writes a note and takes the reminder off.
        let mut ea = e.clone();
        ea.data.start = When::Floating(Wall::new(101, 600));
        ea.data.end = Some(When::Floating(Wall::new(101, 660)));
        a.cal_put_event(&ea).unwrap();
        let mut eb = e.clone();
        eb.data.notes = "Bring the card".into();
        eb.data.alarms.clear();
        b.cal_put_event(&eb).unwrap();
        meet(&mut a, &mut b);
        let got = a.cal_get_event("e1").unwrap().unwrap().data;
        assert_eq!((got.start, got.end, got.notes.as_str(), got.alarms.len()), (ea.data.start, ea.data.end, "Bring the card", 0));
        assert_eq!(b.cal_events_between(101, 102).unwrap().len(), 1, "its days follow");
        // Nothing new: nothing to read again.
        assert!(!give(&mut a, &mut b).calendar);
        // Only what changed travels.
        let n = a.sync_outbox_pending().unwrap().max_seq;
        a.sync_outbox_acked(n).unwrap();
        let same = a.cal_get_event("e1").unwrap().unwrap();
        a.cal_put_event(&same).unwrap();
        let mut c = a.cal_calendars().unwrap()[0].clone();
        c.name = "Home".into();
        a.cal_put_calendar(&c).unwrap();
        let p = a.sync_outbox_pending().unwrap();
        assert!(p.entries == 1 && p.bytes < 400, "{p:?}");
        b.crdt_import(&a.sync_outbox_batch(1 << 20).unwrap().unwrap().envelope).unwrap();
        assert_eq!(b.cal_calendars().unwrap()[0].name, "Home");
    }

    #[test]
    fn deleting_never_takes_what_the_deleter_did_not_see() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&dir, "a"), store(&dir, "b"));
        a.cal_put_calendar(&Calendar { id: "c".into(), name: "C".into(), color: "info".into(), visible: true, sort: 0 }).unwrap();
        a.cal_put_event(&ev("e1", "c", "one")).unwrap();
        a.cal_put_event(&ev("e2", "c", "two")).unwrap();
        give(&mut a, &mut b);
        // A plain deletion.
        a.cal_delete_event("e1").unwrap();
        meet(&mut a, &mut b);
        assert_eq!(titles(&b), ["two"]);
        // Deleted here, changed there: it is back, and stays when changed back to what it was.
        a.cal_delete_event("e2").unwrap();
        b.cal_put_event(&ev("e2", "c", "two, moved")).unwrap();
        meet(&mut a, &mut b);
        assert_eq!(titles(&a), ["two, moved"]);
        a.cal_put_event(&ev("e2", "c", "two")).unwrap();
        meet(&mut a, &mut b);
        assert_eq!(titles(&b), ["two"]);
        // The calendar deleted here while there gets a new event: both stay, without the events that were seen.
        a.cal_delete_calendar("c").unwrap();
        b.cal_put_event(&ev("e3", "c", "three")).unwrap();
        meet(&mut a, &mut b);
        assert_eq!(titles(&a), ["three"]);
        assert_eq!(a.cal_calendars().unwrap().len(), 1);
        // Deleted again, for everyone.
        a.cal_delete_calendar("c").unwrap();
        meet(&mut a, &mut b);
        assert!(b.cal_calendars().unwrap().is_empty() && titles(&b).is_empty());
        // Undone (written again).
        b.cal_put_event(&ev("e3", "c", "three")).unwrap();
        meet(&mut a, &mut b);
        assert_eq!(titles(&a), ["three"]);
    }

    #[test]
    fn what_was_there_before_travels_too() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&dir, "a"), store(&dir, "b"));
        for s in [&mut a, &mut b] {
            // As a notebook of the format before leaves them: rows and no document.
            s.cal_ensure_defaults().unwrap();
            let name = s.actor().device;
            s.cal_put_event(&ev(&format!("e{name}"), "cal_personal", &name)).unwrap();
            s.conn.execute_batch("DELETE FROM crdt_docs; DELETE FROM crdt_heads; DELETE FROM sync_outbox; DELETE FROM crdt_dirty_recs;").unwrap();
            s.crdt.cache.clear();
            assert!(s.sync_build_missing().unwrap() > 0);
            assert!(s.crdt_doc_ids().unwrap().contains(&"cal".to_string()));
            assert_eq!(s.sync_build_missing().unwrap(), 0);
        }
        meet(&mut a, &mut b);
        assert_eq!(titles(&a), ["a", "b"]);
        assert_eq!(a.cal_calendars().unwrap().len(), 2);
    }

    fn roster(s: &mut Store, me: &str) {
        let r = |m: &str, role| RosterEntry { member: m.into(), role };
        s.sync_apply_roster(me, &[r("ana", Role::Owner), r("eva", Role::Editor)]).unwrap();
    }

    fn prefs(s: &Store) -> Value {
        s.kv_get(KV_PREFS).unwrap().map_or(Value::Null, |b| serde_json::from_slice(&b).unwrap())
    }

    #[test]
    fn settings_follow_the_person_and_nobody_else_writes_them() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b, mut e) = (store(&dir, "a"), store(&dir, "b"), store(&dir, "e"));
        let put = |s: &mut Store, v: Value| s.kv_set(KV_PREFS, v.to_string().as_bytes()).unwrap();
        put(&mut a, json!({"autoLockMinutes": 5, "consent": ["openai"], "extEnabled": ["here"]}));
        assert!(!a.crdt_doc_ids().unwrap().contains(&"prefs".to_string()), "not of an account yet");
        roster(&mut a, "ana");
        roster(&mut b, "ana");
        roster(&mut e, "eva");
        // Ana's other computer: all but what names things of the first one.
        assert!(give(&mut a, &mut b).settings);
        assert_eq!(prefs(&b), json!({"autoLockMinutes": 5, "consent": ["openai"]}));
        put(&mut b, json!({"autoLockMinutes": 10, "consent": ["openai"], "extEnabled": ["there"]}));
        meet(&mut a, &mut b);
        assert_eq!(prefs(&a), json!({"autoLockMinutes": 10, "consent": ["openai"], "extEnabled": ["here"]}));
        // Eva, who may edit, does not get them.
        assert!(!give(&mut a, &mut e).settings);
        assert_eq!(prefs(&e), Value::Null);
        // Nor can she set Ana's.
        let l = {
            let mut l = io::load(&e.conn, &mut io::Cache::default(), PREFS, e.crdt.peer).unwrap().unwrap();
            set(&l.doc, &key("pref", "ana", "consent"), &json!(["openai", "elsewhere"])).unwrap();
            l.doc.commit();
            io::save_local(&e.conn, &mut l).unwrap();
            l
        };
        let bytes = l.doc.export(loro::ExportMode::all_updates()).unwrap();
        let env = envelope(&e.conn, "eva", "e", vec![(PREFS.into(), bytes)]).unwrap();
        let writers: HashSet<String> = ["ana".to_string(), "eva".to_string()].into();
        let r = a.crdt_import_with(&env, ImportAuth::Writers(&writers)).unwrap();
        assert!(!r.settings && r.rejected.is_empty());
        assert_eq!(prefs(&a)["consent"], json!(["openai"]));
        // Hers are written apart, and Ana's next change wins again.
        put(&mut a, json!({"autoLockMinutes": 10, "consent": []}));
        assert!(give(&mut a, &mut b).settings);
        assert_eq!(prefs(&b)["consent"], json!([]));
    }

    #[test]
    fn damaged_records_and_documents_of_a_newer_version() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b, mut c) = (store(&dir, "a"), store(&dir, "b"), store(&dir, "c"));
        a.cal_put_event(&ev("good", "c", "good")).unwrap();
        a.cal_put_event(&ev("bad", "c", "bad")).unwrap();
        give(&mut a, &mut b);
        let mut l = io::load(&a.conn, &mut io::Cache::default(), CAL, a.crdt.peer).unwrap().unwrap();
        for (id, when) in [("bad", json!({"start": {"Date": i64::MAX}})), ("new", json!("tomorrow")), ("other", json!({"start": {"Instant": i64::MIN}}))] {
            set(&l.doc, &key("event", id, "title"), &json!("x")).unwrap();
            set(&l.doc, &key("event", id, "calendar"), &json!("c")).unwrap();
            set(&l.doc, &key("event", id, "when"), &when).unwrap();
        }
        set(&l.doc, &key("something", "else", "x"), &json!(1)).unwrap();
        l.doc.get_map("r").insert("loose", 7).unwrap();
        io::save_local(&a.conn, &mut l).unwrap();
        let newer = io::new_doc();
        newer.set_peer_id(a.crdt.peer).unwrap();
        newer.get_map("m").insert("k", "v").unwrap();
        let mut n = Loaded { id: "future".into(), doc: newer, generation: 0, new: true, vv_before: Default::default() };
        io::save_local(&a.conn, &mut n).unwrap();
        a.crdt.cache.clear();
        // What makes no sense is left as it was; what is not known is passed on.
        give(&mut a, &mut b);
        assert_eq!(titles(&b), ["bad", "good"]);
        give(&mut b, &mut c);
        assert_eq!(titles(&c), ["good"]);
        assert_eq!(io::load_plain(&c.conn, "future").unwrap().unwrap().get_deep_value().to_json_value(), json!({"m": {"k": "v"}}));
    }

    #[test]
    fn a_calendar_with_thousands_of_events_is_quick_to_write_and_to_take() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&dir, "a"), store(&dir, "b"));
        for i in 0..3000 {
            a.conn.execute("INSERT INTO cal_events(id, calendar_id, first_day, last_day, data, updated_at) VALUES (?1, 'c', 0, 9, ?2, 0)", params![format!("e{i}"), serde_json::to_string(&ev("x", "c", "t").data).unwrap()]).unwrap();
        }
        let t = web_time::Instant::now();
        a.cal_put_event(&ev("one", "c", "one")).unwrap();
        let first = t.elapsed();
        let t = web_time::Instant::now();
        for i in 0..50 {
            a.cal_put_event(&ev("one", "c", &format!("one {i}"))).unwrap();
        }
        let each = t.elapsed() / 50;
        let bytes = a.crdt_export_all().unwrap();
        let t = web_time::Instant::now();
        b.crdt_import(&bytes).unwrap();
        println!("3,000 events: document built in {first:?}, one event written in {each:?}, taken in {:?} ({} KiB)", t.elapsed(), bytes.len() / 1024);
        assert_eq!(b.cal_all_events().unwrap().len(), 3001);
        let t = web_time::Instant::now();
        b.cal_delete_calendar("c").unwrap();
        println!("all deleted in {:?}", t.elapsed());
        assert!(t.elapsed().as_secs() < 10);
    }
}
