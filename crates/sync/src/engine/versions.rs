//! Pages' versions (C4): this device sends the ones it takes, keeps the list of everybody's, and fetches one when
//! someone wants to see it. What each side of the store does is in `folio-store`, `history_share.rs`.

use std::time::Instant;

use anyhow::{Context as _, Result, anyhow, bail};
use folio_cloud_proto::api::{DropVersions, MAX_VERSIONS, PutVersion};
use folio_cloud_proto::seal::{self, Kind};
use folio_cloud_proto::versions::{self, About};
use folio_cloud_proto::wire::{self, Reject};
use folio_cloud_proto::Uuid;
use folio_store::{CloudVersion, CloudVersionChange};

use super::{BLOB_TURN, Ctx, Nb, Opened, SyncEvent, blocking, of_connection};
use crate::transport::{Rejected, Transport};

/// The biggest version there can be.
const MAX_PLAIN: usize = 256 << 20;
/// Without news of other devices the list is asked for this many times less often.
const CALM: u32 = 30;

/// Where the versions of a notebook are.
#[derive(Default)]
pub(super) struct Sharing {
    /// When the list was last asked for, and whether something came from another device since.
    listed: Option<Instant>,
    heard: bool,
    /// The days its plan keeps them.
    days: u32,
    /// The server refused one: when to go on.
    wait: Option<Instant>,
}

impl Sharing {
    pub(super) fn hear(&mut self) {
        self.heard = true;
    }

    pub(super) fn ask_again(&mut self) {
        (self.listed, self.wait) = (None, None);
    }
}

impl Nb {
    /// Bring the list up to date. `Err`: the connection.
    pub(super) async fn list_versions<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        let every = ctx.cfg.versions_every;
        if ctx.server_minor < wire::MINOR_PLANS || !self.caught_up || self.versions.listed.is_some_and(|t| t.elapsed() < if self.versions.heard { every } else { every * CALM }) {
            return Ok(());
        }
        self.versions.listed = Some(Instant::now());
        self.versions.heard = false;
        let r = self.take_versions(ctx).await;
        match r {
            Err(e) if of_connection(&e) => {
                self.versions.listed = None;
                Err(e)
            }
            Err(e) => {
                folio_log::warn("sync: the versions could not be listed", &[("error", folio_log::err(&e))]);
                Ok(())
            }
            Ok(n) => {
                if n > 0 {
                    ctx.emit(SyncEvent::Versions { notebook: self.id });
                    folio_log::debug("sync: versions listed", &[("changes", n.into())]);
                }
                Ok(())
            }
        }
    }

    async fn take_versions<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<usize> {
        let mut after = blocking(&self.store, |s| s.sync_versions_cursor()).await?;
        let (mut scratch, mut n) = (after == 0, 0);
        loop {
            let v = ctx.t.versions(self.id, after).await?;
            if v.last < after {
                (after, scratch) = (0, true);
                continue;
            }
            self.versions.days = v.days;
            let epoch = self.verified.as_ref().context("no verified roster")?.roster.epoch();
            if v.rows.iter().any(|r| r.about.is_some() && !self.keyring.contains_key(&r.epoch) && r.epoch > epoch) {
                self.refresh_roster(ctx).await?;
            }
            let epoch = self.verified.as_ref().context("no verified roster")?.roster.epoch();
            let mut changes = Vec::with_capacity(v.rows.len());
            for r in &v.rows {
                let uid = r.id.to_string();
                let Some(about) = &r.about else {
                    changes.push(CloudVersionChange::Gone { uid, again: r.epoch < epoch });
                    continue;
                };
                match self.keyring.get(&r.epoch).map(|k| versions::open_about(k, r.id, about)) {
                    Some(Ok(a)) => changes.push(CloudVersionChange::There(CloudVersion {
                        uid,
                        page: a.page,
                        at_ms: r.at_ms,
                        reason: a.reason,
                        label: a.label,
                        blocks: a.blocks as usize,
                        title: a.title,
                        device: a.device,
                    })),
                    // From before this account was a member, or damaged: there is nothing to do with it.
                    _ => folio_log::debug("sync: a version's card cannot be read", &[("epoch", i64::from(r.epoch).into())]),
                }
            }
            n += changes.len();
            after = v.rows.last().map_or(after, |r| r.n);
            let (upto, days, whole) = (after, v.days, std::mem::take(&mut scratch));
            blocking(&self.store, move |s| s.sync_versions_apply(&changes, upto, days, whole)).await?;
            if !v.more {
                return Ok(n);
            }
        }
    }

    /// Send the versions taken here, and delete there those this history lost. For a while each time. `Err`: the
    /// connection.
    pub(super) async fn send_versions<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        if ctx.server_minor < wire::MINOR_PLANS || self.versions.listed.is_none() || self.versions.wait.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        self.versions.wait = Some(Instant::now() + ctx.cfg.maintenance_every);
        match self.send_some(ctx).await {
            Err(e) if of_connection(&e) => Err(e),
            Err(e) => {
                // No space, say: they are here, so it is not worth telling anyone.
                folio_log::warn("sync: versions not sent", &[("error", folio_log::err(&e))]);
                self.versions.wait = Some(Instant::now() + ctx.cfg.retry_refused * 20);
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    async fn send_some<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        let started = Instant::now();
        let drops = blocking(&self.store, |s| s.sync_versions_to_drop(MAX_VERSIONS)).await?;
        if !drops.is_empty() {
            let ids: Vec<Uuid> = drops.iter().filter_map(|d| d.parse().ok()).collect();
            ctx.t.drop_versions(self.id, DropVersions { ids }).await?;
            blocking(&self.store, move |s| s.sync_versions_dropped(&drops)).await?;
        }
        if self.versions.days == 0 {
            return Ok(());
        }
        let since = folio_log::now_ms() - i64::from(self.versions.days) * 86_400_000;
        let new = blocking(&self.store, move |s| s.sync_versions_unsent(since, 32)).await?;
        let (mut sent, mut bytes) = (0usize, 0usize);
        for (id, v) in new {
            if started.elapsed() >= BLOB_TURN {
                self.versions.wait = None;
                break;
            }
            let Some(keys) = self.current_keys() else { return Ok(()) };
            let content = match blocking(&self.store, move |s| s.sync_version_content(id)).await {
                Ok(Some(c)) => c,
                Ok(None) => continue,
                Err(e) => {
                    // Damaged here: it is not sent, and it does not hold the others up.
                    folio_log::warn("sync: a version cannot be read", &[("error", folio_log::err(&e))]);
                    blocking(&self.store, move |s| s.sync_version_sent(id)).await?;
                    continue;
                }
            };
            let uid: Uuid = v.uid.parse()?;
            let about = About { page: v.page, title: v.title, reason: v.reason, label: v.label, blocks: v.blocks as u32, device: ctx.cfg.device_name.clone() };
            let about = versions::seal_about(&keys, uid, &about).map_err(|e| anyhow!("{e}"))?;
            let sealed = ctx.seal(Kind::Version, keys, v.at_ms.max(0) as u64, uid.as_bytes().to_vec(), content).await?;
            let n = sealed.len();
            match ctx.t.put_version(self.id, uid, PutVersion { about, sealed }).await {
                Err(e) if e.downcast_ref::<Rejected>().is_some_and(|r| matches!(r.0, Reject::TooLarge { .. })) => {
                    folio_log::warn("sync: a version is larger than the server takes", &[("bytes", n.into())]);
                }
                r => {
                    r?;
                    sent += 1;
                    bytes += n;
                }
            }
            blocking(&self.store, move |s| s.sync_version_sent(id)).await?;
        }
        if sent > 0 {
            folio_log::debug("sync: versions sent", &[("count", sent.into()), ("bytes", bytes.into()), ("ms", folio_log::since(started))]);
        }
        Ok(())
    }

    /// Fetch a version of the list into the page's history. Its id there; `None`: the server no longer has it.
    pub(super) async fn fetch_version<T: Transport>(&mut self, ctx: &Ctx<'_, T>, uid: Uuid) -> Result<Option<i64>> {
        let Some(sealed) = ctx.t.get_version(self.id, uid).await? else {
            blocking(&self.store, move |s| s.sync_version_missing(&uid.to_string())).await?;
            return Ok(None);
        };
        if seal::parse(&sealed).map_err(|e| anyhow!("version: {e}"))?.header.aux != uid.as_bytes() {
            bail!("the server gave another version");
        }
        match self.check_and_open(ctx, &sealed, Kind::Version, None, MAX_PLAIN).await? {
            Ok(Opened::Plain { plain, .. }) => blocking(&self.store, move |s| s.sync_version_put(&uid.to_string(), &plain)).await.map(Some),
            Ok(Opened::Own) => bail!("not a version"),
            Err(reason) => bail!("the version was refused: {reason}"),
        }
    }
}
