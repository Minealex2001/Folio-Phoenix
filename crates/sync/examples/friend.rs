//! Another person to share a notebook with (docs/FOLIO_CLOUD_DESARROLLO.md): makes an account on a `--dev` server and a
//! notebook with a page, invites the address given, lets it in, and then does what it is told on standard input, a line at a time:
//! `say <text>`, `comment <words of the page>|<text>`, `answer <text>` (to the last comment), `done`, `see` (what it reads).
//!
//! `friend <server> <own email> <email to invite> <editor|reader>`. Secrets in memory, files in a temporary folder.

use std::io::BufRead as _;
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use folio_cloud_proto::crypto::{hex, random};
use folio_store::{About, Store, StoreOptions};
use folio_sync::{Place, account, dev};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [base, email, guest, role] = args.as_slice() else { anyhow::bail!("friend <server> <own email> <email to invite> <editor|reader>") };
    let role = if role == "reader" { folio_cloud_proto::wire::Role::Reader } else { folio_cloud_proto::wire::Role::Editor };
    let dir = tempfile::tempdir()?;
    let place = Place { data_dir: dir.path().into(), secrets: Arc::new(folio_secrets::MemoryStore::new()) };
    account::request_code(base, email).await?;
    let code = dev::last_code(base, email).await?;
    let (acc, _) = account::create_account(base, email, &code, hex(&random::<12>()[..]).as_bytes(), false, &place, "computer").await?;
    let mut s = Store::create(dir.path().join("nb.db"), StoreOptions::default())?;
    let page = s.create_page(None, "Viaje a la sierra")?.id;
    let mut last = s.load_blocks(&page)?[0].id.clone();
    s.update_block_text(&page, &last, "Salimos el jueves 14 y volvemos el domingo. **El tren** es a las 9:05.")?;
    for (id, kind, text) in [("h", "h2", "Alojamiento"), ("p", "paragraph", "Casa rural con tres habitaciones. Hay que confirmar la reserva antes del lunes.")] {
        let b = serde_json::from_value(json!({ "id": id, "type": kind, "text": text }))?;
        s.insert_block_between(&page, Some(&last), None, &b)?;
        last = id.into();
    }
    let store = Arc::new(Mutex::new(s));
    let (nb, ..) = acc.publish(store.clone(), None, false).await?;
    let engine = acc.start_engine(acc.engine_config());
    acc.attach(&engine, store.clone(), None).await?;
    acc.invite(nb, "Viaje", Some(guest), role).await?;
    println!("ready");
    let (tx, mut lines) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || std::io::stdin().lock().lines().map_while(Result::ok).all(|l| tx.send(l).is_ok()));
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    let mut thread = None;
    loop {
        let line = tokio::select! {
            l = lines.recv() => match l { Some(l) => l, None => break },
            _ = tick.tick() => {
                acc.settle_sharing(nb, Some(&store)).await.ok();
                continue;
            }
        };
        let (cmd, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let mut s = store.lock().expect("the store");
        match cmd {
            "say" => drop(s.talk_say(About::Chat, rest)?),
            "comment" => {
                let (quote, text) = rest.split_once('|').context("words|text")?;
                let plain = |t: &str| t.replace("**", "");
                let block = s.load_blocks(&page)?.into_iter().find(|b| plain(&b.text).contains(quote)).map(|b| b.id).unwrap_or_default();
                thread = Some(s.talk_say(About::Page { page: page.clone(), block, quote: quote.into() }, text)?);
            }
            "answer" => {
                let to = s.talk_threads(&page)?.last().map(|t| t.first.id.clone()).context("no comment yet")?;
                s.talk_say(About::Answer { to }, rest)?;
            }
            "done" => {
                if let Some(t) = &thread {
                    s.talk_settle(t, true)?;
                }
            }
            "see" => println!("{:#?}\n{:#?}", s.talk_chat(20)?, s.talk_threads(&page)?),
            _ => println!("?"),
        }
        drop(s);
        engine.nudge();
    }
    Ok(())
}
