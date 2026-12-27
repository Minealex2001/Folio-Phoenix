//! Sealing and signing (docs/PLAN_FOLIO_CLOUD.md 6.5): one format for batches, snapshots and
//! attachments.
//!
//! ```text
//! sealed  = header_len (u16 BE) || header || ciphertext || signature (64 B)
//! header  = "FSL1" || seal version (u8 = 1) || kind (u8) || epoch (u32 BE)
//!           || notebook (16 B) || device (16 B) || counter (u64 BE) || padded_len (u64 BE)
//!           || nonce (24 B) || aux_len (u16 BE) || aux
//! body    = flags (u8; bit 0 = zstd) || data_len (u32 BE) || data || zeros, to padded_len
//! cipher  = XChaCha20-Poly1305(key of the kind, nonce, body, AD = header)   (padded_len + 16 B)
//! sign    = Ed25519(device key, "folio-cloud-seal-v1\0" || header || ciphertext)
//! ```
//!
//! - `counter`: for a batch, the device's counter (never repeats; receivers refuse one not above
//!   the last they saw from that device); for a snapshot, the notebook `seq` it covers up to; for an
//!   attachment, 0.
//! - `aux`: a snapshot's document key (UTF-8), an attachment's id (64 hex characters).
//! - Padding tiers: batches to 256 B, 1 KiB, 4 KiB, 16 KiB, then multiples of 16 KiB; snapshots and
//!   attachments to multiples of 64 KiB. The server sees only the padded size (in the header).
//! - The header is fixed-layout binary, not CBOR: it is signed and authenticated byte for byte, so
//!   it must have exactly one encoding, and it is trivial to write in any language.
//!
//! The server parses and verifies (it has device public keys); only key holders open.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use std::io::Read as _;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::keys::NotebookKeys;

pub const SEAL_VERSION: u8 = 1;
const MAGIC: &[u8; 4] = b"FSL1";
const SIG_CONTEXT: &[u8] = b"folio-cloud-seal-v1\0";
const FIXED: usize = 84;
const SIG_LEN: usize = 64;
const TAG_LEN: usize = 16;
/// flags (1) + data length (4).
const BODY_PREFIX: usize = 5;
const FLAG_ZSTD: u8 = 1;
const ZSTD_LEVEL: i32 = 3;

/// What a sealed object carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Batch = 1,
    Snapshot = 2,
    Attachment = 3,
    /// The vectors of a page for Quill's search ([`crate::wire::MINOR_INDEX`]).
    Index = 4,
    /// A page's version (`versions.rs`, [`crate::wire::MINOR_PLANS`]).
    Version = 5,
    /// Who is where ([`crate::presence`], [`crate::wire::MINOR_SHARE`]). Never kept.
    Presence = 6,
    /// What a member who may only read says in the notebook ([`crate::wire::MINOR_TALK`]): kept among the batches, with
    /// their counters and their key. Whoever takes it accepts nothing else in it.
    Talk = 7,
}

impl Kind {
    /// One of those a notebook's changes are made of.
    pub fn is_batch(self) -> bool {
        matches!(self, Kind::Batch | Kind::Talk)
    }

    fn from_u8(b: u8) -> Option<Kind> {
        match b {
            1 => Some(Kind::Batch),
            2 => Some(Kind::Snapshot),
            3 => Some(Kind::Attachment),
            4 => Some(Kind::Index),
            5 => Some(Kind::Version),
            6 => Some(Kind::Presence),
            7 => Some(Kind::Talk),
            _ => None,
        }
    }
}

/// Why a sealed object was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SealError {
    Truncated,
    BadMagic,
    UnsupportedVersion(u8),
    UnknownKind(u8),
    /// The ciphertext is not `padded_len + 16` bytes, or a length field is out of range.
    BadLength,
    AuxTooLong,
    /// The device's public key is not a valid Ed25519 point.
    BadPublicKey,
    BadSignature,
    /// The keys are for another notebook or epoch.
    WrongKeys,
    /// Authentication of the body failed (wrong key or tampered).
    Decrypt,
    BadPadding,
    Decompress(String),
    /// The opened content would exceed the caller's limit.
    TooLarge { limit: usize },
}

impl std::fmt::Display for SealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SealError::Truncated => f.write_str("sealed object is truncated"),
            SealError::BadMagic => f.write_str("not a Folio sealed object"),
            SealError::UnsupportedVersion(v) => write!(f, "sealed object version {v} is not supported (this build reads {SEAL_VERSION})"),
            SealError::UnknownKind(k) => write!(f, "unknown sealed object kind {k}"),
            SealError::BadLength => f.write_str("sealed object length does not match its header"),
            SealError::AuxTooLong => f.write_str("header aux field too long"),
            SealError::BadPublicKey => f.write_str("device public key is invalid"),
            SealError::BadSignature => f.write_str("device signature does not verify"),
            SealError::WrongKeys => f.write_str("keys are for another notebook or epoch"),
            SealError::Decrypt => f.write_str("body does not authenticate (wrong key or tampered)"),
            SealError::BadPadding => f.write_str("body padding is malformed"),
            SealError::Decompress(e) => write!(f, "body does not decompress: {e}"),
            SealError::TooLarge { limit } => write!(f, "content larger than the limit of {limit} bytes"),
        }
    }
}

impl std::error::Error for SealError {}

/// The clear, authenticated part of a sealed object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: Kind,
    pub epoch: u32,
    pub notebook: Uuid,
    pub device: Uuid,
    pub counter: u64,
    pub padded_len: u64,
    pub nonce: [u8; 24],
    pub aux: Vec<u8>,
}

impl Header {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(FIXED + self.aux.len());
        o.extend_from_slice(MAGIC);
        o.push(SEAL_VERSION);
        o.push(self.kind as u8);
        o.extend_from_slice(&self.epoch.to_be_bytes());
        o.extend_from_slice(self.notebook.as_bytes());
        o.extend_from_slice(self.device.as_bytes());
        o.extend_from_slice(&self.counter.to_be_bytes());
        o.extend_from_slice(&self.padded_len.to_be_bytes());
        o.extend_from_slice(&self.nonce);
        o.extend_from_slice(&(self.aux.len() as u16).to_be_bytes());
        o.extend_from_slice(&self.aux);
        o
    }

    pub fn decode(b: &[u8]) -> Result<Header, SealError> {
        if b.len() < FIXED {
            return Err(SealError::Truncated);
        }
        if &b[0..4] != MAGIC {
            return Err(SealError::BadMagic);
        }
        if b[4] != SEAL_VERSION {
            return Err(SealError::UnsupportedVersion(b[4]));
        }
        let kind = Kind::from_u8(b[5]).ok_or(SealError::UnknownKind(b[5]))?;
        let u32_at = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().expect("4 bytes"));
        let u64_at = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().expect("8 bytes"));
        let aux_len = u16::from_be_bytes([b[82], b[83]]) as usize;
        if b.len() != FIXED + aux_len {
            return Err(SealError::BadLength);
        }
        Ok(Header {
            kind,
            epoch: u32_at(6),
            notebook: Uuid::from_bytes(b[10..26].try_into().expect("16 bytes")),
            device: Uuid::from_bytes(b[26..42].try_into().expect("16 bytes")),
            counter: u64_at(42),
            padded_len: u64_at(50),
            nonce: b[58..82].try_into().expect("24 bytes"),
            aux: b[84..].to_vec(),
        })
    }

    /// The aux field as text (a snapshot's document key, an attachment's id).
    pub fn aux_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.aux).ok()
    }
}

/// Signs as one device. C2 keeps the key in a file ([`SigningKeyPair`] behind folio-sync's
/// `DeviceKeyStore`); C3 moves it to the system keychain behind this same trait.
pub trait DeviceSigner: Send + Sync {
    fn device(&self) -> Uuid;
    fn public_key(&self) -> [u8; 32];
    fn sign(&self, msg: &[u8]) -> [u8; 64];
}

/// An Ed25519 key pair of a device, in memory.
pub struct SigningKeyPair {
    device: Uuid,
    key: SigningKey,
}

impl SigningKeyPair {
    pub fn generate(device: Uuid) -> SigningKeyPair {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut seed[..]).expect("operating system random generator failed");
        SigningKeyPair::from_seed(device, &seed)
    }

    pub fn from_seed(device: Uuid, seed: &[u8; 32]) -> SigningKeyPair {
        SigningKeyPair { device, key: SigningKey::from_bytes(seed) }
    }

    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.key.to_bytes())
    }
}

impl DeviceSigner for SigningKeyPair {
    fn device(&self) -> Uuid {
        self.device
    }
    fn public_key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }
    fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.key.sign(msg).to_bytes()
    }
}

/// The padded body size for `content_len` bytes of (possibly compressed) data.
pub fn padded_len(kind: Kind, content_len: usize) -> u64 {
    let n = (content_len + BODY_PREFIX) as u64;
    match kind {
        Kind::Batch | Kind::Talk | Kind::Presence => {
            for tier in [256u64, 1024, 4096, 16384] {
                if n <= tier {
                    return tier;
                }
            }
            n.div_ceil(16384) * 16384
        }
        // One per page, most of them small: padded like attachments, each would take 64 KiB.
        Kind::Index | Kind::Version => n.next_multiple_of(if n <= 65536 { 4096 } else { 65536 }),
        Kind::Snapshot | Kind::Attachment => n.div_ceil(65536).max(1) * 65536,
    }
}

fn sign_message(header: &[u8], ciphertext: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(SIG_CONTEXT.len() + header.len() + ciphertext.len());
    m.extend_from_slice(SIG_CONTEXT);
    m.extend_from_slice(header);
    m.extend_from_slice(ciphertext);
    m
}

/// Make smaller what is sealed twice (what is sealed does not compress).
pub fn pack(plain: &[u8]) -> Result<Vec<u8>, SealError> {
    zstd::bulk::compress(plain, ZSTD_LEVEL).map_err(|e| SealError::Decompress(e.to_string()))
}

/// What [`pack`] packed, of up to `max` bytes.
pub fn unpack(packed: &[u8], max: usize) -> Result<Vec<u8>, SealError> {
    let dec = zstd::stream::read::Decoder::new(packed).map_err(|e| SealError::Decompress(e.to_string()))?;
    let mut out = Vec::new();
    dec.take(max as u64 + 1).read_to_end(&mut out).map_err(|e| SealError::Decompress(e.to_string()))?;
    if out.len() > max {
        return Err(SealError::TooLarge { limit: max });
    }
    Ok(out)
}

/// Seal `plaintext`: compress, pad, encrypt with the kind's key and sign as the device.
pub fn seal(kind: Kind, keys: &NotebookKeys, signer: &dyn DeviceSigner, counter: u64, aux: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
    if aux.len() > u16::MAX as usize {
        return Err(SealError::AuxTooLong);
    }
    if plaintext.len() > u32::MAX as usize {
        return Err(SealError::TooLarge { limit: u32::MAX as usize });
    }
    let compressed = zstd::bulk::compress(plaintext, ZSTD_LEVEL).map_err(|e| SealError::Decompress(e.to_string()))?;
    let (flags, data): (u8, &[u8]) = if compressed.len() < plaintext.len() { (FLAG_ZSTD, &compressed) } else { (0, plaintext) };
    let padded = padded_len(kind, data.len());
    let mut body = Zeroizing::new(Vec::with_capacity(padded as usize));
    body.push(flags);
    body.extend_from_slice(&(data.len() as u32).to_be_bytes());
    body.extend_from_slice(data);
    body.resize(padded as usize, 0);
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).expect("operating system random generator failed");
    let header = Header { kind, epoch: keys.epoch, notebook: keys.notebook, device: signer.device(), counter, padded_len: padded, nonce, aux: aux.to_vec() }.encode();
    let cipher = XChaCha20Poly1305::new(keys.key_for(kind).into());
    let ct = cipher.encrypt(&XNonce::from(nonce), Payload { msg: &body, aad: &header }).map_err(|_| SealError::Decrypt)?;
    let sig = signer.sign(&sign_message(&header, &ct));
    let mut out = Vec::with_capacity(2 + header.len() + ct.len() + SIG_LEN);
    out.extend_from_slice(&(header.len() as u16).to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&ct);
    out.extend_from_slice(&sig);
    Ok(out)
}

/// A sealed object split into its parts, structure checked (not the signature, not the body).
#[derive(Debug)]
pub struct Parsed<'a> {
    pub header: Header,
    header_bytes: &'a [u8],
    ciphertext: &'a [u8],
    signature: [u8; 64],
}

/// Split a sealed object and check its structure.
pub fn parse(bytes: &[u8]) -> Result<Parsed<'_>, SealError> {
    if bytes.len() < 2 {
        return Err(SealError::Truncated);
    }
    let hl = u16::from_be_bytes([bytes[0], bytes[1]]) as usize;
    if bytes.len() < 2 + hl + SIG_LEN {
        return Err(SealError::Truncated);
    }
    let header_bytes = &bytes[2..2 + hl];
    let header = Header::decode(header_bytes)?;
    let ciphertext = &bytes[2 + hl..bytes.len() - SIG_LEN];
    if header.padded_len < BODY_PREFIX as u64 || ciphertext.len() as u64 != header.padded_len + TAG_LEN as u64 {
        return Err(SealError::BadLength);
    }
    let signature = bytes[bytes.len() - SIG_LEN..].try_into().expect("64 bytes");
    Ok(Parsed { header, header_bytes, ciphertext, signature })
}

impl Parsed<'_> {
    /// Check the device signature (server and clients). `device_public`: the device's Ed25519 key.
    pub fn verify(&self, device_public: &[u8; 32]) -> Result<(), SealError> {
        let key = VerifyingKey::from_bytes(device_public).map_err(|_| SealError::BadPublicKey)?;
        let sig = Signature::from_bytes(&self.signature);
        key.verify_strict(&sign_message(self.header_bytes, self.ciphertext), &sig).map_err(|_| SealError::BadSignature)
    }

    /// Decrypt, unpad and decompress (key holders only). Verify first. `max_plain`: the most bytes
    /// the content may have once decompressed.
    pub fn open(&self, keys: &NotebookKeys, max_plain: usize) -> Result<Vec<u8>, SealError> {
        if self.header.notebook != keys.notebook || self.header.epoch != keys.epoch {
            return Err(SealError::WrongKeys);
        }
        let cipher = XChaCha20Poly1305::new(keys.key_for(self.header.kind).into());
        let body = Zeroizing::new(
            cipher
                .decrypt(&XNonce::from(self.header.nonce), Payload { msg: self.ciphertext, aad: self.header_bytes })
                .map_err(|_| SealError::Decrypt)?,
        );
        let flags = body[0];
        let n = u32::from_be_bytes(body[1..5].try_into().expect("4 bytes")) as usize;
        if flags & !FLAG_ZSTD != 0 || BODY_PREFIX + n > body.len() || body[BODY_PREFIX + n..].iter().any(|b| *b != 0) {
            return Err(SealError::BadPadding);
        }
        let data = &body[BODY_PREFIX..BODY_PREFIX + n];
        if flags & FLAG_ZSTD == 0 {
            if data.len() > max_plain {
                return Err(SealError::TooLarge { limit: max_plain });
            }
            return Ok(data.to_vec());
        }
        unpack(data, max_plain)
    }

    /// Bytes of the whole sealed object.
    pub fn sealed_len(&self) -> usize {
        2 + self.header_bytes.len() + self.ciphertext.len() + SIG_LEN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (NotebookKeys, SigningKeyPair) {
        let nb = Uuid::from_bytes([5; 16]);
        (NotebookKeys::derive(&[1; 32], nb, 1), SigningKeyPair::from_seed(Uuid::from_bytes([6; 16]), &[2; 32]))
    }

    #[test]
    fn round_trip_each_kind() {
        let (k, d) = setup();
        for (kind, aux) in [(Kind::Batch, &b""[..]), (Kind::Snapshot, b"*"), (Kind::Attachment, &[b'a'; 64][..]), (Kind::Index, &[b'b'; 64][..])] {
            let msg = b"hello hello hello hello, some CRDT changes".repeat(10);
            let s = seal(kind, &k, &d, 42, aux, &msg).unwrap();
            let p = parse(&s).unwrap();
            assert_eq!(p.header.kind, kind);
            assert_eq!(p.header.counter, 42);
            assert_eq!(p.header.aux, aux);
            assert_eq!(p.header.device, d.device());
            assert_eq!(p.sealed_len(), s.len());
            p.verify(&d.public_key()).unwrap();
            assert_eq!(p.open(&k, 1 << 20).unwrap(), msg);
        }
        // Incompressible content is stored as is.
        let mut rnd = vec![0u8; 3000];
        getrandom::fill(&mut rnd).unwrap();
        let s = seal(Kind::Batch, &k, &d, 1, b"", &rnd).unwrap();
        assert_eq!(parse(&s).unwrap().open(&k, 1 << 20).unwrap(), rnd);
    }

    #[test]
    fn padding_tiers() {
        let b = |n| padded_len(Kind::Batch, n);
        assert_eq!(b(0), 256);
        assert_eq!(b(251), 256);
        assert_eq!(b(252), 1024);
        assert_eq!(b(1019), 1024);
        assert_eq!(b(1020), 4096);
        assert_eq!(b(4091), 4096);
        assert_eq!(b(4092), 16384);
        assert_eq!(b(16379), 16384);
        assert_eq!(b(16380), 32768);
        assert_eq!(b(100_000), 7 * 16384);
        let s = |n| padded_len(Kind::Snapshot, n);
        assert_eq!(s(0), 65536);
        assert_eq!(s(65531), 65536);
        assert_eq!(s(65532), 131072);
        assert_eq!(padded_len(Kind::Attachment, 200_000), 4 * 65536);
        let i = |n| padded_len(Kind::Index, n);
        assert_eq!((i(0), i(4091), i(4092), i(70_000)), (4096, 4096, 8192, 2 * 65536));
        // The sealed object really has the padded size.
        let (k, d) = setup();
        let sealed = seal(Kind::Batch, &k, &d, 1, b"", b"x").unwrap();
        let p = parse(&sealed).unwrap();
        assert_eq!(p.header.padded_len, 256);
        assert_eq!(sealed.len(), 2 + FIXED + 256 + TAG_LEN + SIG_LEN);
    }

    #[test]
    fn tampering_is_detected() {
        let (k, d) = setup();
        let s = seal(Kind::Batch, &k, &d, 7, b"", b"some changes").unwrap();
        let hl = u16::from_be_bytes([s[0], s[1]]) as usize;
        // Header: the counter.
        let mut t = s.clone();
        t[2 + 42 + 7] ^= 1;
        let p = parse(&t).unwrap();
        assert_eq!(p.verify(&d.public_key()), Err(SealError::BadSignature));
        assert_eq!(p.open(&k, 1 << 20), Err(SealError::Decrypt), "the header is the AD");
        // Body.
        let mut t = s.clone();
        t[2 + hl + 3] ^= 1;
        let p = parse(&t).unwrap();
        assert_eq!(p.verify(&d.public_key()), Err(SealError::BadSignature));
        assert_eq!(p.open(&k, 1 << 20), Err(SealError::Decrypt));
        // Signature.
        let mut t = s.clone();
        let n = t.len();
        t[n - 1] ^= 1;
        assert_eq!(parse(&t).unwrap().verify(&d.public_key()), Err(SealError::BadSignature));
        // Another device's key.
        let other = SigningKeyPair::from_seed(Uuid::from_bytes([6; 16]), &[3; 32]);
        assert_eq!(parse(&s).unwrap().verify(&other.public_key()), Err(SealError::BadSignature));
        // Truncated, or a length that does not match the header.
        assert_eq!(parse(&s[..s.len() - 1]).unwrap_err(), SealError::BadLength);
        assert_eq!(parse(&s[..10]).unwrap_err(), SealError::Truncated);
        let mut t = s.clone();
        t[2] = b'X';
        assert_eq!(parse(&t).unwrap_err(), SealError::BadMagic);
        let mut t = s.clone();
        t[2 + 4] = 9;
        assert_eq!(parse(&t).unwrap_err(), SealError::UnsupportedVersion(9));
    }

    #[test]
    fn wrong_keys_are_refused() {
        let (k, d) = setup();
        let s = seal(Kind::Batch, &k, &d, 7, b"", b"some changes").unwrap();
        let p = parse(&s).unwrap();
        // Other secret, same notebook and epoch: authentication fails.
        let k2 = NotebookKeys::derive(&[9; 32], k.notebook, 1);
        assert_eq!(p.open(&k2, 1 << 20), Err(SealError::Decrypt));
        // Another epoch or notebook.
        assert_eq!(p.open(&NotebookKeys::derive(&[1; 32], k.notebook, 2), 1 << 20), Err(SealError::WrongKeys));
        assert_eq!(p.open(&NotebookKeys::derive(&[1; 32], Uuid::from_bytes([8; 16]), 1), 1 << 20), Err(SealError::WrongKeys));
        // A batch sealed with the snapshot key does not open as a batch: each kind has its key.
        let s = seal(Kind::Snapshot, &k, &d, 7, b"*", b"x").unwrap();
        let mut t = s.clone();
        t[2 + 5] = Kind::Batch as u8;
        assert_eq!(parse(&t).unwrap().open(&k, 1 << 20), Err(SealError::Decrypt));
    }

    #[test]
    fn decompression_is_bounded() {
        let (k, d) = setup();
        let s = seal(Kind::Batch, &k, &d, 1, b"", &vec![0u8; 1 << 20]).unwrap();
        let p = parse(&s).unwrap();
        assert!(p.header.padded_len < 4096, "a megabyte of zeros compresses");
        assert_eq!(p.open(&k, 1000), Err(SealError::TooLarge { limit: 1000 }));
        assert_eq!(p.open(&k, 1 << 20).unwrap().len(), 1 << 20);
    }
}

/// The last batch counter seen from each device of a notebook: a batch whose counter is not above
/// it is a replay (or a reordering the server must never cause) and is refused. The sync engine
/// keeps one per notebook and persists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counters(std::collections::BTreeMap<Uuid, u64>);

/// A batch counter that did not go up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replay {
    pub device: Uuid,
    pub counter: u64,
    pub last: u64,
}

impl std::fmt::Display for Replay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "batch counter {} of device {} is not above the last one seen ({})", self.counter, self.device, self.last)
    }
}

impl std::error::Error for Replay {}

impl Counters {
    /// Accept `counter` from `device` if it is above the last one, and remember it.
    pub fn check(&mut self, device: Uuid, counter: u64) -> Result<(), Replay> {
        let last = self.0.get(&device).copied().unwrap_or(0);
        if counter <= last {
            return Err(Replay { device, counter, last });
        }
        self.0.insert(device, counter);
        Ok(())
    }

    pub fn last(&self, device: &Uuid) -> u64 {
        self.0.get(device).copied().unwrap_or(0)
    }

    /// `device counter` lines, for storing.
    pub fn encode(&self) -> String {
        self.0.iter().map(|(d, c)| format!("{d} {c}\n")).collect()
    }

    pub fn decode(s: &str) -> Counters {
        Counters(s.lines().filter_map(|l| {
            let (d, c) = l.split_once(' ')?;
            Some((d.parse().ok()?, c.parse().ok()?))
        }).collect())
    }
}

#[cfg(test)]
mod counter_tests {
    use super::*;

    #[test]
    fn replayed_counters_are_refused() {
        let mut c = Counters::default();
        let a = Uuid::from_bytes([1; 16]);
        let b = Uuid::from_bytes([2; 16]);
        c.check(a, 1).unwrap();
        c.check(a, 5).unwrap();
        assert_eq!(c.check(a, 5), Err(Replay { device: a, counter: 5, last: 5 }));
        assert_eq!(c.check(a, 3).unwrap_err().last, 5);
        assert_eq!(c.check(a, 0).unwrap_err().counter, 0, "0 is never valid");
        c.check(b, 1).unwrap();
        let again = Counters::decode(&c.encode());
        assert_eq!(again, c);
        assert_eq!(again.last(&a), 5);
    }
}
