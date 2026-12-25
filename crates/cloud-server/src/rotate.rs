//! A new account key and a new identity (`folio_cloud_proto::renew`, docs/FOLIO_CLOUD_CRIPTO.md «Clave nueva al quitar
//! un equipo»): the account's app sends them already sealed, and here they take the place of the ones there were, all at
//! once. The server learns nothing of them. It keeps the chain of public identities, for who knew an earlier one, and a
//! box per device with the new key sealed to it.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::{DeviceList, IdentityPublic, SlotKind};
use folio_cloud_proto::api::RotateAccount;
use folio_cloud_proto::crypto::WRAP_OVERHEAD;
use folio_cloud_proto::opaque;
use folio_cloud_proto::renew::{self, Line, Succession};
use folio_cloud_proto::wire::ServerMsg;
use rusqlite::{OptionalExtension as _, params};

use crate::App;
use crate::account::{body, has_reauth, needs_reauth, ready};
use crate::db::{Db, now_ms};
use crate::http::{Res, plain};
use crate::hub::Fwd;

/// Added in 19. `x25519` and `ed25519`: the identity before.
pub(crate) const SCHEMA_19: &str = "
ALTER TABLE accounts ADD COLUMN former_keys BLOB;
CREATE TABLE identity_line (
  account_id TEXT NOT NULL, n INTEGER NOT NULL, at INTEGER NOT NULL, signed BLOB NOT NULL, x25519 BLOB NOT NULL, ed25519 BLOB NOT NULL,
  PRIMARY KEY (account_id, n)
) WITHOUT ROWID;
CREATE TABLE key_boxes (device_id TEXT PRIMARY KEY, account_id TEXT NOT NULL, sealed BLOB NOT NULL) WITHOUT ROWID;
CREATE INDEX key_boxes_account ON key_boxes(account_id);
";

impl Db {
    fn line_of(&self, account: Uuid) -> anyhow::Result<Vec<serde_bytes::ByteBuf>> {
        let mut st = self.conn.prepare_cached("SELECT signed FROM identity_line WHERE account_id = ?1 ORDER BY n")?;
        let v = st.query_map([account.to_string()], |r| Ok(serde_bytes::ByteBuf::from(r.get::<_, Vec<u8>>(0)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Of those of `accounts` that ever changed it.
    pub(crate) fn lines(&self, accounts: impl IntoIterator<Item = Uuid>) -> anyhow::Result<Vec<Line>> {
        let mut out = Vec::new();
        for account in accounts {
            let signed = self.line_of(account)?;
            if !signed.is_empty() {
                out.push(Line { account, signed });
            }
        }
        Ok(out)
    }

    /// Whether it is the account's identity, or was.
    pub(crate) fn has_been(&self, account: Uuid, id: &IdentityPublic) -> anyhow::Result<bool> {
        if self.identity_of(account)? == Some(*id) {
            return Ok(true);
        }
        let mut st = self.conn.prepare_cached("SELECT 1 FROM identity_line WHERE account_id = ?1 AND x25519 = ?2 AND ed25519 = ?3")?;
        Ok(st.exists(params![account.to_string(), id.x25519.to_vec(), id.ed25519.to_vec()])?)
    }

    /// (former keys, line, box of `device`): what goes with the account's keys.
    #[allow(clippy::type_complexity)]
    pub(crate) fn renewed(&self, account: Uuid, device: Uuid) -> anyhow::Result<(Option<Vec<u8>>, Vec<serde_bytes::ByteBuf>, Option<Vec<u8>>)> {
        let former = self.conn.query_row("SELECT former_keys FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.flatten();
        let boxed = self.conn.query_row("SELECT sealed FROM key_boxes WHERE device_id = ?1 AND account_id = ?2", [device.to_string(), account.to_string()], |r| r.get(0)).optional()?;
        Ok((former, self.line_of(account)?, boxed))
    }

    /// All of it or nothing. `false`: the keys changed meanwhile.
    fn rotate_account(&mut self, account: Uuid, from: &IdentityPublic, req: &RotateAccount, version: u64) -> anyhow::Result<bool> {
        let id = account.to_string();
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let n = tx.execute(
            "UPDATE accounts SET identity_x25519 = ?2, identity_ed25519 = ?3, sealed_identity = ?4, former_keys = ?5, device_list = ?6, device_list_version = ?7
             WHERE id = ?1 AND identity_ed25519 = ?8 AND device_list_version = ?7 - 1 AND sealed_identity IS NOT NULL",
            params![id, req.identity.x25519.to_vec(), req.identity.ed25519.to_vec(), req.sealed_identity, req.former, req.device_list, version as i64, from.ed25519.to_vec()],
        )?;
        if n == 0 {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO identity_line(account_id, n, at, signed, x25519, ed25519) VALUES (?1, (SELECT COALESCE(MAX(n), 0) + 1 FROM identity_line WHERE account_id = ?1), ?2, ?3, ?4, ?5)",
            params![id, now_ms(), req.succession, from.x25519.to_vec(), from.ed25519.to_vec()],
        )?;
        // When each one was made stays: it is the same secret that opens it.
        let kinds: Vec<String> = tx.prepare("SELECT kind FROM account_slots WHERE account_id = ?1")?.query_map([&id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for k in kinds {
            match req.slots.iter().find(|s| s.kind.text() == k) {
                Some(s) => tx.execute("UPDATE account_slots SET wrapped = ?3 WHERE account_id = ?1 AND kind = ?2", params![id, k, s.wrapped])?,
                None => tx.execute("DELETE FROM account_slots WHERE account_id = ?1 AND kind = ?2", [&id, &k])?,
            };
        }
        if !req.slots.iter().any(|s| s.kind == SlotKind::Recovery) {
            tx.execute("UPDATE accounts SET recovery_proof_hash = NULL WHERE id = ?1", [&id])?;
        }
        tx.execute("DELETE FROM key_boxes WHERE account_id = ?1", [&id])?;
        for b in &req.boxes {
            tx.execute("INSERT INTO key_boxes(device_id, account_id, sealed) VALUES (?1, ?2, ?3)", params![b.device.to_string(), id, b.sealed])?;
        }
        // The device taken out may have their secrets, and they are signed by the identity before.
        tx.execute("DELETE FROM shares WHERE notebook_id IN (SELECT id FROM notebooks WHERE owner_id = ?1)", [&id])?;
        tx.commit()?;
        Ok(true)
    }
}

pub async fn rotate(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: RotateAccount = body(&b)?;
    let (acc, me) = (who.account, who.device);
    let proven = has_reauth(&app, &who.token_hash, &opaque::owner_account(acc));
    let bad = |m: &str| plain(StatusCode::BAD_REQUEST, m);
    let s = Succession::verify(&req.succession, acc).map_err(|_| bad("the succession does not verify"))?;
    let list = DeviceList::verify(&req.device_list, acc, &req.identity.ed25519).map_err(|_| bad("device list does not verify"))?;
    let twice = |mut v: Vec<String>| {
        let n = v.len();
        v.sort();
        v.dedup();
        v.len() != n
    };
    if s.to != req.identity || req.sealed_identity.len() != WRAP_OVERHEAD + 64 || !renew::valid_former_len(req.former.len()) {
        return Err(bad("bad keys"));
    }
    if req.slots.iter().any(|s| s.wrapped.len() != renew::SLOT_LEN) || !req.slots.iter().any(|s| s.kind == SlotKind::Opaque) || twice(req.slots.iter().map(|s| s.kind.text()).collect()) {
        return Err(bad("bad slot"));
    }
    if req.boxes.iter().any(|b| b.sealed.len() != renew::BOX_LEN || list.device(&b.device).is_none()) || twice(req.boxes.iter().map(|b| b.device.to_string()).collect()) {
        return Err(bad("bad box"));
    }
    if list.device(&me).is_none_or(|d| d.ed25519 != who.device_key) {
        return Err(bad("the device list must hold this device"));
    }
    let (notebooks, leaders) = app
        .db(move |db| {
            let moved = || Ok(Err(plain(StatusCode::CONFLICT, "the account's keys changed: fetch them and try again")));
            let Some((identity, _, before)) = db.account_keys(acc)? else { return Ok(Err(plain(StatusCode::NOT_FOUND, "no keys"))) };
            if identity != s.from {
                return moved();
            }
            if db.line_of(acc)?.len() >= renew::MAX_FORMER {
                return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "the account changed its keys too many times")));
            }
            // Nobody comes into the list with it, nor a passkey or a recovery key into the account.
            let Ok(before) = DeviceList::verify(&before, acc, &identity.ed25519) else { return moved() };
            if list.devices.iter().any(|d| before.device(&d.id).is_none_or(|b| b.ed25519 != d.ed25519)) {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "a device that was not in the list")));
            }
            // A removal that was cut short is finished without asking again (as in `put_device_list`).
            let out: Vec<Uuid> = before.devices.iter().map(|d| d.id).filter(|d| list.device(d).is_none()).collect();
            let mut revoked = 0;
            for d in &out {
                revoked += usize::from(db.device_revoked(*d)?);
            }
            if !proven && (out.is_empty() || revoked < out.len()) {
                return Ok(Err(needs_reauth()));
            }
            for d in &list.devices {
                if db.device_revoked(d.id)? {
                    return Ok(Err(plain(StatusCode::CONFLICT, "a device of the list was taken out")));
                }
            }
            let had = db.account_slots(acc)?;
            // Only what cannot go on is left behind.
            if had.iter().any(|h| renew::renews(&h.wrapped) && !req.slots.iter().any(|s| s.kind == h.kind)) {
                return Ok(Err(plain(StatusCode::CONFLICT, "a slot is missing")));
            }
            if req.slots.iter().any(|s| !had.iter().any(|h| h.kind == s.kind)) {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "a slot the account did not have")));
            }
            if !db.rotate_account(acc, &identity, &req, list.version)? {
                return moved();
            }
            let notebooks = db.notebook_ids_of(acc)?;
            let mut leaders = Vec::new();
            for nb in &notebooks {
                if let Some(o) = db.owner_of(*nb)? {
                    leaders.extend(db.leaders(o)?);
                }
            }
            leaders.extend(db.team_leaders_of(acc)?);
            leaders.sort();
            leaders.dedup();
            Ok(Ok((notebooks, leaders)))
        })
        .await??;
    folio_log::info("auth: account keys changed", &[("account", folio_log::text(acc.to_string())), ("notebooks", (notebooks.len() as i64).into())]);
    for nb in notebooks {
        app.hub.forward(nb, 0, Fwd::MemberChanged { notebook: nb });
    }
    // Who signs for a notebook or a team the account is in: there are keys to change there too.
    app.hub.notify(acc, ServerMsg::InvitesChanged);
    for a in leaders.into_iter().filter(|a| *a != acc) {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    Ok(StatusCode::OK.into_response())
}
