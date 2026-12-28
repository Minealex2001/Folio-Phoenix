//! «Sincronizar ajustes»: the settings of Folio that are not of a notebook nor of a computer, and the keys of the AI
//! providers, in all the devices of the account (`folio_sync::settings`; mockup `crates/ui/mockup/ajustes-nube/`).
//!
//! What goes is written down in [`APP`], [`MEET`] and [`quill_here`]; whatever is not there stays on its computer:
//! microphone and audio, the tray, starting with the system, sizes, downloaded models, local providers and the MCP
//! servers that run a program. A value is JSON, as in the settings files. The keys go from keychain to keychain, sealed
//! with the account's key in between: never to a file nor to the log.
//!
//! [`turn`] is one round: read what is here, bring the document, put both together, send it, and apply what came. One at
//! a time; it goes when something changes here, when the server says so and when the connection comes back.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, anyhow};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::settings::Said;
use folio_i18n::tr;
use folio_quill::reach;
use folio_sync::Account;
use folio_sync::settings::{self, Doc, First, Here, Kept, Mine, SECRET, Who};
use folio_web::engines::{Engine, Needs};
use gpui::prelude::*;
use gpui::{App, AsyncApp, Context, WeakEntity};
use serde_json::{Value, json};
use web_time::Duration;

use super::{Cloud, CloudEvent};
use crate::app::FolioApp;
use crate::meeting_prefs::MeetingPrefs;
use crate::prefs::{PrefsGlobal, Settings};
use crate::quill::keys::{self, KeyRef};
use crate::quill::prefs::{CLOUD_ID, Connection, ENGINE_ID, QuillPrefs};

/// Of `settings.json`.
const APP: [&str; 25] = [
    "appearance", "accent", "titleFont", "reduceMotion", "remoteImages", "linksOpen", "weekStart", "textBar", "enterNewBlock", "pageEmbeds", "phoneBar", "phonePull", "sidebarNav", "railNames",
    "browserSearch", "browserSearchServer", "language", "shortcuts", "driveDeleteOriginalsOnUpload", "homeHeader/scene", "homeHeader/tint", "homeHeader/motion", "homeParts", "homeLook", "homeWeather",
];
/// Of `meetings.json`.
const MEET: [&str; 17] = [
    "retention", "language", "popupOnBlur", "popupOnTop", "skipSilence", "speakers", "voicesRecognise", "voicesRemember", "voicesAttendeesFirst", "calWarn", "calWarnMin", "calPrep",
    "calPrepMin", "calEndAsk", "calNotesNewTab", "callDetect", "callMuted",
];
/// Of `quill.json`, those that are one value.
const QUILL: [&str; 11] = ["enabled", "tools", "instructions", "cloud/eu", "corner/shown", "corner/inRail", "web/enabled", "web/asked", "web/engine", "web/basic", "web/searxngUrl"];

pub const LOOK: &str = "look";
pub const AI: &str = "quill";
pub const KEYS: &str = "keys";

/// How long after a change it goes.
const SOON: Duration = Duration::from_millis(1200);

fn group(k: &str) -> &'static str {
    if k.starts_with(SECRET) {
        KEYS
    } else if k.starts_with("quill/") {
        AI
    } else {
        LOOK
    }
}

/// Whether this Folio knows what it is.
fn is_one(k: &str) -> bool {
    match k.split_once('/') {
        Some(("app", f)) => APP.contains(&f),
        Some(("meet", f)) => MEET.contains(&f),
        Some(("quill", f)) => QUILL.contains(&f) || f == "active" || f.split_once('/').is_some_and(|(what, id)| !id.is_empty() && ["connections", "externalMcp", "tasks", "permissions", "contextLevels", "usageLimits", "reach"].contains(&what)),
        _ => k.strip_prefix(SECRET).is_some_and(|e| e.starts_with("quill/connection/") || e.starts_with("quill/web/")),
    }
}

/// One of those of this device: known, of a group that is shared from here. The keys go with what they are for.
fn shared(k: &str, kept: &Kept, away: bool) -> bool {
    let g = group(k);
    is_one(k) && !kept.off.contains(g) && (g != KEYS || (!away && !kept.off.contains(AI)))
}

// ------------------------------------------------------------------ what is here

fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('/').fold(v, |v, p| &v[p])
}

fn put_at(v: &mut Value, path: &str, to: Value) {
    let mut v = v;
    for p in path.split('/') {
        v = &mut v[p];
    }
    *v = to;
}

fn take_at(v: &mut Value, what: &str, id: &str) {
    if let Some(o) = v[what].as_object_mut() {
        o.remove(id);
    }
}

fn plain_or(now: &Value, plain: &Value) -> Mine {
    if now == plain { Mine::Plain } else { Mine::Is(now.to_string()) }
}

/// A connection that works the same anywhere: with a key of the person's.
fn goes(c: &Connection) -> bool {
    c.id != ENGINE_ID && c.kind.needs_key()
}

/// What is chosen, by the connection it is of.
fn chosen(p: &QuillPrefs, connection: &str, v: &Value) -> Mine {
    // (every device of the account has the same Quill Cloud)
    if connection == CLOUD_ID || p.connections.iter().any(|c| c.id == connection && goes(c)) { Mine::Is(v.to_string()) } else { Mine::Held }
}

fn quill_here(p: &QuillPrefs, out: &mut Here) {
    let (now, plain) = (p.to_json(), QuillPrefs::default().to_json());
    for f in QUILL {
        out.insert(format!("quill/{f}"), plain_or(at(&now, f), at(&plain, f)));
    }
    let of = |v: &Value| v["connection"].as_str().map(str::to_string);
    out.insert("quill/active".into(), of(&now["active"]).map_or(Mine::Plain, |c| chosen(p, &c, &now["active"])));
    for (t, v) in now["tasks"].as_object().into_iter().flatten() {
        out.insert(format!("quill/tasks/{t}"), of(v).map_or_else(|| Mine::Is(v.to_string()), |c| chosen(p, &c, v)));
    }
    for (a, v) in now["permissions"].as_object().into_iter().flatten() {
        out.insert(format!("quill/permissions/{a}"), Mine::Is(v.to_string()));
    }
    for r in &p.reach {
        out.insert(format!("quill/reach/{}", folio_quill::reach::key(&r.name)), Mine::Is(r.to_json().to_string()));
    }
    for c in p.connections.iter().filter(|c| goes(c)) {
        let mut v = now["connections"].as_array().into_iter().flatten().find(|v| v["id"] == c.id.as_str()).cloned().unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.remove("migrated");
        }
        out.insert(format!("quill/connections/{}", c.id), Mine::Is(v.to_string()));
        for of in ["contextLevels", "usageLimits"] {
            if let Some(v) = now[of].get(&c.id) {
                out.insert(format!("quill/{of}/{}", c.id), Mine::Is(v.to_string()));
            }
        }
    }
    // Their tools are listed again wherever they arrive; whether one is in use is of each notebook.
    for s in now["externalMcp"]["servers"].as_array().into_iter().flatten().filter(|s| s["transport"]["type"] == "remote") {
        if let Some(id) = s["id"].as_str() {
            out.insert(format!("quill/externalMcp/{id}"), Mine::Is(json!({ "id": id, "name": s["name"], "transport": s["transport"] }).to_string()));
        }
    }
}

/// All but the keys, whatever group is shared.
fn here_of(s: &Settings, m: &MeetingPrefs, q: &QuillPrefs) -> Here {
    let mut out = Here::new();
    let (now, plain) = (s.to_json(), Settings::default().to_json());
    for f in APP {
        out.insert(format!("app/{f}"), plain_or(at(&now, f), at(&plain, f)));
    }
    let (now, plain) = (m.to_json(), MeetingPrefs::default().to_json());
    for f in MEET {
        out.insert(format!("meet/{f}"), plain_or(at(&now, f), at(&plain, f)));
    }
    quill_here(q, &mut out);
    out
}

fn here(cx: &App) -> Here {
    let s = cx.try_global::<PrefsGlobal>().map(|g| g.0.clone()).unwrap_or_default();
    here_of(&s, &crate::meeting_prefs::get(cx), &crate::quill::prefs::get(cx))
}

/// The keychain entries that may go.
fn key_refs(q: &QuillPrefs) -> Vec<KeyRef> {
    q.connections.iter().filter(|c| goes(c)).map(KeyRef::of).collect()
}

/// Read the keys (blocking).
fn read_keys(refs: &[KeyRef], out: &mut Here) {
    for name in keys::taken_away() {
        out.insert(format!("{SECRET}{name}"), Mine::Plain);
    }
    let found = refs.iter().filter_map(|r| Some((keys::entry(&r.id), keys::load(r)?)));
    let web = Engine::ALL.iter().filter(|e| matches!(e.needs(), Needs::Key)).filter_map(|e| Some((crate::quill::web_tools::key_entry(*e), crate::quill::web_tools::load_key(*e)?)));
    for (name, k) in found.chain(web) {
        out.insert(format!("{SECRET}{name}"), Mine::Is(k.to_string()));
    }
}

/// Put in the keychain what came (blocking).
fn write_keys(came: &[(String, String)]) {
    for (k, v) in came {
        let Some(name) = k.strip_prefix(SECRET) else { continue };
        if v.is_empty() {
            keys::erase_named(name);
        } else if let Err(e) = keys::put_named(name, v) {
            crate::diag::warn("settings: could not save a key that came", &[("error", crate::diag::text(e))]);
        }
    }
}

// ------------------------------------------------------------------ what comes

fn value_or(v: &str, plain: &Value) -> Value {
    serde_json::from_str(v).unwrap_or_else(|_| plain.clone())
}

fn with_app(s: &Settings, came: &[(String, String)]) -> Option<Settings> {
    let (mut now, plain) = (s.to_json(), Settings::default().to_json());
    let mut any = false;
    for (f, v) in came.iter().filter_map(|(k, v)| Some((k.strip_prefix("app/")?, v))) {
        put_at(&mut now, f, value_or(v, at(&plain, f)));
        any = true;
    }
    any.then(|| Settings::from_json(&now))
}

fn with_meet(m: &MeetingPrefs, came: &[(String, String)]) -> Option<MeetingPrefs> {
    let (mut now, plain) = (m.to_json(), MeetingPrefs::default().to_json());
    let mut any = false;
    for (f, v) in came.iter().filter_map(|(k, v)| Some((k.strip_prefix("meet/")?, v))) {
        put_at(&mut now, f, value_or(v, at(&plain, f)));
        any = true;
    }
    any.then(|| MeetingPrefs::from_json(&now))
}

fn reach_of(v: &str) -> Option<reach::Reach> {
    reach::Reach::from_json(&serde_json::from_str(v).ok()?)
}

fn with_quill(p: &QuillPrefs, came: &[(String, String)]) -> Option<QuillPrefs> {
    let came: Vec<(&str, &String)> = came.iter().filter_map(|(k, v)| Some((k.strip_prefix("quill/")?, v))).collect();
    if came.is_empty() {
        return None;
    }
    let mut p = p.clone();
    for (who, v) in came.iter().filter_map(|(k, v)| Some((k.strip_prefix("reach/")?, v))) {
        reach::forget(&mut p.reach, who);
        if let Some(r) = reach_of(v) {
            reach::put(&mut p.reach, r);
        }
    }
    // What was chosen of one that goes, goes with it.
    for id in came.iter().filter(|(_, v)| v.is_empty()).filter_map(|(k, _)| k.strip_prefix("connections/")) {
        p.remove_connection(id);
    }
    let (mut now, plain) = (p.to_json(), QuillPrefs::default().to_json());
    let mut lists = |now: &mut Value, id: &str, v: Value| {
        let Some(list) = now.as_array_mut() else { return };
        match list.iter_mut().find(|x| x["id"] == id) {
            // (what it has here besides: its tools, whether it is on)
            Some(x) => {
                for (k, v) in v.as_object().into_iter().flatten() {
                    x[k] = v.clone();
                }
            }
            None => list.push(v),
        }
    };
    for (k, v) in came {
        let value = serde_json::from_str::<Value>(v).ok();
        match (k.split_once('/'), value) {
            _ if QUILL.contains(&k) || k == "active" => put_at(&mut now, k, value_or(v, at(&plain, k))),
            (Some(("connections", id)), Some(v)) if v["id"] == id => lists(&mut now["connections"], id, v),
            (Some(("externalMcp", id)), Some(mut v)) if v["id"] == id && v["transport"]["type"] == "remote" => {
                let servers = &mut now["externalMcp"]["servers"];
                if !servers.as_array().is_some_and(|l| l.iter().any(|x| x["id"] == id)) {
                    v["enabled"] = json!(false);
                    v["tools"] = json!([]);
                }
                lists(servers, id, v);
            }
            (Some(("externalMcp", id)), None) => {
                if let Some(l) = now["externalMcp"]["servers"].as_array_mut() {
                    l.retain(|x| x["id"] != id || x["transport"]["type"] != "remote");
                }
            }
            (Some((what @ ("tasks" | "permissions" | "contextLevels" | "usageLimits"), id)), Some(v)) => now[what][id] = v,
            (Some((what @ ("tasks" | "permissions" | "contextLevels" | "usageLimits"), id)), None) => take_at(&mut now, what, id),
            _ => {}
        }
    }
    Some(QuillPrefs::from_json(&now))
}

/// The same provider set up here and in another device, before sharing anything, is one connection: those of here that
/// take the name of one of the document's. Pairs of old and new id.
fn same_ones(p: &QuillPrefs, doc: &Doc) -> Vec<(KeyRef, String)> {
    let mut out: Vec<(KeyRef, String)> = Vec::new();
    for c in p.connections.iter().filter(|c| goes(c) && !doc.items.contains_key(&format!("quill/connections/{}", c.id))) {
        let same = doc.items.iter().filter_map(|(k, i)| Some((k.strip_prefix("quill/connections/")?, serde_json::from_str::<Value>(&i.now.v).ok()?))).find(|(id, v)| {
            v["provider"] == c.kind.id() && v["url"].as_str().unwrap_or("") == c.url && !p.connections.iter().any(|x| x.id == *id) && !out.iter().any(|(_, to)| to == id)
        });
        if let Some((id, _)) = same {
            out.push((KeyRef::of(c), id.to_string()));
        }
    }
    out
}

fn renamed(p: &QuillPrefs, names: &[(KeyRef, String)]) -> QuillPrefs {
    let mut now = p.to_json();
    for (old, new) in names {
        let (old, new) = (old.id.as_str(), json!(new));
        for c in now["connections"].as_array_mut().into_iter().flatten().filter(|c| c["id"] == old) {
            c["id"] = new.clone();
        }
        if now["active"]["connection"] == old {
            now["active"]["connection"] = new.clone();
        }
        for t in now["tasks"].as_object_mut().into_iter().flatten().map(|(_, t)| t).filter(|t| t["connection"] == old) {
            t["connection"] = new.clone();
        }
        for of in ["contextLevels", "usageLimits"] {
            if let Some(o) = now[of].as_object_mut()
                && let Some(v) = o.remove(old)
            {
                o.insert(new.as_str().unwrap_or_default().to_string(), v);
            }
        }
    }
    QuillPrefs::from_json(&now)
}

fn tidy(doc: &mut Doc) -> bool {
    settings::tidy(doc, "quill/connections/", &keys::entry(""))
}

// ------------------------------------------------------------------ the state

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Waiting,
    Done,
    /// The server does not have them.
    OldServer,
    /// For the person.
    Failed(String),
}

/// What Ajustes shows of it.
#[derive(Default)]
pub struct Sharing {
    kept: Kept,
    pub how: How,
    /// The device whose values are in the account, while the person has to say whose are used here.
    pub ask: Option<String>,
    first: Option<First>,
    doc: Doc,
    running: bool,
    again: bool,
    /// What was here the last time, not to go for nothing.
    last: Option<Here>,
    soon: Option<gpui::Task<()>>,
}

/// The same setting, changed in two places.
pub struct Clash {
    pub key: String,
    pub now: Said,
    pub other: Said,
}

fn file(data: &Path) -> PathBuf {
    data.join("cloud").join("settings.json")
}

fn load(data: &Path, account: Uuid) -> Kept {
    let read = || -> Option<Kept> {
        let v: Value = serde_json::from_slice(&folio_store::fs::read(file(data)).ok()?).ok()?;
        (v["account"] == account.to_string()).then(|| serde_json::from_value(v["kept"].clone()).ok())?
    };
    read().unwrap_or_default()
}

fn save(data: &Path, account: Uuid, kept: &Kept) {
    let f = file(data);
    let tmp = f.with_extension("tmp");
    let r = folio_store::fs::create_dir_all(f.parent().expect("a folder"))
        .and_then(|()| folio_store::fs::write(&tmp, json!({ "account": account, "kept": kept }).to_string()))
        .and_then(|()| folio_store::fs::rename(&tmp, &f));
    if let Err(e) = r {
        crate::diag::warn("settings: could not note what is shared", &[("error", crate::diag::err(&e))]);
    }
}

impl Cloud {
    pub fn sharing(&self) -> &Sharing {
        &self.sharing
    }

    /// Follow the settings of this computer from now on.
    pub(super) fn settings_watch(&mut self, cx: &mut Context<Self>) {
        cx.observe_global::<PrefsGlobal>(|this, cx| this.settings_soon(cx)).detach();
        cx.observe_global::<crate::meeting_prefs::MeetingPrefsGlobal>(|this, cx| this.settings_soon(cx)).detach();
        cx.observe_global::<crate::quill::prefs::QuillPrefsGlobal>(|this, cx| this.settings_soon(cx)).detach();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        keys::on_change(move || {
            let _ = tx.unbounded_send(());
        });
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                let ok = this.update(cx, |this, cx| {
                    this.sharing.last = None;
                    this.settings_soon(cx);
                });
                if ok.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// An account opened.
    pub(super) fn settings_in(&mut self, a: &Account) {
        self.sharing = Sharing { kept: load(&self.data, a.account), ..Default::default() };
    }

    pub(super) fn settings_out(&mut self, cx: &mut Context<Self>) {
        self.sharing = Sharing::default();
        cx.set_global(Shares(false));
    }

    /// Something may have changed here.
    fn settings_soon(&mut self, cx: &mut Context<Self>) {
        if self.account().is_none() || !self.sharing.kept.on || self.sharing.soon.is_some() {
            return;
        }
        self.sharing.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SOON).await;
            this.update(cx, |this, cx| {
                this.sharing.soon = None;
                if this.sharing.last.as_ref() != Some(&here(cx)) {
                    this.settings_sync(cx);
                }
            })
            .ok();
        }));
    }

    /// One round, or another after the one that is going.
    pub fn settings_sync(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.account() else { return };
        if !self.sharing.kept.on {
            return;
        }
        if std::mem::replace(&mut self.sharing.running, true) {
            self.sharing.again = true;
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let r = turn(&this, &a, cx).await;
                let more = this.update(cx, |this, cx| {
                    if !this.account().is_some_and(|b| Arc::ptr_eq(&a, &b)) {
                        // Another account, or none: its own round starts by itself.
                        return false;
                    }
                    match r {
                        Ok(how) => this.sharing.how = how,
                        Err(e) => {
                            crate::diag::info("settings: could not share them", &[("error", crate::diag::err(&e))]);
                            this.sharing.how = How::Failed(super::sync_dialog::error_text(&e));
                            // It goes again with the connection.
                            this.sharing.last = None;
                            this.sharing.again = false;
                        }
                    }
                    this.settings_mark(cx);
                    cx.emit(CloudEvent::Settings);
                    cx.notify();
                    let more = std::mem::take(&mut this.sharing.again) && this.sharing.kept.on;
                    this.sharing.running = more;
                    more
                });
                if !more.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// What the other rows of Ajustes say.
    fn settings_mark(&self, cx: &mut Context<Self>) {
        let now = self.account().is_some() && self.sharing.kept.on;
        if cx.try_global::<Shares>().map(|s| s.0) != Some(now) {
            cx.set_global(Shares(now));
        }
    }

    fn settings_keep(&mut self) {
        if let Some(a) = self.account() {
            save(&self.data, a.account, &self.sharing.kept);
        }
    }

    pub fn shares_settings(&self) -> bool {
        self.sharing.kept.on
    }

    pub fn shares_group(&self, g: &str) -> bool {
        !self.sharing.kept.off.contains(g) && (g != KEYS || !self.is_away())
    }

    /// Share them from here, or keep this computer's own.
    pub fn share_settings(&mut self, on: bool, cx: &mut Context<Self>) {
        self.sharing.kept.on = on;
        // Whatever changes meanwhile is of each one: the next time is a first time.
        self.sharing.kept.forget(|_| true);
        self.sharing.kept.begun.clear();
        self.sharing.ask = None;
        self.sharing.how = How::Waiting;
        self.settings_keep();
        self.settings_mark(cx);
        self.settings_sync(cx);
        cx.notify();
    }

    pub fn share_group(&mut self, g: &'static str, on: bool, cx: &mut Context<Self>) {
        let k = &mut self.sharing.kept;
        if on { k.off.remove(g) } else { k.off.insert(g.to_string()) };
        k.forget(|x| group(x) == g);
        k.begun.remove(g);
        self.settings_keep();
        self.settings_sync(cx);
        cx.notify();
    }

    /// «¿Qué ajustes usamos aquí?»
    pub fn settings_first(&mut self, first: First, cx: &mut Context<Self>) {
        self.sharing.first = Some(first);
        self.sharing.ask = None;
        self.settings_sync(cx);
        cx.notify();
    }

    pub fn settings_clashes(&self) -> Vec<Clash> {
        let s = &self.sharing;
        if !s.kept.on || s.ask.is_some() {
            return Vec::new();
        }
        s.doc.items.iter().filter(|(k, _)| shared(k, &s.kept, self.is_away())).filter_map(|(k, i)| Some(Clash { key: k.clone(), now: i.now.clone(), other: i.other.clone()? })).collect()
    }

    /// Which one of a clash is right.
    pub fn settings_choose(&mut self, key: String, other: bool, cx: &mut Context<Self>) {
        let name = super::account_dialog::parts::device_label();
        let k = key.clone();
        let t = self.with_account(
            |a| async move {
                for _ in 0..5 {
                    let Some((rev, mut doc)) = a.settings().await? else { return Ok(()) };
                    if !settings::choose(&mut doc, &k, other, &Who { device: a.device.id(), name: &name }, crate::keys::now_ms()) || a.put_settings(rev, &doc).await?.is_some() {
                        return Ok(());
                    }
                }
                Err(anyhow!("the settings keep changing"))
            },
            cx,
        );
        // It leaves the list at once; if it could not be, it comes back.
        if let Some(i) = self.sharing.doc.items.get_mut(&key) {
            i.other = None;
        }
        cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                if let Err(e) = r {
                    crate::diag::info("settings: could not choose", &[("error", crate::diag::err(&e))]);
                }
                this.settings_sync(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

async fn away<T: Send + 'static>(cx: &mut AsyncApp, f: impl FnOnce() -> T + Send + 'static) -> T {
    cx.background_executor().spawn(async move { f() }).await
}

async fn turn(this: &WeakEntity<Cloud>, a: &Arc<Account>, cx: &mut AsyncApp) -> Result<How> {
    let dig = {
        let a = a.clone();
        move |k: &str, v: &str| a.settings_digest(k, v)
    };
    let name = super::account_dialog::parts::device_label();
    for _ in 0..6 {
        // When it changed is noted before anything else: there may be no connection.
        let (data, away_now, mut kept, plain, refs) =
            this.update(cx, |this, cx| (this.data.clone(), this.is_away(), this.sharing.kept.clone(), here(cx), key_refs(&crate::quill::prefs::get(cx))))?;
        let with_keys = shared("key.quill/connection/x", &kept, away_now);
        let gather = move |mut h: Here, refs: Vec<KeyRef>, kept: &Kept| {
            if with_keys {
                read_keys(&refs, &mut h);
            }
            h.retain(|k, _| shared(k, kept, away_now));
            h
        };
        let (k, p, d) = (kept.clone(), plain.clone(), dig.clone());
        let (mine, stamped, news) = away(cx, move || {
            let mut k = k;
            let h = gather(p, refs, &k);
            let news = k.stamp(&h, crate::keys::now_ms(), &d);
            (h, k, news)
        })
        .await;
        if news {
            save(&data, a.account, &stamped);
        }
        // (what the person switched meanwhile stays)
        let same = this.update(cx, |this, _| {
            let same = this.sharing.kept == kept;
            if same {
                this.sharing.kept = stamped.clone();
                this.sharing.last = Some(plain.clone());
            }
            same
        })?;
        if !same {
            continue;
        }
        kept = stamped;

        let b = a.clone();
        let Some((mut rev, doc)) = this.update(cx, |this, cx| this.run(async move { b.settings().await }, cx))?.await? else { return Ok(How::OldServer) };

        // The same provider in both.
        if !kept.off.contains(AI) {
            let names = this.update(cx, |_, cx| {
                let q = crate::quill::prefs::get(cx);
                let names = same_ones(&q, &doc);
                if !names.is_empty() {
                    let q = renamed(&q, &names);
                    crate::quill::prefs::update(cx, |p| *p = q);
                    cx.emit(CloudEvent::SettingsCame(Vec::new()));
                }
                names
            })?;
            if !names.is_empty() {
                away(cx, move || {
                    for (old, new) in names {
                        if let Some(k) = keys::load(&old)
                            && keys::put_named(&keys::entry(&new), &k).is_ok()
                        {
                            keys::delete(&old);
                        }
                    }
                })
                .await;
                continue;
            }
        }

        let first = this.update(cx, |this, cx| {
            // Before «Hazlo tuyo» is over there is nothing of the person's here yet.
            let new = cx.try_global::<PrefsGlobal>().is_some_and(|g| g.0.first_run.as_ref().is_some_and(|f| !f.done));
            this.sharing.first.unwrap_or(if new { First::Account } else { First::Ask })
        })?;
        let knows = |k: &str| shared(k, &kept, away_now);
        let mut m = settings::merge(&kept, &mine, &doc, &Who { device: a.device.id(), name: &name }, crate::keys::now_ms(), first, &knows, &|k| kept.begun.contains(group(k)), &dig);
        if m.ask {
            let whose = doc.items.values().map(|i| &i.now).max_by_key(|s| s.at_ms).map(|s| s.name.clone()).unwrap_or_default();
            this.update(cx, |this, cx| {
                if this.sharing.ask.replace(whose).is_none() {
                    cx.emit(CloudEvent::SettingsAsk);
                }
            })?;
            return Ok(How::Waiting);
        }
        m.changed |= tidy(&mut m.doc);
        if m.changed {
            let (b, d) = (a.clone(), m.doc.clone());
            match this.update(cx, |this, cx| this.run(async move { b.put_settings(rev, &d).await }, cx))?.await? {
                Some(r) => rev = r,
                // Another device was first.
                None => continue,
            }
        }

        // What changed here meanwhile is not written over: it goes in the next round.
        let came = m.apply;
        let (not, after, refs) = {
            let (not, came) = this.update(cx, |this, cx| {
                let now = here(cx);
                let not: BTreeSet<String> = now.keys().chain(plain.keys()).filter(|k| now.get(*k) != plain.get(*k)).cloned().collect();
                let came: Vec<(String, String)> = came.into_iter().filter(|(k, _)| !not.contains(k)).collect();
                if this.sharing.kept == kept && !came.is_empty() {
                    crate::diag::info("settings: some came from another device", &[("count", came.len().into())]);
                    cx.emit(CloudEvent::SettingsCame(came.iter().filter(|(k, _)| !k.starts_with(SECRET)).cloned().collect()));
                }
                (not, came)
            })?;
            let (after, refs) = this.update(cx, |_, cx| (here(cx), key_refs(&crate::quill::prefs::get(cx))))?;
            if came.iter().any(|(k, _)| k.starts_with(SECRET)) {
                away(cx, move || write_keys(&came)).await;
                // (what shows whether there is a key looks again)
                this.update(cx, |_, cx| cx.emit(CloudEvent::SettingsCame(Vec::new())))?;
            }
            (not, after, refs)
        };
        let (k, plain, d, doc) = (kept.clone(), after.clone(), dig.clone(), m.doc.clone());
        let (again, k) = away(cx, move || {
            let mut k = k;
            let h = gather(after, refs, &k);
            let was = k.clone();
            k.note(&h, &doc, &|x| shared(x, &was, away_now), &not, &d);
            for g in [LOOK, AI, KEYS] {
                if !k.off.contains(g) && (g != KEYS || with_keys) {
                    k.begun.insert(g.to_string());
                }
            }
            (!not.is_empty(), k)
        })
        .await;
        let done = this.update(cx, |this, cx| {
            if this.sharing.kept != kept {
                return false;
            }
            save(&this.data, a.account, &k);
            let s = &mut this.sharing;
            s.kept = k;
            s.doc = m.doc;
            s.last = Some(plain);
            s.first = None;
            s.ask = None;
            s.again |= again;
            for k in m.clashes {
                cx.emit(CloudEvent::SettingsClash(k));
            }
            true
        })?;
        crate::diag::debug("settings: shared", &[("rev", (rev as usize).into()), ("sent", m.changed.into())]);
        if done {
            return Ok(How::Done);
        }
    }
    Err(anyhow!("the settings keep changing"))
}

// ------------------------------------------------------------------ in the window

impl FolioApp {
    /// Put in force what came from another device.
    pub(crate) fn settings_came(&mut self, came: &[(String, String)], cx: &mut Context<Self>) {
        if let Some(s) = with_app(&self.settings, came) {
            let image = s.remote_images;
            self.apply_settings(s.clone(), crate::prefs::system_appearance(cx.window_appearance()), cx);
            self.page.update(cx, |p, cx| p.set_remote(image, None, cx));
            // Ajustes, if open, keeps its own copy.
            if let Some(v) = self.sec.settings.clone() {
                v.update(cx, |v, cx| {
                    v.settings = s;
                    cx.notify();
                });
            }
        }
        if let Some(m) = with_meet(&crate::meeting_prefs::get(cx), came) {
            crate::meeting_prefs::update(cx, |p| *p = m);
        }
        if let Some(q) = with_quill(&crate::quill::prefs::get(cx), came) {
            crate::quill::prefs::update(cx, |p| *p = q);
        }
        self.quill.hub.update(cx, |h, cx| h.reload_prefs(cx));
        crate::quill::settings_web::came(cx);
        cx.notify();
    }

    /// Whose settings: said once, where it is chosen.
    pub(crate) fn settings_ask(&mut self, cx: &mut Context<Self>) {
        if self.screens.main == crate::screens::MainView::Settings {
            return; // it is there to be seen
        }
        let f: crate::toasts::ToastFn = std::rc::Rc::new(|this, cx| this.open_cloud_prefs(cx));
        self.toast(tr!("cloud-prefs-first-toast"), folio_ui::overlays::ToastTone::Neutral, Some((&tr!("cloud-prefs-first-open"), f)), cx);
    }

    /// The last one is used; the other is one press away.
    pub(crate) fn settings_clash(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(c) = self.cloud.read(cx).settings_clashes().into_iter().find(|c| c.key == key) else { return };
        let (name, other) = (name_of(&c.key, &c.now.v, &c.other.v), said_of(&c.key, &c.other));
        let msg = tr!("cloud-prefs-clash-toast", name = name.as_str(), device = c.other.name.as_str());
        let f: crate::toasts::ToastFn = std::rc::Rc::new(move |this, cx| this.cloud.update(cx, |cl, cx| cl.settings_choose(c.key.clone(), true, cx)));
        let use_it = tr!("cloud-prefs-clash-use", value = other.as_str());
        self.toast(msg, folio_ui::overlays::ToastTone::Neutral, Some((use_it.as_str(), f)), cx);
    }
}

/// Whether the settings of this computer are shared, for the rows that say they are not.
struct Shares(bool);

impl gpui::Global for Shares {}

/// Mark a row of Ajustes that is of this computer only, while the others are shared.
pub fn only_here(row: folio_ui::forms::SettingsRow, cx: &App) -> folio_ui::forms::SettingsRow {
    if cx.try_global::<Shares>().is_some_and(|s| s.0) { row.badge(folio_ui::primitives::Chip::new(tr!("cloud-prefs-here-only"))) } else { row }
}

// ------------------------------------------------------------------ in words

fn json_str(v: &str, field: &str) -> Option<String> {
    let v: Value = serde_json::from_str(v).ok()?;
    v[field].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// The setting's name, as Ajustes says it. `v`, `w`: the values it has, for those that have a name of their own.
pub fn name_of(k: &str, v: &str, w: &str) -> String {
    let named = |f: &str| json_str(v, f).or_else(|| json_str(w, f));
    let provider = |id: &str| folio_llm::ProviderKind::from_id(id).map(|k| k.label().to_string());
    match k {
        "app/appearance" => tr!("shell-settings-theme"),
        "app/accent" => tr!("shell-settings-accent"),
        "app/titleFont" => tr!("shell-settings-title-font"),
        "app/reduceMotion" => tr!("shell-settings-reduce-motion"),
        "app/remoteImages" => tr!("shell-settings-remote-images"),
        "app/linksOpen" => tr!("cloud-prefs-links"),
        "app/weekStart" => tr!("shell-settings-week-start"),
        "app/textBar" => tr!("shell-settings-format-bar"),
        "app/pageEmbeds" => tr!("shell-settings-embeds"),
        "app/phoneBar" => tr!("cloud-prefs-phone-bar"),
        "app/phonePull" => tr!("shell-phone-pull"),
        "app/sidebarNav" => tr!("shell-settings-nav"),
        "app/railNames" => tr!("shell-settings-rail-names"),
        "app/browserSearch" | "app/browserSearchServer" => tr!("cloud-prefs-search"),
        "app/enterNewBlock" => tr!("shell-settings-enter"),
        "app/language" => tr!("language-title"),
        "app/shortcuts" => tr!("shell-settings-cat-shortcuts"),
        "app/driveDeleteOriginalsOnUpload" => tr!("cloud-prefs-drive"),
        "meet/retention" => tr!("meet-settings-keep-audio"),
        "meet/language" => tr!("meet-settings-language"),
        "meet/popupOnBlur" => tr!("meet-settings-popup-blur"),
        "meet/popupOnTop" => tr!("meet-settings-popup-top"),
        "meet/speakers" => tr!("meet-settings-split-speakers"),
        "meet/calWarn" | "meet/calWarnMin" => tr!("meet-settings-warn"),
        "meet/calPrep" | "meet/calPrepMin" => tr!("meet-settings-prep"),
        "meet/calEndAsk" => tr!("meet-settings-end"),
        "meet/calNotesNewTab" => tr!("meet-settings-notes-tab"),
        "meet/callDetect" => tr!("meet-settings-detect"),
        "quill/enabled" => tr!("quillset-set-enable"),
        "quill/tools" => tr!("quillset-set-tools"),
        "quill/corner/shown" => tr!("quillset-set-corner"),
        "quill/corner/inRail" => tr!("quillset-set-corner-where"),
        "quill/cloud/eu" => tr!("quillset-cloud-eu"),
        "quill/instructions" => tr!("quillset-set-own"),
        "quill/active" => tr!("cloud-prefs-model"),
        "app/homeWeather" => tr!("shell-home-part-weather"),
        "app/homeParts" | "app/homeLook" => tr!("shell-home-arrange"),
        _ if k.starts_with("app/homeHeader/") => tr!("shell-settings-home-header"),
        _ if k.starts_with("meet/") => tr!("cloud-prefs-meetings"),
        _ if k.starts_with("quill/web/") => tr!("cloud-prefs-web"),
        _ if k.starts_with("quill/reach/") => reach_of(v).or_else(|| reach_of(w)).map_or_else(|| tr!("cloud-prefs-one"), |r| r.name),
        _ if k.starts_with("quill/tasks/") => tr!("cloud-prefs-model"),
        _ if k.starts_with("quill/permissions/") => k.rsplit('/').next().and_then(folio_quill::tools::Action::from_id).map_or_else(|| tr!("cloud-prefs-permission"), |a| a.label().to_string()),
        _ if k.starts_with("quill/connections/") || k.starts_with("quill/externalMcp/") => named("name").or_else(|| provider(&named("provider")?)).unwrap_or_else(|| tr!("cloud-prefs-connection")),
        _ if k.starts_with(SECRET) => tr!("cloud-prefs-key"),
        _ => tr!("cloud-prefs-one"),
    }
}

/// A value, as Ajustes says it; the device, if it has no short one.
pub fn said_of(k: &str, s: &Said) -> String {
    value_of(k, &s.v).unwrap_or_else(|| s.name.clone())
}

pub fn value_of(k: &str, v: &str) -> Option<String> {
    let one = [(k.to_string(), v.to_string())];
    let app = || with_app(&Settings::default(), &one).unwrap_or_default();
    let words = |s: &'static str| Some(s.to_string());
    match k {
        _ if k.starts_with("quill/reach/") => reach_of(v).map(|r| r.via.label()),
        "app/appearance" => words(match app().appearance {
            crate::prefs::AppearancePref::System => folio_i18n::tr_static!("shell-settings-theme-system"),
            crate::prefs::AppearancePref::Dark => folio_i18n::tr_static!("shell-settings-theme-dark"),
            crate::prefs::AppearancePref::Light => folio_i18n::tr_static!("shell-settings-theme-light"),
            crate::prefs::AppearancePref::Oled => folio_i18n::tr_static!("shell-settings-theme-oled"),
        }),
        "app/accent" => words(app().accent.label()),
        "app/titleFont" => words(if app().title_font == folio_ui::TitleFont::Serif { "Serif" } else { "Sans" }),
        "app/weekStart" => words(crate::prefs::week_start_label(app().week_start)),
        "app/textBar" => words(app().format_bar.label()),
        "app/sidebarNav" => words(crate::prefs::nav_layout_label(app().nav)),
        "app/phonePull" => words(app().phone_pull.label()),
        "app/pageEmbeds" => words(if app().page_embeds_as_link { folio_i18n::tr_static!("shell-settings-embed-link") } else { folio_i18n::tr_static!("shell-settings-embed-inside") }),
        "app/homeHeader/scene" => words(app().home.scene.label()),
        "app/homeHeader/tint" => words(app().home.tint.label()),
        "app/homeParts" => Some(app().home_parts.0.iter().map(|p| p.label()).collect::<Vec<_>>().join(" · ")),
        "app/homeWeather" => app().home_weather.place.map(|p| p.name),
        "app/language" => Some(app().language.as_deref().and_then(folio_i18n::Lang::from_code).map_or_else(|| tr!("shell-settings-theme-system"), |l| l.native_name().to_string())),
        "app/browserSearch" => app().browser_engine().map(|b| b.name().to_string()),
        "meet/retention" => with_meet(&MeetingPrefs::default(), &one).map(|m| m.retention.label().to_string()),
        "quill/active" => json_str(v, "model"),
        _ if k.starts_with("quill/tasks/") => json_str(v, "model"),
        _ if k.starts_with(SECRET) => {
            // Enough to know it, no more.
            let end: Vec<char> = v.chars().rev().take(4).collect();
            (v.chars().count() > 12).then(|| format!("…{}", end.into_iter().rev().collect::<String>()))
        }
        _ => {
            let v = if v.is_empty() { default_of(k)? } else { serde_json::from_str(v).ok()? };
            match v {
                Value::Bool(true) => words(folio_i18n::tr_static!("common-yes")),
                Value::Bool(false) => words(folio_i18n::tr_static!("common-no")),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        }
    }
}

fn default_of(k: &str) -> Option<Value> {
    let (file, f) = k.split_once('/')?;
    let v = match file {
        "app" => Settings::default().to_json(),
        "meet" => MeetingPrefs::default().to_json(),
        _ => QuillPrefs::default().to_json(),
    };
    Some(at(&v, f).clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_cloud_proto::settings::Item;

    fn cloud_conn(id: &str, provider: &str) -> Value {
        json!({ "id": id, "provider": provider, "name": "", "region": null, "url": "", "models": ["m1", "m2"] })
    }

    fn quill(conns: Vec<Value>, more: Value) -> QuillPrefs {
        let mut v = QuillPrefs::default().to_json();
        v["connections"] = json!(conns);
        for (k, x) in more.as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        QuillPrefs::from_json(&v)
    }

    fn values(h: &Here) -> Vec<(String, String)> {
        h.iter().filter(|(k, _)| is_one(k)).filter_map(|(k, m)| if let Mine::Is(v) = m { Some((k.clone(), v.clone())) } else { None }).collect()
    }

    #[test]
    fn what_goes_from_one_computer_is_the_same_in_the_other() {
        let s = Settings { reduce_motion: true, week_start: 6, language: Some("en".into()), close_to_tray: false, density: folio_ui::Density::Large, ..Default::default() };
        let m = MeetingPrefs { mic: "Mi micro".into(), skip_silence: !MeetingPrefs::default().skip_silence, ..Default::default() };
        let q = quill(
            vec![cloud_conn("c1", "mistral"), json!({ "id": "o1", "provider": "ollama", "url": "http://127.0.0.1:1", "models": ["x"] })],
            json!({ "enabled": true, "active": { "connection": "c1", "model": "m2" }, "permissions": { "edit_page": "always" }, "contextLevels": { "c1": 3, "o1": 8192 },
                "externalMcp": { "servers": [
                    { "id": "r", "name": "Lejos", "enabled": true, "transport": { "type": "remote", "url": "https://x.test", "auth": { "kind": "none" } }, "tools": [] },
                    { "id": "l", "name": "Cerca", "enabled": true, "transport": { "type": "local", "command": "x", "args": [], "env": [], "cwd": "" }, "tools": [] } ] } }),
        );
        let h = here_of(&s, &m, &q);
        assert!(h.keys().all(|k| is_one(k)), "{:?}", h.keys().filter(|k| !is_one(k)).collect::<Vec<_>>());
        let came = values(&h);
        let text = format!("{came:?}");
        for not in ["Mi micro", "ollama", "8192", "Cerca", "closeToTray", "density"] {
            assert!(!text.contains(not), "{not}");
        }
        let (s2, m2, q2) = (with_app(&Settings::default(), &came).unwrap(), with_meet(&MeetingPrefs::default(), &came).unwrap(), with_quill(&QuillPrefs::default(), &came).unwrap());
        assert!(s2.reduce_motion && s2.week_start == 6 && s2.language.as_deref() == Some("en") && s2.close_to_tray && s2.density == folio_ui::Density::default());
        assert_eq!((m2.skip_silence, m2.mic.as_str()), (m.skip_silence, ""));
        assert_eq!((q2.connections.len(), q2.active.as_ref().unwrap().model.as_str(), q2.external.servers.len()), (1, "m2", 1));
        assert!(q2.enabled && !q2.external.servers[0].enabled && q2.context_levels.get("c1") == Some(&3));
        // The same comes out of there.
        assert_eq!(values(&here_of(&s2, &m2, &q2)), came);
        // Taken away: with what was chosen of it. What is only here stays.
        let q3 = with_quill(&q, &[("quill/connections/c1".into(), String::new()), ("quill/externalMcp/r".into(), String::new())]).unwrap();
        assert_eq!((q3.connections.len(), q3.connections[0].id.as_str(), q3.external.servers.len()), (1, "o1", 1));
        assert!(!q3.context_levels.contains_key("c1"));
    }

    #[test]
    fn how_each_person_is_written_to_goes() {
        let r = |name: &str, via| reach::Reach::new(name, Some("+34 600 000 000"), via).unwrap();
        let (mut a, mut b) = (QuillPrefs::default(), QuillPrefs::default());
        a.reach = vec![r("Ana", reach::Via::WhatsApp)];
        b.reach = vec![r("Ana", reach::Via::Sms), r("Luis", reach::Via::Telegram)];
        let mut h = Here::new();
        quill_here(&a, &mut h);
        let came = values(&h);
        let k = "quill/reach/ana";
        let v = &came.iter().find(|(x, _)| x == k).unwrap().1;
        assert_eq!((name_of(k, v, ""), value_of(k, v).as_deref()), ("Ana".into(), Some("WhatsApp")));
        let b = with_quill(&b, &came).unwrap();
        assert_eq!(b.reach, [r("Ana", reach::Via::WhatsApp), r("Luis", reach::Via::Telegram)]);
        // Forgotten there, forgotten here; and it is kept in the file.
        let b = with_quill(&b, &[(k.into(), String::new())]).unwrap();
        assert_eq!(QuillPrefs::from_json(&b.to_json()).reach, [r("Luis", reach::Via::Telegram)]);
    }

    #[test]
    fn a_local_model_stays_on_its_computer() {
        let q = quill(vec![json!({ "id": "o1", "provider": "ollama", "url": "", "models": ["x"] })], json!({ "active": { "connection": "o1", "model": "x" } }));
        let mut h = Here::new();
        quill_here(&q, &mut h);
        assert!(h["quill/active"] == Mine::Held);
    }

    #[test]
    fn the_same_provider_in_both_is_one() {
        let q = quill(vec![cloud_conn("aqui", "mistral"), cloud_conn("otra", "openai")], json!({ "active": { "connection": "aqui", "model": "m1" }, "usageLimits": { "aqui": 5 } }));
        let said = |v: String| Item { now: Said { v, at_ms: 1, device: Uuid::nil(), name: String::new() }, other: None };
        let mut doc = Doc { items: [("quill/connections/alli".to_string(), said(cloud_conn("alli", "mistral").to_string()))].into() };
        let names = same_ones(&q, &doc);
        assert_eq!(names.iter().map(|(a, b)| (a.id.as_str(), b.as_str())).collect::<Vec<_>>(), [("aqui", "alli")]);
        let q = renamed(&q, &names);
        assert_eq!((q.active.as_ref().unwrap().connection.as_str(), q.usage_limits.get("alli")), ("alli", Some(&5)));
        assert!(same_ones(&q, &doc).is_empty());
        // Its key goes with it.
        doc.items.insert(format!("{SECRET}{}", keys::entry("alli")), said("s".into()));
        assert!(!tidy(&mut doc));
        doc.items.insert("quill/connections/alli".into(), said(String::new()));
        assert!(tidy(&mut doc) && doc.items[&format!("{SECRET}{}", keys::entry("alli"))].now.v.is_empty() && !tidy(&mut doc));
    }

    #[test]
    fn groups_and_somebody_elses_computer() {
        let mut k = Kept::default();
        let key = format!("{SECRET}{}", keys::entry("a"));
        assert!(shared("app/accent", &k, false) && shared(&key, &k, false) && !shared(&key, &k, true));
        assert!(!shared("app/closeToTray", &k, false) && !shared("quill/mcp/enabled", &k, false) && !shared("key.quill/mcp-server/x", &k, false));
        k.off.insert(AI.into());
        assert!(!shared(&key, &k, false) && !shared("quill/enabled", &k, false) && shared("meet/retention", &k, false));
    }

    #[test]
    fn everything_has_a_name_and_no_key_is_shown() {
        for k in APP.iter().map(|f| format!("app/{f}")).chain(MEET.iter().map(|f| format!("meet/{f}"))).chain(QUILL.iter().map(|f| format!("quill/{f}"))) {
            assert_ne!(name_of(&k, "", ""), tr!("cloud-prefs-one"), "{k}");
        }
        assert_eq!(value_of("app/appearance", "\"light\"").unwrap(), tr!("shell-settings-theme-light"));
        assert_eq!(value_of("meet/calWarnMin", "5").unwrap(), "5");
        assert_eq!(value_of("key.quill/connection/x", "abcdefghijklmnop").unwrap(), "…mnop");
        assert_eq!(value_of("key.quill/connection/x", "corta"), None);
    }
}
