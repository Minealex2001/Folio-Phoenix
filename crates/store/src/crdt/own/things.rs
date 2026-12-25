//! Calendar accounts, subscriptions and known voices (see `own.rs`).
//!
//! **Accounts** go without their password or token, and without where this computer keeps it (`config.secret`): on
//! another computer the account is there and asks to sign in. The calendars of the operating system stay on their
//! computer unless the person says otherwise ([`Store::cal_account_share`]); then the others only show them. How the last fetch went is of each device. The events it brought travel as a file (`calendar/shared.rs`):
//! `events` says which one, and when the calendar was read.
//!
//! **Voices** are numbered on each device; their `uid` is the same on all. What a speaker says of a voice names it by
//! `uid`. The undo of a speaker's last change is of the device that made it, and ends when another changes it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context as _, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{CALENDARS, Fields, Key, Rec, Row, entry_id, object, str_of, text_json};
use crate::crdt::remote::CrdtImportReport;

/// The provider of the operating system's own calendars (`syscal.rs` in the app).
const SYSTEM: &str = "system";
/// Those of another computer of the person. In the document they are of the system too; who reads them, no other does.
const FAR: &str = crate::CAL_SYSTEM_FAR;
/// In an account's config: where this computer keeps its password or token.
const SECRET: &str = "secret";

/// Kinds whose records may come back after they were deleted.
pub(super) fn comes_back(kind: &str) -> bool {
    matches!(kind, "account" | "source" | "events" | "voice" | "speaker")
}

/// Name the files the calendars' events are in, and no others, so that the other members' devices tell the server
/// they are in use.
pub(super) fn name_files(own: &super::Own) -> Result<()> {
    let recs = own.read();
    let files: BTreeSet<String> = recs
        .iter()
        .filter(|((k, _), r)| k == "events" && !r.dead)
        .filter_map(|(_, r)| Some(super::entry("file", &super::file_id(own.key, r.fields.get("is")?[0].as_str()?), "")))
        .collect();
    let map = own.doc.get_map("r");
    let there: BTreeSet<String> = own.entries().into_iter().filter(|e| e.starts_with("file")).collect();
    for e in there.difference(&files) {
        map.delete(e)?;
    }
    for e in files.difference(&there) {
        map.insert(e, true)?;
    }
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// A print: whole 32-bit floats, all finite.
fn print_of(v: &Value) -> Option<Vec<u8>> {
    let s = v.as_str().filter(|s| s.is_ascii() && s.len() % 8 == 0)?;
    let b = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect::<Option<Vec<u8>>>()?;
    b.chunks_exact(4).all(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]).is_finite()).then_some(b)
}

/// Voices of this device by number, and the numbers of their `uid`s.
fn uids(conn: &Connection) -> Result<HashMap<i64, String>> {
    Ok(conn.prepare_cached("SELECT id, uid FROM voices")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

fn id_of(conn: &Connection, uid: &str) -> Result<Option<i64>> {
    Ok(conn.prepare_cached("SELECT id FROM voices WHERE uid = ?1")?.query_row([uid], |r| r.get(0)).optional()?)
}

/// The provider as the document says it.
fn said(provider: &str) -> &str {
    if provider == FAR { SYSTEM } else { provider }
}

/// The provider as this computer keeps it: `have` is what the row says, if there is one.
fn kept<'a>(provider: &'a str, have: Option<String>) -> &'a str {
    if provider == SYSTEM && have.as_deref() != Some(SYSTEM) { FAR } else { provider }
}

/// A calendar of this computer's system that the person does not share.
fn private(conn: &Connection, source: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached(&format!("SELECT NOT {} FROM cal_sources s WHERE s.id = ?1", crate::calendar::MAY_SHARE))?
        .query_row([source], |r| r.get(0))
        .optional()?
        .unwrap_or(false))
}

pub(super) fn row(conn: &Connection, kind: &str, id: &str) -> Result<Row> {
    if kind == "source" && crate::calendar::is_joint(id) {
        return Ok(Row::NotYet); // of somebody else (`calendar/joint.rs`)
    }
    let f = match kind {
        "account" => {
            let a = conn
                .prepare_cached("SELECT provider, display, config, sort, created_at FROM cal_accounts WHERE id = ?1")?
                .query_row([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))
                .optional()?;
            let Some((provider, display, config, sort, created)) = a else { return Ok(Row::Gone) };
            let mut config = text_json(Some(config));
            if provider == SYSTEM && config[crate::calendar::SHARE] != json!(true) {
                return Ok(Row::Private);
            }
            if let Some(o) = config.as_object_mut() {
                o.remove(SECRET);
            }
            Fields::from([
                ("made".into(), json!([said(&provider), created])),
                ("display".into(), json!(display)),
                ("config".into(), config),
                ("sort".into(), json!(sort)),
            ])
        }
        "source" => {
            let f = conn
                .prepare_cached("SELECT provider, created_at, name, config, color, visible, interval_min, sort, account_id, remote_id FROM cal_sources WHERE id = ?1")?
                .query_row([id], |r| {
                    Ok(Fields::from([
                        ("made".into(), json!([said(&r.get::<_, String>(0)?), r.get::<_, i64>(1)?])),
                        ("name".into(), json!(r.get::<_, String>(2)?)),
                        ("config".into(), text_json(r.get(3)?)),
                        ("color".into(), json!(r.get::<_, String>(4)?)),
                        ("visible".into(), json!(r.get::<_, i64>(5)? != 0)),
                        ("every".into(), json!(r.get::<_, i64>(6)?)),
                        ("sort".into(), json!(r.get::<_, i64>(7)?)),
                        ("of".into(), json!([r.get::<_, Option<String>>(8)?, r.get::<_, Option<String>>(9)?])),
                    ]))
                })
                .optional()?;
            match f {
                None => return Ok(Row::Gone),
                Some(_) if private(conn, id)? => return Ok(Row::Private),
                Some(f) => f,
            }
        }
        "events" => {
            if private(conn, id)? {
                return Ok(Row::Private);
            }
            let f = conn
                .prepare_cached("SELECT digest, at FROM cal_shared WHERE source_id = ?1 AND digest IS NOT NULL")?
                .query_row([id], |r| Ok(Fields::from([("is".into(), json!([r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?]))])))
                .optional()?;
            return Ok(f.map_or(Row::Gone, Row::Is));
        }
        "voice" => {
            let f = conn
                .prepare_cached(
                    "SELECT name, created_at, model, vec, weight_ms, prints, meetings, speech_ms, heard_at, last_meeting, last_page, sample_from, sample_to FROM voices WHERE uid = ?1",
                )?
                .query_row([id], |r| {
                    Ok(Fields::from([
                        ("name".into(), json!(r.get::<_, String>(0)?)),
                        ("created".into(), json!(r.get::<_, i64>(1)?)),
                        ("print".into(), json!([r.get::<_, String>(2)?, hex(&r.get::<_, Vec<u8>>(3)?), r.get::<_, i64>(4)?, r.get::<_, i64>(5)?])),
                        (
                            "heard".into(),
                            json!([
                                r.get::<_, i64>(6)?,
                                r.get::<_, i64>(7)?,
                                r.get::<_, i64>(8)?,
                                r.get::<_, Option<String>>(9)?,
                                r.get::<_, Option<String>>(10)?,
                                r.get::<_, Option<i64>>(11)?,
                                r.get::<_, Option<i64>>(12)?
                            ]),
                        ),
                    ]))
                })
                .optional()?;
            let Some(f) = f else { return Ok(Row::Gone) };
            f
        }
        "speaker" => {
            let (meeting, speaker) = id.split_once('/').context("a speaker")?;
            let s = conn
                .prepare_cached(
                    "SELECT ord, page, label, model, vec, speech_ms, sample_from, sample_to, state, voice_id, rejected, touch, created_at FROM voice_meeting WHERE meeting = ?1 AND speaker = ?2",
                )?
                .query_row([meeting, speaker], |r| {
                    Ok((
                        json!({
                            "meeting": meeting,
                            "speaker": speaker,
                            "ord": r.get::<_, i64>(0)?,
                            "page": r.get::<_, String>(1)?,
                            "label": r.get::<_, String>(2)?,
                            "model": r.get::<_, String>(3)?,
                            "vec": hex(&r.get::<_, Vec<u8>>(4)?),
                            "speech": r.get::<_, i64>(5)?,
                            "sample": [r.get::<_, Option<i64>>(6)?, r.get::<_, Option<i64>>(7)?],
                            "state": r.get::<_, String>(8)?,
                            "touch": text_json(r.get(11)?),
                            "created": r.get::<_, i64>(12)?,
                        }),
                        r.get::<_, Option<i64>>(9)?,
                        text_json(r.get(10)?),
                    ))
                })
                .optional()?;
            let Some((mut s, voice, rejected)) = s else { return Ok(Row::Gone) };
            let by_id = uids(conn)?;
            s["voice"] = json!(voice.and_then(|v| by_id.get(&v)));
            s["rejected"] = rejected.as_array().into_iter().flatten().filter_map(|v| by_id.get(&v.as_i64()?)).map(|u| json!(u)).collect();
            Fields::from([("is".into(), s)])
        }
        _ => bail!("unknown kind of record"),
    };
    Ok(Row::Is(f))
}

// ------------------------------------------------------------------ remote changes

fn put_account(conn: &Connection, id: &str, f: &Fields) -> Result<bool> {
    let g = |k: &str| f.get(k).unwrap_or(&Value::Null);
    let (Some(provider), Some(display), Some(config)) = (g("made")[0].as_str(), g("display").as_str(), g("config").as_object()) else { return Ok(false) };
    let have = conn.prepare_cached("SELECT provider FROM cal_accounts WHERE id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    let provider = kept(provider, have);
    // Where the password is, only this computer knows.
    let mut config = config.clone();
    config.remove(SECRET);
    let mine: Option<String> = conn.prepare_cached("SELECT config FROM cal_accounts WHERE id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    if let Some(s) = text_json(mine).get(SECRET) {
        config.insert(SECRET.into(), s.clone());
    }
    conn.prepare_cached(
        "INSERT INTO cal_accounts(id, provider, display, config, status, sort, created_at) VALUES (?1, ?2, ?3, ?4, CASE WHEN ?2 = 'system-far' THEN 'ok' ELSE 'reauth' END, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET provider = ?2, display = ?3, config = ?4, sort = ?5, created_at = ?6",
    )?
    .execute(params![id, provider, display, Value::Object(config).to_string(), g("sort").as_i64().unwrap_or(0), g("made")[1].as_i64().unwrap_or(0)])?;
    Ok(true)
}

fn put_source(conn: &Connection, id: &str, f: &Fields) -> Result<bool> {
    let g = |k: &str| f.get(k).unwrap_or(&Value::Null);
    let (Some(provider), Some(name), Some(color)) = (g("made")[0].as_str(), g("name").as_str(), g("color").as_str()) else { return Ok(false) };
    let have = conn.prepare_cached("SELECT provider FROM cal_sources WHERE id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    let provider = kept(provider, have);
    // Another address or calendar: what was read of the one before does not count.
    conn.prepare_cached(
        "INSERT INTO cal_sources(id, provider, created_at, name, config, color, visible, interval_min, sort, account_id, remote_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
           sync_state = CASE WHEN account_id IS ?10 AND remote_id IS ?11 THEN sync_state END,
           last_attempt_ms = CASE WHEN account_id IS ?10 AND remote_id IS ?11 AND config = ?5 THEN last_attempt_ms END,
           provider = ?2, created_at = ?3, name = ?4, config = ?5, color = ?6, visible = ?7, interval_min = ?8, sort = ?9, account_id = ?10, remote_id = ?11",
    )?
    .execute(params![
        id,
        provider,
        g("made")[1].as_i64().unwrap_or(0),
        name,
        object(g("config")),
        color,
        g("visible").as_bool().unwrap_or(true) as i64,
        // (a u32 when it is read)
        g("every").as_i64().unwrap_or(60).clamp(0, 527_040),
        g("sort").as_i64().unwrap_or(0),
        str_of(&g("of")[0]),
        str_of(&g("of")[1])
    ])?;
    Ok(true)
}

fn put_events(conn: &Connection, source: &str, f: &Fields) -> Result<bool> {
    let is = f.get("is").unwrap_or(&Value::Null);
    let (Some(digest), Some(at)) = (is[0].as_str().filter(|d| crate::attachments::valid_hash(d)), is[1].as_i64()) else { return Ok(false) };
    conn.prepare_cached("INSERT INTO cal_shared(source_id, digest, at) VALUES (?1, ?2, ?3) ON CONFLICT(source_id) DO UPDATE SET digest = ?2, at = ?3")?.execute(params![source, digest, at])?;
    Ok(true)
}

fn put_voice(conn: &Connection, uid: &str, f: &Fields) -> Result<bool> {
    let g = |k: &str| f.get(k).unwrap_or(&Value::Null);
    let (p, h) = (g("print"), g("heard"));
    let (Some(name), Some(model), Some(vec)) = (g("name").as_str(), p[0].as_str(), print_of(&p[1])) else { return Ok(false) };
    let n = |v: &Value| v.as_i64().unwrap_or(0).max(0);
    conn.prepare_cached(
        "INSERT INTO voices(id, uid, name, created_at, model, vec, weight_ms, prints, meetings, speech_ms, heard_at, last_meeting, last_page, sample_from, sample_to)
         VALUES ((SELECT COALESCE(MAX(id), 0) + 1 FROM voices), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT(uid) DO UPDATE SET name = ?2, created_at = ?3, model = ?4, vec = ?5, weight_ms = ?6, prints = ?7, meetings = ?8, speech_ms = ?9, heard_at = ?10,
           last_meeting = ?11, last_page = ?12, sample_from = ?13, sample_to = ?14",
    )?
    .execute(params![uid, name, n(g("created")), model, vec, n(&p[2]), n(&p[3]), n(&h[0]), n(&h[1]), n(&h[2]), str_of(&h[3]), str_of(&h[4]), h[5].as_i64(), h[6].as_i64()])?;
    Ok(true)
}

/// `gone`: the voices that were forgotten. The print of a speaker one of them named goes with it.
fn put_speaker(conn: &Connection, s: &Value, gone: &BTreeSet<&str>) -> Result<bool> {
    let t = |k: &str| s[k].as_str();
    let (Some(meeting), Some(speaker), Some(page), Some(label), Some(model), Some(mut vec)) = (t("meeting"), t("speaker"), t("page"), t("label"), t("model"), print_of(&s["vec"])) else {
        return Ok(false);
    };
    let Some(state) = t("state").filter(|s| [crate::VOICE_KNOWN, crate::VOICE_PROPOSED, crate::VOICE_NEW, crate::VOICE_NAMED, crate::VOICE_SHORT].contains(s)) else { return Ok(false) };
    if t("voice").is_some_and(|v| gone.contains(v)) {
        vec.clear();
    }
    let voice = t("voice").map(|v| id_of(conn, v)).transpose()?.flatten();
    let mut rejected = Vec::new();
    for v in s["rejected"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        rejected.extend(id_of(conn, v)?);
    }
    conn.prepare_cached(
        "INSERT INTO voice_meeting(meeting, speaker, ord, page, label, model, vec, speech_ms, sample_from, sample_to, state, voice_id, rejected, touch, undo, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, NULL, ?15)
         ON CONFLICT(meeting, speaker) DO UPDATE SET ord = ?3, page = ?4, label = ?5, model = ?6, vec = ?7, speech_ms = ?8, sample_from = ?9, sample_to = ?10, state = ?11,
           voice_id = ?12, rejected = ?13, touch = ?14, undo = NULL, created_at = ?15",
    )?
    .execute(params![
        meeting,
        speaker,
        s["ord"].as_i64().unwrap_or(0),
        page,
        label,
        model,
        vec,
        s["speech"].as_i64().unwrap_or(0).max(0),
        s["sample"][0].as_i64(),
        s["sample"][1].as_i64(),
        state,
        voice,
        json!(rejected).to_string(),
        s["touch"].is_object().then(|| s["touch"].to_string()),
        s["created"].as_i64().unwrap_or(0)
    ])?;
    Ok(true)
}

fn delete(conn: &Connection, kind: &str, id: &str, rep: &mut CrdtImportReport) -> Result<()> {
    match kind {
        "account" => {
            let config: String = conn.query_row("SELECT config FROM cal_accounts WHERE id = ?1", [id], |r| r.get(0))?;
            if let Some(place) = text_json(Some(config))[SECRET].as_str() {
                rep.accounts_gone.insert((id.to_string(), place.to_string()));
            }
            crate::calendar::delete_account(conn, id)?;
        }
        "source" => crate::calendar::delete_source(conn, id)?,
        "events" => {
            conn.execute("DELETE FROM cal_shared WHERE source_id = ?1", [id])?;
        }
        "voice" => {
            let n = id_of(conn, id)?;
            conn.execute("DELETE FROM voices WHERE uid = ?1", [id])?;
            // Its number may be given to another.
            conn.execute("UPDATE voice_meeting SET voice_id = NULL, touch = NULL, undo = NULL WHERE voice_id = ?1", [n])?;
        }
        _ => {
            let (meeting, speaker) = id.split_once('/').context("a speaker")?;
            conn.execute("DELETE FROM voice_meeting WHERE meeting = ?1 AND speaker = ?2", [meeting, speaker])?;
        }
    }
    Ok(())
}

/// Make the rows say what the document of the calendars or of the voices says. Returns how many changed.
pub(super) fn materialize(conn: &Connection, key: &Key, part: &str, recs: &BTreeMap<(String, String), Rec>, rep: &mut CrdtImportReport) -> Result<usize> {
    let calendars = part == CALENDARS;
    let of = |kind: &'static str| recs.iter().filter(move |((k, _), _)| k == kind).map(|((_, id), r)| (id.as_str(), r));
    let gone: BTreeSet<&str> = of("voice").filter(|(_, r)| r.dead).map(|(id, _)| id).collect();
    let mut n = 0;
    // What others refer to, first.
    for kind in if calendars { &["account", "source", "events"][..] } else { &["voice", "speaker"] }.iter().copied() {
        // Speakers' ids say nothing of the row: which of those here is each deleted one?
        let mut here: HashMap<String, String> = HashMap::new();
        if kind == "speaker" && of(kind).any(|(_, r)| r.dead) {
            for id in conn.prepare_cached("SELECT meeting || '/' || speaker FROM voice_meeting")?.query_map([], |r| r.get::<_, String>(0))? {
                let id = id?;
                here.insert(entry_id(key, kind, &id), id);
            }
        }
        for (rid, r) in of(kind) {
            let id = match (kind, r.dead) {
                ("speaker", true) => here.get(rid).cloned().unwrap_or_default(),
                ("speaker", false) => {
                    let s = r.fields.get("is").unwrap_or(&Value::Null);
                    format!("{}/{}", str_of(&s["meeting"]).unwrap_or_default(), str_of(&s["speaker"]).unwrap_or_default())
                }
                _ => rid.to_string(),
            };
            if id.is_empty() || id == "/" {
                continue;
            }
            let before = match row(conn, kind, &id)? {
                Row::NotYet | Row::Private => continue,
                Row::Gone if r.dead => continue,
                Row::Gone => None,
                Row::Is(f) => Some(f),
            };
            if r.dead {
                delete(conn, kind, &id, rep)?;
                n += 1;
                continue;
            }
            if before.as_ref() == Some(&r.fields) {
                continue;
            }
            let put = match kind {
                "account" => put_account(conn, &id, &r.fields)?,
                "source" => put_source(conn, &id, &r.fields)?,
                "events" => put_events(conn, &id, &r.fields)?,
                "voice" => put_voice(conn, &id, &r.fields)?,
                _ => put_speaker(conn, r.fields.get("is").unwrap_or(&Value::Null), &gone)?,
            };
            // (what it cannot say, such as a voice that is not here, is no change each time)
            n += usize::from(put && !matches!((row(conn, kind, &id)?, before), (Row::Is(a), Some(b)) if a == b));
        }
    }
    if n > 0 {
        *(if calendars { &mut rep.calendar } else { &mut rep.voices }) = true;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use folio_core::calendar::{Account, AccountStatus, Source};

    use super::super::tests::{ANA, BEA, device, give, has};
    use super::*;
    use crate::{NameAs, NewMeetingVoice, Store, VOICE_KNOWN, VOICE_NAMED, VOICE_NEW};

    fn account(id: &str, provider: &str) -> Account {
        Account { id: id.into(), provider: provider.into(), display: "ana@mail.test".into(), config: json!({ "url": "https://dav.test/", "secret": "keyring" }) }
    }

    fn source(id: &str, provider: &str, url: &str) -> Source {
        Source { id: id.into(), provider: provider.into(), name: format!("Cal {id}"), config: json!({ "url": url }), color: "info".into(), visible: true, interval_min: 15, last_attempt_ms: None, last_ok_ms: None, last_error: None, sort: 0 }
    }

    fn sources(s: &Store) -> Vec<String> {
        let mut v: Vec<String> = s.cal_sources().unwrap().into_iter().map(|s| s.name).collect();
        v.sort();
        v
    }

    fn heard(speaker: &str, v: [f32; 2], state: &str, voice: Option<i64>) -> NewMeetingVoice {
        NewMeetingVoice { speaker: speaker.into(), model: "campp".into(), vector: v.to_vec(), speech_ms: 10_000, sample: Some((0, 5_000)), state: state.into(), voice_id: voice }
    }

    fn name(s: &mut Store, meeting: &str, speaker: &str, who: &str) -> i64 {
        s.voice_meeting_name(meeting, speaker, &NameAs::Name { name: who.into(), remember: true }).unwrap().voice_id.unwrap()
    }

    fn voices(s: &Store) -> Vec<(String, i64)> {
        let mut v: Vec<_> = s.voices_list().unwrap().into_iter().map(|v| (v.name, v.meetings)).collect();
        v.sort();
        v
    }

    fn same(a: &Store, b: &Store) {
        assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
        for s in [a, b] {
            assert_eq!(s.check_crdt_consistency().unwrap(), Vec::<String>::new());
        }
    }

    #[test]
    fn accounts_and_subscriptions_travel_without_their_secret() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = device(&dir, "a", "ana", ANA);
        a.cal_put_account(&account("acc", "caldav"), 0).unwrap();
        a.cal_put_account_source(&source("Work", "caldav", ""), "acc", "/cal/work/").unwrap();
        a.cal_put_source(&source("Football", "ics", "https://ics.test/private-token")).unwrap();
        a.cal_put_account(&account("sys", "system"), 1).unwrap();
        a.cal_put_account_source(&source("Of this computer", "system", ""), "sys", "x").unwrap();
        a.secret_put("acct", b"the password").ok();
        a.cal_set_source_status("Football", 7, Some(7), None).unwrap();
        let sent = a.crdt_export_all().unwrap();
        for s in ["dav.test", "private-token", "ana@mail.test", "Cal ", "keyring", "the password", "Of this computer"] {
            assert!(!has(&sent, s), "{s}");
        }
        // Not for another member.
        let mut bea = device(&dir, "bea", "bea", BEA);
        assert!(!give(&mut a, &mut bea).calendar);
        assert!(bea.cal_sources().unwrap().is_empty() && bea.cal_accounts().unwrap().is_empty());

        let mut b = device(&dir, "b", "ana", ANA);
        assert!(give(&mut bea, &mut b).calendar);
        assert_eq!(sources(&b), ["Cal Football", "Cal Work"]);
        let acc = b.cal_accounts().unwrap();
        assert_eq!((acc.len(), acc[0].status, acc[0].account.config.get("secret")), (1, AccountStatus::Reauth, None));
        assert_eq!(b.cal_source_link("Work").unwrap().unwrap().remote_id, "/cal/work/");
        assert!(b.cal_sources().unwrap().iter().all(|s| s.last_attempt_ms.is_none()));

        // Signed in there: each computer keeps where its own secret is.
        let mut acct = acc[0].account.clone();
        acct.config["secret"] = json!("notebook");
        acct.config["default_source"] = json!("Work");
        b.cal_put_account(&acct, 0).unwrap();
        b.cal_set_account_status("acc", AccountStatus::Ok, None).unwrap();
        let mut f = source("Football", "ics", "https://ics.test/other");
        f.color = "danger".into();
        b.cal_put_source(&f).unwrap();
        give(&mut b, &mut a);
        let c = a.cal_account("acc").unwrap().unwrap();
        assert_eq!((c.account.config["secret"].as_str(), c.account.config["default_source"].as_str(), c.status), (Some("keyring"), Some("Work"), AccountStatus::Ok));
        let f = a.cal_sources().unwrap().into_iter().find(|s| s.id == "Football").unwrap();
        assert_eq!((f.color.as_str(), f.last_attempt_ms), ("danger", None), "another address: read again");
        give(&mut a, &mut b);
        same(&a, &b);

        // Deleted: also there, and the app is told which secret to forget. The computer's own calendar stays.
        b.cal_delete_account("acc").unwrap();
        let r = give(&mut b, &mut a);
        assert!(r.calendar);
        assert_eq!(r.accounts_gone.into_iter().collect::<Vec<_>>(), [("acc".to_string(), "keyring".to_string())]);
        assert_eq!(sources(&a), ["Cal Football", "Cal Of this computer"]);
        // And back.
        a.cal_put_account(&account("acc", "caldav"), 0).unwrap();
        give(&mut a, &mut b);
        assert_eq!(b.cal_accounts().unwrap().len(), 1);
        assert!(!give(&mut a, &mut b).calendar, "nothing new");
        same(&a, &b);
    }

    #[test]
    fn the_systems_calendars_are_shared_only_while_the_person_wants() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (device(&dir, "a", "ana", ANA), device(&dir, "b", "ana", ANA));
        a.cal_put_account(&account("sys", "system"), 1).unwrap();
        a.cal_put_account_source(&source("Work", "system", ""), "sys", "x").unwrap();
        a.cal_put_source(&source("Football", "ics", "https://ics.test/")).unwrap();
        give(&mut a, &mut b);
        assert_eq!((sources(&b), b.cal_accounts().unwrap().len()), (vec!["Cal Football".to_string()], 0));

        a.cal_account_share("sys", true).unwrap();
        give(&mut a, &mut b);
        let (acc, src) = (b.cal_accounts().unwrap().remove(0), b.cal_sources().unwrap());
        assert_eq!((acc.account.provider.as_str(), acc.status), (crate::CAL_SYSTEM_FAR, AccountStatus::Ok));
        assert!(src.iter().any(|s| s.name == "Cal Work" && s.provider == crate::CAL_SYSTEM_FAR));
        // Each keeps its own word for it, whoever changes something.
        let mut w = src.into_iter().find(|s| s.name == "Cal Work").unwrap();
        w.color = "danger".into();
        b.cal_put_source(&w).unwrap();
        give(&mut b, &mut a);
        let w = a.cal_sources().unwrap().into_iter().find(|s| s.name == "Cal Work").unwrap();
        assert_eq!((w.color.as_str(), w.provider.as_str(), a.cal_account("sys").unwrap().unwrap().account.provider.as_str()), ("danger", "system", "system"));
        same(&a, &b);

        // No more: gone from there, still here.
        a.cal_account_share("sys", false).unwrap();
        give(&mut a, &mut b);
        assert_eq!((sources(&b), b.cal_accounts().unwrap().len()), (vec!["Cal Football".to_string()], 0));
        assert_eq!((sources(&a), a.cal_accounts().unwrap().len()), (vec!["Cal Football".to_string(), "Cal Work".to_string()], 1));
        give(&mut b, &mut a);
        assert_eq!(sources(&a).len(), 2);
        same(&a, &b);
        // And again.
        a.cal_account_share("sys", true).unwrap();
        give(&mut a, &mut b);
        assert_eq!(sources(&b).len(), 2);
        same(&a, &b);
    }

    #[test]
    fn voices_keep_who_they_are_on_every_device() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = device(&dir, "a", "ana", ANA);
        let mut b = device(&dir, "b", "ana", ANA);
        // The same number on each for different people.
        a.voices_record_meeting("m1", "p", &[heard("S/1", [1., 0.], VOICE_NEW, None), heard("S2", [0., 1.], VOICE_NEW, None)]).unwrap();
        b.voices_record_meeting("m2", "p", &[heard("S1", [0., 1.], VOICE_NEW, None)]).unwrap();
        let marta = name(&mut a, "m1", "S/1", "Marta");
        let luis = name(&mut b, "m2", "S1", "Luis");
        assert_eq!(marta, luis);
        let sent = a.crdt_export_all().unwrap();
        assert!(!has(&sent, "Marta") && !has(&sent, "S/1") && !has(&sent, "m1/"));
        assert!(give(&mut a, &mut b).voices);
        assert!(give(&mut b, &mut a).voices);
        same(&a, &b);
        let both = [("Luis".to_string(), 1), ("Marta".to_string(), 1)];
        assert_eq!((voices(&a), voices(&b)), (both.to_vec(), both.to_vec()));
        for s in [&a, &b] {
            let rows = s.voice_meeting_rows("m1").unwrap();
            assert_eq!((rows[0].voice_name.as_deref(), rows[0].state.as_str(), rows[1].voice_name.as_deref()), (Some("Marta"), VOICE_NAMED, None));
            assert_eq!(s.voice_meeting_rows("m2").unwrap()[0].voice_name.as_deref(), Some("Luis"));
        }
        // Heard on b, turned down on a: the meeting stops counting on both.
        let on_b = b.voices_list().unwrap().into_iter().find(|v| v.name == "Marta").unwrap().id;
        b.voices_record_meeting("m3", "p", &[heard("S1", [1., 0.], VOICE_KNOWN, Some(on_b))]).unwrap();
        give(&mut b, &mut a);
        assert_eq!(voices(&a)[1], ("Marta".to_string(), 2));
        a.voice_meeting_reject("m3", "S1").unwrap();
        give(&mut a, &mut b);
        assert_eq!(voices(&b)[1], ("Marta".to_string(), 1));
        assert_eq!(b.voice_meeting_rows("m3").unwrap()[0].rejected, [on_b]);
        assert!(!b.voice_meeting_rows("m3").unwrap()[0].can_undo);
        same(&a, &b);

        // Forgotten on a while b hears it again: forgotten, with every print.
        let on_a = a.voices_list().unwrap().into_iter().find(|v| v.name == "Marta").unwrap().id;
        let undo = a.voices_forget(on_a).unwrap();
        b.voices_record_meeting("m4", "p", &[heard("S1", [1., 0.], VOICE_KNOWN, Some(on_b))]).unwrap();
        give(&mut a, &mut b);
        give(&mut b, &mut a);
        for s in [&a, &b] {
            assert_eq!(voices(s), [("Luis".to_string(), 1)]);
            for m in ["m1", "m4"] {
                assert!(s.voice_meeting_rows(m).unwrap()[0].vector.is_empty(), "{m}");
            }
        }
        assert!(!give(&mut a, &mut b).voices && !give(&mut b, &mut a).voices, "nothing new");
        // «Deshacer» brings it back everywhere.
        a.voices_restore(&undo).unwrap();
        give(&mut a, &mut b);
        assert_eq!(voices(&b), [("Luis".to_string(), 1), ("Marta".to_string(), 1)]);
        assert_eq!(b.voice_meeting_rows("m1").unwrap()[0].voice_name.as_deref(), Some("Marta"));
        // Joined into one.
        let id = |s: &Store, n: &str| s.voices_list().unwrap().into_iter().find(|v| v.name == n).unwrap().id;
        b.voices_merge(id(&b, "Luis"), id(&b, "Marta"), "Luis").unwrap();
        give(&mut b, &mut a);
        assert_eq!(voices(&a), [("Luis".to_string(), 2)]);
        assert_eq!(a.voice_meeting_rows("m1").unwrap()[0].voice_name.as_deref(), Some("Luis"));
        same(&a, &b);
        // A meeting deleted and processed again.
        a.voices_delete_meeting("m1").unwrap();
        give(&mut a, &mut b);
        assert!(b.voice_meeting_rows("m1").unwrap().is_empty());
        a.voices_record_meeting("m1", "p", &[heard("S/1", [1., 0.], VOICE_NEW, None)]).unwrap();
        give(&mut a, &mut b);
        assert_eq!(b.voice_meeting_rows("m1").unwrap().len(), 1);
        b.voices_forget_all().unwrap();
        give(&mut b, &mut a);
        assert!(a.voices_list().unwrap().is_empty() && a.voice_meeting_rows("m2").unwrap().is_empty());
        same(&a, &b);
    }
}
