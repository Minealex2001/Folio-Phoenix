//! The set-up flow: choose what Quill thinks with. Three ways, as the owner decided (CLAUDE.md, «Quill»):
//! Folio's own engine (nothing to install: the «este equipo puede / no puede» verdict, the recommended
//! model, its download with progress, pause and resume, and a test that shows the first-load warm-up);
//! a local server the user already runs (Ollama / LM Studio: detect, pick a model, test); or the user's own
//! key for OpenAI, Claude or Gemini (key field, pick a model, test). The old app had a provider list in
//! Ajustes with the key in plain text; here the key goes to the system keyring (`keys.rs`).
//!
//! The flow adds a connection, or changes one (`Setup::editing`: «Cambiar…» in Ajustes, «Cambiar la clave» in
//! the chat): its key (one keyring entry per connection), region, address, name and, with a key, the models the
//! chip offers for it (several can be ticked).

use web_time::Duration;

use folio_llm::{LlmError, ProviderKind, Region};
use folio_ui::forms::{RadioCard, Segmented};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::surfaces::CalloutTone;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Task, div, px, relative};

use super::backend::{self, ProviderSetup};
use super::engine_impl::{self, DlView, Verdict};
use super::keys::{self, KeyPlace, KeyRef};
use super::service::{AfterConsent, QuillEvent, QuillHub, needs_consent};
use super::view::run_blocking;

/// The three ways (and the test provider in debug builds with `FOLIO_QUILL_FAKE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Engine,
    Server,
    Key,
    /// GitHub Copilot through the user's own Copilot CLI (`setup_copilot.rs`).
    Copilot,
    Fake,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Choose,
    Detail,
}

#[derive(Default)]
pub struct Setup {
    /// The connection being changed (`None`: adding one).
    pub editing: Option<super::prefs::Connection>,
    /// The id the key is saved under: the edited connection's, or a fresh one for the connection being added.
    pub conn_id: String,
    /// A key was saved under `conn_id` for a connection not added yet (removed if the flow is left).
    orphan_key: Option<KeyRef>,
    /// With a key: the models ticked for the chip (`model` is the one «Probar» tries and «Usar» picks).
    pub enabled: Vec<String>,
    pub stage: Stage,
    pub path: Option<Path>,
    /// Bumped on every stage change (replays the entrance) and to drop stale answers.
    pub epoch: usize,
    // engine
    pub verdict: Option<Verdict>,
    pub engine_model: Option<String>,
    // local servers: (kind, address, models or why not)
    pub scanning: bool,
    pub servers: Vec<(ProviderKind, String, Result<Vec<String>, String>)>,
    pub server: Option<ProviderKind>,
    // own key
    pub key_kind: Option<ProviderKind>,
    pub key_place: Option<KeyPlace>,
    pub key_busy: bool,
    pub key_error: Option<String>,
    /// The region chosen for providers that offer several (`ProviderKind::regions`).
    pub region: Option<Region>,
    /// «Avanzado» is open.
    pub advanced: bool,
    /// What the «Dirección del servidor» field holds (the official address, or the user's own).
    pub custom_url: String,
    /// Why that address cannot be used.
    pub url_error: Option<String>,
    /// OpenAI's EU endpoint refused the key (likely not from a project with European residency): offer the global
    /// region, which only the user switches to.
    pub eu_refused: bool,
    /// All models offered: the recommended ones first (see `recommended`), then the rest.
    pub models: Vec<String>,
    /// The recommended models the picker shows first, with their note (`models::curated`).
    pub recommended: Vec<(String, &'static str)>,
    pub models_busy: bool,
    /// Bumped by every model listing, to drop the answer of an older one.
    list_epoch: usize,
    pub models_error: Option<String>,
    /// The model picked in this flow.
    pub model: String,
    // test
    pub testing: bool,
    pub test_step: String,
    pub test: Option<Result<String, String>>,
    // GitHub Copilot
    pub copilot: super::setup_copilot::CopilotState,
    /// Inside the card of the first use: the provider and the way are picked there, and the name waits for Ajustes.
    pub inline: bool,
    pub(crate) work: Option<Task<()>>,
    poll: Option<Task<()>>,
}

/// The way of the set-up flow a provider belongs to.
pub fn path_of(kind: ProviderKind) -> Path {
    match kind {
        ProviderKind::Embedded => Path::Engine,
        ProviderKind::Ollama | ProviderKind::LmStudio => Path::Server,
        ProviderKind::Fake => Path::Fake,
        ProviderKind::Copilot => Path::Copilot,
        _ => Path::Key,
    }
}

impl Setup {
    /// Adding (`editing` `None`: from the first step, or straight at `path`), or changing `editing`.
    pub fn start(path: Option<Path>, prefs: &super::prefs::QuillPrefs, editing: Option<&super::prefs::Connection>) -> Self {
        let mut s = Self { path, ..Default::default() };
        match editing {
            Some(c) => {
                s.path = Some(path_of(c.kind));
                s.stage = Stage::Detail;
                s.conn_id = c.id.clone();
                s.editing = Some(c.clone());
                s.enabled = c.models.clone();
                s.model = match &prefs.active {
                    Some(a) if a.connection == c.id => a.model.clone(),
                    _ => c.models.first().cloned().unwrap_or_default(),
                };
                if c.kind.needs_key() {
                    s.key_kind = Some(c.kind);
                }
                if c.is_local_server() {
                    s.server = Some(c.kind);
                }
            }
            None => {
                s.conn_id = super::prefs::new_id();
                if path.is_some() {
                    s.stage = Stage::Detail;
                }
            }
        }
        s
    }

    /// The key reference of the connection being added or changed.
    pub fn key_ref(&self, kind: ProviderKind) -> KeyRef {
        KeyRef { id: self.conn_id.clone(), kind, legacy: self.editing.as_ref().is_some_and(|c| c.legacy_key && c.kind == kind) }
    }

    /// The key saved for a connection that was never added (the flow is being left).
    pub fn take_orphan_key(&mut self) -> Option<KeyRef> {
        self.orphan_key.take()
    }

    /// The provider's official address for the chosen region.
    pub fn official_url(&self, kind: ProviderKind) -> String {
        self.region.and_then(|r| kind.region_base_url(r)).unwrap_or(kind.default_base_url()).to_string()
    }

    /// The address the key step talks to: the official one, or the user's own (checked).
    pub fn key_url(&self, kind: ProviderKind) -> Result<String, &'static str> {
        let official = self.official_url(kind);
        let typed = self.custom_url.trim().trim_end_matches('/');
        if typed.is_empty() || typed == official {
            Ok(official)
        } else {
            super::prefs::check_server_url(typed)
        }
    }

    pub fn cancel_work(&mut self) {
        self.work = None;
        self.poll = None;
        self.testing = false;
        self.copilot.stop_login();
    }

    pub(crate) fn kind(&self) -> Option<ProviderKind> {
        match self.path? {
            Path::Engine => Some(ProviderKind::Embedded),
            Path::Server => self.server,
            Path::Key => self.key_kind,
            Path::Copilot => Some(ProviderKind::Copilot),
            Path::Fake => Some(ProviderKind::Fake),
        }
    }
}

fn path_label(p: Path) -> &'static str {
    match p {
        Path::Engine => folio_i18n::tr_static!("quillui-setup-p-engine"),
        Path::Server => folio_i18n::tr_static!("quillui-setup-p-server"),
        Path::Key => folio_i18n::tr_static!("quillui-setup-p-key"),
        Path::Copilot => folio_i18n::tr_static!("quillui-setup-p-copilot"),
        Path::Fake => folio_i18n::tr_static!("quillui-setup-p-fake"),
    }
}

impl QuillHub {
    /// Run when the flow opens or moves to a path's detail: start what that stage needs.
    pub(crate) fn setup_enter(&mut self, cx: &mut Context<Self>) {
        self.setup.epoch += 1;
        self.setup.test = None;
        self.setup.testing = false;
        if self.setup.stage != Stage::Detail {
            return;
        }
        match self.setup.path {
            Some(Path::Engine) => self.setup_engine(cx),
            Some(Path::Server) => self.setup_scan(cx),
            Some(Path::Key) => {
                let kind = *self.setup.key_kind.get_or_insert(super::service::cloud_kinds()[0]);
                self.setup_key_kind(kind, cx);
            }
            Some(Path::Copilot) => self.setup_copilot_enter(cx),
            Some(Path::Fake) => {
                self.setup.models = backend::fake_models();
                if self.setup.model.is_empty() || !self.setup.models.contains(&self.setup.model) {
                    self.setup.model = self.prefs.model_for(ProviderKind::Fake);
                    if self.setup.model.is_empty() {
                        self.setup.model = "fake".into();
                    }
                }
            }
            None => {}
        }
    }

    /// Start over at `path` inside the first use's card (`onboarding/quill.rs`), with no dialog.
    pub(crate) fn setup_inline(&mut self, path: Path, cx: &mut Context<Self>) {
        self.close_setup(cx);
        // Bumped from the old one: answers on their way to it are dropped.
        let epoch = self.setup.epoch;
        self.setup = Setup { inline: true, epoch, ..Setup::start(Some(path), &self.prefs, None) };
        self.setup_name_reset(cx);
        self.setup_enter(cx);
        cx.notify();
    }

    /// «Usar…» would work now.
    pub(crate) fn setup_ready(&self) -> bool {
        self.setup_target().is_some() && self.setup_can_finish()
    }

    /// What the way picked in the first use's card needs: the same blocks as the dialog. The engine's is drawn there.
    pub(crate) fn setup_inline_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        match self.setup.path {
            Some(Path::Server) => self.setup_server_body(t, cx),
            Some(Path::Key) => self.setup_key_body(t, cx),
            Some(Path::Copilot) => self.setup_copilot_body(t, cx),
            Some(Path::Fake) => self.setup_models_list(t, cx),
            _ => div().into_any_element(),
        }
    }

    pub(crate) fn setup_choose(&mut self, p: Path, cx: &mut Context<Self>) {
        self.setup.path = Some(p);
        cx.notify();
    }

    pub(crate) fn setup_next(&mut self, cx: &mut Context<Self>) {
        if self.setup.path.is_none() {
            return;
        }
        self.setup.stage = Stage::Detail;
        self.setup.model.clear();
        self.setup_enter(cx);
        cx.notify();
    }

    pub(crate) fn setup_back(&mut self, cx: &mut Context<Self>) {
        self.setup.cancel_work();
        self.setup.stage = Stage::Choose;
        self.setup.epoch += 1;
        cx.notify();
    }

    // -- engine --

    fn setup_engine(&mut self, cx: &mut Context<Self>) {
        let epoch = self.setup.epoch;
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let v = run_blocking(engine_impl::verdict).await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch {
                    return;
                }
                let current = this.prefs.model_for(ProviderKind::Embedded);
                this.setup.engine_model = if !current.is_empty() { Some(current) } else { v.recommended.as_ref().map(|m| m.id.clone()) };
                if let Some(m) = &this.setup.engine_model {
                    this.setup.model = m.clone();
                }
                this.setup.verdict = Some(v);
                this.setup_poll_downloads(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// While a model downloads, repaint four times a second.
    pub(crate) fn setup_poll_downloads(&mut self, cx: &mut Context<Self>) {
        self.setup.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let go = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.setup_presence.is_open() || engine_impl::any_downloading()
                    })
                    .unwrap_or(false);
                if !go {
                    break;
                }
            }
        }));
    }

    pub(crate) fn setup_download(&mut self, id: String, cx: &mut Context<Self>) {
        crate::threads::spawn(move || engine_impl::download(&id));
        self.setup_poll_downloads(cx);
        cx.notify();
    }

    pub(crate) fn setup_pause(&mut self, cx: &mut Context<Self>) {
        crate::threads::spawn(engine_impl::pause);
        cx.notify();
    }

    // -- local servers --

    pub(crate) fn setup_scan(&mut self, cx: &mut Context<Self>) {
        self.setup.scanning = true;
        self.setup.servers.clear();
        let epoch = self.setup.epoch;
        // The edited connection's address, else the one of a saved connection of that server, else the default.
        let only = self.setup.editing.as_ref().map(|c| c.kind);
        let urls: Vec<(ProviderKind, String)> = [ProviderKind::Ollama, ProviderKind::LmStudio]
            .into_iter()
            .filter(|k| only.is_none_or(|o| o == *k))
            .map(|k| {
                let c = self.setup.editing.clone().filter(|c| c.kind == k).or_else(|| self.prefs.connections.iter().find(|c| c.kind == k).cloned());
                (k, c.map(|c| c.base_url()).unwrap_or_else(|| k.default_base_url().to_string()))
            })
            .collect();
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let found = crate::threads::job_for("folio-quill-io", move || async move {
                let mut out = Vec::new();
                for (kind, url) in urls {
                    let res = backend::list_models(kind, &url, None).await.map_err(|e| e.message);
                    // the provider already logged the request; this says what the scan found
                    crate::diag::debug("quill: local server lookup", &[("provider", kind.id().into()), ("found", res.is_ok().into()), ("models", res.as_ref().map(|m| m.len()).unwrap_or(0).into())]);
                    out.push((kind, url, res));
                }
                out
            })
            .await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch {
                    return;
                }
                this.setup.scanning = false;
                let current = this.setup.server.or(this.prefs.provider).filter(|k| matches!(k, ProviderKind::Ollama | ProviderKind::LmStudio));
                let first_ok = found.iter().find(|(_, _, r)| r.as_ref().is_ok_and(|m| !m.is_empty())).map(|f| f.0);
                this.setup.server = current.filter(|c| found.iter().any(|f| f.0 == *c && f.2.is_ok())).or(first_ok);
                this.setup.servers = found;
                this.setup_pick_server_model(cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn setup_pick_server_model(&mut self, _cx: &mut Context<Self>) {
        let Some(kind) = self.setup.server else { return };
        let models: Vec<String> = self.setup.servers.iter().find(|s| s.0 == kind).and_then(|s| s.2.clone().ok()).unwrap_or_default();
        let current = if models.contains(&self.setup.model) { self.setup.model.clone() } else { self.prefs.model_for(kind) };
        self.setup.model = if models.contains(&current) { current } else { models.first().cloned().unwrap_or_default() };
        self.setup.models = models;
    }

    pub(crate) fn setup_server(&mut self, kind: ProviderKind, cx: &mut Context<Self>) {
        self.setup.server = Some(kind);
        self.setup.test = None;
        self.setup_pick_server_model(cx);
        cx.notify();
    }

    // -- own key --

    pub(crate) fn setup_key_kind(&mut self, kind: ProviderKind, cx: &mut Context<Self>) {
        // A key saved for another provider while adding is not this one's: it goes.
        if let Some(r) = self.setup.orphan_key.take_if(|r| r.kind != kind) {
            crate::threads::spawn(move || keys::delete(&r));
        }
        let from = self.setup.editing.clone().filter(|c| c.kind == kind);
        self.setup.key_kind = Some(kind);
        self.setup.key_error = None;
        self.setup.models.clear();
        self.setup.models_error = None;
        self.setup.test = None;
        if from.is_none() {
            self.setup.model.clear();
            self.setup.enabled.clear();
        }
        self.setup.recommended.clear();
        self.setup.region = from.as_ref().and_then(|c| c.region_for()).or_else(|| kind.default_region());
        self.setup.url_error = None;
        self.setup.eu_refused = false;
        let custom = from.as_ref().and_then(|c| c.custom_url());
        self.setup.advanced = custom.is_some();
        self.setup.custom_url = custom.unwrap_or_else(|| self.setup.official_url(kind));
        let url = self.setup.custom_url.clone();
        self.url_field.update(cx, |f, cx| f.set_value(&url, cx));
        self.key_field.update(cx, |f, cx| f.clear(cx));
        let epoch = self.setup.epoch;
        let r = self.setup.key_ref(kind);
        self.setup.key_place = keys::known(&r.id);
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let id = r.id.clone();
            let has = run_blocking(move || keys::load(&r).is_some()).await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch || this.setup.key_kind != Some(kind) {
                    return;
                }
                this.setup.key_place = if has { keys::known(&id) } else { None };
                if has {
                    this.setup_list_key_models(cx);
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(crate) fn setup_save_key(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.setup.key_kind else { return };
        let key = zeroize::Zeroizing::new(self.key_field.read(cx).value().trim().to_string());
        if key.is_empty() {
            self.setup.key_error = Some(folio_i18n::tr!("quillui-setup-key-first"));
            self.key_field.update(cx, |f, cx| f.fail(cx));
            cx.notify();
            return;
        }
        self.setup.key_busy = true;
        self.setup.key_error = None;
        cx.notify();
        let r = self.setup.key_ref(kind);
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let saved = r.clone();
            let res = run_blocking(move || keys::save(&r, &key)).await;
            this.update(cx, |this, cx| {
                this.setup.key_busy = false;
                match res {
                    Ok(place) => {
                        this.setup.key_place = Some(place);
                        if this.setup.editing.is_none() {
                            this.setup.orphan_key = Some(saved);
                        }
                        this.key_field.update(cx, |f, cx| f.clear(cx));
                        this.setup_list_key_models(cx);
                    }
                    Err(e) => {
                        crate::diag::warn("quill: could not save key", &[("provider", kind.id().into()), ("error", crate::diag::text(&e))]);
                        this.setup.key_error = Some(e)
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub(crate) fn setup_forget_key(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.setup.key_kind else { return };
        self.setup.key_place = None;
        self.setup.models.clear();
        self.setup.test = None;
        let r = self.setup.key_ref(kind);
        self.setup.orphan_key = None;
        crate::threads::spawn(move || keys::delete(&r));
        cx.notify();
    }

    /// The provider's models, with the saved key. A rejected key shows here, before anything is asked.
    fn setup_list_key_models(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.setup.key_kind else { return };
        if self.setup.key_place.is_none() {
            return;
        }
        let url = match self.setup.key_url(kind) {
            Ok(u) => u,
            Err(e) => {
                self.setup.url_error = Some(e.into());
                self.setup.advanced = true;
                cx.notify();
                return;
            }
        };
        self.setup.models_busy = true;
        self.setup.models_error = None;
        self.setup.url_error = None;
        self.setup.list_epoch += 1;
        let (epoch, list_epoch) = (self.setup.epoch, self.setup.list_epoch);
        let url_used = url.clone();
        let r = self.setup.key_ref(kind);
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let res = crate::threads::job_for("folio-quill-io", move || async move {
                let key = keys::load(&r);
                backend::list_models(kind, &url, key.as_deref().map(|s| s.as_str())).await
            })
            .await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch || this.setup.list_epoch != list_epoch || this.setup.key_kind != Some(kind) {
                    return;
                }
                this.setup.models_busy = false;
                this.setup.eu_refused = matches!(&res, Err(e) if super::service::eu_key_refused(kind, &url_used, e.kind));
                match &res {
                    Ok(list) => crate::diag::info("quill: key checked with the model list", &[("provider", kind.id().into()), ("models", list.len().into())]),
                    Err(e) => crate::diag::warn("quill: model list with that key failed", &[("provider", kind.id().into()), ("kind", "list".into()), ("detail", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message))), ("refused_by_region", this.setup.eu_refused.into())]),
                }
                let picker = match res {
                    Ok(list) => super::models::picker(kind, Some(&chat_models(kind, list)), &this.setup.model),
                    Err(e) => {
                        this.setup.models_error = Some(e.message);
                        super::models::picker(kind, None, &this.setup.model)
                    }
                };
                this.setup.models = picker.all().cloned().collect();
                this.setup.recommended = picker.recommended;
                // Adding: the recommended model starts ticked. Changing: the ticked ones stay.
                if this.setup.enabled.is_empty() && !picker.selected.is_empty() {
                    this.setup.enabled.push(picker.selected.clone());
                }
                if this.setup.model.is_empty() || !this.setup.enabled.contains(&this.setup.model) {
                    this.setup.model = this.setup.enabled.first().cloned().unwrap_or(picker.selected);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    // -- test and finish --

    /// A model row: the model «Probar» tries and «Usar» picks (with a key it is also ticked for the chip).
    pub(crate) fn setup_pick_model(&mut self, m: String, cx: &mut Context<Self>) {
        if self.setup.path == Some(Path::Key) && !self.setup.enabled.contains(&m) {
            self.setup.enabled.push(m.clone());
        }
        self.setup.model = m;
        self.setup.test = None;
        cx.notify();
    }

    /// A model's tick (with a key): offered in the chip or not. At least one stays ticked; unticking the chosen
    /// one moves the choice to another ticked one.
    pub(crate) fn setup_toggle_model(&mut self, m: String, cx: &mut Context<Self>) {
        match self.setup.enabled.iter().position(|x| *x == m) {
            Some(i) if self.setup.enabled.len() > 1 => {
                self.setup.enabled.remove(i);
                if self.setup.model == m {
                    self.setup.model = self.setup.enabled.first().cloned().unwrap_or_default();
                    self.setup.test = None;
                }
            }
            Some(_) => {}
            None => {
                self.setup.enabled.push(m.clone());
                if self.setup.model.is_empty() {
                    self.setup.model = m;
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn setup_target(&self) -> Option<ProviderSetup> {
        let kind = self.setup.kind()?;
        if self.setup.model.is_empty() {
            return None;
        }
        let base_url = match kind {
            ProviderKind::Ollama | ProviderKind::LmStudio => {
                self.setup.servers.iter().find(|s| s.0 == kind).map(|s| s.1.clone()).unwrap_or_else(|| kind.default_base_url().into())
            }
            k if k.needs_key() => self.setup.key_url(k).ok()?,
            ProviderKind::Copilot => self.setup.copilot.host.clone(),
            _ => kind.default_base_url().into(),
        };
        Some(ProviderSetup { kind, base_url, model: self.setup.model.clone(), key: self.setup.key_ref(kind), context: None })
    }

    /// «Probar»: a tiny request (nothing of the notebook). A cloud provider asks for consent first.
    pub(crate) fn setup_test(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.setup_target() else { return };
        if needs_consent(target.kind) && !self.prefs.has_consent(target.kind) {
            self.ask_consent(target.kind, AfterConsent::Test, cx);
            return;
        }
        self.setup.testing = true;
        self.setup.test = None;
        self.setup.test_step = folio_i18n::tr!("quillui-setup-connecting");
        self.setup.eu_refused = false;
        let (test_kind, test_url) = (target.kind, target.base_url.clone());
        let engine = self.engine.handle();
        let epoch = self.setup.epoch;
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Result<String, Result<String, LlmError>>>();
        crate::threads::job("folio-quill-test", move || async move {
            let tx2 = tx.clone();
            let mut step = |s: &str| {
                let _ = tx2.unbounded_send(Ok(s.to_string()));
            };
            let started = web_time::Instant::now();
            crate::diag::info("quill: test connection", &[("provider", target.kind.id().into()), ("model", crate::diag::text(&target.model)), ("host", crate::diag::text(folio_llm_host(&target.base_url)))]);
            let res = backend::test_provider(&target, &engine, &mut step).await;
            match &res {
                Ok(_) => crate::diag::info("quill: connection responds", &[("provider", target.kind.id().into()), ("ms", started.elapsed().into())]),
                Err(e) => crate::diag::warn("quill: connection test failed", &[("provider", target.kind.id().into()), ("model", crate::diag::text(&target.model)), ("kind", "test".into()), ("detail", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message))), ("ms", started.elapsed().into())]),
            }
            let _ = tx.unbounded_send(Err(res));
        });
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            use futures::StreamExt;
            while let Some(m) = rx.next().await {
                let done = this
                    .update(cx, |this, cx| {
                        if this.setup.epoch != epoch {
                            return true;
                        }
                        let done = match m {
                            Ok(step) => {
                                this.setup.test_step = step;
                                false
                            }
                            Err(res) => {
                                this.setup.testing = false;
                                if let Err(e) = &res {
                                    this.setup.eu_refused = super::service::eu_key_refused(test_kind, &test_url, e.kind);
                                }
                                this.setup.test = Some(res.map_err(|e| e.message));
                                true
                            }
                        };
                        cx.notify();
                        done
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// The «Nombre» field shows the edited connection's own name (empty: the default one is used).
    pub(crate) fn setup_name_reset(&mut self, cx: &mut Context<Self>) {
        let name = self.setup.editing.as_ref().map(|c| c.name.clone()).unwrap_or_default();
        self.conns.name_field.update(cx, |f, cx| f.set_value(&name, cx));
    }

    /// The connection the flow would save: the edited one changed, or a new one (a local server already saved at
    /// the same address is the same connection; Folio's engine is always the built-in one).
    pub(crate) fn setup_connection(&self, cx: &gpui::App) -> Option<(super::prefs::Connection, String)> {
        use super::prefs::{Connection, ENGINE_ID, FAKE_ID};
        let target = self.setup_target()?;
        let (kind, model, url) = (target.kind, target.model.clone(), target.base_url.clone());
        let name = self.conns.name_field.read(cx).value().trim().to_string();
        let mut c = match (&self.setup.editing, kind) {
            (_, ProviderKind::Embedded) => return Some((Connection::engine(), model)),
            (Some(e), _) if e.kind == kind => e.clone(),
            // one Copilot connection: the CLI's own sign-in is the account
            (_, ProviderKind::Copilot) => self.prefs.connections.iter().find(|c| c.kind == ProviderKind::Copilot).cloned().unwrap_or_else(|| Connection { id: self.setup.conn_id.clone(), ..Connection::new(ProviderKind::Copilot) }),
            (_, ProviderKind::Fake) => self.prefs.connection(FAKE_ID).unwrap_or(Connection { id: FAKE_ID.into(), ..Connection::new(kind) }),
            (_, k) if matches!(k, ProviderKind::Ollama | ProviderKind::LmStudio) => {
                self.prefs.connections.iter().find(|c| c.kind == k && c.base_url() == url).cloned().unwrap_or_else(|| Connection { id: self.setup.conn_id.clone(), ..Connection::new(k) })
            }
            (_, k) => Connection { id: self.setup.conn_id.clone(), ..Connection::new(k) },
        };
        debug_assert!(c.id != ENGINE_ID);
        c.name = name;
        if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) {
            c.url = if url == kind.default_base_url() { String::new() } else { url };
            if !c.models.contains(&model) {
                c.models.insert(0, model.clone());
            }
        } else if kind.needs_key() {
            // An official address (of any region) is saved as its region, never as an address of the user's own.
            if super::prefs::is_official(kind, &url) {
                c.url.clear();
                c.region = Region::of_url(&url).filter(|r| kind.regions().contains(r)).or(self.setup.region.filter(|r| kind.regions().contains(r)));
            } else {
                c.url = url;
                // The region chosen stays, for when the address is reset.
                c.region = self.setup.region.filter(|r| kind.regions().contains(r));
            }
            c.models = self.setup.enabled.clone();
            if !c.models.contains(&model) {
                c.models.insert(0, model.clone());
            }
        } else if !c.models.contains(&model) {
            c.models.push(model.clone());
        }
        if kind == ProviderKind::Copilot {
            // the GitHub Enterprise host (empty: github.com)
            c.url = target.base_url.clone();
        }
        Some((c, model))
    }

    /// «Usar …» (adding: the new connection becomes the one in use) or «Guardar» (changing: the one in use stays,
    /// unless it was this connection, which then uses the model chosen here).
    pub(crate) fn setup_finish(&mut self, cx: &mut Context<Self>) {
        let Some((conn, model)) = self.setup_connection(cx) else { return };
        let adding = self.setup.editing.is_none();
        let was_active = self.prefs.active.as_ref().is_some_and(|a| self.setup.editing.as_ref().is_some_and(|e| e.id == a.connection));
        let kind = conn.kind;
        let id = conn.id.clone();
        let name = conn.display_name();
        let is_engine = id == super::prefs::ENGINE_ID;
        self.change_prefs(
            |p| {
                p.enabled = true;
                if !is_engine {
                    p.upsert_connection(conn);
                }
                if adding || was_active || is_engine || p.active.is_none() {
                    p.set_active(&id, &model);
                }
            },
            cx,
        );
        // The key now belongs to a saved connection.
        self.setup.orphan_key = None;
        self.conns.active_epoch += 1;
        crate::diag::info(if adding { "quill: connection added" } else { "quill: connection changed" }, &[("provider", kind.id().into())]);
        self.close_setup(cx);
        let message = if adding || was_active || is_engine {
            folio_i18n::tr!("quillui-setup-toast-uses", model = super::service::model_display(kind, &model).as_str(), name = name.as_str())
        } else {
            folio_i18n::tr!("quillui-setup-toast-saved", name = name.as_str())
        };
        cx.emit(QuillEvent::Toast { message, error: false });
    }

    // -- render --

    pub(crate) fn render_setup(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.setup_presence.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let leaving = !self.setup_presence.is_open();
        let editing = self.setup.editing.clone();
        let (title, subtitle): (SharedString, SharedString) = match (self.setup.stage, self.setup.path) {
            _ if editing.as_ref().is_some_and(|e| e.id != super::prefs::ENGINE_ID) => {
                let e = editing.clone().unwrap_or_else(super::prefs::Connection::engine);
                let what = match e.kind {
                    ProviderKind::Copilot => folio_i18n::tr_static!("quillui-setup-what-copilot"),
                    ProviderKind::Ollama | ProviderKind::LmStudio => folio_i18n::tr_static!("quillui-setup-what-server"),
                    _ => folio_i18n::tr_static!("quillui-setup-what-key"),
                };
                (folio_i18n::tr!("quillui-setup-change-title", name = e.display_name().as_str()).into(), folio_i18n::tr!("quillui-setup-change-sub", kind = e.kind.label(), what = what).into())
            }
            (Stage::Choose, _) | (_, None) => (folio_i18n::tr!("quillui-setup-add-title").into(), folio_i18n::tr!("quillui-setup-add-sub").into()),
            (Stage::Detail, Some(p)) => (path_label(p).into(), match p {
                Path::Engine => folio_i18n::tr_static!("quillui-setup-d-engine"),
                Path::Server => folio_i18n::tr_static!("quillui-setup-d-server"),
                Path::Key => folio_i18n::tr_static!("quillui-setup-d-key"),
                Path::Copilot => folio_i18n::tr_static!("quillui-setup-d-copilot"),
                Path::Fake => folio_i18n::tr_static!("quillui-setup-d-fake"),
            }.into()),
        };
        let body = match (self.setup.stage, self.setup.path) {
            (Stage::Detail, Some(Path::Engine)) => self.setup_engine_body(&t, cx),
            (Stage::Detail, Some(Path::Server)) => self.setup_server_body(&t, cx),
            (Stage::Detail, Some(Path::Key)) => self.setup_key_body(&t, cx),
            (Stage::Detail, Some(Path::Copilot)) => self.setup_copilot_body(&t, cx),
            (Stage::Detail, Some(Path::Fake)) => self.setup_models_list(&t, cx),
            _ => self.setup_choose_body(&t, cx),
        };
        let body = fade_in(div().flex().flex_col().gap(t.space_3).child(body), replay_id("quill-setup-stage", self.setup.epoch), &t);
        let mut d = Dialog::new(title)
            .subtitle(subtitle)
            .icon(if self.setup.path == Some(Path::Copilot) && self.setup.stage == Stage::Detail { IconName::BrandCopilot } else { IconName::Sparkles }, false)
            .width(px(600.))
            .layer(true)
            .leaving(leaving)
            .epoch(self.setup_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close_setup(cx)))
            .child(body);
        match self.setup.stage {
            Stage::Choose => {
                d = d
                    .action(Button::new("quill-setup-cancel", folio_i18n::tr_static!("quillui-setup-b-cancel")).ghost().on_click(cx.listener(|this, _, _, cx| this.close_setup(cx))))
                    .action(
                        Button::new("quill-setup-next", folio_i18n::tr_static!("quillui-setup-b-continue"))
                            .primary()
                            .disabled(self.setup.path.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.setup_next(cx))),
                    );
            }
            Stage::Detail => {
                let ready = self.setup_target().is_some() && self.setup_can_finish();
                let use_label = match (self.setup.path, &editing) {
                    (Some(Path::Engine), _) => folio_i18n::tr!("quillui-setup-use-engine"),
                    (_, Some(_)) => folio_i18n::tr!("common-save"),
                    _ => match self.setup_connection(cx) {
                        Some((c, _)) => folio_i18n::tr!("quillui-setup-use-named", name = c.display_name().as_str()),
                        None => match self.setup.kind() {
                            Some(k) => folio_i18n::tr!("quillui-setup-use-named", name = k.label()),
                            None => folio_i18n::tr!("quillui-setup-use"),
                        },
                    },
                };
                let back = if editing.is_some() {
                    Button::new("quill-setup-back", folio_i18n::tr_static!("quillui-setup-b-cancel")).ghost().on_click(cx.listener(|this, _, _, cx| this.close_setup(cx)))
                } else {
                    Button::new("quill-setup-back", folio_i18n::tr_static!("quillui-setup-b-back")).ghost().icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.setup_back(cx)))
                };
                d = d
                    .action(back)
                    .action(
                        Button::new("quill-setup-test", if self.setup.testing { folio_i18n::tr_static!("quillui-setup-b-testing") } else { folio_i18n::tr_static!("quillui-setup-b-test") })
                            .outline()
                            .disabled(!ready || self.setup.testing)
                            .on_click(cx.listener(|this, _, _, cx| this.setup_test(cx))),
                    )
                    .action(Button::new("quill-setup-use", use_label).primary().disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.setup_finish(cx))));
            }
        }
        Some(d.into_any_element())
    }

    fn setup_can_finish(&self) -> bool {
        match self.setup.path {
            Some(Path::Engine) => self.setup.engine_model.as_deref().is_some_and(engine_impl::model_ready),
            Some(Path::Key) => self.setup.key_place.is_some() && !self.setup.enabled.is_empty(),
            Some(Path::Copilot) => self.setup.copilot.step == super::setup_copilot::Step::Ready,
            _ => true,
        }
    }

    fn setup_choose_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_2);
        let mut paths = vec![
            (Path::Engine, IconName::Zap, folio_i18n::tr_static!("quillui-setup-p-engine"), folio_i18n::tr_static!("quillui-setup-c-engine"), Some(folio_i18n::tr_static!("quillui-setup-recommended-f"))),
            (Path::Server, IconName::Monitor, folio_i18n::tr_static!("quillui-setup-p-server"), folio_i18n::tr_static!("quillui-setup-c-server"), Some(folio_i18n::tr_static!("quillui-setup-recommended-f"))),
            (Path::Key, IconName::KeyRound, folio_i18n::tr_static!("quillui-setup-p-key"), folio_i18n::tr_static!("quillui-setup-c-key"), None),
            (Path::Copilot, IconName::BrandCopilot, folio_i18n::tr_static!("quillui-setup-p-copilot"), folio_i18n::tr_static!("quillui-setup-c-copilot"), None),
        ];
        if cfg!(target_arch = "wasm32") {
            paths.retain(|p| p.0 == Path::Key);
        }
        if super::service::fake_mode() {
            paths.push((Path::Fake, IconName::Puzzle, folio_i18n::tr_static!("quillui-setup-p-fake"), folio_i18n::tr_static!("quillui-setup-c-fake"), None));
        }
        for (i, (p, icon, title, desc, chip)) in paths.into_iter().enumerate() {
            let mut card = RadioCard::new(("quill-setup-path", i), icon, title, desc, self.setup.path == Some(p))
                .on_select(cx.listener(move |this, _, _, cx| this.setup_choose(p, cx)));
            if let Some(c) = chip {
                card = card.chip(c);
            }
            col = col.child(card);
        }
        col.child(
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .pt(t.space_1)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child(Icon::new(IconName::ShieldCheck).size(t.icon_xs).color(t.text_faint))
                .child(folio_i18n::tr!("quillui-setup-index-local")),
        )
        .into_any_element()
    }

    fn setup_engine_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = self.setup.verdict.clone() else {
            return busy_line(t, folio_i18n::tr_static!("quillui-setup-checking")).into_any_element();
        };
        let mut col = div().flex().flex_col().gap(t.space_3);
        let tone = if v.can { CalloutTone::Accent } else { CalloutTone::Warning };
        let icon = if v.can { IconName::CircleCheck } else { IconName::TriangleAlert };
        col = col.child(
            Callout::new().tone(tone).icon(icon).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(match (v.can, v.hardware.is_empty()) {
                        (true, _) => folio_i18n::tr_static!("quillui-setup-can"),
                        // No hardware read: the engine itself is missing or did not answer.
                        (false, true) => folio_i18n::tr_static!("quillui-setup-engine-missing"),
                        (false, false) => folio_i18n::tr_static!("quillui-setup-cannot"),
                    }))
                    .child(div().text_color(t.text_muted).child(v.why.clone()))
                    .children((!v.hardware.is_empty()).then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(v.hardware.clone()))),
            ),
        );
        let Some(rec) = v.recommended.clone() else {
            col = col.child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("quillui-setup-try-other")));
            // «Solo en segundo plano»: the search model still runs on the processor.
            if let Some(e) = v.embedding.clone() {
                let ready = engine_impl::model_ready(&e.id);
                col = col.child(self.setup_embedding_block(t, &e, cx));
                if !ready {
                    col = col.child(crate::model_source_ui::compact(cx));
                }
            }
            return col.into_any_element();
        };
        let id = self.setup.engine_model.clone().unwrap_or(rec.id.clone());
        let model = engine_impl::catalog().into_iter().find(|m| m.id == id).unwrap_or(rec.clone());
        col = col.child(model_download_row(t, &model, id == rec.id, cx, "quill-setup-dl"));
        // A network that does not reach Hugging Face: import the file, or the organisation's mirror.
        if !engine_impl::model_ready(&model.id) {
            col = col.child(crate::model_source_ui::compact(cx));
        }
        // «Probar» answers here, next to the model it tried (the list below can be scrolled out of sight).
        col = col.child(self.test_line(t));
        // The other chat models of the catalogue (a lighter one, or a bigger one at the user's risk).
        let others: Vec<_> = engine_impl::catalog().into_iter().filter(|m| !m.embedding).collect();
        if others.len() > 1 {
            let mut list = div().flex().flex_col().gap(t.space_1).child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("quillui-setup-other-models")));
            for (i, m) in others.into_iter().enumerate() {
                let mid = m.id.clone();
                let ready = engine_impl::model_ready(&m.id);
                let size_txt = crate::meeting_models::size_label(m.bytes);
                let desc = if ready { folio_i18n::tr!("quillui-setup-model-desc-ready", size = size_txt.as_str(), note = m.note.as_str()) } else { folio_i18n::tr!("quillui-setup-model-desc", size = size_txt.as_str(), note = m.note.as_str()) };
                let mut card = RadioCard::new(("quill-setup-engine-model", i), IconName::Sparkles, m.name.clone(), desc, m.id == id)
                    .on_select(cx.listener(move |this, _, _, cx| {
                        this.setup.engine_model = Some(mid.clone());
                        this.setup.model = mid.clone();
                        this.setup.test = None;
                        cx.notify();
                    }));
                if m.id == rec.id {
                    card = card.chip(folio_i18n::tr_static!("quillui-setup-recommended"));
                }
                list = list.child(card);
            }
            col = col.child(list);
        }
        if let Some(e) = v.embedding.clone() {
            col = col.child(self.setup_embedding_block(t, &e, cx));
        }
        col.into_any_element()
    }

    /// «Búsqueda por significado»: the small search model, optional, downloaded here like the chat model.
    fn setup_embedding_block(&mut self, t: &folio_ui::Tokens, e: &engine_impl::ModelChoice, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("quillui-setup-semantic")))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("quillui-setup-semantic-desc")))
            .child(model_download_row(t, e, false, cx, "quill-setup-dl-emb"))
            .into_any_element()
    }

    fn setup_server_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.setup.scanning {
            return busy_line(t, folio_i18n::tr_static!("quillui-setup-looking")).into_any_element();
        }
        let mut col = div().flex().flex_col().gap(t.space_3);
        let any = self.setup.servers.iter().any(|s| s.2.is_ok());
        if !any {
            col = col.child(
                Callout::new().tone(CalloutTone::Warning).icon(IconName::Monitor).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_0_5)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr!("quillui-setup-no-server")))
                        .child(div().text_color(t.text_muted).child(folio_i18n::tr!("quillui-setup-no-server-desc"))),
                ),
            );
            col = col.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.space_2)
                    .child(Button::new("quill-setup-rescan", folio_i18n::tr_static!("quillui-setup-b-rescan")).sm().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.setup_scan(cx))))
                    .child(Button::new("quill-setup-ollama", folio_i18n::tr_static!("quillui-setup-b-web-ollama")).sm().ghost().icon(IconName::ExternalLink).on_click(|_, _, cx| cx.open_url("https://ollama.com/download")))
                    .child(Button::new("quill-setup-lmstudio", folio_i18n::tr_static!("quillui-setup-b-web-lmstudio")).sm().ghost().icon(IconName::ExternalLink).on_click(|_, _, cx| cx.open_url("https://lmstudio.ai/download"))),
            );
            return col.into_any_element();
        }
        let mut servers = div().flex().flex_col().gap(t.space_1_5);
        for (i, (kind, url, res)) in self.setup.servers.clone().into_iter().enumerate() {
            let k = kind;
            let addr = url.split("://").nth(1).unwrap_or(&url).trim_end_matches("/v1").to_string();
            let (desc, ok) = match &res {
                Ok(m) if m.is_empty() => (folio_i18n::tr!("quillui-setup-srv-no-models", addr = addr.as_str()), true),
                Ok(m) => (folio_i18n::tr!("quillui-setup-srv-models", addr = addr.as_str(), count = m.len()), true),
                Err(_) => (folio_i18n::tr!("quillui-setup-srv-down", addr = addr.as_str()), false),
            };
            let mut card = RadioCard::new(("quill-setup-server", i), IconName::Monitor, kind.label(), desc, self.setup.server == Some(kind));
            if super::service::recommended(kind) {
                card = card.chip(folio_i18n::tr_static!("quillui-setup-recommended-f"));
            }
            if ok {
                card = card.on_select(cx.listener(move |this, _, _, cx| this.setup_server(k, cx)));
            }
            servers = servers.child(div().when(!ok, |d| d.opacity(0.55)).child(card));
        }
        col = col.child(servers);
        if self.setup.server.is_some() {
            if self.setup.models.is_empty() {
                col = col.child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("quillui-setup-srv-empty")));
            } else {
                col = col.child(self.setup_models_list(t, cx));
            }
        }
        col = col.child(div().flex().child(Button::new("quill-setup-rescan", folio_i18n::tr_static!("quillui-setup-b-rescan")).sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.setup_scan(cx)))));
        if self.setup.server.is_some() && !self.setup.inline {
            col = col.child(self.setup_name_block(t, cx));
        }
        col.into_any_element()
    }

    fn setup_key_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let kinds = super::service::cloud_kinds();
        let sel = kinds.iter().position(|k| Some(*k) == self.setup.key_kind).unwrap_or(0);
        let kind = kinds[sel];
        // Two cards per row (one on a phone): the provider, its «Recomendada» badge, and the European note.
        let mut grid = div().flex().flex_col().gap(t.space_1_5);
        let across = if t.phone.is_some() { 1 } else { 2 };
        for (r, pair) in kinds.chunks(across).enumerate() {
            let mut row = div().flex().gap(t.space_1_5);
            for (c, k) in pair.iter().copied().enumerate() {
                let desc = match k {
                    ProviderKind::Mistral => folio_i18n::tr_static!("quillui-setup-n-mistral"),
                    ProviderKind::OpenAi => folio_i18n::tr_static!("quillui-setup-n-openai"),
                    ProviderKind::Anthropic => folio_i18n::tr_static!("quillui-setup-n-anthropic"),
                    ProviderKind::Gemini => folio_i18n::tr_static!("quillui-setup-n-gemini"),
                    ProviderKind::Meta => folio_i18n::tr_static!("quillui-setup-n-meta"),
                    ProviderKind::DeepSeek => folio_i18n::tr_static!("quillui-setup-n-deepseek"),
                    _ => "",
                };
                let mut card = RadioCard::new(("quill-setup-keykind", r * across + c), IconName::Cloud, super::service::short_label(k), desc, k == kind)
                    .on_select(cx.listener(move |this, _, _, cx| this.setup_key_kind(k, cx)));
                if super::service::recommended(k) {
                    card = card.chip(folio_i18n::tr_static!("quillui-setup-recommended-f"));
                }
                row = row.child(div().flex_1().min_w_0().child(card));
            }
            if pair.len() < across {
                row = row.child(div().flex_1());
            }
            grid = grid.child(row);
        }
        let picked = self.setup.editing.is_some() || self.setup.inline;
        let mut col = div().flex().flex_col().gap(t.space_3).when(!picked, |d| d.child(grid)).child(self.setup_region_block(kind, t, cx));
        match self.setup.key_place {
            Some(place) => {
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_3)
                        .p(t.space_3)
                        .rounded(t.radius_md)
                        .bg(t.surface_sunken)
                        .border_1()
                        .border_color(t.border)
                        .child(Icon::new(IconName::KeyRound).size(t.icon_md).color(if place == KeyPlace::Keyring { t.accent_text } else { t.warning }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_color(t.text_strong).font_weight(FontWeight::SEMIBOLD).child(if place == KeyPlace::Keyring { folio_i18n::tr_static!("quillui-setup-key-saved") } else { folio_i18n::tr_static!("quillui-setup-key-session") }))
                                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(keys::place_text(place))),
                        )
                        .child(Button::new("quill-setup-unkey", folio_i18n::tr_static!("quillui-setup-key-remove")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.setup_forget_key(cx)))),
                );
                if self.setup.models_busy {
                    col = col.child(busy_line(t, &folio_i18n::tr!("quillui-setup-asking-models", provider = kind.label())));
                } else {
                    if let Some(e) = self.setup.models_error.clone().filter(|_| !self.setup.eu_refused) {
                        col = col.child(Callout::new().tone(CalloutTone::Danger).icon(IconName::CircleAlert).text(folio_i18n::tr!("quillui-setup-models-error", error = e.as_str())));
                    }
                    if !self.setup.models.is_empty() {
                        col = col.child(self.setup_models_list(t, cx));
                    }
                }
            }
            None => {
                let field = self.key_field.clone();
                col = col
                    .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("quillui-setup-key-of", provider = kind.label())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(div().flex_1().child(field))
                            .child(Button::new("quill-setup-savekey", if self.setup.key_busy { folio_i18n::tr_static!("quillui-setup-b-saving") } else { folio_i18n::tr_static!("quillui-setup-b-save") }).primary().disabled(self.setup.key_busy).on_click(cx.listener(|this, _, _, cx| this.setup_save_key(cx)))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(if self.setup.key_error.is_some() { t.danger } else { t.text_faint })
                            .child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint))
                            .child(div().flex_1().min_w_0().child(
                                self.setup.key_error.clone().unwrap_or_else(|| folio_i18n::tr!("quillui-setup-key-hint", store = crate::wording::key_store().to_string().as_str())),
                            )),
                    );
            }
        }
        // («Probar» answers under the model list, `setup_models_list`.)
        if !self.setup.inline {
            col = col.child(self.setup_name_block(t, cx));
        }
        col.child(self.setup_advanced_block(kind, t, cx)).into_any_element()
    }

    /// The region selector (providers with several) and what is true about where the provider processes.
    fn setup_region_block(&mut self, kind: ProviderKind, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let custom = self.setup.key_url(kind).map(|u| !super::prefs::is_official(kind, &u)).unwrap_or(true);
        let note = if custom {
            Some(folio_i18n::tr_static!("quillui-setup-own-address"))
        } else {
            super::service::provider_note(kind, self.setup.region)
        };
        let regions = kind.regions();
        let mut row = div().flex().items_center().gap(t.space_3);
        if !regions.is_empty() && !custom {
            let sel = regions.iter().position(|r| Some(*r) == self.setup.region).unwrap_or(0);
            let opts = regions.iter().map(|r| (SharedString::from(r.label()), None)).collect();
            let hub = cx.entity();
            row = row
                .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("quillui-setup-region")))
                .child(Segmented::new("quill-setup-region", opts, sel).on_select(move |i, _, cx| {
                    let r = regions[i];
                    hub.update(cx, |this, cx| this.setup_region(r, cx));
                }));
        }
        let mut col = div().flex().flex_col().gap(t.space_1_5);
        match super::service::no_eu_notice(kind).filter(|_| !custom) {
            // No EU option: a visible notice, not a footnote.
            Some(n) => col = col.child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(n)),
            None => {
                let note_el = note.map(|n| div().flex_1().min_w_0().text_size(t.text_xs).text_color(t.text_muted).child(n));
                col = col.child(row.children(note_el));
            }
        }
        if self.setup.eu_refused {
            col = col.child(
                Callout::new()
                    .tone(CalloutTone::Danger)
                    .icon(IconName::KeyRound)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(t.space_2)
                            .child(div().text_size(t.text_sm).text_color(t.text).child(super::service::eu_key_refused_text()))
                            .child(Button::new("quill-setup-use-global", folio_i18n::tr_static!("quillui-setup-b-use-global")).sm().on_click(cx.listener(|this, _, _, cx| this.setup_region(Region::Global, cx)))),
                    ),
            );
        }
        col.into_any_element()
    }

    pub(crate) fn setup_region(&mut self, r: Region, cx: &mut Context<Self>) {
        let Some(kind) = self.setup.key_kind else { return };
        let was_official = self.setup.key_url(kind).ok() == Some(self.setup.official_url(kind));
        self.setup.region = Some(r);
        self.setup.test = None;
        self.setup.eu_refused = false;
        if was_official {
            let url = self.setup.official_url(kind);
            self.setup.custom_url = url.clone();
            self.url_field.update(cx, |f, cx| f.set_value(&url, cx));
        }
        // Each region serves its own models (docs.mistral.ai/studio-api/regional-inference).
        self.setup_list_key_models(cx);
        cx.notify();
    }

    /// «Restablecer»: back to the official address of the chosen region.
    pub(crate) fn setup_reset_url(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.setup.key_kind else { return };
        let url = self.setup.official_url(kind);
        self.setup.custom_url = url.clone();
        self.setup.url_error = None;
        self.setup.test = None;
        self.url_field.update(cx, |f, cx| f.set_value(&url, cx));
        self.setup_list_key_models(cx);
        cx.notify();
    }

    /// The «Dirección del servidor» field changed (`submit`: Enter, which checks it by listing the models).
    pub(crate) fn setup_url_edited(&mut self, submit: bool, cx: &mut Context<Self>) {
        self.setup.custom_url = self.url_field.read(cx).value().to_string();
        self.setup.test = None;
        self.setup.url_error = None;
        if submit {
            self.setup_list_key_models(cx);
        }
        cx.notify();
    }

    /// «Avanzado» (folded): the server address, for a proxy or gateway that speaks the provider's API.
    fn setup_advanced_block(&mut self, kind: ProviderKind, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let open = self.setup.advanced;
        let head = folio_ui::tap("quill-setup-advanced")
            .flex()
            .items_center()
            .gap(t.space_1)
            .cursor_pointer()
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .hover(|s| s.text_color(t.text))
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(t.icon_sm).color(t.text_faint))
            .child(folio_i18n::tr!("quillui-setup-advanced"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.setup.advanced = !this.setup.advanced;
                cx.notify();
            }));
        let mut col = div().flex().flex_col().gap(t.space_1_5).child(head);
        if open {
            let official = self.setup.official_url(kind);
            let is_custom = self.setup.custom_url.trim().trim_end_matches('/') != official;
            let hint = self.setup.url_error.clone().unwrap_or_else(|| {
                folio_i18n::tr!("quillui-setup-url-hint", provider = kind.label())
            });
            let body = div()
                .flex()
                .flex_col()
                .gap(t.space_1_5)
                .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("quillui-setup-server-address")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(div().flex_1().child(self.url_field.clone()))
                        .child(Button::new("quill-setup-url-reset", folio_i18n::tr_static!("quillui-setup-b-reset")).sm().ghost().disabled(!is_custom).on_click(cx.listener(|this, _, _, cx| this.setup_reset_url(cx)))),
                )
                .child(div().text_size(t.text_xs).text_color(if self.setup.url_error.is_some() { t.danger } else { t.text_faint }).child(hint));
            col = col.child(fade_in(body, replay_id("quill-setup-adv", 0), t));
        }
        col.into_any_element()
    }

    /// «Nombre»: how the connection is called in the chip and Ajustes (empty: the default one).
    pub(crate) fn setup_name_block(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let default = self
            .setup_target()
            .map(|tg| super::prefs::Connection::default_name(tg.kind, self.setup.region, tg.kind.needs_key() && !super::prefs::is_official(tg.kind, &tg.base_url)))
            .or_else(|| self.setup.kind().map(|k| super::prefs::Connection::default_name(k, self.setup.region, false)))
            .unwrap_or_default();
        let _ = cx;
        div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("quillui-setup-name")))
            .child(self.conns.name_field.clone())
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("quillui-setup-name-hint", default = default.as_str())))
            .into_any_element()
    }

    /// The models to pick from: radio rows; with a key, also a tick per model for the chip.
    pub(crate) fn setup_models_list(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let multi = self.setup.path == Some(Path::Key);
        // (in the narrow card of the first use the name comes first, with one word at most beside it)
        let tight = self.setup.inline;
        let mut list = div().id("quill-setup-models").flex().flex_col().max_h(px(220.)).overflow_y_scroll().rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface_sunken);
        let recommended = self.setup.recommended.clone();
        let header = |text: &str| {
            div().flex_none().px(t.space_3).pt(t.space_2).pb(t.space_1).text_size(t.text_2xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(text.to_string())
        };
        for (i, m) in self.setup.models.clone().into_iter().enumerate() {
            if i == recommended.len() && !recommended.is_empty() {
                list = list.child(header(folio_i18n::tr_static!("quillui-setup-others-head")));
            }
            let note = recommended.get(i).filter(|(r, _)| *r == m).map(|(_, n)| *n);
            let on = self.setup.model == m;
            let pick = m.clone();
            list = list.child(
                folio_ui::tap(("quill-setup-model", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_2_5)
                    .px(t.space_3)
                    .h(t.control_lg)
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.accent_soft))
                    .hover(|s| s.bg(t.surface_hover))
                    .when(multi, |d| {
                        let ticked = self.setup.enabled.contains(&m);
                        let hub = cx.entity();
                        let tm = m.clone();
                        d.child(
                            div()
                                .id(("quill-setup-model-tick-hit", i))
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(Checkbox::new(("quill-setup-model-tick", i), ticked).on_change(move |_, _, cx| hub.update(cx, |this, cx| this.setup_toggle_model(tm.clone(), cx)))),
                        )
                    })
                    .when(!multi, |d| d.child(Radio::new(("quill-setup-model-r", i), on)))
                    .child(div().flex_1().min_w_0().truncate().text_color(if on { t.text_strong } else { t.text }).child(super::service::model_display(self.setup.kind().unwrap_or(ProviderKind::Fake), &m)))
                    .children((multi && on && !(tight && note.is_some())).then(|| div().flex_none().text_size(t.text_2xs).text_color(t.accent_text).child(folio_i18n::tr!("quillui-setup-tested-used"))))
                    .children(note.filter(|_| !(tight && i == 0)).map(|n| div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(n)))
                    .children((i == 0 && note.is_some()).then(|| StatusChip::new(folio_i18n::tr_static!("quillui-setup-recommended")).tone(Tone::Accent).icon(IconName::Sparkles)))
                    .on_click(cx.listener(move |this, _, _, cx| this.setup_pick_model(pick.clone(), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(if multi { folio_i18n::tr_static!("quillui-setup-models-plural") } else { folio_i18n::tr_static!("quillui-setup-model-singular") }))
            .children(multi.then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("quillui-setup-models-hint"))))
            .child(list)
            .child(self.test_line(t))
            .into_any_element()
    }

    pub(crate) fn test_line(&self, t: &folio_ui::Tokens) -> AnyElement {
        if self.setup.testing {
            return busy_line(t, &self.setup.test_step).into_any_element();
        }
        match &self.setup.test {
            Some(Ok(msg)) => line(t, IconName::CircleCheck, t.success, folio_i18n::tr!("quillui-setup-works", msg = msg.as_str())),
            Some(Err(e)) => line(t, IconName::CircleAlert, t.danger, folio_i18n::tr!("quillui-setup-not-works", error = e.as_str())),
            None => div().into_any_element(),
        }
    }
}

/// A row with a model, its size and its download (progress, pause, resume).
/// The host of a base URL, for the log (never the path or a query).
fn folio_llm_host(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}

pub(crate) fn model_download_row(t: &folio_ui::Tokens, m: &engine_impl::ModelChoice, recommended: bool, cx: &mut Context<QuillHub>, id: &'static str) -> AnyElement {
    let state = engine_impl::dl_state(&m.id);
    let size = crate::meeting_models::size_label(m.bytes);
    let mid = m.id.clone();
    let control: AnyElement = match &state {
        DlView::Ready => line(t, IconName::CircleCheck, t.success, folio_i18n::tr!("quillui-setup-dl-ready")),
        DlView::Downloading(..) | DlView::Verifying => Button::new((id, 1usize), folio_i18n::tr_static!("quillui-setup-dl-pause")).sm().icon(IconName::Pause).on_click(cx.listener(|this, _, _, cx| this.setup_pause(cx))).into_any_element(),
        DlView::Paused(..) => Button::new((id, 2usize), folio_i18n::tr_static!("quillui-setup-dl-resume")).sm().primary().icon(IconName::Play).on_click(cx.listener(move |this, _, _, cx| this.setup_download(mid.clone(), cx))).into_any_element(),
        _ => Button::new((id, 3usize), folio_i18n::tr!("quillui-setup-dl-start", size = size.as_str())).sm().primary().icon(IconName::Download).on_click(cx.listener(move |this, _, _, cx| this.setup_download(mid.clone(), cx))).into_any_element(),
    };
    let progress: Option<AnyElement> = match &state {
        DlView::Downloading(a, b) | DlView::Paused(a, b) => {
            let f = if *b > 0 { *a as f32 / *b as f32 } else { 0. };
            let paused = matches!(state, DlView::Paused(..));
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(ProgressBar::new(f).animated((id, 9usize)))
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child({
                        let (done, total, pct) = (crate::meeting_models::size_label(*a), crate::meeting_models::size_label(*b), (f * 100.).round() as u32);
                        if paused { folio_i18n::tr!("quillui-setup-dl-progress-paused", done = done.as_str(), total = total.as_str(), pct = pct) } else { folio_i18n::tr!("quillui-setup-dl-progress", done = done.as_str(), total = total.as_str(), pct = pct) }
                    }))
                    .into_any_element(),
            )
        }
        DlView::Verifying => Some(busy_line(t, folio_i18n::tr_static!("quillui-setup-dl-verifying")).into_any_element()),
        DlView::DiskLow { need_mb, free_mb } => Some(line(t, IconName::TriangleAlert, t.warning, folio_i18n::tr!("quillui-setup-dl-disk", need = *need_mb, free = *free_mb))),
        DlView::Failed(e) => Some(line(t, IconName::CircleAlert, t.danger, folio_i18n::tr!("quillui-setup-dl-failed", error = e.as_str()))),
        _ => None,
    };
    div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .p(t.space_3)
        .rounded(t.radius_md)
        .bg(t.surface_sunken)
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .child(Icon::new(IconName::Zap).size(t.icon_md).color(t.accent_text))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.space_2)
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(m.name.clone()))
                                .children(recommended.then(|| StatusChip::new(folio_i18n::tr_static!("quillui-setup-recommended-pc")).tone(Tone::Accent).icon(IconName::Sparkles))),
                        )
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("quillui-setup-b-size-note", size = size.as_str(), note = m.note.as_str()))),
                )
                .child(control),
        )
        .children(progress)
        .into_any_element()
}

/// Only the chat models of a provider's list (OpenAI lists embeddings, audio and images too).
pub fn chat_models(kind: ProviderKind, list: Vec<String>) -> Vec<String> {
    let keep = |m: &str| {
        let m = m.to_lowercase();
        match kind {
            ProviderKind::OpenAi => (m.starts_with("gpt-") || m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") || m.starts_with("chatgpt"))
                && !["audio", "realtime", "transcribe", "tts", "image", "search", "embedding"].iter().any(|x| m.contains(x)),
            ProviderKind::Anthropic => m.starts_with("claude"),
            ProviderKind::Mistral => !["embed", "moderation", "ocr", "transcribe"].iter().any(|x| m.contains(x)),
            // Meta lists Muse Image, Voice Transcribe and SAM with the chat models (dev.meta.ai/docs/models).
            ProviderKind::Meta => !["image", "voice", "transcribe", "sam-"].iter().any(|x| m.contains(x)),
            ProviderKind::Gemini => {
                let m = m.trim_start_matches("models/");
                m.starts_with("gemini") && !["embedding", "image", "tts", "audio", "live"].iter().any(|x| m.contains(x))
            }
            _ => true,
        }
    };
    let mut out: Vec<String> = list.into_iter().filter(|m| keep(m)).map(|m| m.trim_start_matches("models/").to_string()).collect();
    out.sort();
    out.dedup();
    out
}

pub(crate) fn busy_line(t: &folio_ui::Tokens, text: &str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(t.space_2)
        .text_size(t.text_sm)
        .text_color(t.text_muted)
        .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent_text).spin(true))
        .child(text.to_string())
}

pub(crate) fn line(t: &folio_ui::Tokens, icon: IconName, color: gpui::Hsla, text: String) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(t.space_2)
        .text_size(t.text_sm)
        .line_height(relative(t.line_normal))
        .text_color(t.text_secondary)
        .child(div().pt(px(2.)).child(Icon::new(icon).size(t.icon_sm).color(color)))
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chat_models_are_offered() {
        let openai = vec!["gpt-5.4-mini".into(), "text-embedding-3-small".into(), "gpt-4o-audio-preview".into(), "whisper-1".into(), "o4-mini".into(), "dall-e-3".into()];
        assert_eq!(chat_models(ProviderKind::OpenAi, openai), ["gpt-5.4-mini", "o4-mini"]);
        let gem = vec!["models/gemini-2.5-flash".into(), "models/text-embedding-004".into(), "models/gemini-embedding-001".into()];
        assert_eq!(chat_models(ProviderKind::Gemini, gem), ["gemini-2.5-flash"]);
        assert_eq!(chat_models(ProviderKind::Anthropic, vec!["claude-sonnet-4-5".into()]), ["claude-sonnet-4-5"]);
        assert_eq!(chat_models(ProviderKind::Mistral, vec!["mistral-medium-latest".into(), "mistral-embed".into(), "mistral-moderation-latest".into()]), ["mistral-medium-latest"]);
        assert_eq!(chat_models(ProviderKind::Meta, vec!["muse-spark-1.3".into(), "muse-image-1.0".into(), "sam-3.1".into(), "muse-voice-transcribe-1.0".into()]), ["muse-spark-1.3"]);
    }
}
