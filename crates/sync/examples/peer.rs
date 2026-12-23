//! The computer of `crates/web-check` (tools/ci/web-check.sh): it makes an account on a `--dev` server and a notebook,
//! puts it in the cloud, and then does what it is told on standard input, one JSON a line:
//! `{"edit": [block, text]}`, `{"add": [block, text]}` or `{"dump": true}`; each is answered with a line.
//! `peer <server> <email>`, the password in `FOLIO_CHECK_PASSWORD`. Secrets in memory, files in a temporary folder.

use std::io::BufRead as _;
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use folio_store::{Store, StoreOptions};
use folio_sync::{Place, account, dev};
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (base, email) = (args.next().context("the server")?, args.next().context("the email")?);
    let password = std::env::var("FOLIO_CHECK_PASSWORD")?;
    let dir = tempfile::tempdir()?;
    let place = Place { data_dir: dir.path().into(), secrets: Arc::new(folio_secrets::MemoryStore::new()) };
    account::request_code(&base, &email).await?;
    let code = dev::last_code(&base, &email).await?;
    let (acc, _) = account::create_account(&base, &email, &code, password.as_bytes(), false, &place, "computer").await?;
    let mut s = Store::create(dir.path().join("nb.db"), StoreOptions::default())?;
    let page = s.create_page(None, "Shared")?.id;
    let first = s.load_blocks(&page)?[0].id.clone();
    s.update_block_text(&page, &first, "from the computer")?;
    let picture: Vec<u8> = (0..1_000_000u32).map(|i| (i * 31 % 253) as u8).collect();
    let a = s.add_attachment_bytes(&picture, Some("p.png"), Some("image/png"))?;
    let image = serde_json::from_value(json!({ "id": "image", "type": "image", "text": a.v1_relative_path() }))?;
    s.insert_block_between(&page, Some(&first), None, &image)?;
    let store = Arc::new(Mutex::new(s));
    acc.publish(store.clone(), None, false).await?;
    let engine = acc.start_engine(acc.engine_config());
    acc.attach(&engine, store.clone(), None).await?;
    println!("{}", json!({ "ready": first }));
    for line in std::io::stdin().lock().lines() {
        let v: Value = serde_json::from_str(&line?)?;
        let mut s = store.lock().expect("the store");
        let pair = |k: &str| Some((v[k][0].as_str()?, v[k][1].as_str()?));
        if let Some((id, text)) = pair("edit") {
            s.update_block_text(&page, id, text)?;
        } else if let Some((id, text)) = pair("add") {
            let b = serde_json::from_value(json!({ "id": id, "type": "paragraph", "text": text }))?;
            let last = s.load_blocks(&page)?.last().map(|b| b.id.clone());
            s.insert_block_between(&page, last.as_deref(), None, &b)?;
        }
        let blocks: std::collections::BTreeMap<_, _> = s.load_blocks(&page)?.into_iter().map(|b| (b.id, b.text)).collect();
        println!("{}", json!({ "blocks": blocks }));
    }
    Ok(())
}
