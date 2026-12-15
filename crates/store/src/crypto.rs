//! Optional whole-notebook encryption: key design and the primitives behind it.
//!
//! # Decision (user's, in their words): encrypt "solo si el usuario quiere"
//!
//! A notebook without a password is a plain SQLite file, exactly as before.
//! A notebook with a password is encrypted entirely at rest: the database (pages,
//! blocks, FTS index, ops log, history chunks, kv, WAL, journal) and every
//! attachment file. Nothing readable remains on disk without the password.
//!
//! # Key hierarchy
//!
//! ```text
//! password --NFKC--> Argon2id(salt, m, t, p) --> KEK_pw  --+
//! recovery key (152 random bits) --HKDF-SHA256--> KEK_rk --+--> XChaCha20-Poly1305 wrap
//! OS key (Windows Hello PRF, Secure Enclave...) wraps it outside this crate (slot "external")
//!                                                           |
//!                                                           v
//!                    DEK: 256 random bits per notebook (never derived from a password)
//!                     |-- HKDF-SHA256(info "folio/sqlcipher-key/v1")     --> SQLCipher raw key
//!                     |-- HKDF-SHA256(info "folio/header-mac/v1")        --> header HMAC key
//!                     `-- HKDF-SHA256(info "folio/attachment/v1" || sha256(plaintext)) --> file key
//! ```
//!
//! The password never encrypts data directly. Changing it re-wraps the DEK
//! (milliseconds, whatever the notebook size). Several *slots* can wrap the same
//! DEK at once: `password`, `recovery` (printable key shown once) and `external`
//! (an opaque blob wrapped by an OS facility; the store only keeps it and hands it
//! back, see [`crate::Store::add_external_slot`]).
//!
//! # Algorithms and parameters (all standard constructions, nothing invented)
//!
//! * Password KDF: Argon2id v1.3 (RFC 9106), 32-byte output, 16-byte random salt,
//!   p = 1. Default parameters are calibrated on the running machine to roughly
//!   250-500 ms with m = 64 MiB and t >= 3 (OWASP's minimum is m = 19 MiB, t = 2;
//!   the old Flutter app used m = 46 MiB/t = 3 "balanced" and m = 64 MiB/t = 4
//!   "hardened", both available as [`KdfParams::balanced`]/[`KdfParams::hardened`]).
//!   The parameters are stored in the slot, so they can be raised later
//!   ([`crate::Store::upgrade_password_kdf`]). The password is Unicode NFKC
//!   normalised, then UTF-8 encoded.
//! * Wrapping the DEK: XChaCha20-Poly1305 (24-byte random nonce) with the slot's
//!   metadata (format version, notebook id, slot id, kind, KDF parameters, salt) as
//!   associated data, so a slot cannot be moved to another notebook or have its
//!   parameters downgraded without detection.
//! * Recovery key: 19 random bytes + 1 check byte, shown as 8 groups of 4
//!   Crockford-base32 characters. High entropy, so a single HKDF-SHA256 (salt =
//!   slot salt) is enough; no stretching is needed. The check byte lets typos be
//!   told apart from a wrong key.
//! * Database: SQLCipher 4 (AES-256-CBC pages + HMAC-SHA512 per page, 4096-byte
//!   pages) given the 32-byte sub-key as a raw key (`x'<64 hex>'`), so SQLCipher runs
//!   no password KDF of its own. A sub-key is derived with HKDF (not a stretching
//!   step) for key separation: the DEK itself is never used as an engine key.
//!   WAL frames and the rollback journal are encrypted by SQLCipher; `temp_store`
//!   is forced to MEMORY so sorts and temp tables never reach a file.
//! * Attachments: STREAM-style chunked AEAD, XChaCha20-Poly1305, 64 KiB plaintext
//!   chunks, file key = HKDF-SHA256(DEK, info = "folio/attachment/v1" || SHA-256 of
//!   the plaintext), chunk nonce = 16 random bytes (stored in the file) || 64-bit
//!   chunk counter, associated data = plaintext hash || last-chunk flag (stops
//!   truncation and reordering). The blob keeps the name `<sha256 of the PLAINTEXT>`
//!   so deduplication, GC and v1 export work unchanged. Reading streams; no
//!   random access.
//!
//! # Header file `<notebook>.folio.keys` (plaintext, versioned, authenticated)
//!
//! ```text
//! "FOLIOKEY" | u16 BE format version (1) | u32 BE body length | body (JSON, UTF-8)
//!            | SHA-256 of everything before (bit-rot check) | HMAC-SHA256(header-mac key, everything before)
//! ```
//!
//! The body holds the notebook id, the cipher names and the slots (kind, id, KDF
//! parameters, salt, nonce, wrapped DEK or external blob). The SHA-256 trailer
//! detects corruption (so *corrupt header* and *wrong password* are different
//! errors); the HMAC, checkable only after unlocking, detects tampering with any
//! slot. The previous header is kept as `.keys.bak`; writes are tmp + fsync +
//! rename. A plain-file notebook has no header file; an encrypted one is
//! recognised by it.
//!
//! # Not covered (the app must handle)
//!
//! * Brute-force limits are only as good as Argon2id: an attacker with the files
//!   can try passwords offline. [`LockoutState`] only throttles the UI.
//! * File names and sizes of attachments, the notebook's total size, the header's
//!   slot kinds and timestamps, and the `.keys` file itself are not secret.
//! * A running process holds the DEK in RAM (zeroized on drop). SQLCipher also
//!   keeps page keys in locked, zeroed memory. Hibernation files, crash dumps,
//!   swap and the clipboard are outside this crate.
//! * Deleting plaintext after conversion overwrites the file once and removes it;
//!   on SSDs, journaling or copy-on-write file systems that is best effort.
//! * An attacker who can roll the header back to an older `.bak` can resurrect an
//!   old password slot; the HMAC cannot detect a *consistent* older header.

use std::fmt;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

pub const HEADER_MAGIC: &[u8; 8] = b"FOLIOKEY";
pub const HEADER_VERSION: u16 = 1;
const ATT_MAGIC: &[u8; 4] = b"FAT1";
const ATT_CHUNK: usize = 64 * 1024;
const TAG_LEN: usize = 16;
const ATT_HEADER_LEN: usize = 4 + 16;

pub type Dek = Zeroizing<[u8; 32]>;

// ------------------------------------------------------------------ errors

/// Typed errors of the encryption layer. Returned inside `anyhow::Error`; use
/// `err.downcast_ref::<CryptoError>()` to branch on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// The notebook is encrypted and was opened without a key.
    PasswordRequired,
    /// No password slot accepted the password.
    WrongPassword,
    /// No recovery slot accepted the recovery key.
    WrongRecoveryKey,
    /// The recovery key text is not well formed (typo): wrong length, characters or check byte.
    RecoveryKeyMalformed,
    /// A raw key / external key did not open any slot or the database.
    WrongKey,
    /// The header file is missing (the notebook cannot be unlocked without it or its `.bak`).
    HeaderMissing,
    /// The header file is damaged (checksum, structure) in both the main file and the `.bak`.
    HeaderCorrupt(String),
    /// Header written by a newer version of the format.
    UnsupportedVersion(u16),
    /// The key opened the header but the database does not decrypt / is damaged.
    DatabaseCorrupt(String),
    /// Operation needs an encrypted notebook.
    NotEncrypted,
    /// Operation needs a plain notebook.
    AlreadyEncrypted,
    /// Too many failed attempts: try again in this many milliseconds.
    LockedOut { retry_after_ms: u64 },
    /// The header has no slot of the requested kind / id.
    NoSuchSlot,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CryptoError::PasswordRequired => write!(f, "this notebook is encrypted: a password is required"),
            CryptoError::WrongPassword => write!(f, "wrong password"),
            CryptoError::WrongRecoveryKey => write!(f, "wrong recovery key"),
            CryptoError::RecoveryKeyMalformed => write!(f, "the recovery key is not well formed (check for typos)"),
            CryptoError::WrongKey => write!(f, "the key does not unlock this notebook"),
            CryptoError::HeaderMissing => write!(f, "the notebook's key file is missing"),
            CryptoError::HeaderCorrupt(why) => write!(f, "the notebook's key file is damaged: {why}"),
            CryptoError::UnsupportedVersion(v) => write!(f, "key file version {v} is newer than this build supports"),
            CryptoError::DatabaseCorrupt(why) => write!(f, "the encrypted database is damaged: {why}"),
            CryptoError::NotEncrypted => write!(f, "the notebook is not encrypted"),
            CryptoError::AlreadyEncrypted => write!(f, "the notebook is already encrypted"),
            CryptoError::LockedOut { retry_after_ms } => write!(f, "too many failed attempts; retry in {retry_after_ms} ms"),
            CryptoError::NoSuchSlot => write!(f, "no such key slot"),
        }
    }
}

impl std::error::Error for CryptoError {}


// -------------------------------------------------------------- primitives

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("operating system random generator failed");
    b
}

pub fn random_dek() -> Dek {
    Zeroizing::new(random_bytes::<32>())
}

fn hkdf(ikm: &[u8], salt: Option<&[u8]>, info: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    let hk = hkdf::Hkdf::<Sha256>::new(salt, ikm);
    let info: Vec<u8> = info.concat();
    let mut out = Zeroizing::new([0u8; 32]);
    hk.expand(&info, &mut out[..]).expect("32 bytes is a valid HKDF-SHA256 length");
    out
}

/// The key given to SQLCipher (raw, 32 bytes).
pub fn db_key(dek: &Dek) -> Zeroizing<[u8; 32]> {
    hkdf(&dek[..], None, &[b"folio/sqlcipher-key/v1"])
}

fn header_mac_key(dek: &Dek, notebook_id: &[u8]) -> Zeroizing<[u8; 32]> {
    hkdf(&dek[..], Some(notebook_id), &[b"folio/header-mac/v1"])
}

fn attachment_key(dek: &Dek, hash: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    hkdf(&dek[..], None, &[b"folio/attachment/v1", hash])
}

/// `x'<64 hex>'` as SQLCipher wants a raw key, in a zeroizing buffer.
pub(crate) fn sqlcipher_key_literal(dek: &Dek) -> Zeroizing<Vec<u8>> {
    let k = db_key(dek);
    let mut v = Vec::with_capacity(67);
    v.extend_from_slice(b"x'");
    v.extend_from_slice(crate::attachments::hex(&k[..]).as_bytes());
    v.push(b'\'');
    Zeroizing::new(v)
}

fn aead_seal(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], msg: &[u8]) -> Vec<u8> {
    let c = XChaCha20Poly1305::new(key.into());
    c.encrypt(&XNonce::from(*nonce), Payload { msg, aad }).expect("encryption cannot fail")
}

fn aead_open(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], ct: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let c = XChaCha20Poly1305::new(key.into());
    c.decrypt(&XNonce::from(*nonce), Payload { msg: ct, aad }).ok().map(Zeroizing::new)
}

/// Wrap a 32-byte key under an externally supplied 32-byte key (for the OS slot:
/// the app obtains the key from Windows Hello / Secure Enclave, calls this, and
/// stores the blob with [`crate::Store::add_external_slot`]).
/// Output: nonce(24) || ciphertext(32) || tag(16).
pub fn wrap_with_key(wrapping_key: &[u8; 32], secret: &[u8; 32], context: &[u8]) -> Vec<u8> {
    let nonce = random_bytes::<24>();
    let mut out = nonce.to_vec();
    out.extend(aead_seal(wrapping_key, &nonce, context, secret));
    out
}

/// Inverse of [`wrap_with_key`]. `None` if the key or context is wrong.
pub fn unwrap_with_key(wrapping_key: &[u8; 32], blob: &[u8], context: &[u8]) -> Option<Dek> {
    if blob.len() != 24 + 32 + TAG_LEN {
        return None;
    }
    let nonce: [u8; 24] = blob[..24].try_into().ok()?;
    let pt = aead_open(wrapping_key, &nonce, context, &blob[24..])?;
    let mut d = Zeroizing::new([0u8; 32]);
    d.copy_from_slice(&pt);
    Some(d)
}

// --------------------------------------------------------------------- KDF

/// Argon2id parameters, stored in the slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// Memory in KiB.
    pub m_kib: u32,
    /// Iterations.
    pub t: u32,
    /// Lanes.
    pub p: u32,
}

impl KdfParams {
    /// The old app's "Balanceado" profile (46 MiB, t = 3).
    pub const fn balanced() -> Self {
        Self { m_kib: 47_104, t: 3, p: 1 }
    }
    /// The old app's "Reforzado" profile (64 MiB, t = 4).
    pub const fn hardened() -> Self {
        Self { m_kib: 65_536, t: 4, p: 1 }
    }
    /// Very cheap parameters for tests only. Never use for real notebooks.
    #[doc(hidden)]
    pub const fn insecure_fast_for_tests() -> Self {
        Self { m_kib: 256, t: 1, p: 1 }
    }

    /// Choose `t` (m = 64 MiB, p = 1, t in 3..=16) so one derivation takes about
    /// `target` on this machine.
    pub fn calibrate(target: Duration) -> Self {
        let probe = Self { m_kib: 65_536, t: 1, p: 1 };
        let salt = [7u8; 16];
        let start = Instant::now();
        let _ = probe.derive(b"calibration", &salt);
        let one = start.elapsed().as_secs_f64().max(1e-4);
        let t = (target.as_secs_f64() / one).round().clamp(3.0, 16.0) as u32;
        Self { m_kib: 65_536, t, p: 1 }
    }

    /// Reject values that are absurd (a hostile header must not make us allocate 100 GB).
    fn check_readable(&self) -> Result<(), CryptoError> {
        if self.p == 0 || self.p > 16 || self.t == 0 || self.t > 64 || self.m_kib < 8 * self.p || self.m_kib > 2 * 1024 * 1024 {
            return Err(CryptoError::HeaderCorrupt(format!("unreasonable KDF parameters {self:?}")));
        }
        Ok(())
    }

    fn derive(&self, password: &[u8], salt: &[u8]) -> Zeroizing<[u8; 32]> {
        let params = argon2::Params::new(self.m_kib, self.t, self.p, Some(32)).expect("validated parameters");
        let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
        let mut out = Zeroizing::new([0u8; 32]);
        a.hash_password_into(password, salt, &mut out[..]).expect("argon2 with valid parameters");
        out
    }
}

fn normalize_password(pw: &str) -> Zeroizing<Vec<u8>> {
    let s: Zeroizing<String> = Zeroizing::new(pw.nfkc().collect());
    Zeroizing::new(s.as_bytes().to_vec())
}

// ------------------------------------------------------------------ header

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlotKind {
    Password,
    Recovery,
    External,
}

impl SlotKind {
    fn byte(self) -> u8 {
        match self {
            SlotKind::Password => 1,
            SlotKind::Recovery => 2,
            SlotKind::External => 3,
        }
    }
}

mod hexser {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::attachments::hex(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        super::unhex(&s).ok_or_else(|| serde::de::Error::custom("bad hex"))
    }
}

pub(crate) fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let b = s.as_bytes();
    let v = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    (0..b.len() / 2).map(|i| Some(v(b[2 * i])? << 4 | v(b[2 * i + 1])?)).collect()
}

/// One way to obtain the DEK.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub id: u32,
    pub kind: SlotKind,
    pub created_ms: i64,
    /// Free text for `external` slots ("windows-hello", "secure-enclave", ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Password slots only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
    #[serde(with = "hexser")]
    pub salt: Vec<u8>,
    #[serde(with = "hexser")]
    pub nonce: Vec<u8>,
    /// password/recovery: AEAD of the DEK; external: the opaque blob given by the app.
    #[serde(with = "hexser")]
    pub wrapped: Vec<u8>,
}

/// What a slot looks like from outside (no secrets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotInfo {
    pub id: u32,
    pub kind: SlotKind,
    pub created_ms: i64,
    pub label: Option<String>,
    pub kdf: Option<KdfParams>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    #[serde(with = "hexser")]
    pub notebook_id: Vec<u8>,
    pub created_ms: i64,
    pub db_cipher: String,
    pub attachment_cipher: String,
    pub next_slot_id: u32,
    pub slots: Vec<Slot>,
}

fn slot_aad(h_id: &[u8], s: &Slot) -> Vec<u8> {
    let mut a = b"folio-slot-v1".to_vec();
    a.extend_from_slice(&HEADER_VERSION.to_be_bytes());
    a.extend_from_slice(h_id);
    a.extend_from_slice(&s.id.to_be_bytes());
    a.push(s.kind.byte());
    let k = s.kdf.unwrap_or(KdfParams { m_kib: 0, t: 0, p: 0 });
    for v in [k.m_kib, k.t, k.p] {
        a.extend_from_slice(&v.to_be_bytes());
    }
    a.extend_from_slice(&s.salt);
    a
}

impl Header {
    /// A new header wrapping `dek` under `password`.
    pub fn new(dek: &Dek, password: &str, kdf: KdfParams, now_ms: i64) -> Self {
        let mut h = Header {
            notebook_id: random_bytes::<16>().to_vec(),
            created_ms: now_ms,
            db_cipher: "sqlcipher-4 aes-256-cbc hmac-sha512 raw-key".into(),
            attachment_cipher: "xchacha20poly1305-stream-64k".into(),
            next_slot_id: 1,
            slots: Vec::new(),
        };
        h.set_password_slot(dek, password, kdf, now_ms);
        h
    }

    pub fn slot_infos(&self) -> Vec<SlotInfo> {
        self.slots
            .iter()
            .map(|s| SlotInfo { id: s.id, kind: s.kind, created_ms: s.created_ms, label: s.label.clone(), kdf: s.kdf })
            .collect()
    }

    fn new_slot_id(&mut self) -> u32 {
        let id = self.next_slot_id;
        self.next_slot_id += 1;
        id
    }

    /// Replace (or create) the password slot.
    pub fn set_password_slot(&mut self, dek: &Dek, password: &str, kdf: KdfParams, now_ms: i64) {
        self.slots.retain(|s| s.kind != SlotKind::Password);
        let salt = random_bytes::<16>().to_vec();
        let nonce = random_bytes::<24>();
        let id = self.new_slot_id();
        let mut slot = Slot {
            id,
            kind: SlotKind::Password,
            created_ms: now_ms,
            label: None,
            kdf: Some(kdf),
            salt,
            nonce: nonce.to_vec(),
            wrapped: Vec::new(),
        };
        let kek = kdf.derive(&normalize_password(password), &slot.salt);
        slot.wrapped = aead_seal(&kek, &nonce, &slot_aad(&self.notebook_id, &slot), &dek[..]);
        self.slots.insert(0, slot);
    }

    /// Replace (or create) the recovery slot; returns the key to show the user once.
    pub fn set_recovery_slot(&mut self, dek: &Dek, now_ms: i64) -> RecoveryKey {
        self.slots.retain(|s| s.kind != SlotKind::Recovery);
        let rk = RecoveryKey::generate();
        let salt = random_bytes::<16>().to_vec();
        let nonce = random_bytes::<24>();
        let id = self.new_slot_id();
        let mut slot =
            Slot { id, kind: SlotKind::Recovery, created_ms: now_ms, label: None, kdf: None, salt, nonce: nonce.to_vec(), wrapped: Vec::new() };
        let kek = recovery_kek(&rk.bytes, &slot.salt);
        slot.wrapped = aead_seal(&kek, &nonce, &slot_aad(&self.notebook_id, &slot), &dek[..]);
        self.slots.push(slot);
        rk
    }

    /// Add an externally wrapped key blob (see [`wrap_with_key`]); returns the slot id.
    pub fn add_external_slot(&mut self, label: &str, blob: Vec<u8>, now_ms: i64) -> u32 {
        let id = self.new_slot_id();
        self.slots.push(Slot {
            id,
            kind: SlotKind::External,
            created_ms: now_ms,
            label: Some(label.to_string()),
            kdf: None,
            salt: Vec::new(),
            nonce: Vec::new(),
            wrapped: blob,
        });
        id
    }

    pub fn remove_slot(&mut self, id: u32) -> bool {
        let n = self.slots.len();
        self.slots.retain(|s| s.id != id);
        self.slots.len() != n
    }

    pub fn remove_kind(&mut self, kind: SlotKind) -> bool {
        let n = self.slots.len();
        self.slots.retain(|s| s.kind != kind);
        self.slots.len() != n
    }

    pub fn external_slots(&self) -> Vec<&Slot> {
        self.slots.iter().filter(|s| s.kind == SlotKind::External).collect()
    }

    fn open_slot(&self, s: &Slot, kek: &[u8; 32]) -> Option<Dek> {
        let nonce: [u8; 24] = s.nonce.as_slice().try_into().ok()?;
        let pt = aead_open(kek, &nonce, &slot_aad(&self.notebook_id, s), &s.wrapped)?;
        if pt.len() != 32 {
            return None;
        }
        let mut d = Zeroizing::new([0u8; 32]);
        d.copy_from_slice(&pt);
        Some(d)
    }

    /// Unlock with the password. `WrongPassword` if no password slot accepts it;
    /// `HeaderCorrupt` if a slot unlocks but the header HMAC fails (tampering).
    pub fn unlock_password(&self, password: &str, raw: &RawHeader) -> Result<Dek, CryptoError> {
        let pw = normalize_password(password);
        for s in self.slots.iter().filter(|s| s.kind == SlotKind::Password) {
            let Some(kdf) = s.kdf else { continue };
            kdf.check_readable()?;
            let kek = kdf.derive(&pw, &s.salt);
            if let Some(dek) = self.open_slot(s, &kek) {
                self.verify_mac(&dek, raw)?;
                return Ok(dek);
            }
        }
        Err(CryptoError::WrongPassword)
    }

    pub fn unlock_recovery(&self, key_text: &str, raw: &RawHeader) -> Result<Dek, CryptoError> {
        let rk = RecoveryKey::parse(key_text)?;
        for s in self.slots.iter().filter(|s| s.kind == SlotKind::Recovery) {
            let kek = recovery_kek(&rk.bytes, &s.salt);
            if let Some(dek) = self.open_slot(s, &kek) {
                self.verify_mac(&dek, raw)?;
                return Ok(dek);
            }
        }
        Err(CryptoError::WrongRecoveryKey)
    }

    /// Check that `dek` is this notebook's key (header HMAC), for quick-unlock paths.
    pub fn check_dek(&self, dek: &Dek, raw: &RawHeader) -> Result<(), CryptoError> {
        self.verify_mac(dek, raw).map_err(|_| CryptoError::WrongKey)
    }

    fn verify_mac(&self, dek: &Dek, raw: &RawHeader) -> Result<(), CryptoError> {
        let key = header_mac_key(dek, &self.notebook_id);
        let mut m = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(&key[..]).expect("hmac accepts any key length");
        m.update(&raw.signed);
        m.verify_slice(&raw.mac).map_err(|_| CryptoError::HeaderCorrupt("authentication failed (header was modified)".into()))
    }

    /// Serialise and authenticate under `dek`.
    pub fn encode(&self, dek: &Dek) -> Vec<u8> {
        let body = serde_json::to_vec(self).expect("header serialises");
        let mut out = Vec::with_capacity(body.len() + 14 + 64);
        out.extend_from_slice(HEADER_MAGIC);
        out.extend_from_slice(&HEADER_VERSION.to_be_bytes());
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
        let sum = Sha256::digest(&out);
        let key = header_mac_key(dek, &self.notebook_id);
        let mut m = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(&key[..]).expect("hmac accepts any key length");
        m.update(&out);
        let mac = m.finalize().into_bytes();
        out.extend_from_slice(&sum);
        out.extend_from_slice(&mac);
        out
    }

    /// Parse; checks the structure and the SHA-256 trailer only (not the HMAC).
    pub fn decode(bytes: &[u8]) -> Result<(Header, RawHeader), CryptoError> {
        if bytes.len() < 14 + 64 || &bytes[..8] != HEADER_MAGIC {
            return Err(CryptoError::HeaderCorrupt("not a Folio key file".into()));
        }
        let ver = u16::from_be_bytes([bytes[8], bytes[9]]);
        if ver != HEADER_VERSION {
            return Err(if ver > HEADER_VERSION {
                CryptoError::UnsupportedVersion(ver)
            } else {
                CryptoError::HeaderCorrupt(format!("unknown version {ver}"))
            });
        }
        let len = u32::from_be_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
        if bytes.len() != 14 + len + 64 {
            return Err(CryptoError::HeaderCorrupt("length mismatch".into()));
        }
        let signed = &bytes[..14 + len];
        let (sum, mac) = (&bytes[14 + len..14 + len + 32], &bytes[14 + len + 32..]);
        if Sha256::digest(signed).as_slice() != sum {
            return Err(CryptoError::HeaderCorrupt("checksum mismatch".into()));
        }
        let h: Header = serde_json::from_slice(&bytes[14..14 + len]).map_err(|e| CryptoError::HeaderCorrupt(format!("structure: {e}")))?;
        if h.notebook_id.len() != 16 {
            return Err(CryptoError::HeaderCorrupt("bad notebook id".into()));
        }
        for s in &h.slots {
            if s.kind == SlotKind::Password {
                match s.kdf {
                    Some(k) => k.check_readable()?,
                    None => return Err(CryptoError::HeaderCorrupt("password slot without KDF parameters".into())),
                }
            }
            if s.kind != SlotKind::External && (s.nonce.len() != 24 || s.wrapped.len() != 32 + TAG_LEN) {
                return Err(CryptoError::HeaderCorrupt("bad slot size".into()));
            }
        }
        Ok((h, RawHeader { signed: signed.to_vec(), mac: mac.to_vec() }))
    }
}

/// The signed bytes and MAC of a parsed header (for [`Header::unlock_password`] etc.).
#[derive(Debug, Clone)]
pub struct RawHeader {
    signed: Vec<u8>,
    mac: Vec<u8>,
}

fn recovery_kek(key: &[u8; 19], salt: &[u8]) -> Zeroizing<[u8; 32]> {
    hkdf(key, Some(salt), &[b"folio/recovery-slot/v1"])
}

// ------------------------------------------------------------ header files

/// `<db>.keys`
pub fn header_path_for(db: &Path) -> PathBuf {
    let mut p = db.as_os_str().to_owned();
    p.push(".keys");
    PathBuf::from(p)
}

fn with_suffix(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    PathBuf::from(o)
}

/// Read the header; falls back to `.bak` if the main file is missing or damaged.
pub fn read_header(db: &Path) -> Result<(Header, RawHeader), CryptoError> {
    let main = header_path_for(db);
    let bak = with_suffix(&main, ".bak");
    let first = match fs::read(&main) {
        Ok(b) => Header::decode(&b),
        Err(_) => Err(CryptoError::HeaderMissing),
    };
    match first {
        Ok(h) => Ok(h),
        Err(e @ CryptoError::UnsupportedVersion(_)) => Err(e),
        Err(e) => match fs::read(&bak).map_err(|_| e.clone()).and_then(|b| Header::decode(&b).map_err(|_| e)) {
            Ok(h) => Ok(h),
            Err(e) => Err(e),
        },
    }
}

/// Atomically replace the header file (tmp + fsync + rename), keeping the old one as `.bak`.
pub fn write_header(db: &Path, bytes: &[u8]) -> io::Result<()> {
    let main = header_path_for(db);
    let tmp = with_suffix(&main, ".tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if main.exists() {
        let _ = fs::copy(&main, with_suffix(&main, ".bak"));
    }
    fs::rename(&tmp, &main)
}

/// What a notebook path is, decided without any password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotebookKind {
    Missing,
    /// Plain SQLite file.
    Plain,
    /// Encrypted: has a key file (and a database that is not plain SQLite).
    Encrypted,
    /// The database is not plain SQLite and there is no key file (nor `.bak`): unrecoverable without it.
    EncryptedHeaderLost,
}

/// Decide whether the notebook at `db` is encrypted, without any key.
/// (Does not look for an interrupted conversion; opening resolves that first.)
pub fn detect(db: &Path) -> NotebookKind {
    let main = header_path_for(db);
    let has_header = main.exists() || with_suffix(&main, ".bak").exists();
    let Ok(mut f) = fs::File::open(db) else {
        return if has_header { NotebookKind::Encrypted } else { NotebookKind::Missing };
    };
    let mut head = [0u8; 16];
    let n = f.read(&mut head).unwrap_or(0);
    let plain_magic = n == 16 && &head == b"SQLite format 3\0";
    if has_header {
        NotebookKind::Encrypted
    } else if plain_magic || n == 0 {
        NotebookKind::Plain
    } else {
        NotebookKind::EncryptedHeaderLost
    }
}

// ------------------------------------------------------------ recovery key

/// A printable recovery key.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryKey {
    bytes: [u8; 19],
}

impl Drop for RecoveryKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RecoveryKey(..)")
    }
}

const B32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl RecoveryKey {
    fn generate() -> Self {
        Self { bytes: random_bytes::<19>() }
    }

    fn check_byte(bytes: &[u8; 19]) -> u8 {
        Sha256::new().chain_update(b"folio-recovery-v1").chain_update(bytes).finalize()[0]
    }

    /// `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX` (Crockford base32; 152 bits + 8-bit check).
    /// Shown once; nothing in the store can reproduce it.
    pub fn to_text(&self) -> Zeroizing<String> {
        let mut raw = self.bytes.to_vec();
        raw.push(Self::check_byte(&self.bytes));
        let mut s = String::with_capacity(39);
        let (mut acc, mut bits) = (0u32, 0u32);
        let mut n = 0;
        for b in raw {
            acc = acc << 8 | b as u32;
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                if n > 0 && n % 4 == 0 {
                    s.push('-');
                }
                s.push(B32[(acc >> bits & 31) as usize] as char);
                n += 1;
            }
        }
        Zeroizing::new(s)
    }

    /// Parse user input: case-insensitive, dashes and spaces ignored, `O`->`0`, `I`/`L`->`1`.
    pub fn parse(text: &str) -> Result<Self, CryptoError> {
        let mut vals: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(32));
        for c in text.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                x => x,
            };
            let Some(v) = B32.iter().position(|&b| b as char == c) else { return Err(CryptoError::RecoveryKeyMalformed) };
            vals.push(v as u8);
        }
        if vals.len() != 32 {
            return Err(CryptoError::RecoveryKeyMalformed);
        }
        let mut raw = Zeroizing::new(Vec::with_capacity(20));
        let (mut acc, mut bits) = (0u32, 0u32);
        for v in vals.iter() {
            acc = acc << 5 | *v as u32;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                raw.push((acc >> bits & 0xff) as u8);
            }
        }
        if raw.len() != 20 {
            return Err(CryptoError::RecoveryKeyMalformed);
        }
        let mut bytes = [0u8; 19];
        bytes.copy_from_slice(&raw[..19]);
        if Self::check_byte(&bytes) != raw[19] {
            bytes.zeroize();
            return Err(CryptoError::RecoveryKeyMalformed);
        }
        Ok(Self { bytes })
    }
}

// ------------------------------------------------------- attachment streams

/// Size on disk of an encrypted attachment with `plain` bytes of content.
pub fn encrypted_len(plain: u64) -> u64 {
    let chunks = if plain == 0 { 1 } else { plain.div_ceil(ATT_CHUNK as u64) };
    ATT_HEADER_LEN as u64 + plain + chunks * TAG_LEN as u64
}

fn chunk_nonce(prefix: &[u8; 16], counter: u64) -> [u8; 24] {
    let mut n = [0u8; 24];
    n[..16].copy_from_slice(prefix);
    n[16..].copy_from_slice(&counter.to_be_bytes());
    n
}

fn chunk_aad(hash: &[u8; 32], last: bool) -> [u8; 33] {
    let mut a = [0u8; 33];
    a[..32].copy_from_slice(hash);
    a[32] = last as u8;
    a
}

/// Encrypt `src` into `dst`; `hash` is the SHA-256 of the plaintext (known beforehand).
/// Returns the number of plaintext bytes. The caller verifies that it matches the size/hash it expects.
pub fn encrypt_stream(dek: &Dek, hash: &[u8; 32], mut src: impl Read, mut dst: impl Write) -> io::Result<u64> {
    let key = attachment_key(dek, hash);
    let prefix = random_bytes::<16>();
    dst.write_all(ATT_MAGIC)?;
    dst.write_all(&prefix)?;
    let mut pending: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(ATT_CHUNK * 5 / 2));
    let mut buf = Zeroizing::new(vec![0u8; 256 * 1024]);
    let (mut counter, mut total) = (0u64, 0u64);
    loop {
        let n = src.read(&mut buf[..])?;
        if n == 0 {
            break;
        }
        total += n as u64;
        pending.extend_from_slice(&buf[..n]);
        while pending.len() > ATT_CHUNK {
            let ct = aead_seal(&key, &chunk_nonce(&prefix, counter), &chunk_aad(hash, false), &pending[..ATT_CHUNK]);
            dst.write_all(&ct)?;
            pending.drain(..ATT_CHUNK);
            counter += 1;
        }
    }
    let ct = aead_seal(&key, &chunk_nonce(&prefix, counter), &chunk_aad(hash, true), &pending[..]);
    dst.write_all(&ct)?;
    Ok(total)
}

/// Streaming decryption of a blob written by [`encrypt_stream`].
pub struct DecryptReader<R: Read> {
    src: R,
    key: Zeroizing<[u8; 32]>,
    hash: [u8; 32],
    prefix: [u8; 16],
    counter: u64,
    cur: Vec<u8>,
    ahead: Vec<u8>,
    started: bool,
    plain: Zeroizing<Vec<u8>>,
    pos: usize,
    done: bool,
}

fn read_up_to(r: &mut impl Read, n: usize) -> io::Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    let mut got = 0;
    while got < n {
        let k = r.read(&mut v[got..])?;
        if k == 0 {
            break;
        }
        got += k;
    }
    v.truncate(got);
    Ok(v)
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

impl<R: Read> DecryptReader<R> {
    pub fn new(mut src: R, dek: &Dek, hash: &[u8; 32]) -> io::Result<Self> {
        let head = read_up_to(&mut src, ATT_HEADER_LEN)?;
        if head.len() != ATT_HEADER_LEN || &head[..4] != ATT_MAGIC {
            return Err(bad("not an encrypted Folio attachment"));
        }
        let mut prefix = [0u8; 16];
        prefix.copy_from_slice(&head[4..]);
        Ok(Self {
            src,
            key: attachment_key(dek, hash),
            hash: *hash,
            prefix,
            counter: 0,
            cur: Vec::new(),
            ahead: Vec::new(),
            started: false,
            plain: Zeroizing::new(Vec::new()),
            pos: 0,
            done: false,
        })
    }

    fn next_chunk(&mut self) -> io::Result<bool> {
        if self.done {
            return Ok(false);
        }
        if !self.started {
            self.cur = read_up_to(&mut self.src, ATT_CHUNK + TAG_LEN)?;
            self.started = true;
        }
        if self.cur.len() < TAG_LEN {
            return Err(bad("encrypted attachment is truncated"));
        }
        self.ahead = read_up_to(&mut self.src, ATT_CHUNK + TAG_LEN)?;
        let last = self.ahead.is_empty();
        if !last && self.cur.len() != ATT_CHUNK + TAG_LEN {
            return Err(bad("encrypted attachment is malformed"));
        }
        let nonce = chunk_nonce(&self.prefix, self.counter);
        let c = XChaCha20Poly1305::new((&*self.key).into());
        let pt = c
            .decrypt(&XNonce::from(nonce), Payload { msg: &self.cur, aad: &chunk_aad(&self.hash, last) })
            .map_err(|_| bad("encrypted attachment failed authentication (damaged, truncated or wrong key)"))?;
        self.plain = Zeroizing::new(pt);
        self.pos = 0;
        self.counter += 1;
        self.cur = std::mem::take(&mut self.ahead);
        if last {
            self.done = true;
        }
        Ok(true)
    }
}

impl<R: Read> Read for DecryptReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.plain.len() {
            if !self.next_chunk()? {
                return Ok(0);
            }
        }
        let n = out.len().min(self.plain.len() - self.pos);
        out[..n].copy_from_slice(&self.plain[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Random-access decryption of a blob written by [`encrypt_stream`]: a seek costs one chunk (64 KiB)
/// decrypted, so a long recording can be played and cut without holding it in memory. The last chunk is
/// checked when opening (it must be sealed as the last one), so a blob cut at a chunk boundary is refused
/// and [`SeekDecryptReader::len`] can be trusted.
pub struct SeekDecryptReader<R: Read + Seek> {
    src: R,
    key: Zeroizing<[u8; 32]>,
    hash: [u8; 32],
    prefix: [u8; 16],
    /// Encrypted bytes after the header, chunks and plaintext length.
    body: u64,
    chunks: u64,
    len: u64,
    pos: u64,
    /// The chunk held in `plain`, if any.
    held: Option<u64>,
    plain: Zeroizing<Vec<u8>>,
}

impl<R: Read + Seek> SeekDecryptReader<R> {
    pub fn new(mut src: R, dek: &Dek, hash: &[u8; 32]) -> io::Result<Self> {
        let total = src.seek(SeekFrom::End(0))?;
        src.seek(SeekFrom::Start(0))?;
        let head = read_up_to(&mut src, ATT_HEADER_LEN)?;
        if head.len() != ATT_HEADER_LEN || &head[..4] != ATT_MAGIC {
            return Err(bad("not an encrypted Folio attachment"));
        }
        let body = total - ATT_HEADER_LEN as u64;
        if body < TAG_LEN as u64 {
            return Err(bad("encrypted attachment is truncated"));
        }
        let step = (ATT_CHUNK + TAG_LEN) as u64;
        let chunks = body.div_ceil(step);
        // A last chunk of only a tag is an empty one: valid only when it is the sole chunk.
        if chunks > 1 && body - (chunks - 1) * step < TAG_LEN as u64 + 1 {
            return Err(bad("encrypted attachment is malformed"));
        }
        let mut prefix = [0u8; 16];
        prefix.copy_from_slice(&head[4..]);
        let mut r = Self { src, key: attachment_key(dek, hash), hash: *hash, prefix, body, chunks, len: body - chunks * TAG_LEN as u64, pos: 0, held: None, plain: Zeroizing::new(Vec::new()) };
        r.load(chunks - 1)?;
        Ok(r)
    }

    /// Plaintext length.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn load(&mut self, k: u64) -> io::Result<()> {
        if self.held == Some(k) {
            return Ok(());
        }
        let step = (ATT_CHUNK + TAG_LEN) as u64;
        let last = k + 1 == self.chunks;
        let size = if last { self.body - k * step } else { step };
        self.src.seek(SeekFrom::Start(ATT_HEADER_LEN as u64 + k * step))?;
        let ct = read_up_to(&mut self.src, size as usize)?;
        if ct.len() as u64 != size {
            return Err(bad("encrypted attachment is truncated"));
        }
        let c = XChaCha20Poly1305::new((&*self.key).into());
        let pt = c
            .decrypt(&XNonce::from(chunk_nonce(&self.prefix, k)), Payload { msg: &ct, aad: &chunk_aad(&self.hash, last) })
            .map_err(|_| bad("encrypted attachment failed authentication (damaged, truncated or wrong key)"))?;
        self.plain = Zeroizing::new(pt);
        self.held = Some(k);
        Ok(())
    }
}

impl<R: Read + Seek> Read for SeekDecryptReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        let k = self.pos / ATT_CHUNK as u64;
        self.load(k)?;
        let at = (self.pos - k * ATT_CHUNK as u64) as usize;
        let n = out.len().min(self.plain.len().saturating_sub(at));
        if n == 0 {
            return Err(bad("encrypted attachment is malformed"));
        }
        out[..n].copy_from_slice(&self.plain[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for SeekDecryptReader<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(d) => self.len as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

pub(crate) fn hash_bytes(hex_hash: &str) -> Option<[u8; 32]> {
    unhex(hex_hash)?.try_into().ok()
}

// ----------------------------------------------------------- secure delete

/// Overwrite a file with zeros, flush it and remove it. Best effort: see the module docs.
pub fn secure_remove_file(p: &Path) -> io::Result<()> {
    if let Ok(meta) = fs::metadata(p) {
        if meta.is_file() {
            if let Ok(mut f) = fs::OpenOptions::new().write(true).open(p) {
                let zeros = vec![0u8; 256 * 1024];
                let mut left = meta.len();
                while left > 0 {
                    let n = left.min(zeros.len() as u64) as usize;
                    if f.write_all(&zeros[..n]).is_err() {
                        break;
                    }
                    left -= n as u64;
                }
                let _ = f.sync_all();
            }
        }
    }
    match fs::remove_file(p) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// [`secure_remove_file`] for every file under `dir`, then the directories.
pub fn secure_remove_dir(dir: &Path) -> io::Result<()> {
    let Ok(rd) = fs::read_dir(dir) else { return Ok(()) };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            secure_remove_dir(&p)?;
        } else {
            secure_remove_file(&p)?;
        }
    }
    match fs::remove_dir(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ----------------------------------------------------------------- lockout

/// Pure policy for failed unlock attempts: the first `free_attempts` failures cost
/// nothing, then the wait doubles with every further failure up to `max_delay_ms`.
/// It throttles the UI; it does not stop an attacker who has the files (Argon2id does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockoutPolicy {
    pub free_attempts: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for LockoutPolicy {
    fn default() -> Self {
        Self { free_attempts: 3, base_delay_ms: 1_000, max_delay_ms: 15 * 60 * 1_000 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockoutState {
    pub failures: u32,
    pub last_failure_ms: i64,
}

impl LockoutPolicy {
    /// Wait required after `failures` consecutive failures.
    pub fn delay_ms(&self, failures: u32) -> u64 {
        if failures <= self.free_attempts {
            return 0;
        }
        let exp = (failures - self.free_attempts - 1).min(40);
        self.base_delay_ms.saturating_mul(1u64 << exp).min(self.max_delay_ms)
    }

    /// Milliseconds still to wait at `now_ms` (0 = may try). A clock that went
    /// backwards counts as "just failed".
    pub fn remaining_ms(&self, s: &LockoutState, now_ms: i64) -> u64 {
        let need = self.delay_ms(s.failures);
        if need == 0 {
            return 0;
        }
        let elapsed = (now_ms - s.last_failure_ms).max(0) as u64;
        need.saturating_sub(elapsed)
    }
}

impl LockoutState {
    pub fn record_failure(&mut self, now_ms: i64) {
        self.failures = self.failures.saturating_add(1);
        self.last_failure_ms = now_ms;
    }
    pub fn record_success(&mut self) {
        *self = Self::default();
    }
}

/// Persists a [`LockoutState`] (small JSON file, atomic replace).
pub struct LockoutStore {
    path: PathBuf,
}

impl LockoutStore {
    /// Conventional location: `<db>.attempts`.
    pub fn for_notebook(db: &Path) -> Self {
        Self { path: with_suffix(db, ".attempts") }
    }
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }
    pub fn load(&self) -> LockoutState {
        fs::read(&self.path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, s: &LockoutState) -> io::Result<()> {
        let tmp = with_suffix(&self.path, ".tmp");
        fs::write(&tmp, serde_json::to_vec(s).expect("serialises"))?;
        fs::rename(&tmp, &self.path)
    }
    /// Run an unlock attempt under the policy: refuses with [`CryptoError::LockedOut`] while
    /// a wait is pending; counts a failure when `f` fails with `WrongPassword`/`WrongRecoveryKey`/`WrongKey`
    /// (other errors, e.g. corruption, are not the user's fault and are not counted); resets on success.
    pub fn attempt<T>(&self, policy: &LockoutPolicy, now_ms: i64, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
        let mut st = self.load();
        let wait = policy.remaining_ms(&st, now_ms);
        if wait > 0 {
            folio_log::warn("almacen: desbloqueo rechazado por intentos fallidos", &[("espera_ms", wait.into()), ("fallos", st.failures.into())]);
            return Err(CryptoError::LockedOut { retry_after_ms: wait }.into());
        }
        match f() {
            Ok(v) => {
                if st.failures > 0 {
                    st.record_success();
                    let _ = self.save(&st);
                }
                Ok(v)
            }
            Err(e) => {
                if matches!(
                    e.downcast_ref::<CryptoError>(),
                    Some(CryptoError::WrongPassword | CryptoError::WrongRecoveryKey | CryptoError::WrongKey)
                ) {
                    st.record_failure(now_ms);
                    let _ = self.save(&st);
                }
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast() -> KdfParams {
        KdfParams::insecure_fast_for_tests()
    }

    #[test]
    fn header_roundtrip_and_unlock() {
        let dek = random_dek();
        let h = Header::new(&dek, "pässword", fast(), 1000);
        let bytes = h.encode(&dek);
        let (h2, raw) = Header::decode(&bytes).unwrap();
        assert_eq!(h, h2);
        let got = h2.unlock_password("pässword", &raw).unwrap();
        assert_eq!(&got[..], &dek[..]);
        assert_eq!(h2.unlock_password("passwor", &raw), Err(CryptoError::WrongPassword));
    }

    #[test]
    fn nfkc_normalisation_makes_equivalent_spellings_equal() {
        let dek = random_dek();
        let h = Header::new(&dek, "caf\u{e9}", fast(), 0);
        let (h, raw) = Header::decode(&h.encode(&dek)).unwrap();
        assert!(h.unlock_password("cafe\u{301}", &raw).is_ok());
    }

    #[test]
    fn corruption_is_not_a_wrong_password() {
        let dek = random_dek();
        let bytes = Header::new(&dek, "pw", fast(), 0).encode(&dek);
        // flip one bit anywhere in the signed part
        for i in [0usize, 9, 12, 20, bytes.len() / 2, bytes.len() - 70] {
            let mut b = bytes.clone();
            b[i] ^= 1;
            assert!(matches!(Header::decode(&b), Err(CryptoError::HeaderCorrupt(_)) | Err(CryptoError::UnsupportedVersion(_))), "byte {i}");
        }
        let mut b = bytes.clone();
        b.truncate(bytes.len() - 1);
        assert!(matches!(Header::decode(&b), Err(CryptoError::HeaderCorrupt(_))));
    }

    #[test]
    fn tampering_with_a_slot_is_detected_after_unlock() {
        let dek = random_dek();
        let mut h = Header::new(&dek, "pw", fast(), 0);
        let rk = h.set_recovery_slot(&dek, 5);
        let bytes = h.encode(&dek);
        // an attacker who recomputes the checksum but not the HMAC: change a label/timestamp
        let (mut h2, _) = Header::decode(&bytes).unwrap();
        h2.created_ms += 1;
        let forged = {
            let body = serde_json::to_vec(&h2).unwrap();
            let mut out = Vec::new();
            out.extend_from_slice(HEADER_MAGIC);
            out.extend_from_slice(&HEADER_VERSION.to_be_bytes());
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            out.extend_from_slice(&body);
            let sum = Sha256::digest(&out);
            out.extend_from_slice(&sum);
            out.extend_from_slice(&[0u8; 32]);
            out
        };
        let (h3, raw3) = Header::decode(&forged).unwrap();
        assert!(matches!(h3.unlock_password("pw", &raw3), Err(CryptoError::HeaderCorrupt(_))));
        assert!(matches!(h3.unlock_recovery(&rk.to_text(), &raw3), Err(CryptoError::HeaderCorrupt(_))));
    }

    #[test]
    fn slot_cannot_move_between_notebooks() {
        let dek = random_dek();
        let a = Header::new(&dek, "pw", fast(), 0);
        let mut b = Header::new(&dek, "other", fast(), 0);
        b.slots = a.slots.clone(); // same slots, different notebook id
        let bytes = b.encode(&dek);
        let (b, raw) = Header::decode(&bytes).unwrap();
        assert_eq!(b.unlock_password("pw", &raw), Err(CryptoError::WrongPassword));
    }

    #[test]
    fn kdf_params_roundtrip_and_bounds() {
        let dek = random_dek();
        let k = KdfParams { m_kib: 512, t: 2, p: 1 };
        let h = Header::new(&dek, "pw", k, 0);
        let (h, _) = Header::decode(&h.encode(&dek)).unwrap();
        assert_eq!(h.slots[0].kdf, Some(k));
        let mut bad = h.clone();
        bad.slots[0].kdf = Some(KdfParams { m_kib: u32::MAX, t: 1, p: 1 });
        let bytes = bad.encode(&dek);
        assert!(matches!(Header::decode(&bytes), Err(CryptoError::HeaderCorrupt(_))));
    }

    #[test]
    fn newer_version_is_reported() {
        let dek = random_dek();
        let mut bytes = Header::new(&dek, "pw", fast(), 0).encode(&dek);
        bytes[9] = 9;
        assert_eq!(Header::decode(&bytes).unwrap_err(), CryptoError::UnsupportedVersion(9));
    }

    #[test]
    fn recovery_key_roundtrip_typos_and_unlock() {
        let dek = random_dek();
        let mut h = Header::new(&dek, "pw", fast(), 0);
        let rk = h.set_recovery_slot(&dek, 1);
        let text = rk.to_text().to_string();
        assert_eq!(text.len(), 39);
        assert_eq!(text.matches('-').count(), 7);
        let (h, raw) = Header::decode(&h.encode(&dek)).unwrap();
        assert_eq!(&h.unlock_recovery(&text, &raw).unwrap()[..], &dek[..]);
        // lower case, spaces and look-alike letters are accepted
        let sloppy = text.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
        assert!(h.unlock_recovery(&sloppy, &raw).is_ok());
        // a typo is "malformed" (check byte), not "wrong". The last character holds only check-byte bits
        // (152 data bits + 8 check bits = 32 characters of 5), so a typo there always fails the check. A typo
        // in the data part fails it too except 1 time in 256 (an 8-bit check): then it reads as "wrong"
        // (never as a valid key), which is why that case is not asserted as "malformed".
        let swap = |i: usize| {
            let mut chars: Vec<char> = text.chars().collect();
            chars[i] = if chars[i] == 'A' { 'B' } else { 'A' };
            chars.into_iter().collect::<String>()
        };
        assert_eq!(h.unlock_recovery(&swap(text.len() - 1), &raw), Err(CryptoError::RecoveryKeyMalformed));
        assert!(matches!(h.unlock_recovery(&swap(0), &raw), Err(CryptoError::RecoveryKeyMalformed | CryptoError::WrongRecoveryKey)));
        assert_eq!(h.unlock_recovery("ABCD", &raw), Err(CryptoError::RecoveryKeyMalformed));
        // a well-formed key of another notebook is "wrong"
        let mut other = Header::new(&random_dek(), "x", fast(), 0);
        let other_rk = other.set_recovery_slot(&random_dek(), 0);
        assert_eq!(h.unlock_recovery(&other_rk.to_text(), &raw), Err(CryptoError::WrongRecoveryKey));
    }

    #[test]
    fn external_slot_is_kept_opaque_and_authenticated() {
        let dek = random_dek();
        let mut h = Header::new(&dek, "pw", fast(), 0);
        let os_key = random_bytes::<32>();
        let blob = wrap_with_key(&os_key, &dek, b"ctx");
        let id = h.add_external_slot("windows-hello", blob.clone(), 3);
        let (h2, raw) = Header::decode(&h.encode(&dek)).unwrap();
        let s = h2.external_slots();
        assert_eq!((s.len(), s[0].id, s[0].wrapped.clone()), (1, id, blob.clone()));
        let got = unwrap_with_key(&os_key, &blob, b"ctx").unwrap();
        assert!(h2.check_dek(&got, &raw).is_ok());
        assert!(unwrap_with_key(&os_key, &blob, b"other").is_none());
        assert!(unwrap_with_key(&random_bytes::<32>(), &blob, b"ctx").is_none());
        assert_eq!(h2.check_dek(&random_dek(), &raw), Err(CryptoError::WrongKey));
    }

    #[test]
    fn attachment_stream_roundtrip_edges() {
        let dek = random_dek();
        for len in [0usize, 1, ATT_CHUNK - 1, ATT_CHUNK, ATT_CHUNK + 1, 3 * ATT_CHUNK, 3 * ATT_CHUNK + 17] {
            let data: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            let hash: [u8; 32] = Sha256::digest(&data).into();
            let mut enc = Vec::new();
            assert_eq!(encrypt_stream(&dek, &hash, &data[..], &mut enc).unwrap(), len as u64);
            assert_eq!(enc.len() as u64, encrypted_len(len as u64), "len {len}");
            let mut out = Vec::new();
            DecryptReader::new(&enc[..], &dek, &hash).unwrap().read_to_end(&mut out).unwrap();
            assert_eq!(out, data, "len {len}");
            if len >= 100 {
                assert!(!enc.windows(64).any(|w| data[..64] == *w), "plaintext leaked");
            }
        }
    }

    #[test]
    fn the_seekable_reader_reads_any_range_and_refuses_damage() {
        let dek = random_dek();
        for len in [0usize, 1, ATT_CHUNK - 1, ATT_CHUNK, ATT_CHUNK + 1, 3 * ATT_CHUNK + 17] {
            let data: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            let hash: [u8; 32] = Sha256::digest(&data).into();
            let mut enc = Vec::new();
            encrypt_stream(&dek, &hash, &data[..], &mut enc).unwrap();
            let mut r = SeekDecryptReader::new(io::Cursor::new(&enc), &dek, &hash).unwrap();
            assert_eq!(r.len(), len as u64, "len {len}");
            let mut all = Vec::new();
            r.read_to_end(&mut all).unwrap();
            assert_eq!(all, data, "len {len}");
            for (from, n) in [(0usize, 10usize), (ATT_CHUNK.saturating_sub(5), 10), (len / 2, 70_000), (len.saturating_sub(3), 10)] {
                let from = from.min(len);
                r.seek(SeekFrom::Start(from as u64)).unwrap();
                let mut got = vec![0u8; n];
                let mut have = 0;
                while have < n {
                    let k = r.read(&mut got[have..]).unwrap();
                    if k == 0 {
                        break;
                    }
                    have += k;
                }
                assert_eq!(&got[..have], &data[from..(from + n).min(len)], "len {len} from {from}");
            }
            assert_eq!(r.seek(SeekFrom::End(0)).unwrap(), len as u64);
        }
        let data = vec![7u8; 3 * ATT_CHUNK + 5];
        let hash: [u8; 32] = Sha256::digest(&data).into();
        let mut enc = Vec::new();
        encrypt_stream(&dek, &hash, &data[..], &mut enc).unwrap();
        let open = |b: &[u8]| SeekDecryptReader::new(io::Cursor::new(b.to_vec()), &dek, &hash).map(|_| ());
        assert!(open(&enc[..ATT_HEADER_LEN + 2 * (ATT_CHUNK + TAG_LEN)]).is_err(), "cut at a chunk boundary");
        assert!(open(&enc[..enc.len() - 1]).is_err());
        assert!(SeekDecryptReader::new(io::Cursor::new(&enc), &random_dek(), &hash).is_err(), "wrong key");
        let mut t = enc.clone();
        t[ATT_HEADER_LEN + 100] ^= 1;
        let mut r = SeekDecryptReader::new(io::Cursor::new(&t), &dek, &hash).unwrap();
        assert!(r.read_to_end(&mut Vec::new()).is_err(), "a damaged chunk fails when it is read");
    }

    #[test]
    fn attachment_stream_detects_truncation_tamper_reorder_and_wrong_key() {
        let dek = random_dek();
        let data = vec![0xABu8; 3 * ATT_CHUNK + 5];
        let hash: [u8; 32] = Sha256::digest(&data).into();
        let mut enc = Vec::new();
        encrypt_stream(&dek, &hash, &data[..], &mut enc).unwrap();
        let read = |bytes: &[u8], dek: &Dek, hash: &[u8; 32]| -> io::Result<Vec<u8>> {
            let mut o = Vec::new();
            DecryptReader::new(bytes, dek, hash)?.read_to_end(&mut o)?;
            Ok(o)
        };
        assert!(read(&enc, &dek, &hash).is_ok());
        // truncated at a chunk boundary: the new last chunk was not sealed as last
        let cut = ATT_HEADER_LEN + 2 * (ATT_CHUNK + TAG_LEN);
        assert!(read(&enc[..cut], &dek, &hash).is_err());
        assert!(read(&enc[..enc.len() - 1], &dek, &hash).is_err());
        assert!(read(&enc[..ATT_HEADER_LEN], &dek, &hash).is_err());
        let mut t = enc.clone();
        t[ATT_HEADER_LEN + 100] ^= 1;
        assert!(read(&t, &dek, &hash).is_err());
        // swap chunk 0 and 1
        let c = ATT_CHUNK + TAG_LEN;
        let mut r = enc.clone();
        let (a, b) = (ATT_HEADER_LEN, ATT_HEADER_LEN + c);
        let first = r[a..a + c].to_vec();
        let second = r[b..b + c].to_vec();
        r[a..a + c].copy_from_slice(&second);
        r[b..b + c].copy_from_slice(&first);
        assert!(read(&r, &dek, &hash).is_err());
        assert!(read(&enc, &random_dek(), &hash).is_err());
        assert!(read(&enc, &dek, &[1u8; 32]).is_err());
    }

    #[test]
    fn lockout_policy_grows_and_resets() {
        let p = LockoutPolicy::default();
        let delays: Vec<u64> = (0..=6).map(|n| p.delay_ms(n)).collect();
        assert_eq!(delays, vec![0, 0, 0, 0, 1000, 2000, 4000]);
        assert_eq!(p.delay_ms(1000), p.max_delay_ms);
        let mut s = LockoutState::default();
        for i in 0..5 {
            s.record_failure(i * 10);
        }
        assert_eq!(p.remaining_ms(&s, 40), 2000);
        assert_eq!(p.remaining_ms(&s, 40 + 1500), 500);
        assert_eq!(p.remaining_ms(&s, 40 + 2000), 0);
        assert_eq!(p.remaining_ms(&s, -100_000), 2000, "clock going backwards must not unlock");
        s.record_success();
        assert_eq!(s, LockoutState::default());
    }

    #[test]
    fn lockout_store_persists_and_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let st = LockoutStore::for_notebook(&dir.path().join("nb.folio"));
        let p = LockoutPolicy::default();
        let wrong = || -> anyhow::Result<()> { Err(CryptoError::WrongPassword.into()) };
        for i in 0..4 {
            assert!(st.attempt(&p, i, wrong).is_err());
        }
        assert_eq!(st.load().failures, 4);
        // reloaded from disk by a "new process": now locked out
        let st2 = LockoutStore::for_notebook(&dir.path().join("nb.folio"));
        let e = st2.attempt(&p, 10, || Ok(())).unwrap_err();
        assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::LockedOut { retry_after_ms }) if *retry_after_ms > 0));
        // corruption errors are not counted
        let st3 = LockoutStore::at(dir.path().join("other"));
        let _ = st3.attempt(&p, 0, || -> anyhow::Result<()> { Err(CryptoError::HeaderMissing.into()) });
        assert_eq!(st3.load().failures, 0);
        // after the wait, success resets
        assert!(st2.attempt(&p, 100_000, || Ok(1)).is_ok());
        assert_eq!(st2.load().failures, 0);
    }

    #[test]
    fn header_files_atomic_with_bak_fallback_and_detect() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("nb.folio");
        assert_eq!(detect(&db), NotebookKind::Missing);
        fs::write(&db, b"SQLite format 3\0rest").unwrap();
        assert_eq!(detect(&db), NotebookKind::Plain);
        fs::write(&db, [0x99u8; 4096]).unwrap();
        assert_eq!(detect(&db), NotebookKind::EncryptedHeaderLost);
        let dek = random_dek();
        let h1 = Header::new(&dek, "one", fast(), 0);
        write_header(&db, &h1.encode(&dek)).unwrap();
        assert_eq!(detect(&db), NotebookKind::Encrypted);
        let mut h2 = h1.clone();
        h2.set_password_slot(&dek, "two", fast(), 1);
        write_header(&db, &h2.encode(&dek)).unwrap();
        let (cur, _) = read_header(&db).unwrap();
        assert_eq!(cur, h2);
        // damage the main file: the previous header (.bak) is used
        let main = header_path_for(&db);
        let mut b = fs::read(&main).unwrap();
        b[30] ^= 0xFF;
        fs::write(&main, b).unwrap();
        let (cur, _) = read_header(&db).unwrap();
        assert_eq!(cur, h1);
        fs::remove_file(with_suffix(&main, ".bak")).unwrap();
        assert!(matches!(read_header(&db), Err(CryptoError::HeaderCorrupt(_))));
        fs::remove_file(&main).unwrap();
        assert_eq!(detect(&db), NotebookKind::EncryptedHeaderLost);
    }

    #[test]
    fn calibrate_stays_in_bounds() {
        let k = KdfParams::calibrate(Duration::from_millis(30));
        assert!(k.m_kib == 65_536 && (3..=16).contains(&k.t) && k.p == 1);
    }

    #[test]
    fn secure_remove_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x");
        fs::write(&p, vec![7u8; 300_000]).unwrap();
        secure_remove_file(&p).unwrap();
        assert!(!p.exists());
        secure_remove_file(&p).unwrap();
    }
}
