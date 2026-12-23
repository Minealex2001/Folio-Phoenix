//! Putting a notebook in the cloud, and getting it on a new device.
//!
//! - [`publish`]: a local notebook goes to the cloud. It is registered with its first signed roster
//!   and the owner's envelope (built by `account.rs`), the members table follows the roster (`local`
//!   becomes the account), and its whole content is uploaded as the first snapshot (covering seq 0). Changes after that travel as
//!   batches. The outbox written so far is in the snapshot, so it is marked sent.
//! - [`join`]: a device builds a fresh local notebook from the server: the latest whole-notebook
//!   snapshot, then the batches after it, until it reaches the server's head. Then
//!   `Engine::attach` keeps it in sync.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use folio_cloud_proto::wire::WHOLE_NOTEBOOK;
use folio_cloud_proto::api::CreateNotebook;
use folio_cloud_proto::{Kind, Uuid, seal};
use folio_store::{Store, StoreOptions};

use crate::device::Device;
use crate::engine::{Ctx, EngineConfig, KV_NOTEBOOK, Nb, NotebookAccess, NotebookSync, blocking};
use crate::transport::Transport;

/// Register `ns` on the server with `create` (its signed roster and envelopes) and upload its first
/// snapshot.
pub async fn publish<T: Transport>(t: &T, device: &Arc<Device>, cfg: &EngineConfig, ns: NotebookSync, create: CreateNotebook) -> Result<()> {
    let ctx = Ctx { t, device, account: cfg.account, cfg, events: None, got: None, server_minor: 0 };
    if create.notebook != ns.notebook {
        bail!("the roster is for another notebook");
    }
    let id = ns.notebook;
    t.create_notebook(create).await.context("registering the notebook")?;
    let r = first_upload(&ctx, ns).await;
    if r.is_err() {
        // Nothing half-made stays there (the store is not linked to it yet).
        if let Err(e) = t.delete_notebook(id).await {
            folio_log::warn("sync: an unfinished notebook stays on the server", &[("notebook", folio_log::text(id.to_string())), ("error", folio_log::err(&e))]);
        }
    }
    r
}

async fn first_upload<T: Transport>(ctx: &Ctx<'_, T>, ns: NotebookSync) -> Result<()> {
    let (t, device) = (ctx.t, ctx.device);
    let mut nb = Nb::load(ns, true).await?;
    nb.refresh_roster(ctx).await?;
    let (env, max_seq) = blocking(&nb.store, |s| s.sync_snapshot()).await?;
    let keys = nb.current_keys().context("no notebook key after publishing")?;
    let dev = device.clone();
    let n = env.len();
    let sealed = tokio::task::spawn_blocking(move || seal::seal(Kind::Snapshot, &keys, dev.signer(), 0, WHOLE_NOTEBOOK.as_bytes(), &env))
        .await?
        .map_err(|e| anyhow::anyhow!("sealing: {e}"))?;
    t.put_snapshot(nb.id, WHOLE_NOTEBOOK, sealed).await.context("uploading the first snapshot")?;
    let id = nb.id.to_string();
    blocking(&nb.store, move |s| {
        s.sync_outbox_acked(max_seq)?;
        s.kv_set(KV_NOTEBOOK, id.as_bytes())
    })
    .await?;
    folio_log::info("sync: notebook published", &[("notebook", folio_log::text(nb.id.to_string())), ("bytes", n.into())]);
    Ok(())
}

/// Build a fresh local notebook at `path` from the server. The store starts as the implicit owner
/// `local` and the server's roster turns it into this account, with the role the roster gives it
/// (kv `local.sync.member`: later handles opened with the default member act as the account).
///
/// `opts.device` is used as given: `None` (the app) makes the file keep its own device id in kv
/// `local.device_id`, the one every later handle opened with `None` uses too, so all handles of the
/// file write as one device (one CRDT peer). The store's device id is not the sync device's id:
/// the server knows the sync device (it signs the batches), the store's id names the CRDT peer.
///
/// `got`: told the bytes received since the last call.
#[allow(clippy::too_many_arguments)]
pub async fn join<T: Transport>(
    t: &T,
    device: &Arc<Device>,
    cfg: &EngineConfig,
    notebook: Uuid,
    access: NotebookAccess,
    path: &Path,
    opts: StoreOptions,
    got: Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> Result<Arc<Mutex<Store>>> {
    let ctx = Ctx { t, device, account: cfg.account, cfg, events: None, got: got.clone(), server_minor: 0 };
    let p = path.to_path_buf();
    let store = tokio::task::spawn_blocking(move || Store::create(&p, opts)).await??;
    let store = Arc::new(Mutex::new(store));
    let mut nb = Nb::load(NotebookSync { notebook, access, store: store.clone() }, true).await?;
    nb.joining = true;
    nb.refresh_roster(&ctx).await?;
    nb.resync_from_snapshot(&ctx).await?;
    loop {
        let page = t.batches_after(notebook, nb.cursor).await?;
        if page.compacted_upto > nb.cursor {
            bail!("the server compacted batches the snapshot does not cover");
        }
        let n = page.batches.len();
        for b in page.batches {
            let bytes = b.sealed.len() as u64;
            nb.apply_batch(&ctx, b.seq, b.sealed).await?;
            if let Some(g) = &got {
                g(bytes);
            }
        }
        nb.persist().await?;
        if n == 0 || nb.cursor >= page.head {
            break;
        }
    }
    // The kv marks and the members table are written even when nothing came.
    let id = notebook.to_string();
    blocking(&store, move |s| s.kv_set(KV_NOTEBOOK, id.as_bytes())).await?;
    folio_log::info("sync: notebook joined", &[("notebook", folio_log::text(notebook.to_string())), ("cursor", (nb.cursor as i64).into())]);
    Ok(store)
}
