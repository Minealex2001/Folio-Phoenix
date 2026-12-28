//! A browser as one more device of an account: it signs in, brings a notebook and goes on in sync with it.

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, ensure};
use folio_store::{KdfParams, Store, StoreOptions};
use folio_sync::{Account, Engine, Place, Unlock, account, dev};
use serde_json::{Value, json};

const BASE: &str = "n/cloud.folio";

struct Here {
    store: Arc<Mutex<Store>>,
    page: String,
    _account: Account,
    _engine: Engine,
}

thread_local! {
    static HERE: RefCell<Option<Here>> = const { RefCell::new(None) };
}

/// `{"enter": [server, email, password]}` first; then the same as `crates/sync/examples/peer.rs`.
pub async fn run(v: Value) -> Result<Value> {
    if let [Some(server), Some(email), Some(password)] = [0, 1, 2].map(|i| v["enter"][i].as_str()) {
        let here = enter(server, email, password).await?;
        HERE.set(Some(here));
    }
    let wrote = !v["edit"].is_null() || !v["add"].is_null();
    let now = HERE.with_borrow(|h| {
        let h = h.as_ref().context("not in yet")?;
        let mut s = h.store.lock().expect("the store");
        let pair = |k: &str| Some((v[k][0].as_str()?, v[k][1].as_str()?));
        if let Some((id, text)) = pair("edit") {
            s.update_block_text(&h.page, id, text)?;
        } else if let Some((id, text)) = pair("add") {
            let last = s.load_blocks(&h.page)?.last().map(|b| b.id.clone());
            s.insert_block_between(&h.page, last.as_deref(), None, &crate::block(id, text)?)?;
        }
        let blocks: std::collections::BTreeMap<_, _> = s.load_blocks(&h.page)?.into_iter().map(|b| (b.id, b.text)).collect();
        // The picture came, and is what the computer sent.
        let files = s.list_attachments()?;
        let picture = files.iter().any(|f| s.read_attachment(&f.hash).is_ok_and(|b| b == crate::picture()));
        Ok(json!({ "blocks": blocks, "picture": picture }))
    });
    // What is written reaches the browser's storage a moment later (`folio_store::web`): a tab closed right after the
    // answer has to have it.
    if wrote && now.is_ok() {
        folio_store::web::saved().await?;
    }
    now
}

async fn enter(server: &str, email: &str, password: &str) -> Result<Here> {
    folio_store::web::start("folio-check").await?;
    folio_store::fs::create_dir_all("n")?;
    let place = Place::new(Path::new("data"), "folio-check");
    account::request_code(server, email).await?;
    let code = dev::last_code(server, email).await?;
    let acc = account::sign_in(server, email, &code, Unlock::Password(password.as_bytes()), &place, "browser").await?;
    let pass = password.to_owned();
    let store = if folio_store::fs::exists(Path::new(BASE)) {
        Arc::new(Mutex::new(Store::open_with_password(BASE, StoreOptions::default(), &pass)?))
    } else {
        let all = acc.notebooks().await?;
        ensure!(all.len() == 1, "{} notebooks", all.len());
        let make = move || Store::create_encrypted_with(BASE, StoreOptions::default(), &pass, KdfParams::balanced());
        acc.join_in(all[0].id, None, make, None).await?
    };
    let page = store.lock().expect("the store").largest_page()?.context("no page")?.0;
    let engine = acc.start_engine(acc.engine_config());
    acc.attach(&engine, store.clone(), None).await?;
    Ok(Here { store, page, _account: acc, _engine: engine })
}
