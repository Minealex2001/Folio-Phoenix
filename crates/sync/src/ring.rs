//! The account's keys on this device. They change when a device is taken out of the account
//! (`folio_cloud_proto::renew`): the one that does it makes the new ones ([`Account::renew_keys`]) and the others find
//! theirs sealed to them on the server ([`Keeper::catch_up`]), with nobody asked anything. Those from before are kept:
//! what was sealed with them still opens, and nothing new is.

use std::sync::{Arc, RwLock};

use anyhow::{Result, anyhow, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::{AccountKey, Identity, IdentityPublic, SlotKind};
use folio_cloud_proto::api::{AccountKeys, KeyBox, RotateAccount, Slot};
use folio_cloud_proto::crypto::X25519Pair;
use folio_cloud_proto::opaque;
use folio_cloud_proto::renew::{self, Line, Lines, Succession};

use crate::account::{Account, Keeper};
use crate::device::Device;
use crate::engine::SessionOver;
use crate::rt;
use crate::transport::http_status;

/// The keys of one moment.
pub struct Keys {
    /// It opens what those before it sealed too.
    pub(crate) ak: AccountKey,
    pub(crate) identity: Arc<Identity>,
    /// The newest first.
    pub(crate) former: Vec<(AccountKey, Identity)>,
}

impl Keys {
    pub(crate) fn new(ak: AccountKey, identity: Identity, former: Vec<(AccountKey, Identity)>) -> Keys {
        Keys { ak: ak.with_former(former.iter().map(|f| &f.0)), identity: Arc::new(identity), former }
    }

    /// Those of the account's identities: of now, and from before.
    pub(crate) fn pairs(&self) -> impl Iterator<Item = &X25519Pair> {
        std::iter::once(&self.identity.x25519).chain(self.former.iter().map(|f| &f.1.x25519))
    }

    pub(crate) fn pair(&self, public: &[u8; 32]) -> Option<&X25519Pair> {
        self.pairs().find(|p| p.public() == *public)
    }

    pub(crate) fn knows(&self, ed25519: &[u8; 32]) -> bool {
        self.identity.ed25519.public() == *ed25519 || self.former.iter().any(|f| f.1.ed25519.public() == *ed25519)
    }

    /// Whether the account has another identity after the one of these.
    pub(crate) fn behind(&self, account: &Uuid, lines: &Lines) -> bool {
        lines.after(account, &self.identity.ed25519.public()).next().is_some()
    }
}

/// The keys of now, for everybody who holds the account.
pub struct Ring(RwLock<Arc<Keys>>);

impl std::fmt::Debug for Ring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ring")
    }
}

impl Ring {
    pub(crate) fn new(k: Keys) -> Arc<Ring> {
        Arc::new(Ring(RwLock::new(Arc::new(k))))
    }

    pub(crate) fn keys(&self) -> Arc<Keys> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, k: Keys) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(k);
    }
}

/// Open what the server has of the account with `ak`, or, if the keys changed since, with the box of this device.
/// `known`: the identity it had when this device last looked; the one of now has to come from it.
pub(crate) fn open_keys(k: &AccountKeys, ak: AccountKey, device: &Device, known: Option<IdentityPublic>) -> Result<Keys> {
    if let Some(known) = known.filter(|i| *i != k.identity) {
        let lines = Lines::open(&[Line { account: k.account, signed: k.line.clone() }]).map_err(|e| anyhow!("the account's identities: {e}"))?;
        if lines.now(&k.account, &known) != k.identity {
            bail!("the server lists another identity for this account than this device saw before");
        }
    }
    let (ak, identity) = match Identity::open(&ak, k.account, &k.sealed_identity, &k.identity) {
        Ok(i) => (ak, i),
        Err(e) if k.line.is_empty() => return Err(anyhow!("the account identity: {e}")),
        // Without a box for it, this device comes in as a new one.
        Err(_) => {
            let next = k.boxed.as_deref().and_then(|b| renew::open_box(b, &device.pair(), k.account, device.id(), &k.identity).ok()).ok_or(SessionOver)?;
            let i = Identity::open(&next, k.account, &k.sealed_identity, &k.identity).map_err(|e| anyhow!("the account identity: {e}"))?;
            (next, i)
        }
    };
    let former = match &k.former {
        Some(f) => renew::open_former(&ak, k.account, f).map_err(|e| anyhow!("the account's keys from before: {e}"))?,
        None => Vec::new(),
    };
    Ok(Keys::new(ak, identity, former))
}

impl Keeper {
    pub(crate) async fn fetch(&self) -> Result<AccountKeys> {
        let k: AccountKeys = self.t.cbor::<(), _>("GET", "/account/keys", None, true).await?;
        if k.account != self.account {
            bail!("the server answered for another account");
        }
        Ok(k)
    }

    /// Follow the account if another of its devices changed its keys. What the server has now.
    pub(crate) async fn catch_up(&self) -> Result<AccountKeys> {
        let k = self.fetch().await?;
        let now = self.ring.keys();
        if k.identity != now.identity.public() {
            let next = open_keys(&k, now.ak.clone(), &self.device, Some(now.identity.public()))?;
            self.take(next)?;
            folio_log::info("sync: the account has new keys", &[("account", folio_log::text(self.account.to_string()))]);
        }
        Ok(k)
    }

    /// Use `next` from now on, and keep them.
    fn take(&self, next: Keys) -> Result<()> {
        crate::account::save_keys(&self.place, self.account, &next)?;
        self.ring.set(next);
        Ok(())
    }
}

impl Account {
    pub(crate) fn keys(&self) -> Arc<Keys> {
        self.ring.keys()
    }

    /// The account's keys of now, if another device changed them.
    pub(crate) async fn up_to_date(&self) -> Result<()> {
        self.keeper().catch_up().await.map(drop)
    }

    /// [`Account::up_to_date`], if `lines` say this device is not.
    pub(crate) async fn follow(&self, lines: &Lines) -> Result<()> {
        if self.keys().behind(&self.account, lines) { self.up_to_date().await } else { Ok(()) }
    }

    /// Whether the account's keys can change without asking for the password: the server does it, and the password's
    /// slot is one of those that are renewed. `None`: this server does not.
    pub(crate) async fn may_renew(&self) -> Result<Option<bool>> {
        let k = self.keeper().catch_up().await?;
        Ok(k.renews.then(|| k.slots.iter().any(|s| s.kind == SlotKind::Opaque && renew::renews(&s.wrapped))))
    }

    /// A new account key and a new identity, and `gone` out of the signed list. What the password, the recovery key and
    /// the passkeys open is renewed with them; one of an older Folio that cannot be stops opening the account. `false`:
    /// this server does not, or the password was put by an older Folio.
    pub(crate) async fn renew_keys(&self, gone: Uuid, last_counter: u64) -> Result<bool> {
        let (keeper, owner) = (self.keeper(), opaque::owner_account(self.account));
        for attempt in 0..5 {
            let k = keeper.catch_up().await?;
            let now = self.keys();
            let list = keeper.verify(&k.device_list)?;
            if list.device(&gone).is_none() {
                return Ok(true); // the answer was lost, or another device did it
            }
            if !k.renews || !k.slots.iter().any(|s| s.kind == SlotKind::Opaque && renew::renews(&s.wrapped)) || now.former.len() + 1 >= renew::MAX_FORMER {
                return Ok(false);
            }
            let (ak, identity) = (AccountKey::generate(), Identity::generate());
            let public = identity.public();
            let before = |(k, i): (&AccountKey, &Identity)| (AccountKey::from_bytes(k.bytes()), i.again());
            let former = std::iter::once((&now.ak, &*now.identity)).chain(now.former.iter().map(|f| (&f.0, &f.1))).map(before).collect::<Vec<_>>();
            let mut slots = Vec::new();
            for s in &k.slots {
                if renew::renews(&s.wrapped) {
                    let wrapped = renew::renew(&s.wrapped, &s.kind, &owner, &now.ak, &ak).map_err(|e| anyhow!("renewing a slot: {e}"))?;
                    slots.push(Slot { kind: s.kind.clone(), wrapped });
                } else {
                    folio_log::warn("sync: a way into the account ends with its key", &[("recovery_key", (s.kind == SlotKind::Recovery).into())]);
                }
            }
            let list = list.without_device(&gone, last_counter, folio_log::now_ms());
            let boxes = list
                .devices
                .iter()
                .filter_map(|d| Some((d.id, d.x25519?)))
                .map(|(device, x)| Ok(KeyBox { device, sealed: renew::seal_box(&ak, self.account, device, &x, &public).map_err(|e| anyhow!("{e}"))? }))
                .collect::<Result<Vec<_>>>()?;
            let req = RotateAccount {
                succession: Succession::sign(self.account, &now.identity, &identity, folio_log::now_ms()),
                identity: public,
                sealed_identity: identity.seal(&ak, self.account),
                former: renew::seal_former(&ak, self.account, &former),
                slots,
                boxes,
                device_list: list.sign(&identity.ed25519),
            };
            match self.t.cbor::<_, ()>("POST", "/account/rotate", Some(&req), true).await {
                Ok(()) => {
                    keeper.take(Keys::new(ak, identity, former))?;
                    folio_log::info("sync: account keys changed", &[("account", folio_log::text(self.account.to_string())), ("devices", req.boxes.len().into())]);
                    return Ok(true);
                }
                // Another device changed them, the list or a slot meanwhile.
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => rt::sleep(std::time::Duration::from_millis(50 << attempt)).await,
                Err(e) => return Err(e.context("changing the account's keys")),
            }
        }
        unreachable!("the loop returns")
    }
}
