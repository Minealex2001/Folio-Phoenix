//! The notebook store in a real browser: `store.cjs` opens the page, and each step runs in a worker of its own.
//! `sync.rs` and `sync.cjs`: a browser in sync with a computer.
//! Only made-up text goes in, with a password made up on the spot.
#![cfg(target_arch = "wasm32")]

use anyhow::{Context, Result, ensure};
use folio_core::Block;
use folio_store::{KdfParams, SnapshotReason, Store, StoreOptions};
use serde_json::json;
use wasm_bindgen::prelude::*;
use web_time::Instant;

mod sync;

/// Its name, and words that must never be readable in the browser's storage.
const BASE: &str = "n/check.folio";
const BLOCKS: usize = 300;

/// `make`, `again`, `write` (never ends by itself) or `after`.
#[wasm_bindgen]
pub async fn step(name: String, password: String, tick: js_sys::Function) -> Result<String, String> {
    console_error_panic_hook::set_once();
    run(&name, &password, &|n| drop(tick.call1(&JsValue::NULL, &n.into()))).await.map_err(|e| format!("{e:#}"))
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn log(s: &str);
}

/// One order of `sync.rs`, in JSON; and its answer.
#[wasm_bindgen]
pub async fn order(json: String) -> Result<String, String> {
    console_error_panic_hook::set_once();
    folio_log::init_console(log);
    let r = async { sync::run(serde_json::from_str(&json)?).await };
    r.await.map(|v| v.to_string()).map_err(|e: anyhow::Error| format!("{e:#}"))
}

async fn run(name: &str, password: &str, tick: &dyn Fn(u32)) -> Result<String> {
    let mut times = Vec::new();
    let mut t = Instant::now();
    let mut lap = |what: &str| {
        times.push(format!("{what} {:.0} ms", t.elapsed().as_secs_f64() * 1e3));
        t = Instant::now();
    };
    folio_store::web::start("folio-check").await?;
    lap("storage");
    match name {
        "make" => {
            folio_store::fs::create_dir_all("n")?;
            let mut s = Store::create_encrypted_with(BASE, StoreOptions::default(), password, KdfParams::balanced())?;
            lap("create");
            let page = s.create_page(None, "zanahoria")?;
            let mut prev: Option<String> = None;
            for i in 0..BLOCKS {
                let b = block(&format!("b{i}"), &format!("berenjena número {i}"))?;
                s.insert_block_between(&page.id, prev.as_deref(), None, &b)?;
                prev = Some(b.id);
            }
            lap("300 blocks, one by one");
            s.create_snapshot(&page.id, SnapshotReason::Manual, None)?;
            ensure!(s.update_block_text(&page.id, "b7", "calabacín")?, "nothing to edit");
            let a = s.add_attachment_bytes(&picture(), Some("p.png"), Some("image/png"))?;
            s.add_attachment_ref(&a.hash, &page.id, "b7")?;
            lap("history and a file of 1 MB");
            check(&s, &page.id)?;
            lap("read it all back");
        }
        "again" => {
            ensure!(Store::open_with_password(BASE, StoreOptions::default(), "no").is_err(), "opens with any password");
            lap("wrong password");
            let mut s = Store::open_with_password(BASE, StoreOptions::default(), password)?;
            lap("open");
            let page = s.largest_page()?.context("no page")?.0;
            check(&s, &page)?;
            lap("read it all back");
            let new = format!("{password}2");
            s.change_password(password, &new)?;
            drop(s);
            ensure!(Store::open_with_password(BASE, StoreOptions::default(), password).is_err(), "the old password still opens it");
            let mut s = Store::open_with_password(BASE, StoreOptions::default(), &new)?;
            s.change_password(&new, password)?;
            lap("change the password twice");
            let old = s.list_snapshots(&page)?[0].id;
            s.restore_snapshot(old)?;
            ensure!(text(&s, &page, "b7")? == "berenjena número 7", "the version did not come back");
            s.update_block_text(&page, "b7", "calabacín")?;
            lap("restore a version");
        }
        "write" => {
            let mut s = Store::open_with_password(BASE, StoreOptions::default(), password)?;
            let page = s.largest_page()?.context("no page")?.0;
            // Killed from outside, in the middle of whatever it is doing.
            for i in 1.. {
                s.update_block_text(&page, "b0", &format!("tick {i}"))?;
                folio_store::web::saved().await?;
                tick(i);
            }
        }
        "after" => {
            let s = Store::open_with_password(BASE, StoreOptions::default(), password)?;
            lap("open after being killed");
            let page = s.largest_page()?.context("no page")?.0;
            let got = text(&s, &page, "b0")?;
            check(&s, &page)?;
            return Ok(got.trim_start_matches("tick ").to_owned());
        }
        "plain" => {
            // Two connections to one notebook without a password, as in the app: one writes, the other reads.
            folio_store::fs::create_dir_all("p/a")?;
            let mut w = Store::create("p/a/n.folio", StoreOptions::default())?;
            let r = Store::open("p/a/n.folio", StoreOptions::default())?;
            let page = w.create_page(None, "zanahoria")?.id;
            ensure!(r.largest_page()?.is_some_and(|p| p.0 == page), "the other connection does not see the page");
            drop((r, w));
            folio_store::fs::rename("p/a", "p/b")?;
            ensure!(!folio_store::fs::exists("p/a/n.folio".as_ref()) && Store::open("p/b/n.folio", StoreOptions::default())?.largest_page()?.is_some(), "the folder did not move whole");
            folio_store::web::set_secret("k", Some(b"cebolla"));
            lap("two connections and a folder renamed");
        }
        "plain again" => {
            ensure!(Store::open("p/b/n.folio", StoreOptions::default())?.largest_page()?.is_some(), "the page is not there");
            ensure!(folio_store::web::secret("k").as_deref() == Some(b"cebolla"), "the key is not there");
            lap("read them again");
        }
        _ => anyhow::bail!("no step called {name}"),
    }
    folio_store::web::saved().await?;
    Ok(times.join(", "))
}

fn block(id: &str, text: &str) -> Result<Block> {
    Ok(serde_json::from_value(json!({ "id": id, "type": "paragraph", "text": text }))?)
}

fn picture() -> Vec<u8> {
    (0..1_000_000u32).map(|i| (i * 31 % 253) as u8).collect()
}

fn text(s: &Store, page: &str, id: &str) -> Result<String> {
    Ok(s.load_blocks(page)?.into_iter().find(|b| b.id == id).context("the block is not there")?.text)
}

fn check(s: &Store, page: &str) -> Result<()> {
    ensure!(s.is_encrypted(), "not encrypted");
    // A new page comes with an empty block of its own.
    let n = s.load_blocks(page)?.len();
    ensure!(n == BLOCKS + 1, "{n} blocks");
    ensure!(text(s, page, "b7")? == "calabacín", "an edit is missing");
    ensure!(s.search("calabacin", 10)?.len() == 1, "the search does not find it");
    let files = s.list_attachments()?;
    ensure!(files.len() == 1 && s.read_attachment(&files[0].hash)? == picture(), "the file is not the same");
    ensure!(s.verify_attachments()?.is_ok(), "the files do not verify");
    let bad = s.check_consistency()?;
    ensure!(bad.is_empty(), "{bad:?}");
    Ok(())
}
