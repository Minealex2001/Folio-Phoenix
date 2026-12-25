//! Another device's copy of a notebook, for trying Folio with `FOLIO_TEST_REMOTE=<folder>` (debug builds; see
//! `crates/app/src/cloud/live.rs`): it writes in its own copy and leaves its changes in a file.
//!
//!     cargo run -p folio-store --example crdt_peer -- <copy.db> <name> <from> <out.crdt> [change…]
//!
//! `copy.db` is made the first time; with `-` as the name it is the app's own notebook (closed), as its
//! device. `from`: the notebook file to start from (closed), the changes the app left in `out/app.bin`, or `-`. Changes, in the page with the most blocks (blocks are named by their id):
//! `text:<id>:<text>`, `replace:<id>:<what>:<with>` (or `<what>=><with>`, if they have colons), `add:<id before>:<new id>:<text>`, `del:<id>`,
//! `move:<id>:<id before>`, `prop:<name>:<value>`, `event:<id>:<title>` (today at 10:00), `unevent:<id>`,
//! `ask:<conversation title>:<question>:<answer>` (made if there is none), `unchat:<title>`, `memory:<text>`,
//! `subscribe:<name>:<ICS address>`, `unsubscribe:<name>`, `account:<id>:<address>`, `voice:<meeting block>:<name>`, `meeting:<id>:<file.wav>` (a meeting with that recording) (these with
//! `FOLIO_TEST_REMOTE_OWN=1`, here and in the app), `title:<text>`, `purge:` (delete the page for ever).

use anyhow::{Context as _, Result, bail};
use folio_core::calendar::{Account, ItemData, OwnEvent, Source, Wall, When};
use folio_core::Block;
use folio_store::{Store, StoreOptions};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [db, name, from, out, changes @ ..] = args.as_slice() else { bail!("see the top of crdt_peer.rs") };
    let opts = || StoreOptions { device: (name != "-").then(|| format!("peer-{name}")), ..Default::default() };
    let db = std::path::Path::new(db);
    let mut s = if db.exists() { Store::open(db, opts())? } else { Store::create(db, opts())? };
    if name != "-" {
        s.set_device_name(name)?;
    }
    if std::env::var_os("FOLIO_TEST_REMOTE_OWN").is_some() {
        s.sync_apply_roster("test", &[folio_store::RosterEntry { member: "test".into(), role: folio_store::Role::Owner }])?;
        s.sync_own([7; 32])?;
    }
    if from != "-" {
        let bytes = if from.ends_with(".bin") { std::fs::read(from)? } else { Store::open(std::path::Path::new(from), StoreOptions::default())?.crdt_export_all()? };
        s.crdt_import(&bytes)?;
    }
    let mut pages: Vec<(usize, String)> = Vec::new();
    for p in s.page_tree()? {
        pages.push((s.load_blocks(&p.meta.id)?.len(), p.meta.id.clone()));
    }
    let page = pages.into_iter().max().context("no pages")?.1;
    for c in changes {
        let (what, rest) = c.split_once(':').context("a change is <what>:<…>")?;
        let parts: Vec<&str> = rest.splitn(3, ':').collect();
        let text = |s: &Store, id: &str| -> Result<String> { Ok(s.load_blocks(&page)?.into_iter().find(|b| b.id == id).context("no such block")?.text) };
        match (what, parts.as_slice()) {
            ("text", [id, ..]) => {
                s.update_block_text(&page, id, &rest[id.len() + 1..])?;
            }
            ("replace", [id, ..]) if rest.contains("=>") => {
                let (a, b) = rest[id.len() + 1..].split_once("=>").context("what=>with")?;
                let t = text(&s, id)?;
                anyhow::ensure!(t.contains(a), "nothing to replace in {id}");
                s.update_block_text(&page, id, &t.replacen(a, b, 1))?;
            }
            ("replace", [id, a, b]) => {
                let t = text(&s, id)?;
                s.update_block_text(&page, id, &t.replacen(a, b, 1))?;
            }
            ("meeting", [id, ..]) => {
                let info = s.add_attachment_file(std::path::Path::new(&rest[id.len() + 1..]))?;
                let mut extra = serde_json::Map::new();
                extra.insert("url".into(), info.v1_relative_path().into());
                extra.insert("meetingNoteTitle".into(), "Reunión de prueba".into());
                extra.insert("meetingNoteDurationMs".into(), 20_000.into());
                let b = Block { id: id.to_string(), kind: "meeting_note".into(), text: "Speaker 1: Hola a todos.\nSpeaker 2: Empezamos.".into(), depth: 0, checked: None, extra: extra.into_iter().collect() };
                s.insert_block(&page, None, None, &b)?;
            }
            ("add", [prev, id, t]) => {
                let b = Block { id: id.to_string(), kind: "paragraph".into(), text: t.to_string(), depth: 0, checked: None, extra: Default::default() };
                s.insert_block(&page, Some(prev), None, &b)?;
            }
            ("del", [id]) => {
                s.delete_block(&page, id)?;
            }
            ("move", [id, prev]) => {
                s.move_block(&page, id, Some(prev), None)?;
            }
            ("event", [id, title]) => {
                // Today at 10:00, in the first calendar (made as the app does, if there is none).
                s.cal_ensure_defaults()?;
                let day = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64 / 86_400;
                let at = |min| When::Floating(Wall::new(day, min));
                let calendar_id = s.cal_calendars()?.first().context("no calendars")?.id.clone();
                s.cal_put_event(&OwnEvent { id: id.to_string(), calendar_id, data: ItemData::new(*title, at(600), Some(at(660))) })?;
            }
            ("unevent", [id]) => anyhow::ensure!(s.cal_delete_event(id)?, "no such event"),
            ("ask", [title, q, a]) => {
                let known = s.quill_list_conversations(Some("chat"), 500)?.into_iter().find(|c| c.title == *title);
                let conv = match known {
                    Some(c) => c.id,
                    None => s.quill_create_conversation(title, "chat", None, &Default::default())?.id,
                };
                for (role, text) in [("user", q), ("assistant", a)] {
                    let m = folio_store::QuillNewMessage { role: role.into(), text: text.to_string(), citations: serde_json::json!([]), status: folio_store::QUILL_MSG_DONE.into(), ..Default::default() };
                    s.quill_append_message(&conv, &m)?;
                }
            }
            ("unchat", [title]) => {
                let c = s.quill_list_conversations(Some("chat"), 500)?.into_iter().find(|c| c.title == *title).context("no such chat")?;
                s.quill_delete_conversation(&c.id)?;
            }
            ("memory", _) => {
                s.quill_memory_add(&folio_store::QuillNewMemory { text: rest.into(), source_kind: "manual".into(), ..Default::default() })?;
            }
            ("subscribe", [name, ..]) if rest.len() > name.len() + 1 => s.cal_put_source(&Source {
                id: format!("src_{name}"),
                provider: "ics".into(),
                name: name.to_string(),
                config: serde_json::json!({ "url": &rest[name.len() + 1..] }),
                color: "info".into(),
                visible: true,
                interval_min: 60,
                last_attempt_ms: None,
                last_ok_ms: None,
                last_error: None,
                sort: 0,
            })?,
            ("unsubscribe", [name]) => s.cal_delete_source(&format!("src_{name}"))?,
            ("account", [id, address]) => {
                let config = serde_json::json!({ "url": "https://dav.example.test/", "user": address });
                s.cal_put_account(&Account { id: id.to_string(), provider: "caldav".into(), display: address.to_string(), config }, 0)?;
            }
            ("voice", [meeting, name]) => {
                let v = folio_store::NewMeetingVoice { speaker: "S1".into(), model: "campp".into(), vector: vec![1.0, 0.0], speech_ms: 60_000, sample: None, state: folio_store::VOICE_NEW.into(), voice_id: None };
                s.voices_record_meeting(meeting, &page, &[v])?;
                s.voice_meeting_name(meeting, "S1", &folio_store::NameAs::Name { name: name.to_string(), remember: true })?;
            }
            ("prop", [name, value]) => {
                let extra = s.page_meta(&page)?.context("no page")?.extra;
                let mut props = extra.get("properties").cloned().unwrap_or_else(|| serde_json::json!([]));
                let list = props.as_array_mut().context("properties")?;
                let value: serde_json::Value = serde_json::from_str(value).unwrap_or_else(|_| (*value).into());
                match list.iter_mut().find(|p| p["name"] == *name) {
                    Some(p) => p["value"] = value,
                    None => list.push(serde_json::json!({ "id": name, "name": name, "type": "select", "value": value, "options": [] })),
                }
                s.set_page_field(&page, "properties", Some(props))?;
            }
            ("purge", _) => {
                s.trash_page(&page)?;
                s.purge_trashed_page(&page)?;
                break;
            }
            ("title", [t]) => {
                s.rename_page(&page, t)?;
            }
            _ => bail!("unknown change {what}"),
        }
    }
    let tmp = format!("{out}.tmp");
    std::fs::write(&tmp, s.crdt_export_all()?)?;
    std::fs::rename(tmp, out)?;
    println!("{} conflicts", s.crdt_conflicts()?.len());
    for b in s.load_blocks(&page)? {
        println!("{}\t{}\t{}", b.id, b.kind, b.text);
    }
    Ok(())
}
