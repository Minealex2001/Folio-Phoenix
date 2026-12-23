//! Another device's copy of a notebook, for trying Folio with `FOLIO_TEST_REMOTE=<folder>` (debug builds; see
//! `crates/app/src/cloud/live.rs`): it writes in its own copy and leaves its changes in a file.
//!
//!     cargo run -p folio-store --example crdt_peer -- <copy.db> <name> <from> <out.crdt> [change…]
//!
//! `copy.db` is made the first time; with `-` as the name it is the app's own notebook (closed), as its
//! device. `from`: the notebook file to start from (closed), the changes the app left in `out/app.bin`, or `-`. Changes, in the page with the most blocks (blocks are named by their id):
//! `text:<id>:<text>`, `replace:<id>:<what>:<with>` (or `<what>=><with>`, if they have colons), `add:<id before>:<new id>:<text>`, `del:<id>`,
//! `move:<id>:<id before>`, `prop:<name>:<value>`, `event:<id>:<title>` (today at 10:00), `unevent:<id>`, `title:<text>`, `purge:` (delete the page for ever).

use anyhow::{Context as _, Result, bail};
use folio_core::calendar::{ItemData, OwnEvent, Wall, When};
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
