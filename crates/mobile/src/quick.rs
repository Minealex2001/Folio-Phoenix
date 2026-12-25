//! Open a notebook with the finger. As on the desktop (`docs/DESBLOQUEO_RAPIDO.md`): a random key, which only the
//! phone gives and only after seeing the finger, wraps the notebook's own key in a slot of its header. The
//! notebook's key is never kept outside, and without the slot the phone's key opens nothing.

use std::path::Path;
use std::sync::Arc;

use anyhow::Context as _;
use folio_store::crypto::{CryptoError, random_bytes, unwrap_with_key, wrap_with_key};
use folio_store::{Store, notebooks};
use zeroize::Zeroizing;

use crate::notebook::{Notebook, opts};
use crate::{Folio, Result};

const PREFIX: &str = "folio-quick/1/app.folio.android/";

/// What the phone keeps behind the finger: `secret`, under the name `reference`.
#[derive(uniffi::Record)]
pub struct QuickKey {
    pub reference: String,
    pub secret: Vec<u8>,
}

struct Slot {
    id: u32,
    reference: String,
    blob: Vec<u8>,
}

/// The slots this app made, the ones of a copied folder too (`own` false).
fn slots(db: &Path, notebook: &str) -> Vec<(Slot, bool)> {
    let all = Store::external_slot_blobs(db).unwrap_or_default();
    all.into_iter()
        .filter_map(|(id, label, blob)| {
            let (of, reference) = label.strip_prefix(PREFIX)?.split_once('/')?;
            Some((Slot { id, reference: reference.into(), blob }, of == notebook))
        })
        .collect()
}

/// The name of the key that opens it, if it opens with the finger.
pub(crate) fn reference(db: &Path, notebook: &str) -> Option<String> {
    slots(db, notebook).pop().filter(|(_, own)| *own).map(|(s, _)| s.reference)
}

fn context(notebook: &str, reference: &str) -> Vec<u8> {
    format!("folio-quick-unlock/v1|app.folio.android|{notebook}|{reference}").into_bytes()
}

#[uniffi::export]
impl Folio {
    /// Open a notebook of this phone with what it kept behind the finger.
    pub fn open_quick(&self, id: String, secret: Vec<u8>) -> Result<Arc<Notebook>> {
        let secret = Zeroizing::new(secret);
        let n = notebooks::list(&self.0.data).into_iter().find(|n| n.id == id).context("the notebook is not here")?;
        let (slot, _) = slots(&n.db, &id).into_iter().rfind(|(_, own)| *own).context("no quick slot")?;
        let wrap: &[u8; 32] = secret.as_slice().try_into().context("not a key")?;
        let key = unwrap_with_key(wrap, &slot.blob, &context(&id, &slot.reference)).ok_or(CryptoError::WrongKey).map_err(anyhow::Error::from)?;
        self.0.open_as(n, |info| Store::open_with_dek(&info.db, opts("folio-phone"), &key), None)
    }
}

#[uniffi::export]
impl Notebook {
    pub fn has_password(&self) -> bool {
        self.store().is_encrypted()
    }

    /// The name of its key in this phone, if it opens with the finger.
    pub fn quick(&self) -> Option<String> {
        reference(&self.info().db, &self.info().id)
    }

    /// A new key for the phone to keep, for who knows the password. It does nothing until [`Self::quick_keep`].
    pub fn quick_make(&self, password: String) -> Result<QuickKey> {
        let password = Zeroizing::new(password);
        self.store().verify_password(&password)?;
        Ok(QuickKey { reference: random_bytes::<16>().iter().map(|b| format!("{b:02x}")).collect(), secret: random_bytes::<32>().to_vec() })
    }

    /// The phone has it: from now on it opens this notebook, and only it.
    pub fn quick_keep(&self, key: QuickKey) -> Result<()> {
        let secret = Zeroizing::new(key.secret);
        let wrap: &[u8; 32] = secret.as_slice().try_into().context("not a key")?;
        let (db, id) = (&self.info().db, &self.info().id);
        let old = slots(db, id);
        let mut s = self.store();
        let blob = wrap_with_key(wrap, &*s.data_key()?, &context(id, &key.reference));
        s.add_external_slot(&format!("{PREFIX}{id}/{}", key.reference), blob)?;
        for (o, _) in old {
            s.remove_slot(o.id)?;
        }
        folio_log::info("phone: the notebook opens with the finger", &[]);
        Ok(())
    }

    /// Only with its password again.
    pub fn quick_drop(&self) -> Result<()> {
        let (db, id) = (&self.info().db, &self.info().id);
        let mut s = self.store();
        for (o, _) in slots(db, id) {
            s.remove_slot(o.id)?;
        }
        Ok(())
    }

    /// Minutes out of sight after which it shuts (`None`: never). The notebook's own setting, the one of the
    /// desktop; «al minimizar» is one minute here, or taking a photo would shut it.
    pub fn shuts_after(&self) -> Option<u32> {
        if !self.has_password() {
            return None;
        }
        let p = crate::more::prefs(&self.store()).unwrap_or_default();
        if p.get("lockOnMinimize").and_then(|v| v.as_bool()) == Some(true) {
            return Some(1);
        }
        match p.get("autoLockMinutes").and_then(|v| v.as_u64()) {
            Some(0) => None,
            Some(n) => Some(n.min(60) as u32),
            None => Some(15),
        }
    }
}
