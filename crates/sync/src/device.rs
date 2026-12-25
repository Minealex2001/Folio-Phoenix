//! This device's identity for Folio Cloud: an id, an Ed25519 key pair and the batch counter.
//!
//! Behind the [`DeviceKeyStore`] trait: [`SecretKeyStore`] keeps the private key in the system
//! keychain (Windows Credential Manager, macOS Keychain, Secret Service, through `folio-secrets`)
//! and the id and counter in `<data dir>/cloud/device.json`; [`FileKeyStore`] keeps everything in
//! that file (tests only). The counter is written before each use, so it never repeats, even after a
//! crash.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::seal::{DeviceSigner, SigningKeyPair};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::X25519Pair;
use folio_cloud_proto::renew;
use folio_store::fs;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// What a device keeps about itself.
pub struct DeviceRecord {
    pub device: Uuid,
    pub seed: Zeroizing<[u8; 32]>,
    /// The last batch counter used.
    pub counter: u64,
}

/// Where the device record lives.
pub trait DeviceKeyStore: Send + Sync {
    fn load(&self) -> Result<Option<DeviceRecord>>;
    fn save(&self, rec: &DeviceRecord) -> Result<()>;
}

/// The device record in a JSON file, key included (tests only: see the module comment). Written
/// atomically.
pub struct FileKeyStore {
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    format: u32,
    device: Uuid,
    /// Format 1: the key in the file. Format 2: empty, the key is in the keychain.
    #[serde(default)]
    seed: String,
    counter: u64,
}

impl FileKeyStore {
    /// `<data dir>/cloud/device.json`.
    pub fn in_data_dir(data_dir: &Path) -> FileKeyStore {
        FileKeyStore { path: data_dir.join("cloud").join("device.json") }
    }

    pub fn at(path: PathBuf) -> FileKeyStore {
        FileKeyStore { path }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

impl DeviceKeyStore for FileKeyStore {
    fn load(&self) -> Result<Option<DeviceRecord>> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => Zeroizing::new(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", self.path.display())),
        };
        let f: FileFormat = serde_json::from_str(&text).context("the device file does not parse")?;
        if f.format != 1 {
            bail!("device file format {} is not supported here", f.format);
        }
        let seed = Zeroizing::new(unhex32(&f.seed).context("the device key is malformed")?);
        Ok(Some(DeviceRecord { device: f.device, seed, counter: f.counter }))
    }

    fn save(&self, rec: &DeviceRecord) -> Result<()> {
        self.write(&FileFormat { format: 1, device: rec.device, seed: hex(&rec.seed[..]), counter: rec.counter })
    }
}

impl FileKeyStore {
    fn read_any(&self) -> Result<Option<FileFormat>> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => Zeroizing::new(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", self.path.display())),
        };
        Ok(Some(serde_json::from_str(&text).context("the device file does not parse")?))
    }

    fn write(&self, f: &FileFormat) -> Result<()> {
        let dir = self.path.parent().context("device file has no folder")?;
        fs::create_dir_all(dir)?;
        let body = Zeroizing::new(serde_json::to_string(f)?);
        let tmp = dir.join(format!(".device-{}.tmp", Uuid::new_v4().simple()));
        {
            use std::io::Write as _;
            let mut o = fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                o.mode(0o600);
            }
            let mut f = o.open(&tmp)?;
            f.write_all(body.as_bytes())?;
            f.sync_all()?;
        }
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(e).with_context(|| format!("writing {}", self.path.display()));
        }
        Ok(())
    }
}

/// The private key in the keychain (`folio-cloud/device/<id>`), the id and counter in
/// `<data dir>/cloud/device.json` (format 2).
pub struct SecretKeyStore {
    file: FileKeyStore,
    secrets: std::sync::Arc<dyn folio_secrets::SecretStore>,
    /// The key was written to the keychain by this process (counter saves do not touch it again).
    saved_key: Mutex<Option<Uuid>>,
}

impl SecretKeyStore {
    pub fn in_data_dir(data_dir: &Path, secrets: std::sync::Arc<dyn folio_secrets::SecretStore>) -> SecretKeyStore {
        SecretKeyStore { file: FileKeyStore::in_data_dir(data_dir), secrets, saved_key: Mutex::new(None) }
    }
}

impl DeviceKeyStore for SecretKeyStore {
    fn load(&self) -> Result<Option<DeviceRecord>> {
        let Some(f) = self.file.read_any()? else { return Ok(None) };
        if f.format != 2 {
            bail!("device file format {} is not supported here", f.format);
        }
        let key = self.secrets.get(&crate::secrets::device_key(f.device)).map_err(|e| anyhow::anyhow!("keychain: {e}"))?;
        // A browser keeps no keys when the tab closes: it is another device then.
        if cfg!(target_arch = "wasm32") && key.is_none() {
            return Ok(None);
        }
        let Some(key) = key else { bail!("this device's key is missing from the keychain") };
        let seed: [u8; 32] = key.as_slice().try_into().context("the device key is malformed")?;
        *self.saved_key.lock().unwrap_or_else(|e| e.into_inner()) = Some(f.device);
        Ok(Some(DeviceRecord { device: f.device, seed: Zeroizing::new(seed), counter: f.counter }))
    }

    fn save(&self, rec: &DeviceRecord) -> Result<()> {
        let mut saved = self.saved_key.lock().unwrap_or_else(|e| e.into_inner());
        if *saved != Some(rec.device) {
            self.secrets.put(&crate::secrets::device_key(rec.device), &rec.seed[..]).map_err(|e| anyhow::anyhow!("keychain: {e}"))?;
            *saved = Some(rec.device);
        }
        self.file.write(&FileFormat { format: 2, device: rec.device, seed: String::new(), counter: rec.counter })
    }
}

/// This device: signs batches and hands out counters that never repeat.
pub struct Device {
    signer: SigningKeyPair,
    counter: Mutex<u64>,
    store: Box<dyn DeviceKeyStore>,
}

impl Device {
    /// The device kept in `store`, or a new one (new id and key pair) saved there.
    pub fn load_or_create(store: Box<dyn DeviceKeyStore>) -> Result<Device> {
        match store.load()? {
            Some(rec) => Ok(Device::of(rec, store)),
            None => Device::create(store),
        }
    }

    /// A new device (new id and key pair) saved in `store`, over the one that was there.
    pub fn create(store: Box<dyn DeviceKeyStore>) -> Result<Device> {
        let device = Uuid::new_v4();
        let rec = DeviceRecord { device, seed: SigningKeyPair::generate(device).seed(), counter: 0 };
        store.save(&rec)?;
        folio_log::info("sync: device identity created", &[("device", folio_log::text(device.to_string()))]);
        Ok(Device::of(rec, store))
    }

    fn of(rec: DeviceRecord, store: Box<dyn DeviceKeyStore>) -> Device {
        Device { signer: SigningKeyPair::from_seed(rec.device, &rec.seed), counter: Mutex::new(rec.counter), store }
    }

    pub fn id(&self) -> Uuid {
        self.signer.device()
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.signer.public_key()
    }

    pub fn public_key_hex(&self) -> String {
        hex(&self.public_key())
    }

    /// What the account's new key is sealed to for this device (`renew.rs`).
    pub(crate) fn pair(&self) -> X25519Pair {
        renew::device_pair(&self.signer.seed())
    }

    pub fn signer(&self) -> &dyn DeviceSigner {
        &self.signer
    }

    /// The next batch counter, saved before it is returned.
    pub fn next_counter(&self) -> Result<u64> {
        let mut c = self.counter.lock().unwrap_or_else(|e| e.into_inner());
        let next = *c + 1;
        self.store.save(&DeviceRecord { device: self.id(), seed: self.signer.seed(), counter: next })?;
        *c = next;
        Ok(next)
    }

    /// The server saw counters up to `last` from this device (a restored device file): continue above.
    pub fn skip_past(&self, last: u64) -> Result<()> {
        let mut c = self.counter.lock().unwrap_or_else(|e| e.into_inner());
        if last > *c {
            self.store.save(&DeviceRecord { device: self.id(), seed: self.signer.seed(), counter: last })?;
            *c = last;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_file_keeps_identity_and_counter() {
        let dir = tempfile::tempdir().unwrap();
        let d = Device::load_or_create(Box::new(FileKeyStore::in_data_dir(dir.path()))).unwrap();
        let (id, pk) = (d.id(), d.public_key());
        assert_eq!(d.next_counter().unwrap(), 1);
        assert_eq!(d.next_counter().unwrap(), 2);
        drop(d);
        let d = Device::load_or_create(Box::new(FileKeyStore::in_data_dir(dir.path()))).unwrap();
        assert_eq!((d.id(), d.public_key()), (id, pk));
        assert_eq!(d.next_counter().unwrap(), 3, "a counter is never handed out twice");
        d.skip_past(10).unwrap();
        assert_eq!(d.next_counter().unwrap(), 11);
        d.skip_past(5).unwrap();
        assert_eq!(d.next_counter().unwrap(), 12);
    }

    #[test]
    fn keychain_store_keeps_the_key_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let secrets: std::sync::Arc<dyn folio_secrets::SecretStore> = std::sync::Arc::new(folio_secrets::MemoryStore::new());
        let d = Device::load_or_create(Box::new(SecretKeyStore::in_data_dir(dir.path(), secrets.clone()))).unwrap();
        let (id, pk) = (d.id(), d.public_key());
        assert_eq!(d.next_counter().unwrap(), 1);
        drop(d);
        let file = std::fs::read_to_string(dir.path().join("cloud").join("device.json")).unwrap();
        assert!(file.contains("\"seed\":\"\""), "no key in the file");
        let d = Device::load_or_create(Box::new(SecretKeyStore::in_data_dir(dir.path(), secrets.clone()))).unwrap();
        assert_eq!((d.id(), d.public_key()), (id, pk));
        assert_eq!(d.next_counter().unwrap(), 2);
        // Without the keychain entry the device does not load (it never silently makes a new key).
        secrets.delete(&crate::secrets::device_key(id)).unwrap();
        assert!(Device::load_or_create(Box::new(SecretKeyStore::in_data_dir(dir.path(), secrets))).is_err());
    }
}
