//! «Dejar que otras apps envíen páginas»: what `folio_mcp::bridge` asks for, done in the open notebook. The questions go
//! by the way the MCP ones do (`quill/mcp_glue.rs`): a dialog on top, answered by the user.
//!
//! An app that was allowed only makes pages of its own and changes those. For any other page the user is asked every time,
//! and a version is kept in its history first. The switch and the list of apps are of this computer.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use folio_core::Block;
use folio_mcp::bridge::{App, Content, Folio, Import, Imported, Mode, Refusal};
use folio_store::{SnapshotReason, Store};
use gpui::Context;
use serde_json::{Value, json};
use web_time::{Duration, Instant};

use crate::app::FolioApp;
use crate::quill::mcp_glue::{Answer, HostState, NbState, Question, UiMsg};

/// As long as the MCP questions wait.
const ASK: Duration = Duration::from_secs(120);
const WRITE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub version: String,
    pub speaks: String,
}

/// Kept in the MCP preferences of this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Apps {
    pub on: bool,
    pub known: std::collections::BTreeMap<String, Known>,
}

impl Apps {
    pub fn of(v: Option<&Value>) -> Self {
        let Some(v) = v else { return Self::default() };
        let t = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        Self {
            on: v.get("on").and_then(Value::as_bool).unwrap_or(false),
            known: v
                .get("known")
                .and_then(Value::as_object)
                .map(|m| m.iter().map(|(id, k)| (id.clone(), Known { name: t(k, "name"), version: t(k, "version"), speaks: t(k, "speaks") })).collect())
                .unwrap_or_default(),
        }
    }

    pub fn to_json(&self) -> Value {
        let known: serde_json::Map<String, Value> = self.known.iter().map(|(id, k)| (id.clone(), json!({"name": k.name, "version": k.version, "speaks": k.speaks}))).collect();
        json!({"on": self.on, "known": known})
    }
}

/// The open notebook as the server's threads see it.
pub struct Door {
    pub state: Arc<Mutex<HostState>>,
    pub tx: Mutex<Sender<UiMsg>>,
}

impl Door {
    fn read<R>(&self, f: impl FnOnce(&mut HostState) -> R) -> R {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn tell(&self, m: UiMsg) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(m);
    }

    fn question(&self, question: Question) -> bool {
        let (reply, rx) = mpsc::channel();
        self.tell(UiMsg::Ask { question, reply, deadline: Instant::now() + ASK });
        matches!(rx.recv_timeout(ASK), Ok(Answer::Client(true)))
    }

    fn notebook(&self) -> Result<NbState, Refusal> {
        self.read(|s| if s.locked { None } else { s.nb.clone() }).ok_or(Refusal::Locked)
    }
}

impl Folio for Door {
    fn knows(&self, app: &App) -> bool {
        let (known, news) = self.read(|s| match s.prefs.apps.known.get_mut(&app.id) {
            Some(k) if k.speaks == app.speaks => {
                let news = k.version != app.version;
                k.version = app.version.clone();
                (true, news)
            }
            _ => (false, false),
        });
        if news {
            self.tell(UiMsg::PrefsChanged);
        }
        known
    }

    fn ask(&self, app: &App) -> bool {
        let yes = self.question(Question::App { label: app.name.clone(), page: None });
        crate::diag::info("apps: permission to send pages answered", &[("app", crate::diag::text(&app.id)), ("yes", yes.into())]);
        if yes {
            self.read(|s| s.prefs.apps.known.insert(app.id.clone(), Known { name: app.name.clone(), version: app.version.clone(), speaks: app.speaks.clone() }));
            self.tell(UiMsg::PrefsChanged);
        }
        yes
    }

    fn about(&self) -> Value {
        // The page on screen is not told: its title is the user's.
        let (open, locked) = self.read(|s| (s.nb.is_some(), s.locked));
        let state = if locked || !open { "locked" } else { "unlocked" };
        json!({"name": "Folio", "version": env!("CARGO_PKG_VERSION"), "platform": std::env::consts::OS, "state": state, "isUnlocked": state == "unlocked"})
    }

    fn import(&self, i: Import) -> Result<Imported, Refusal> {
        let nb = self.notebook()?;
        let on_screen = self.read(|s| s.open_page.clone());
        let log = |what: &'static str, e: &dyn std::fmt::Display| crate::diag::warn(what, &[("app", crate::diag::text(&i.app.id)), ("error", crate::diag::text(e.to_string()))]);
        let target = match (i.mode, &i.page) {
            (Mode::New, _) => None,
            (_, Some(p)) => Some(p.clone()),
            (_, None) => Some(on_screen.ok_or(Refusal::Rejected)?),
        };
        if let Some(p) = &target {
            let store = crate::opener::open_reader(&nb.db).map_err(|e| {
                log("apps: could not open the notebook", &e);
                Refusal::Failed
            })?;
            let meta = store.page_meta(p).ok().flatten().filter(|m| m.trashed_at.is_none()).ok_or(Refusal::Missing)?;
            if maker(&meta.extra) != Some(i.app.id.as_str()) {
                if i.page.is_some() {
                    return Err(Refusal::NotYours);
                }
                let title = if meta.title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { meta.title.clone() };
                if !self.question(Question::App { label: i.app.name.clone(), page: Some(title) }) {
                    return Err(Refusal::Rejected);
                }
            }
        }
        let (work, tree) = (i.clone(), target.is_none() || i.mode == Mode::Replace);
        let rx = nb.writer.run_job("app-page", move |s| write(s, &work, target.as_deref(), crate::keys::now_ms() as i64));
        match rx.recv_timeout(WRITE) {
            Ok(Ok(done)) => {
                crate::diag::info("apps: a page came in", &[("app", crate::diag::text(&i.app.id)), ("mode", i.mode.id().into()), ("blocks", done.blocks.into())]);
                self.tell(UiMsg::Applied { page_id: Some(done.page.clone()), tree_changed: tree, appearance: None });
                Ok(done)
            }
            Ok(Err(e)) => {
                log("apps: the page could not be written", &e);
                Err(Refusal::Failed)
            }
            Err(e) => {
                log("apps: the notebook did not answer", &e);
                Err(Refusal::Failed)
            }
        }
    }

    fn pages(&self, app: &App) -> Result<Vec<Value>, Refusal> {
        let nb = self.notebook()?;
        let store = crate::opener::open_reader(&nb.db).map_err(|_| Refusal::Failed)?;
        let tree = store.page_tree().map_err(|_| Refusal::Failed)?;
        Ok(tree
            .into_iter()
            .filter(|p| maker(&p.meta.extra) == Some(app.id.as_str()))
            .map(|p| {
                let info = &p.meta.extra["lastImportInfo"];
                let blocks = store.load_blocks(&p.meta.id).unwrap_or_default();
                let mut icons: Vec<&str> = blocks.iter().filter_map(|b| b.extra.get("icon").and_then(Value::as_str)).filter(|s| !s.is_empty()).collect();
                icons.sort_unstable();
                icons.dedup();
                let mut v = json!({
                    "pageId": p.meta.id, "title": p.meta.title, "emoji": p.meta.emoji, "parentId": p.meta.parent_id,
                    "blockCount": blocks.len(), "icons": icons, "importedAtMs": info["importedAtMs"], "importMode": info["importMode"],
                });
                for k in ["sourceApp", "sourceUrl"] {
                    if let Some(x) = info.get(k) {
                        v[k] = x.clone();
                    }
                }
                v
            })
            .collect())
    }
}

/// The app that sent a page.
pub fn maker(extra: &serde_json::Map<String, Value>) -> Option<&str> {
    extra.get("lastImportInfo")?.get("clientAppId")?.as_str().filter(|s| !s.is_empty())
}

fn write(store: &mut Store, i: &Import, target: Option<&str>, now: i64) -> Result<Imported> {
    let mut blocks: Vec<Block> = match &i.content {
        Content::Markdown(md) => folio_interop::markdown_to_blocks(md),
        Content::Blocks(list) => list
            .iter()
            .cloned()
            .map(|mut b| {
                // (an id of theirs could be that of another block)
                b.as_object_mut().map(|o| o.remove("id"));
                serde_json::from_value(b)
            })
            .collect::<Result<_, _>>()?,
    };
    let mut title = i.title.clone();
    // A first heading that is the title is not said twice.
    if let Some(h) = blocks.first().filter(|b| b.kind == "h1" && (title.is_empty() || b.text.trim() == title)) {
        title = h.text.trim().to_string();
        if blocks.len() > 1 {
            blocks.remove(0);
        }
    }
    for b in &mut blocks {
        b.id = crate::ids::new_block_id("app");
    }
    if blocks.is_empty() {
        blocks.push(serde_json::from_value(json!({"id": crate::ids::new_block_id("app"), "type": "paragraph", "text": ""}))?);
    }
    let made = target.is_none();
    let page = match target {
        Some(p) => {
            store.create_snapshot(p, SnapshotReason::Quill, Some(&i.app.name))?;
            p.to_string()
        }
        None => {
            let parent = i.parent.as_deref().filter(|p| store.page_meta(p).ok().flatten().is_some_and(|m| m.trashed_at.is_none()));
            store.create_page(parent, if title.is_empty() { &i.app.name } else { &title })?.id
        }
    };
    let r = (|| -> Result<()> {
        let old = store.load_blocks(&page)?;
        let mut prev = old.last().map(|b| b.id.clone());
        for b in &blocks {
            prev = Some(store.insert_block(&page, prev.as_deref(), None, b)?.id);
        }
        if made || i.mode == Mode::Replace {
            for b in &old {
                store.delete_block(&page, &b.id)?;
            }
            if !made && !title.is_empty() {
                store.rename_page(&page, &title)?;
            }
        }
        // Who changed someone else's page is not its owner from then on.
        if made || store.page_meta(&page)?.is_some_and(|m| maker(&m.extra) == Some(i.app.id.as_str())) {
            let mut info = i.from.clone();
            info.insert("clientAppId".into(), json!(i.app.id));
            info.insert("clientAppName".into(), json!(i.app.name));
            info.insert("importedAtMs".into(), json!(now));
            info.insert("importMode".into(), json!(i.mode.id()));
            store.set_page_field(&page, "lastImportInfo", Some(Value::Object(info)))?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        if made {
            let _ = store.trash_page(&page);
        }
        return Err(e);
    }
    let title = store.page_meta(&page)?.map(|m| m.title).unwrap_or_default();
    Ok(Imported { blocks: store.load_blocks(&page)?.len(), page, title })
}

// ------------------------------------------------------------------ the server

#[derive(Default)]
struct Own {
    server: Option<folio_mcp::McpServer>,
    tried: Option<Instant>,
    error: Option<String>,
}

static OWN: Mutex<Own> = Mutex::new(Own { server: None, tried: None, error: None });

fn own() -> std::sync::MutexGuard<'static, Own> {
    OWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The MCP server is about to take the port: it will answer for both.
pub fn make_way() {
    let mut o = own();
    o.server = None;
    o.tried = Some(Instant::now());
}

/// Why nothing is listening, if it is so.
pub fn trouble() -> Option<String> {
    own().error.clone()
}

/// Open the door, or close it. Then keep it open: the port may be free only later, or the MCP server may have left it.
fn tend(on: bool, mcp_has_it: bool) -> bool {
    let mut o = own();
    let before = o.error.clone();
    if !on {
        *o = Own::default();
    } else if mcp_has_it {
        (o.server, o.error) = (None, None);
    } else if o.server.is_none() && o.tried.is_none_or(|t| t.elapsed() > Duration::from_secs(if o.error.is_some() { 30 } else { 3 })) {
        o.tried = Some(Instant::now());
        match folio_mcp::McpServer::start_bridge() {
            Ok(s) => (o.server, o.error) = (Some(s), None),
            Err(e) => o.error = Some(e.to_string()),
        }
    }
    before != o.error
}

impl FolioApp {
    /// From `mcp_tick`.
    pub(crate) fn apps_tick(&mut self, cx: &mut Context<Self>) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let glue = self.quill.mcp.clone();
        let (on, has) = glue.update(cx, |g, _| g.apps_door());
        if tend(on, has) {
            glue.update(cx, |_, cx| cx.notify());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(mode: Mode, title: &str, md: &str) -> Import {
        let app = App { id: "run2doc".into(), name: "Run2Doc".into(), version: "1".into(), speaks: "1".into() };
        Import { app, title: title.into(), content: Content::Markdown(md.into()), mode, page: None, parent: None, from: Default::default() }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::create(d.path().join("n.db"), Default::default()).unwrap();
        (d, s)
    }

    fn texts(s: &Store, p: &str) -> Vec<String> {
        s.load_blocks(p).unwrap().into_iter().map(|b| b.text).collect()
    }

    #[test]
    fn a_page_comes_in_and_is_changed_by_its_app() {
        let (_d, mut s) = store();
        let a = write(&mut s, &import(Mode::New, "Acta", "# Acta\n\nUno\n\n- dos"), None, 5).unwrap();
        assert_eq!((a.title.as_str(), texts(&s, &a.page)), ("Acta", vec!["Uno".to_string(), "dos".into()]));
        assert_eq!(maker(&s.page_meta(&a.page).unwrap().unwrap().extra), Some("run2doc"));
        write(&mut s, &import(Mode::Append, "Otra", "Tres"), Some(&a.page), 6).unwrap();
        assert_eq!(texts(&s, &a.page), ["Uno", "dos", "Tres"]);
        let b = write(&mut s, &import(Mode::Replace, "Nueva", "Cuatro"), Some(&a.page), 7).unwrap();
        assert_eq!((b.title.as_str(), texts(&s, &a.page)), ("Nueva", vec!["Cuatro".to_string()]));
        assert_eq!(s.list_snapshots(&a.page).unwrap().len(), 2);
    }

    #[test]
    fn someone_elses_page_stays_so() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "Mía").unwrap().id;
        write(&mut s, &import(Mode::Append, "", "Más"), Some(&p), 1).unwrap();
        let m = s.page_meta(&p).unwrap().unwrap();
        assert_eq!((m.title.as_str(), maker(&m.extra)), ("Mía", None));
    }

    #[test]
    fn blocks_as_they_are() {
        let (_d, mut s) = store();
        let mut i = import(Mode::New, "", "");
        i.content = Content::Blocks(vec![json!({"id": "x", "type": "h1", "text": "Hola"}), json!({"type": "todo", "text": "a", "checked": true})]);
        let p = write(&mut s, &i, None, 1).unwrap();
        let b = s.load_blocks(&p.page).unwrap();
        assert_eq!((p.title.as_str(), b.len(), b[0].checked), ("Hola", 1, Some(true)));
    }

    #[test]
    fn prefs() {
        let mut a = Apps { on: true, ..Default::default() };
        a.known.insert("x".into(), Known { name: "X".into(), version: "1".into(), speaks: "2".into() });
        assert_eq!(Apps::of(Some(&a.to_json())), a);
        assert_eq!(Apps::of(None), Apps::default());
    }
}
