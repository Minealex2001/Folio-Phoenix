//! A newer Folio for the phone, while it is not in a store: the signed list of the releases (`folio-update`, the one of a
//! computer) says there is one, and the APK is only given once its size and SHA-256 are those the list says. Android
//! installs it, asking the person, and only over an app signed with the same key. docs/ACTUALIZACIONES.md, «Android».
//!
//! Apart from [`crate::Folio`]: a download takes minutes and holds nothing else up.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use folio_i18n::tr;
use folio_update::channel::identity_of;
use folio_update::updater::INDEX_BASE_URL;
use folio_update::{Decision, Edition, InstallKind, TrustedKeys, UpdateError, Updater, Version};

use crate::Problem;

type Result<T> = std::result::Result<T, Problem>;

impl From<UpdateError> for Problem {
    fn from(e: UpdateError) -> Problem {
        let text = e.to_string();
        match e {
            UpdateError::Network(_) => Problem::Offline { text },
            _ => Problem::Other { text },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NewVersion {
    pub version: String,
    /// What it brings, one thing in each line.
    pub notes: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Checked {
    pub offer: Option<NewVersion>,
    /// Why there is none, for whoever asked.
    pub said: String,
}

/// How a download goes, told from its thread.
#[uniffi::export(with_foreign)]
pub trait Fetching: Send + Sync {
    /// `false`: leave it there. The next time it goes on from where it was.
    fn at(&self, done: u64, total: u64) -> bool;
}

#[derive(uniffi::Object)]
pub struct Updates(Updater);

/// A version made by hand (`0.1.0-nightly`, with no date) is nobody's to update.
fn edition(version: &str, nightly: bool) -> Edition {
    match nightly {
        false => Edition::Main,
        true if version.contains("-nightly.") => Edition::Nightly,
        true => Edition::Dev,
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[uniffi::export]
impl Updates {
    /// `data`: the folder of the app. `version`: that of the app installed.
    #[uniffi::constructor]
    pub fn new(data: String, version: String, nightly: bool) -> Arc<Updates> {
        let installed = Version::parse(&version).unwrap_or_else(folio_update::current_version);
        let u = Updater::with(
            Path::new(&data),
            identity_of(edition(&version, nightly)),
            installed,
            TrustedKeys::release().ok(),
            folio_update::download::Fetcher::github(),
            INDEX_BASE_URL.into(),
            folio_update::index::current_platform(),
            // Android does it.
            InstallKind::Unsupported(String::new()),
        );
        u.forget_installed();
        Arc::new(Updates(u))
    }

    /// Whether it is time to look without being asked.
    pub fn due(&self) -> bool {
        self.0.auto_check_due(now_ms())
    }

    pub fn check(&self) -> Result<Checked> {
        let channel = self.0.channel().label();
        let none = |said| Checked { offer: None, said };
        Ok(match self.0.check(now_ms())? {
            Decision::Available(o) => Checked { offer: Some(NewVersion { version: o.version.to_string(), notes: o.index.notes, bytes: o.asset.size }), said: String::new() },
            Decision::UpToDate => none(tr!("data-update-up-to-date", channel = channel)),
            Decision::NothingPublished => none(tr!("data-update-nothing-published", channel = channel)),
            Decision::WaitForChannel { installed, channel_latest } => none(tr!("data-update-wait", installed = installed.to_string(), channel = channel, latest = channel_latest.to_string())),
            Decision::NoAssetForPlatform { version } => none(tr!("mobile-update-no-asset", version = version.to_string())),
        })
    }

    /// Brings the newest one there is now, and gives the path of its APK. `None`: it was stopped, or there is none any more.
    pub fn fetch(&self, on: Arc<dyn Fetching>) -> Result<Option<String>> {
        // Asked again: a nightly takes the place of the one before, whose file is no longer there.
        let Decision::Available(offer) = self.0.check(now_ms())? else { return Ok(None) };
        let stop = AtomicBool::new(false);
        let told = |done, total| {
            if !on.at(done, total) {
                stop.store(true, Ordering::Relaxed);
            }
        };
        match self.0.download(&offer, &told, &stop) {
            Ok(f) => Ok(Some(f.path.to_string_lossy().into_owned())),
            Err(UpdateError::Cancelled) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;
    use std::sync::Mutex;

    use folio_update::download::Fetcher;
    use folio_update::index::{Asset, INDEX_FORMAT, INDEX_FORMAT_VERSION, sign};
    use folio_update::{Channel, ReleaseIndex, SecretKey};

    use super::*;

    /// Serves the signed list and the APK, whole.
    fn serve(index: impl FnOnce(&str) -> Vec<u8>, apk: Vec<u8>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let index = index(&base);
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines().map(|l| l.unwrap());
                let asked = lines.next().unwrap_or_default();
                lines.take_while(|l| !l.is_empty()).for_each(drop);
                let (status, body) = if asked.contains("folio-update-nightly.json") { ("200 OK", &index[..]) } else if asked.contains(".apk") { ("200 OK", &apk[..]) } else { ("404 Not Found", &[][..]) };
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(body);
            }
        });
        base
    }

    struct Told(Mutex<Vec<u64>>, bool);
    impl Fetching for Told {
        fn at(&self, done: u64, _: u64) -> bool {
            self.0.lock().unwrap().push(done);
            self.1
        }
    }

    fn open(dir: &Path, base: &str, key: &SecretKey, version: &str) -> Updates {
        let keys = TrustedKeys::new(vec![key.public()]);
        let u = Updater::with(dir, identity_of(Edition::Nightly), Version::parse(version).unwrap(), Some(keys), Fetcher::for_tests(&["127.0.0.1"]), base.into(), "android-aarch64".into(), InstallKind::Unsupported(String::new()));
        u.forget_installed();
        Updates(u)
    }

    #[test]
    fn a_new_version_is_told_brought_and_forgotten_once_installed() {
        const OLD: &str = "0.1.0-nightly.202612250400";
        const NEW: &str = "0.1.0-nightly.202612260400";
        let dir = tempfile::tempdir().unwrap();
        let key = SecretKey::generate();
        let apk = vec![7u8; 600_000];
        let file = dir.path().join("a.apk");
        std::fs::write(&file, &apk).unwrap();
        let (sha256, size) = folio_update::download::hash_file(&file).unwrap();
        let base = serve(
            |base| {
                let asset = Asset { url: format!("{base}/Folio-android-arm64.apk"), size, sha256 };
                let index = ReleaseIndex {
                    format: INDEX_FORMAT.into(),
                    format_version: INDEX_FORMAT_VERSION,
                    channel: Channel::Nightly,
                    version: NEW.into(),
                    date: "2026-12-26T04:00:00Z".into(),
                    published_ms: 1,
                    notes: "- Algo".into(),
                    notebook_format: 1,
                    assets: [("android-aarch64".to_string(), asset)].into(),
                };
                sign(&index.to_json(), &key).unwrap()
            },
            apk.clone(),
        );

        let u = open(dir.path(), &base, &key, OLD);
        assert!(u.due());
        assert_eq!(u.check().unwrap().offer, Some(NewVersion { version: NEW.into(), notes: "- Algo".into(), bytes: size }));
        assert!(!u.due());

        // Stopped, and then whole.
        assert_eq!(u.fetch(Arc::new(Told(Mutex::default(), false))).unwrap(), None);
        let told = Arc::new(Told(Mutex::default(), true));
        let path = u.fetch(told.clone()).unwrap().unwrap();
        assert!(path.ends_with(".apk"));
        assert_eq!(std::fs::read(&path).unwrap(), apk);
        assert_eq!(told.0.lock().unwrap().last(), Some(&size));

        // Opened again before installing it, the file waits; with the new one installed, it goes.
        drop(u);
        open(dir.path(), &base, &key, OLD);
        assert!(Path::new(&path).exists());
        let u = open(dir.path(), &base, &key, NEW);
        assert!(!Path::new(&path).exists());
        let c = u.check().unwrap();
        assert!(c.offer.is_none() && !c.said.is_empty());

        // Signed by somebody else: nothing.
        assert!(open(tempfile::tempdir().unwrap().path(), &base, &SecretKey::generate(), OLD).check().is_err());
    }

    #[test]
    fn one_made_by_hand_does_not_look() {
        assert_eq!(edition("0.1.0-nightly", true), Edition::Dev);
        assert_eq!(edition("0.1.0-nightly.202612260400", true), Edition::Nightly);
        assert_eq!(edition("0.1.0", false), Edition::Main);
        let dir = tempfile::tempdir().unwrap();
        let u = Updates::new(dir.path().to_string_lossy().into_owned(), "0.1.0-nightly".into(), true);
        assert!(!u.due() && u.check().is_err());
    }
}
