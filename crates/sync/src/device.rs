//! This device's identity for Folio Cloud: an id, an Ed25519 key pair and the batch counter.
//!
//! **C2 keeps them in a file** (`<data dir>/cloud/device.json`, [`FileKeyStore`]) behind the
//! [`DeviceKeyStore`] trait; C3 moves the private key to the system keychain (Windows Credential
//! Manager, macOS Keychain, Secret Service) behind the same trait. The counter is written before
//! each use, so it never repeats, even after a crash.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::seal::{DeviceSigner, SigningKeyPair};
use folio_cloud_proto::Uuid;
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

/// The device record in a JSON file (C2 only: see the module comment). Written atomically.
pub struct FileKeyStore {
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    format: u32,
    device: Uuid,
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
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => Zeroizing::new(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", self.path.display())),
        };
        let f: FileFormat = serde_json::from_str(&text).context("the device file does not parse")?;
        if f.format != 1 {
            bail!("device file format {} is not supported", f.format);
        }
        let seed = Zeroizing::new(unhex32(&f.seed).context("the device key is malformed")?);
        Ok(Some(DeviceRecord { device: f.device, seed, counter: f.counter }))
    }

    fn save(&self, rec: &DeviceRecord) -> Result<()> {
        let dir = self.path.parent().context("device file has no folder")?;
        std::fs::create_dir_all(dir)?;
        let body = Zeroizing::new(serde_json::to_string(&FileFormat { format: 1, device: rec.device, seed: hex(&rec.seed[..]), counter: rec.counter })?);
        let tmp = dir.join(format!(".device-{}.tmp", Uuid::new_v4().simple()));
        {
            use std::io::Write as _;
            let mut o = std::fs::OpenOptions::new();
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
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| format!("writing {}", self.path.display()));
        }
        Ok(())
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
        let rec = match store.load()? {
            Some(r) => r,
            None => {
                let device = Uuid::new_v4();
                let kp = SigningKeyPair::generate(device);
                let rec = DeviceRecord { device, seed: kp.seed(), counter: 0 };
                store.save(&rec)?;
                folio_log::info("sync: device identity created", &[("device", folio_log::text(device.to_string()))]);
                rec
            }
        };
        Ok(Device { signer: SigningKeyPair::from_seed(rec.device, &rec.seed), counter: Mutex::new(rec.counter), store })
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
}
