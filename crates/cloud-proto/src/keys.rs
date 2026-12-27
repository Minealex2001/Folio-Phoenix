//! The keys of one notebook epoch (docs/PLAN_FOLIO_CLOUD.md 6.4–6.5).
//!
//! The notebook secret is the epoch's notebook key (`roster::NotebookKey`, 32 bytes); it reaches each
//! member in an HPKE envelope (`roster.rs`). From that one secret, HKDF-SHA256 derives a key per use,
//! with distinct labels, so no key ever serves two purposes:
//!
//! ```text
//! salt = "folio-cloud/notebook-keys/v1"
//! info = label || notebook id (16 bytes) || epoch (u32 big-endian)
//! batch      = HKDF(secret, salt, "batch"      || …)   XChaCha20-Poly1305 of batches
//! snapshot   = HKDF(secret, salt, "snapshot"   || …)   XChaCha20-Poly1305 of snapshots
//! attachment = HKDF(secret, salt, "attachment" || …)   XChaCha20-Poly1305 of attachments
//! index      = HKDF(secret, salt, "index"      || …)   XChaCha20-Poly1305 of Quill's vectors
//! version    = HKDF(secret, salt, "version"    || …)   XChaCha20-Poly1305 of a page's versions
//! about      = HKDF(secret, salt, "version-about" || …) XChaCha20-Poly1305 of what each version is (`versions.rs`)
//! presence   = HKDF(secret, salt, "presence"   || …)   XChaCha20-Poly1305 of who is where (`presence.rs`)
//! blob id    = HKDF(attachment, -, "attachment-id")    HMAC-SHA256 key of attachment ids
//! ```
//!
//! An attachment's id is `hex(HMAC-SHA256(blob-id key, sha256(content)))`, never the plain hash
//! (which would let the server tell whether someone holds a given file). The id key is derived from
//! the attachment key rather than being the attachment key itself, so one key is never used both
//! for AEAD and for HMAC.

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop};

const SALT: &[u8] = b"folio-cloud/notebook-keys/v1";

/// The keys of one notebook epoch. Wiped on drop. Never sent anywhere.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct NotebookKeys {
    #[zeroize(skip)]
    pub notebook: Uuid,
    #[zeroize(skip)]
    pub epoch: u32,
    pub(crate) batch: [u8; 32],
    pub(crate) snapshot: [u8; 32],
    pub(crate) attachment: [u8; 32],
    pub(crate) index: [u8; 32],
    pub(crate) version: [u8; 32],
    pub(crate) about: [u8; 32],
    pub(crate) presence: [u8; 32],
    blob_id: [u8; 32],
}

impl std::fmt::Debug for NotebookKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotebookKeys").field("notebook", &self.notebook).field("epoch", &self.epoch).finish_non_exhaustive()
    }
}

fn expand(prk: &Hkdf<Sha256>, label: &[u8], notebook: &Uuid, epoch: u32) -> [u8; 32] {
    let mut info = Vec::with_capacity(label.len() + 20);
    info.extend_from_slice(label);
    info.extend_from_slice(notebook.as_bytes());
    info.extend_from_slice(&epoch.to_be_bytes());
    let mut out = [0u8; 32];
    prk.expand(&info, &mut out).expect("32 bytes is a valid HKDF-SHA256 length");
    out
}

impl NotebookKeys {
    /// The keys of `notebook` at `epoch`, from the notebook secret.
    pub fn derive(secret: &[u8; 32], notebook: Uuid, epoch: u32) -> NotebookKeys {
        let prk = Hkdf::<Sha256>::new(Some(SALT), secret);
        let attachment = expand(&prk, b"attachment", &notebook, epoch);
        let mut blob_id = [0u8; 32];
        Hkdf::<Sha256>::new(None, &attachment).expand(b"attachment-id", &mut blob_id).expect("32 bytes is a valid HKDF-SHA256 length");
        NotebookKeys {
            notebook,
            epoch,
            batch: expand(&prk, b"batch", &notebook, epoch),
            snapshot: expand(&prk, b"snapshot", &notebook, epoch),
            attachment,
            index: expand(&prk, b"index", &notebook, epoch),
            version: expand(&prk, b"version", &notebook, epoch),
            about: expand(&prk, b"version-about", &notebook, epoch),
            presence: expand(&prk, b"presence", &notebook, epoch),
            blob_id,
        }
    }

    /// A fresh random notebook secret (tests; the app uses `roster::NotebookKey`).
    pub fn random_secret() -> [u8; 32] {
        let mut s = [0u8; 32];
        getrandom::fill(&mut s).expect("operating system random generator failed");
        s
    }

    /// The id of an attachment on the server: 64 hex characters of HMAC-SHA256 over the content's
    /// SHA-256. The same content in the same notebook always gets the same id (uploaded once).
    pub fn blob_id(&self, content_sha256: &[u8; 32]) -> String {
        let mut m = <Hmac<Sha256>>::new_from_slice(&self.blob_id).expect("hmac accepts any key length");
        m.update(content_sha256);
        m.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(crate) fn key_for(&self, kind: crate::seal::Kind) -> &[u8; 32] {
        match kind {
            crate::seal::Kind::Batch | crate::seal::Kind::Talk => &self.batch,
            crate::seal::Kind::Snapshot => &self.snapshot,
            crate::seal::Kind::Attachment => &self.attachment,
            crate::seal::Kind::Index => &self.index,
            crate::seal::Kind::Version => &self.version,
            crate::seal::Kind::Presence => &self.presence,
        }
    }
}

/// Is `s` the shape of a blob id (64 lowercase hex characters)?
/// The id of part `n` of an attachment too big for one object. The server sees which parts go together, as it
/// would see the size of the whole: it keeps them while the attachment is in use.
pub fn blob_part(id: &str, n: u64) -> String {
    format!("{id}-{n}")
}

/// The attachment a part belongs to; any other id, itself.
pub fn blob_whole(id: &str) -> &str {
    id.split_once('-').map_or(id, |(w, _)| w)
}

/// The most parts of an attachment.
pub const MAX_PARTS: u64 = 1024;

/// An id [`blob_part`] makes.
pub fn is_blob_part(s: &str) -> bool {
    s.split_once('-').is_some_and(|(w, n)| is_blob_id(w) && n.parse::<u64>().is_ok_and(|v| v < MAX_PARTS && v.to_string() == n))
}

pub fn is_blob_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_distinct_and_deterministic() {
        let s = [7u8; 32];
        let nb = Uuid::from_bytes([1; 16]);
        let a = NotebookKeys::derive(&s, nb, 1);
        let b = NotebookKeys::derive(&s, nb, 1);
        assert_eq!(a.batch, b.batch);
        assert_ne!(a.batch, a.snapshot);
        assert_ne!(a.snapshot, a.attachment);
        assert_ne!(a.attachment, a.blob_id);
        // Another epoch or notebook: other keys.
        assert_ne!(a.batch, NotebookKeys::derive(&s, nb, 2).batch);
        assert_ne!(a.batch, NotebookKeys::derive(&s, Uuid::from_bytes([2; 16]), 1).batch);
    }

    #[test]
    fn blob_id_hides_the_hash() {
        let k = NotebookKeys::derive(&[3; 32], Uuid::from_bytes([1; 16]), 1);
        let h = [9u8; 32];
        let id = k.blob_id(&h);
        assert!(is_blob_id(&id));
        assert_eq!(id, k.blob_id(&h));
        let plain: String = h.iter().map(|b| format!("{b:02x}")).collect();
        assert_ne!(id, plain);
        // Another notebook's key gives another id for the same file.
        let k2 = NotebookKeys::derive(&[4; 32], Uuid::from_bytes([1; 16]), 1);
        assert_ne!(id, k2.blob_id(&h));
        let p = blob_part(&id, 12);
        assert!(is_blob_part(&p) && !is_blob_id(&p) && !is_blob_part(&id));
        assert_eq!((blob_whole(&p), blob_whole(&id)), (id.as_str(), id.as_str()));
        for bad in ["", "-", "-01", "--1", "-+1", "-1024", "-1-1", "-/x", ".1"] {
            assert!(!is_blob_part(&format!("{id}{bad}")), "{bad}");
        }
    }
}
