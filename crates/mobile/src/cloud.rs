//! Ajustes › Folio Cloud: what the account takes, its devices, its password and key, and helping another device in.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{CleanWhat, LinkRequest};
use folio_i18n::tr;
use folio_store::backup;
use folio_sync::Account;
use folio_sync::mailbox;
use folio_sync::link::{LinkGuest, LinkHost};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::carry::Carrying;
use crate::{Folio, Inner, Problem, Result, lock};

/// A file that is there if locked notebooks go on synchronising on this phone.
const LOCKED_SYNC: &str = "sync-locked";

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CloudHome {
    pub email: String,
    /// How the others see it; `None`: this server keeps no names.
    pub name: Option<String>,
    pub used: String,
    pub quota: String,
    /// Of 1.
    pub part: f32,
    /// When the recovery key was made; `None`: there is none.
    pub key_ms: Option<i64>,
    pub devices: Vec<CloudDevice>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CloudDevice {
    pub id: String,
    pub name: String,
    pub seen_ms: Option<i64>,
    pub this_one: bool,
}

/// What one notebook of the account takes, each thing already in words; `None`: nothing.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CloudTakes {
    pub id: String,
    pub name: String,
    pub total: String,
    /// Of all that is taken.
    pub part: f32,
    pub pages: Option<String>,
    pub files: Option<String>,
    /// What no page uses any more.
    pub unused: Option<String>,
    pub audio: Option<String>,
    pub history: Option<String>,
    pub copies: Option<String>,
    /// It is the open one: its recordings can be taken off the cloud.
    pub open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CloudClean {
    Unused,
    /// The recordings, which stop going up too.
    Audio,
    History,
}

/// What «Descargar mis datos» left, and what is not in it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CloudTaken {
    pub file: String,
    pub missing: Vec<String>,
}

impl crate::notebook::Notebook {
    /// The recordings stay in the devices that have them.
    fn no_audio_up(&self) -> Result<()> {
        self.write(|s| {
            let mut p = crate::more::prefs(s)?;
            p.insert(folio_store::KEY_MEETING_AUDIO.into(), false.into());
            crate::more::set_prefs(s, &p)
        })
    }
}

fn size(b: u64) -> String {
    folio_store::backup_prefs::size_label(b)
}

impl Inner {
    fn mine(&self) -> Result<Arc<Account>> {
        self.account().ok_or_else(Problem::again)
    }

    pub(crate) fn locked_sync(&self) -> bool {
        self.data.join(LOCKED_SYNC).exists()
    }

    /// The mailboxes of the notebooks here go: with the account, or because it is not wanted.
    pub(crate) fn discard_boxes(&self) {
        for (_, n) in self.here() {
            if let Err(e) = mailbox::discard(&n.dir) {
                folio_log::warn("phone: could not throw away a mailbox", &[("error", folio_log::err(&e))]);
            }
        }
    }

    /// The password first: what is asked next is only for whoever knows it.
    fn proven(&self, password: String) -> Result<Arc<Account>> {
        let (a, password) = (self.mine()?, Zeroizing::new(password));
        self.rt.block_on(a.confirm_password(password.as_bytes()))?;
        Ok(a)
    }
}

#[uniffi::export]
impl Folio {
    /// The account as the server has it. Slow, as all that is here.
    pub fn cloud_home(&self) -> Result<CloudHome> {
        let me = &self.0;
        let a = me.mine()?;
        let (i, devices) = me.rt.block_on(async { tokio::try_join!(a.info(), a.devices()) })?;
        // Another device may have changed it.
        if let Some(s) = lock(&me.signed).as_mut().filter(|s| s.email != i.email) {
            s.email = i.email.clone();
            let _ = a.remember_email(&i.email);
        }
        Ok(CloudHome {
            email: i.email,
            name: i.name,
            used: size(i.used_bytes),
            quota: size(i.quota_bytes),
            part: (i.used_bytes as f64 / i.quota_bytes.max(1) as f64).min(1.) as f32,
            key_ms: i.recovery_ms,
            devices: devices.into_iter().map(|d| CloudDevice { id: d.id.to_string(), name: d.label, seen_ms: d.last_seen_ms, this_one: d.this_device }).collect(),
        })
    }

    pub fn set_cloud_name(&self, name: String) -> Result<()> {
        let a = self.0.mine()?;
        Ok(self.0.rt.block_on(a.set_name(name.trim()))?)
    }

    /// What takes the space, the biggest first.
    pub fn cloud_space(&self) -> Result<Vec<CloudTakes>> {
        let me = &self.0;
        let a = me.mine()?;
        let (r, all) = me.rt.block_on(async { tokio::try_join!(a.space(), a.notebooks()) })?;
        let open = lock(&me.open).as_ref().and_then(|n| n.cloud());
        let total = |n: &folio_cloud_proto::api::NotebookSpace| n.pages + n.files + n.audio + n.history + n.backups;
        let some = |b: u64| (b > 0).then(|| size(b));
        let mut of = r.notebooks;
        of.sort_by_key(|n| std::cmp::Reverse(total(n)));
        Ok(of
            .into_iter()
            .filter(|n| total(n) > 0)
            .map(|n| CloudTakes {
                name: all.iter().find(|c| c.id == n.id).and_then(|c| c.name.clone()).unwrap_or_else(|| tr!("data-notebooks-synced-name")),
                total: size(total(&n)),
                part: (total(&n) as f64 / r.used_bytes.max(1) as f64).min(1.) as f32,
                pages: some(n.pages),
                files: some(n.files),
                unused: some(n.unused),
                audio: some(n.audio),
                history: some(n.history),
                copies: some(n.backups),
                open: open == Some(n.id),
                id: n.id.to_string(),
            })
            .collect())
    }

    /// Make room in the cloud. What the devices have stays. What was made free.
    pub fn cloud_clean(&self, notebook: String, what: CloudClean) -> Result<String> {
        let me = &self.0;
        let a = me.mine()?;
        let id: Uuid = notebook.parse().context("not a notebook")?;
        if what == CloudClean::Audio {
            // Or it would go up again.
            let n = lock(&me.open).clone().filter(|n| n.cloud() == Some(id)).context("the notebook is not open")?;
            n.no_audio_up()?;
        }
        let what = match what { CloudClean::Unused => CleanWhat::Unused, CloudClean::Audio => CleanWhat::Audio, CloudClean::History => CleanWhat::History };
        Ok(size(me.rt.block_on(a.clean(id, what))?))
    }

    pub fn cloud_change_password(&self, old: String, new: String) -> Result<()> {
        let new = Zeroizing::new(new);
        let a = self.0.proven(old)?;
        Ok(self.0.rt.block_on(a.reset_password(new.as_bytes()))?)
    }

    /// Another recovery key: the one before stops working. To be shown once.
    pub fn cloud_new_key(&self, password: String) -> Result<String> {
        let a = self.0.proven(password)?;
        Ok((*self.0.rt.block_on(a.new_recovery_key())?.to_text()).clone())
    }

    /// Mail a code to the address the account will have.
    pub fn cloud_new_email(&self, password: String, email: String) -> Result<()> {
        let a = self.0.proven(password)?;
        Ok(self.0.rt.block_on(a.change_email_start(&email))?)
    }

    pub fn cloud_new_email_code(&self, email: String, code: String) -> Result<()> {
        let a = self.0.mine()?;
        self.0.rt.block_on(a.change_email_finish(&email, code.trim()))?;
        if let Some(s) = lock(&self.0.signed).as_mut() {
            s.email = email;
        }
        Ok(())
    }

    /// It stops syncing, and the account's key becomes another.
    pub fn cloud_remove_device(&self, id: String, password: String) -> Result<()> {
        let a = self.0.proven(password)?;
        Ok(self.0.rt.block_on(a.remove_device(id.parse().context("not a device")?))?)
    }

    /// What the server knows of the account and a backup of each notebook of this phone, in one file inside `scratch`.
    pub fn cloud_take(&self, scratch: String, job: Arc<Carrying>) -> Result<CloudTaken> {
        let me = &self.0;
        let a = me.mine()?;
        let (json, all) = me.rt.block_on(async { tokio::try_join!(a.export(), a.notebooks()) })?;
        let here = me.here();
        let now = folio_log::now_ms();
        let day = crate::copies::stamp(now);
        let dir = PathBuf::from(scratch).join(tr!("cloud-yours-export-folder", date = day.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(anyhow::Error::from)?;
        let made = pack(&dir, &json, &all, &here, now, &day, &job);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(made?)
    }

    /// Go on with it now.
    pub fn sync_now(&self) {
        if let Some(s) = lock(&self.0.signed).as_ref() {
            s.engine.set_online(true);
            s.engine.nudge();
        }
    }

    /// Whether the notebooks with a password go on synchronising while they are locked.
    pub fn cloud_locked_sync(&self) -> bool {
        self.0.locked_sync()
    }

    pub fn set_cloud_locked_sync(&self, on: bool) -> Result<()> {
        let f = self.0.data.join(LOCKED_SYNC);
        if on {
            std::fs::write(&f, b"").map_err(anyhow::Error::from)?;
        } else {
            if f.exists() {
                std::fs::remove_file(&f).map_err(anyhow::Error::from)?;
            }
            self.0.discard_boxes();
        }
        folio_log::info("phone: syncing locked notebooks", &[("on", on.into())]);
        Ok(())
    }

    /// The app is out of sight (`on`), and Android may end it at any time: the open notebook, if it has a password, goes on
    /// as if it were locked. Back in sight, as always.
    pub fn out_of_sight(&self, on: bool) {
        let me = &self.0;
        let Some(n) = lock(&me.open).clone() else { return };
        if !on {
            return n.sync();
        }
        let Some((a, e)) = lock(&me.signed).as_ref().map(|s| (s.account.clone(), s.engine.clone())) else { return };
        if n.key().is_none() || n.cloud().is_none() || n.is_out() || !me.locked_sync() {
            return;
        }
        me.rt.block_on(async {
            n.let_go(&e).await;
            n.box_up(&a, &e).await;
        });
        self.deliver_locked();
    }

    /// Send what the locked notebooks left, and take in, sealed, what there is for them. How many are not all up.
    pub fn deliver_locked(&self) -> u32 {
        let me = &self.0;
        let Some((a, e)) = lock(&me.signed).as_ref().map(|s| (s.account.clone(), s.engine.clone())) else { return 0 };
        if !me.locked_sync() {
            return 0;
        }
        let open = lock(&me.open).as_ref().filter(|n| n.syncing()).map(|n| n.info().id.clone());
        let mut left = 0;
        for (link, n) in me.here() {
            let Some(id) = link.filter(|_| Some(&n.id) != open.as_ref() && mailbox::exists(&n.dir)) else { continue };
            match me.rt.block_on(a.box_round(&e, id, &n.dir)) {
                Ok(s) => left += s.is_some_and(|s| s.to_send > 0) as u32,
                Err(e) => {
                    folio_log::info("phone: a mailbox waits for another time", &[("why", folio_log::err(&e))]);
                    left += 1;
                }
            }
        }
        left
    }

    /// The devices that ask for the keys now.
    pub fn cloud_asking(&self) -> Vec<CloudGuest> {
        let Ok(a) = self.0.mine() else { return Vec::new() };
        let all = self.0.rt.block_on(a.pending_links()).unwrap_or_default();
        all.into_iter().map(CloudGuest::from).collect()
    }

    /// Make a code for the device `link` asks for: it is written there. Then [`CloudHelp::await_device`].
    pub fn cloud_help(&self, link: String) -> Result<Arc<CloudHelp>> {
        let me = &self.0;
        let a = me.mine()?;
        let host = me.rt.block_on(async {
            let r = a.pending_links().await?.into_iter().find(|r| r.link.to_string() == link).ok_or(folio_sync::AccountError::LinkExpired)?;
            a.show_link_code(&r).await
        })?;
        let (stop, stopped) = oneshot::channel();
        Ok(Arc::new(CloudHelp { folio: me.clone(), code: host.code().to_string(), seconds: host.expires_in().as_secs() as u32, host: Mutex::new(Some((host, stopped))), stop: Mutex::new(Some(stop)) }))
    }

    pub fn cloud_refuse(&self, link: String) -> Result<()> {
        let a = self.0.mine()?;
        Ok(self.0.rt.block_on(a.refuse_link(link.parse().context("not a link")?))?)
    }
}

fn pack(dir: &Path, json: &[u8], all: &[folio_sync::CloudNotebook], here: &[(Option<Uuid>, folio_store::notebooks::NotebookInfo)], now: i64, day: &str, job: &Carrying) -> anyhow::Result<CloudTaken> {
    // The server knows the notebooks by their id.
    let mut v: serde_json::Value = serde_json::from_slice(json)?;
    for n in v["notebooks"].as_array_mut().into_iter().flatten() {
        let id = n["id"].as_str().and_then(|s| s.parse::<Uuid>().ok());
        if let Some(name) = all.iter().find(|c| Some(c.id) == id).and_then(|c| c.name.as_ref()) {
            n["name"] = name.as_str().into();
        }
    }
    let mut files = vec![dir.join(tr!("cloud-yours-export-file"))];
    std::fs::write(&files[0], serde_json::to_vec_pretty(&v)?)?;
    let mut missing = Vec::new();
    for n in all.iter().filter(|n| n.owned) {
        let name = n.name.clone().unwrap_or_else(|| tr!("data-notebooks-synced-name"));
        let Some((_, i)) = here.iter().find(|(l, _)| *l == Some(n.id)) else {
            missing.push(name);
            continue;
        };
        // One with a password is copied as it is, without opening it.
        let src = backup::BackupSource { db: &i.db, dek: None, notebook_id: &i.id, notebook_name: &i.name, app_version: env!("CARGO_PKG_VERSION") };
        match backup::create_backup(&src, dir, now, day, &|_, a, b| job.told(a, b), &job.stop) {
            Ok(b) => files.push(b.path),
            Err(e) => {
                folio_log::warn("phone: a notebook was not taken out", &[("error", folio_log::err(&e))]);
                missing.push(name);
            }
        }
    }
    let to = dir.with_extension("zip");
    // Backups are compressed already.
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let mut z = zip::ZipWriter::new(std::fs::File::create(&to)?);
    for f in &files {
        z.start_file(f.file_name().context("a file without a name")?.to_string_lossy(), how)?;
        std::io::copy(&mut std::fs::File::open(f)?, &mut z)?;
    }
    z.finish()?;
    Ok(CloudTaken { file: to.to_string_lossy().into_owned(), missing })
}

/// A device of the account that asks for its keys.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CloudGuest {
    pub link: String,
    pub name: String,
}

impl From<LinkRequest> for CloudGuest {
    fn from(r: LinkRequest) -> Self {
        CloudGuest { link: r.link.to_string(), name: r.label }
    }
}

/// A code shown to let another device in.
#[derive(uniffi::Object)]
pub struct CloudHelp {
    folio: Arc<Inner>,
    code: String,
    seconds: u32,
    host: Mutex<Option<(LinkHost, oneshot::Receiver<()>)>>,
    stop: Mutex<Option<oneshot::Sender<()>>>,
}

#[uniffi::export]
impl CloudHelp {
    pub fn code(&self) -> String {
        self.code.clone()
    }

    /// How long it is good for.
    pub fn seconds(&self) -> u32 {
        self.seconds
    }

    /// Until the other device is in, or why it is not. `false`: it was cancelled here.
    pub fn await_device(&self) -> Result<bool> {
        let Some((mut host, mut stopped)) = lock(&self.host).take() else { return Ok(false) };
        let r = self.folio.rt.block_on(async {
            tokio::select! {
                r = host.wait() => r.map(|_| true),
                _ = &mut stopped => {
                    let _ = host.cancel().await;
                    Ok(false)
                }
            }
        });
        Ok(r?)
    }

    pub fn cancel(&self) {
        if let Some(s) = lock(&self.stop).take() {
            let _ = s.send(());
        }
    }
}

/// This phone, asking another device of the account to let it in.
#[derive(uniffi::Object)]
pub struct CloudAsk {
    folio: Arc<Inner>,
    guest: Mutex<Option<LinkGuest>>,
}

#[uniffi::export]
impl CloudAsk {
    /// Until the other device shows a code.
    pub fn await_code(&self) -> Result<()> {
        let mut g = lock(&self.guest);
        let g = g.as_mut().ok_or_else(Problem::again)?;
        Ok(self.folio.rt.block_on(g.wait_code())?)
    }

    /// The code of the other device: the account is open here.
    pub fn enter(&self, code: String) -> Result<()> {
        let a = {
            let mut g = lock(&self.guest);
            self.folio.rt.block_on(g.as_mut().ok_or_else(Problem::again)?.enter(&code))?
        };
        self.folio.start(a);
        Ok(())
    }
}

#[uniffi::export]
impl Folio {
    /// Instead of [`Folio::unlock`]: ask the other devices of the account.
    pub fn ask_devices(&self) -> Result<Arc<CloudAsk>> {
        let me = &self.0;
        let s = match &*lock(&me.going) {
            crate::Going::Ready(s) => s.clone(),
            _ => return Err(Problem::again()),
        };
        let g = me.rt.block_on(s.start_link())?;
        Ok(Arc::new(CloudAsk { folio: me.clone(), guest: Mutex::new(Some(g)) }))
    }
}
