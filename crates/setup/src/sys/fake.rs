//! A pretend Windows inside one folder (`FOLIO_SETUP_FAKE=<root>`), to try the installer and test it anywhere:
//!
//! - known folders: `<root>/LocalAppData`, `<root>/Roaming/Microsoft/Windows/Start Menu/Programs`, `<root>/Desktop`,
//!   `<root>/Temp`;
//! - the registry (HKCU): `<root>/registry.json`, `{ "<key, lower case>": { "<value>": "text" | number } }`;
//! - shortcuts: text files with `target=…`, `icon=…`, `description=…`;
//! - running programs: `<root>/running.txt`, one `<pid> <executable>` per line. `folio.exe --quit-running` empties
//!   the lines of its folder, or exits with 3 when `<root>/folio-busy` exists (Folio recording);
//! - Inno Setup's `unins000.exe` removes its folder, its key and its Start menu group, like the real one;
//! - programs started: `<root>/launched.txt`; files to delete after exit: `<root>/delete-after-exit.txt`;
//! - free space: `<root>/free-bytes` or `FOLIO_SETUP_FAKE_FREE=<bytes>` (212 GB otherwise); «Reducir movimiento»: `FOLIO_SETUP_FAKE_REDUCE=1`.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result};

use super::{Exit, RegValues, Shortcut, System};

pub struct Fake {
    root: PathBuf,
    lock: Mutex<()>,
}

impl Fake {
    pub fn new(root: PathBuf) -> Fake {
        for d in [
            "LocalAppData",
            "Desktop",
            "Temp",
            "Roaming/Microsoft/Windows/Start Menu/Programs",
        ] {
            let _ = std::fs::create_dir_all(root.join(d));
        }
        Fake {
            root,
            lock: Mutex::new(()),
        }
    }

    fn reg_file(&self) -> PathBuf {
        self.root.join("registry.json")
    }

    fn load(&self) -> std::collections::BTreeMap<String, RegValues> {
        std::fs::read(self.reg_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, map: &std::collections::BTreeMap<String, RegValues>) -> Result<()> {
        std::fs::write(self.reg_file(), serde_json::to_vec_pretty(map)?)?;
        Ok(())
    }

    fn append(&self, file: &str, line: &str) {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join(file))
        {
            let _ = writeln!(f, "{line}");
        }
    }

    fn running(&self) -> Vec<(u32, PathBuf)> {
        std::fs::read_to_string(self.root.join("running.txt"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (pid, exe) = l.trim().split_once(' ')?;
                Some((pid.parse().ok()?, PathBuf::from(exe.trim())))
            })
            .collect()
    }

    fn set_running(&self, list: &[(u32, PathBuf)]) {
        let text: String = list
            .iter()
            .map(|(p, e)| format!("{p} {}\n", e.display()))
            .collect();
        let _ = std::fs::write(self.root.join("running.txt"), text);
    }

    /// What Inno Setup's uninstaller does: its files, its folder if empty, its key, its Start menu group.
    fn inno_uninstall(&self, exe: &Path) -> Result<()> {
        let dir = exe.parent().context("unins000.exe has no folder")?;
        let map = self.load();
        let key = map
            .iter()
            .find(|(_, v)| {
                v.get("InstallLocation")
                    .and_then(|x| x.as_str())
                    .is_some_and(|l| Path::new(l.trim_end_matches(['\\', '/'])) == dir)
            })
            .map(|(k, _)| k.clone());
        if let Some(k) = &key {
            let title = map[k]
                .get("DisplayName")
                .and_then(|v| v.as_str())
                .unwrap_or("Folio")
                .to_string();
            let group = self.start_menu_programs()?.join(&title);
            let _ = std::fs::remove_dir_all(group);
            let _ = std::fs::remove_file(self.desktop()?.join(format!("{title}.lnk")));
            self.reg_delete_tree(k)?;
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}

fn key_id(key: &str) -> String {
    key.trim_matches('\\').to_ascii_lowercase()
}

impl System for Fake {
    fn local_app_data(&self) -> Result<PathBuf> {
        Ok(self.root.join("LocalAppData"))
    }
    fn start_menu_programs(&self) -> Result<PathBuf> {
        Ok(self
            .root
            .join("Roaming/Microsoft/Windows/Start Menu/Programs"))
    }
    fn desktop(&self) -> Result<PathBuf> {
        Ok(self.root.join("Desktop"))
    }
    fn temp_dir(&self) -> PathBuf {
        self.root.join("Temp")
    }
    fn free_space(&self, _: &Path) -> Option<u64> {
        let set = std::fs::read_to_string(self.root.join("free-bytes"))
            .ok()
            .or_else(|| std::env::var("FOLIO_SETUP_FAKE_FREE").ok());
        Some(
            set.and_then(|v| v.trim().parse().ok())
                .unwrap_or(212 * 1024 * 1024 * 1024),
        )
    }
    fn drive_name(&self, _: &Path) -> String {
        "C:".into()
    }

    fn reg_read(&self, key: &str) -> Option<RegValues> {
        let _g = self.lock.lock();
        self.load().remove(&key_id(key))
    }
    fn reg_write(&self, key: &str, values: &RegValues) -> Result<()> {
        let _g = self.lock.lock();
        let mut map = self.load();
        let e = map.entry(key_id(key)).or_default();
        for (k, v) in values {
            e.insert(k.clone(), v.clone());
        }
        self.save(&map)
    }
    fn reg_delete_tree(&self, key: &str) -> Result<()> {
        let _g = self.lock.lock();
        let mut map = self.load();
        let id = key_id(key);
        map.retain(|k, _| k != &id && !k.starts_with(&format!("{id}\\")));
        self.save(&map)
    }
    fn reg_delete_value(&self, key: &str, name: &str) -> Result<()> {
        let _g = self.lock.lock();
        let mut map = self.load();
        if let Some(v) = map.get_mut(&key_id(key)) {
            v.remove(name);
        }
        self.save(&map)
    }
    fn reg_delete_if_empty(&self, key: &str) -> Result<()> {
        let _g = self.lock.lock();
        let mut map = self.load();
        let id = key_id(key);
        let has_sub = map.keys().any(|k| k.starts_with(&format!("{id}\\")));
        if !has_sub && map.get(&id).is_some_and(|v| v.is_empty()) {
            map.remove(&id);
        }
        self.save(&map)
    }

    fn create_shortcut(&self, lnk: &Path, s: &Shortcut) -> Result<()> {
        if let Some(p) = lnk.parent() {
            std::fs::create_dir_all(p)?;
        }
        let text = format!(
            "target={}\nworking_dir={}\nicon={},0\ndescription={}\napp_id={}\n",
            s.target.display(),
            s.working_dir.display(),
            s.icon.display(),
            s.description,
            s.app_id.as_deref().unwrap_or("")
        );
        std::fs::write(lnk, text).with_context(|| format!("write {}", lnk.display()))?;
        Ok(())
    }

    fn processes_in(&self, dir: &Path) -> Vec<u32> {
        self.running()
            .into_iter()
            .filter(|(_, e)| e.starts_with(dir))
            .map(|(p, _)| p)
            .collect()
    }

    fn run_wait(&self, exe: &Path, args: &[&str], _timeout: Duration) -> Result<Exit> {
        self.append("ran.txt", &format!("{} {}", exe.display(), args.join(" ")));
        let name = exe
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name == "folio.exe" && args.contains(&"--quit-running") {
            if self.root.join("folio-busy").exists() {
                return Ok(Exit::Code(3));
            }
            let dir = exe.parent().unwrap_or(Path::new(""));
            let left: Vec<_> = self
                .running()
                .into_iter()
                .filter(|(_, e)| !e.starts_with(dir))
                .collect();
            self.set_running(&left);
            return Ok(Exit::Code(0));
        }
        if name == "unins000.exe" {
            self.inno_uninstall(exe)?;
        }
        Ok(Exit::Code(0))
    }

    fn spawn(&self, exe: &Path, args: &[&str]) -> Result<()> {
        self.append(
            "launched.txt",
            format!("{} {}", exe.display(), args.join(" ")).trim_end(),
        );
        Ok(())
    }
    fn open_folder(&self, dir: &Path) -> Result<()> {
        self.append("launched.txt", &format!("open-folder {}", dir.display()));
        Ok(())
    }
    fn delete_after_exit(&self, file: &Path, then_dir: Option<&Path>) -> Result<()> {
        self.append("delete-after-exit.txt", &file.display().to_string());
        if let Some(d) = then_dir {
            self.append("delete-after-exit.txt", &d.display().to_string());
        }
        Ok(())
    }
    fn reduce_motion(&self) -> bool {
        std::env::var("FOLIO_SETUP_FAKE_REDUCE").is_ok_and(|v| v == "1")
    }
}
