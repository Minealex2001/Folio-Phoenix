//! Tools of other apps (MCP servers), as on a computer (`folio_quill::ext_mcp`): those at an address; a program of a
//! computer cannot run here. What they are goes to every device of the person; which ones are used, of each notebook.
//! Their secrets stay in the phone's Keystore.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use folio_i18n::tr;
use folio_mcp::client::ErrorKind;
use folio_mcp::client::oauth::{self, Pending};
use folio_quill::ext_mcp::{self as ext, ExtServer, KeyPlace, RemoteAuth, Status, Transport, Vault};
use folio_secrets::SecretStore;
use zeroize::Zeroizing;

use super::*;

/// Ids of those in use, in the notebook's settings (the desktop's `notebook_prefs.rs`).
const ON: &str = "extEnabled";

struct Keystore(Arc<dyn SecretStore>);

impl Vault for Keystore {
    fn put(&self, name: &str, value: &str) -> std::result::Result<KeyPlace, String> {
        self.0.put(name, value.as_bytes()).map(|()| KeyPlace::Keyring).map_err(|_| tr!("mobile-quill-key-not-kept"))
    }

    fn get(&self, name: &str) -> Option<(Zeroizing<String>, KeyPlace)> {
        let b = self.0.get(name).ok().flatten()?;
        Some((Zeroizing::new(std::str::from_utf8(&b).ok()?.to_string()), KeyPlace::Keyring))
    }

    fn erase(&self, name: &str) {
        let _ = self.0.delete(name);
    }
}

pub(crate) fn begin(secrets: Arc<dyn SecretStore>) {
    ext::set_vault(Keystore(secrets));
}

/// How an app knows who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AppDoor {
    Open,
    /// A header with a key.
    Header,
    /// In the browser.
    SignIn,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillTool {
    pub name: String,
    pub label: String,
    pub about: String,
    pub on: bool,
    pub may: QuillMay,
    /// It says that it only reads, or that it may erase.
    pub reads: bool,
    pub harms: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillApp {
    pub id: String,
    pub name: String,
    /// «Remoto · mcp.empresa.com».
    pub place: String,
    /// Used in the open notebook.
    pub on: bool,
    pub url: String,
    pub door: AppDoor,
    /// The name of its header, and whether its value is kept.
    pub header: String,
    pub kept: bool,
    pub client: String,
    pub tools: Vec<QuillTool>,
    /// What was seen the last time it was asked.
    pub said: Option<String>,
    pub failed: bool,
    /// It waits for a sign-in.
    pub signs_in: bool,
}

/// What is written of one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillAppAs {
    pub name: String,
    pub url: String,
    pub door: AppDoor,
    pub header: String,
    /// Empty: that of before.
    pub value: String,
    pub client: String,
}

fn view(s: &ExtServer, on: bool) -> Option<QuillApp> {
    let Transport::Remote { url, auth } = &s.transport else { return None };
    let (door, header, client) = match auth {
        RemoteAuth::None => (AppDoor::Open, String::new(), String::new()),
        RemoteAuth::Header { name } => (AppDoor::Header, name.clone(), String::new()),
        RemoteAuth::OAuth { client_id } => (AppDoor::SignIn, String::new(), client_id.clone()),
    };
    let kept = match door {
        AppDoor::Open => false,
        AppDoor::Header => ext::load_secrets(&s.id).0.header.is_some(),
        AppDoor::SignIn => ext::load_secrets(&s.id).0.oauth.is_some(),
    };
    let status = ext::status(&s.id);
    let signs_in = door == AppDoor::SignIn && (status == Status::NeedsSignIn || !kept);
    let (said, failed) = match status {
        Status::Unknown => (None, false),
        Status::Working(t) => (Some(t), false),
        Status::Connected { about, .. } => (Some(about), false),
        Status::Error(t) => (Some(t), true),
        Status::NeedsSignIn => (None, false),
    };
    let tools = s.tools.iter().map(|t| QuillTool { name: t.name.clone(), label: t.label(), about: t.description.trim().chars().take(240).collect(), on: t.enabled, may: QuillMay::of(t.rule), reads: t.read_only, harms: t.destructive }).collect();
    Some(QuillApp { id: s.id.clone(), name: s.label(), place: s.place(), on, url: url.clone(), door, header, kept, client, tools, said, failed, signs_in })
}

/// Those in use in a notebook.
fn on_in(s: &folio_store::Store) -> Res<Vec<String>> {
    Ok(crate::more::prefs(s)?.get(ON).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| Some(x.as_str()?.to_string())).collect()).unwrap_or_default())
}

/// The tools offered in a question.
pub(super) fn offered(p: &Prefs, s: &folio_store::Store) -> Res<ext::TurnTools> {
    let on = on_in(s)?;
    let mut apps = p.apps.clone();
    apps.servers.retain_mut(|x| {
        x.enabled = on.contains(&x.id);
        x.enabled && x.is_remote()
    });
    Ok(ext::turn_tools(&apps))
}

/// What was answered to its card is kept.
pub(super) fn keep_tool(me: &Inner, server: &str, tool: &str, r: Rule) -> Res<()> {
    keep(me, |p| {
        if let Some(t) = p.apps.get_mut(server).and_then(|s| s.tools.iter_mut().find(|t| t.name == tool)) {
            t.rule = r;
        }
    })
}

#[uniffi::export]
impl Notebook {
    pub fn quill_apps(&self) -> Result<Vec<QuillApp>> {
        let Some(me) = self.folio() else { return Ok(Vec::new()) };
        let on = self.read(on_in)?;
        Ok(Prefs::read(&me).apps.servers.iter().filter_map(|s| view(s, on.contains(&s.id))).collect())
    }

    /// Use it in this notebook, or not.
    pub fn quill_app_use(&self, id: String, on: bool) -> Result<()> {
        self.write(|s| {
            let mut list = on_in(s)?;
            list.retain(|x| *x != id);
            if on {
                list.push(id.clone());
            }
            let mut p = crate::more::prefs(s)?;
            p.insert(ON.into(), json!(list));
            crate::more::set_prefs(s, &p)
        })?;
        if !on {
            ext::forget(&id);
        }
        Ok(())
    }
}

#[uniffi::export]
impl Folio {
    /// Write one down; `id`, when it is there already. Its id.
    pub fn quill_app_save(&self, id: Option<String>, app: QuillAppAs) -> Result<String> {
        let url = app.url.trim().to_string();
        if !url.starts_with("https://") && !oauth::is_loopback_url(&url) {
            return Err(Problem::Other { text: tr!("quillset-extset-url-scheme") });
        }
        let auth = match app.door {
            AppDoor::Open => RemoteAuth::None,
            AppDoor::Header if app.header.trim().is_empty() => return Err(Problem::Other { text: tr!("quillset-extset-need-header") }),
            AppDoor::Header => RemoteAuth::Header { name: app.header.trim().into() },
            AppDoor::SignIn => RemoteAuth::OAuth { client_id: app.client.trim().into() },
        };
        let name = if app.name.trim().is_empty() { ext::host_of(&url) } else { app.name.trim().to_string() };
        let transport = Transport::Remote { url, auth };
        let me = &self.0;
        let was = id.and_then(|id| Prefs::read(me).apps.get(&id).cloned());
        let same = was.as_ref().is_some_and(|w| w.transport == transport);
        let new = match was {
            Some(w) => ExtServer { name, transport, era: None, ..w },
            None => ExtServer::new(&name, transport),
        };
        let id = new.id.clone();
        let mut kept = ext::load_secrets(&id).0;
        let value = Some(app.value.trim()).filter(|v| !v.is_empty()).map(|v| Zeroizing::new(v.to_string()));
        kept.header = if app.door == AppDoor::Header { value.or(kept.header) } else { None };
        if !same || app.door != AppDoor::SignIn {
            kept.oauth = None;
        }
        ext::save_secrets(&id, &kept).map_err(|text| Problem::Other { text })?;
        ext::forget(&id);
        keep(me, |p| match p.apps.get_mut(&new.id) {
            Some(s) => *s = new,
            None => p.apps.servers.push(new),
        })?;
        me.settings_sync();
        Ok(id)
    }

    /// Ask it what it has (takes a while). What came of it is in [`Notebook::quill_apps`].
    pub fn quill_app_try(&self, id: String) {
        let me = &self.0;
        let Some(s) = Prefs::read(me).apps.get(&id).cloned() else { return };
        ext::set_status(&id, Status::Working(tr!("quillset-extset-connecting")));
        let now = match ext::probe(&s, &|| false) {
            Ok(p) => {
                let n = p.tools.len();
                let kept = keep(me, |q| {
                    if let Some(s) = q.apps.get_mut(&id) {
                        s.tools = ext::merge_tools(&s.tools, &p.tools);
                        s.era = Some(p.era.id().into());
                    }
                });
                if kept.is_err() {
                    folio_log::warn("phone: quill: the tools of an app were not kept", &[]);
                }
                Status::Connected { tools: n, about: if n == 0 { tr!("quillset-extset-connected-none", about = "MCP") } else { tr!("quillset-extset-connected") } }
            }
            Err(e) if s.uses_oauth() && e.kind == ErrorKind::Auth => Status::NeedsSignIn,
            Err(e) => Status::Error(ext::error_text(&e)),
        };
        ext::set_status(&id, now);
    }

    pub fn quill_app_tool(&self, id: String, tool: String, on: bool, may: QuillMay) -> Result<()> {
        keep(&self.0, |p| {
            if let Some(t) = p.apps.get_mut(&id).and_then(|s| s.tools.iter_mut().find(|t| t.name == tool)) {
                t.enabled = on;
                t.rule = match may {
                    QuillMay::Ask => Rule::Ask,
                    QuillMay::Always => Rule::Always,
                    QuillMay::Never => Rule::Never,
                };
            }
        })?;
        Ok(())
    }

    pub fn quill_app_remove(&self, id: String) -> Result<()> {
        keep(&self.0, |p| p.apps.servers.retain(|s| s.id != id))?;
        ext::forget(&id);
        ext::delete_secrets(&id);
        self.0.settings_sync();
        Ok(())
    }

    /// Those of a configuration as other apps write it. The programs of a computer are left out: how many of them.
    pub fn quill_apps_paste(&self, text: String) -> Result<QuillPasted> {
        let all = ext::parse_import(&text).map_err(|text| Problem::Other { text })?;
        let (here, not): (Vec<_>, Vec<_>) = all.into_iter().partition(|i| i.server.is_remote() && i.server.enabled);
        let mut ids = Vec::new();
        for i in &here {
            if let Some(h) = &i.header {
                ext::save_secrets(&i.server.id, &ext::Secrets { header: Some(Zeroizing::new(h.clone())), ..Default::default() }).map_err(|text| Problem::Other { text })?;
            }
            ids.push(i.server.id.clone());
        }
        keep(&self.0, |p| p.apps.servers.extend(here.into_iter().map(|i| i.server)))?;
        self.0.settings_sync();
        Ok(QuillPasted { ids, left_out: not.len() as u32 })
    }

    /// Sign in to one, in the browser (takes a while).
    pub fn quill_app_sign_in(&self, id: String) -> Result<Arc<QuillAppSign>> {
        let Some(s) = Prefs::read(&self.0).apps.get(&id).cloned() else { return Err(Problem::again()) };
        let p = ext::sign_in_begin(&s).map_err(|e| Problem::Other { text: ext::error_text(&e) })?;
        Ok(Arc::new(QuillAppSign { id, url: p.url.clone(), pending: Mutex::new(Some(p)), stop: AtomicBool::new(false) }))
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillPasted {
    pub ids: Vec<String>,
    pub left_out: u32,
}

/// A sign-in that is waiting for the browser.
#[derive(uniffi::Object)]
pub struct QuillAppSign {
    id: String,
    url: String,
    pending: Mutex<Option<Pending>>,
    stop: AtomicBool,
}

#[uniffi::export]
impl QuillAppSign {
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// Until it is done there, it is stopped or nobody answers. `false`: stopped.
    pub fn finish(&self) -> Result<bool> {
        let Some(p) = lock(&self.pending).take() else { return Ok(false) };
        match p.finish(&|| self.stop.load(Ordering::SeqCst), oauth::WAIT) {
            Ok(s) => {
                ext::sign_in_keep(&self.id, s).map_err(|e| Problem::Other { text: tr!("quillset-extset-save-session-failed", error = e) })?;
                Ok(true)
            }
            Err(e) if e.kind == ErrorKind::Cancelled => Ok(false),
            Err(e) => Err(Problem::Other { text: ext::error_text(&e) }),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}
