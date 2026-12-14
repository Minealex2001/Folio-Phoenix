//! The set-up flow: choose what Quill thinks with. Three ways, as the owner decided (CLAUDE.md, «Quill»):
//! Folio's own engine (nothing to install: the «este equipo puede / no puede» verdict, the recommended
//! model, its download with progress, pause and resume, and a test that shows the first-load warm-up);
//! a local server the user already runs (Ollama / LM Studio: detect, pick a model, test); or the user's own
//! key for OpenAI, Claude or Gemini (key field, pick a model, test). The old app had a provider list in
//! Ajustes with the key in plain text; here the key goes to the system keyring (`keys.rs`).

use std::time::Duration;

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
use super::keys::{self, KeyPlace};
use super::service::{AfterConsent, QuillEvent, QuillHub, needs_consent};
use super::view::run_blocking;

/// The three ways (and the test provider in debug builds with `FOLIO_QUILL_FAKE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Engine,
    Server,
    Key,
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
    work: Option<Task<()>>,
    poll: Option<Task<()>>,
}

impl Setup {
    pub fn start(path: Option<Path>, prefs: &super::prefs::QuillPrefs) -> Self {
        let mut s = Self { path: path.or(match prefs.provider {
            Some(ProviderKind::Embedded) => Some(Path::Engine),
            Some(ProviderKind::Ollama | ProviderKind::LmStudio) => Some(Path::Server),
            Some(ProviderKind::Fake) => Some(Path::Fake),
            Some(k) if k.needs_key() => Some(Path::Key),
            _ => None,
        }), ..Default::default() };
        if path.is_some() {
            s.stage = Stage::Detail;
        }
        if let Some(k) = prefs.provider.filter(|k| k.needs_key()) {
            s.key_kind = Some(k);
            s.model = prefs.model_for(k);
        }
        s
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
    }

    fn kind(&self) -> Option<ProviderKind> {
        match self.path? {
            Path::Engine => Some(ProviderKind::Embedded),
            Path::Server => self.server,
            Path::Key => self.key_kind,
            Path::Fake => Some(ProviderKind::Fake),
        }
    }
}

fn path_label(p: Path) -> &'static str {
    match p {
        Path::Engine => "Motor de Folio",
        Path::Server => "Un servidor que ya tienes",
        Path::Key => "Con tu clave",
        Path::Fake => "Proveedor de prueba",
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
        std::thread::spawn(move || engine_impl::download(&id));
        self.setup_poll_downloads(cx);
        cx.notify();
    }

    pub(crate) fn setup_pause(&mut self, cx: &mut Context<Self>) {
        std::thread::spawn(engine_impl::pause);
        cx.notify();
    }

    // -- local servers --

    pub(crate) fn setup_scan(&mut self, cx: &mut Context<Self>) {
        self.setup.scanning = true;
        self.setup.servers.clear();
        let epoch = self.setup.epoch;
        let custom = self.prefs.base_url.clone();
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let found = run_blocking(move || {
                let mut out = Vec::new();
                for kind in [ProviderKind::Ollama, ProviderKind::LmStudio] {
                    let url = if !custom.trim().is_empty() && kind == ProviderKind::Ollama { custom.trim().to_string() } else { kind.default_base_url().to_string() };
                    let res = backend::list_models(kind, &url, None).map_err(|e| e.message);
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
                let current = this.prefs.provider.filter(|k| matches!(k, ProviderKind::Ollama | ProviderKind::LmStudio));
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
        let current = self.prefs.model_for(kind);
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
        self.setup.key_kind = Some(kind);
        self.setup.key_error = None;
        self.setup.models.clear();
        self.setup.models_error = None;
        self.setup.test = None;
        self.setup.model = self.prefs.model_for(kind);
        self.setup.recommended.clear();
        self.setup.region = self.prefs.region_for(kind);
        self.setup.url_error = None;
        self.setup.eu_refused = false;
        let custom = self.prefs.custom_url(kind);
        self.setup.advanced = custom.is_some();
        self.setup.custom_url = custom.unwrap_or_else(|| self.setup.official_url(kind));
        let url = self.setup.custom_url.clone();
        self.url_field.update(cx, |f, cx| f.set_value(&url, cx));
        self.key_field.update(cx, |f, cx| f.clear(cx));
        let epoch = self.setup.epoch;
        self.setup.key_place = keys::known(kind);
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let has = run_blocking(move || keys::load(kind).is_some()).await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch || this.setup.key_kind != Some(kind) {
                    return;
                }
                this.setup.key_place = if has { keys::known(kind) } else { None };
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
            self.setup.key_error = Some("Pega la clave primero.".into());
            self.key_field.update(cx, |f, cx| f.fail(cx));
            cx.notify();
            return;
        }
        self.setup.key_busy = true;
        self.setup.key_error = None;
        cx.notify();
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let res = run_blocking(move || keys::save(kind, &key)).await;
            this.update(cx, |this, cx| {
                this.setup.key_busy = false;
                match res {
                    Ok(place) => {
                        this.setup.key_place = Some(place);
                        this.key_field.update(cx, |f, cx| f.clear(cx));
                        this.setup_list_key_models(cx);
                    }
                    Err(e) => this.setup.key_error = Some(e),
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
        std::thread::spawn(move || keys::delete(kind));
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
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let res = run_blocking(move || {
                let key = keys::load(kind);
                backend::list_models(kind, &url, key.as_deref().map(|s| s.as_str()))
            })
            .await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch || this.setup.list_epoch != list_epoch || this.setup.key_kind != Some(kind) {
                    return;
                }
                this.setup.models_busy = false;
                this.setup.eu_refused = matches!(&res, Err(e) if super::service::eu_key_refused(kind, &url_used, e.kind));
                let picker = match res {
                    Ok(list) => super::models::picker(kind, Some(&chat_models(kind, list)), &this.setup.model),
                    Err(e) => {
                        this.setup.models_error = Some(e.message);
                        super::models::picker(kind, None, &this.setup.model)
                    }
                };
                this.setup.models = picker.all().cloned().collect();
                this.setup.recommended = picker.recommended;
                this.setup.model = picker.selected;
                cx.notify();
            })
            .ok();
        }));
    }

    // -- test and finish --

    pub(crate) fn setup_pick_model(&mut self, m: String, cx: &mut Context<Self>) {
        self.setup.model = m;
        self.setup.test = None;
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
            _ => kind.default_base_url().into(),
        };
        Some(ProviderSetup { kind, base_url, model: self.setup.model.clone() })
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
        self.setup.test_step = "Conectando…".into();
        self.setup.eu_refused = false;
        let (test_kind, test_url) = (target.kind, target.base_url.clone());
        let engine = self.engine.handle();
        let epoch = self.setup.epoch;
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Result<String, Result<String, LlmError>>>();
        std::thread::Builder::new()
            .name("folio-quill-test".into())
            .spawn(move || {
                let tx2 = tx.clone();
                let mut step = |s: &str| {
                    let _ = tx2.unbounded_send(Ok(s.to_string()));
                };
                let res = backend::test_provider(&target, &engine, &mut step);
                let _ = tx.unbounded_send(Err(res));
            })
            .ok();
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

    /// «Usar …»: Quill is on, with this provider and model.
    pub(crate) fn setup_finish(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.setup_target() else { return };
        let (kind, model, url) = (target.kind, target.model.clone(), target.base_url.clone());
        let region = self.setup.region.filter(|r| kind.regions().contains(r));
        self.change_prefs(
            |p| {
                p.enabled = true;
                p.provider = Some(kind);
                p.models.insert(kind.id().to_string(), model.clone());
                if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) {
                    p.base_url = if url == kind.default_base_url() { String::new() } else { url.clone() };
                }
                if kind.needs_key() {
                    // An official address (of any region) is saved as its region, never as a custom address.
                    if super::prefs::is_official(kind, &url) {
                        p.custom_urls.remove(kind.id());
                        if let Some(r) = Region::of_url(&url).filter(|r| kind.regions().contains(r)) {
                            p.regions.insert(kind.id().to_string(), r.id().to_string());
                        }
                    } else {
                        p.custom_urls.insert(kind.id().to_string(), url.clone());
                        // The region chosen stays, for when the address is reset.
                        if let Some(r) = region {
                            p.regions.insert(kind.id().to_string(), r.id().to_string());
                        }
                    }
                }
            },
            cx,
        );
        crate::diag::info("quill: configurado", &[("proveedor", kind.id().into())]);
        self.close_setup(cx);
        cx.emit(QuillEvent::Toast { message: format!("Quill usa {} con {}.", super::service::model_display(kind, &model), kind.label()), error: false });
    }

    // -- render --

    pub(crate) fn render_setup(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.setup_presence.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let leaving = !self.setup_presence.is_open();
        let (title, subtitle): (SharedString, SharedString) = match (self.setup.stage, self.setup.path) {
            (Stage::Choose, _) | (_, None) => ("Con qué piensa Quill".into(), "Elige dónde se ejecuta el modelo. Lo puedes cambiar cuando quieras en Ajustes › Quill.".into()),
            (Stage::Detail, Some(p)) => (path_label(p).into(), match p {
                Path::Engine => "Folio trae su propio motor: el modelo se descarga una vez y todo se queda en este equipo.",
                Path::Server => "Ollama o LM Studio, si ya los usas en este equipo. Nada sale de él.",
                Path::Key => "Tu cuenta de Mistral, OpenAI, Anthropic, Google, Meta o DeepSeek. Lo que Quill lea para responder irá a ese proveedor, y cada respuesta lo dice.",
                Path::Fake => "Solo para pruebas: responde sin modelo, siempre igual.",
            }.into()),
        };
        let body = match (self.setup.stage, self.setup.path) {
            (Stage::Detail, Some(Path::Engine)) => self.setup_engine_body(&t, cx),
            (Stage::Detail, Some(Path::Server)) => self.setup_server_body(&t, cx),
            (Stage::Detail, Some(Path::Key)) => self.setup_key_body(&t, cx),
            (Stage::Detail, Some(Path::Fake)) => self.setup_models_list(&t, cx),
            _ => self.setup_choose_body(&t, cx),
        };
        let body = fade_in(div().flex().flex_col().gap(t.space_3).child(body), replay_id("quill-setup-stage", self.setup.epoch), &t);
        let mut d = Dialog::new(title)
            .subtitle(subtitle)
            .icon(IconName::Sparkles, false)
            .width(px(600.))
            .layer(true)
            .leaving(leaving)
            .epoch(self.setup_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close_setup(cx)))
            .child(body);
        match self.setup.stage {
            Stage::Choose => {
                d = d
                    .action(Button::new("quill-setup-cancel", "Cancelar").ghost().on_click(cx.listener(|this, _, _, cx| this.close_setup(cx))))
                    .action(
                        Button::new("quill-setup-next", "Continuar")
                            .primary()
                            .disabled(self.setup.path.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.setup_next(cx))),
                    );
            }
            Stage::Detail => {
                let ready = self.setup_target().is_some() && self.setup_can_finish();
                let use_label = match self.setup.path {
                    Some(Path::Engine) => "Usar el motor de Folio".to_string(),
                    _ => match self.setup.kind() {
                        Some(k) => format!("Usar {}", k.label()),
                        None => "Usar".into(),
                    },
                };
                d = d
                    .action(Button::new("quill-setup-back", "Atrás").ghost().icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.setup_back(cx))))
                    .action(
                        Button::new("quill-setup-test", if self.setup.testing { "Probando…" } else { "Probar" })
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
            Some(Path::Key) => self.setup.key_place.is_some(),
            _ => true,
        }
    }

    fn setup_choose_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_2);
        let mut paths = vec![
            (Path::Engine, IconName::Zap, "Motor de Folio", "En este equipo, sin instalar nada. Folio descarga un modelo adecuado a tu equipo.", Some("Recomendada")),
            (Path::Server, IconName::Monitor, "Un servidor que ya tienes", "Ollama o LM Studio, si ya los tienes abiertos en este equipo.", Some("Recomendada")),
            (Path::Key, IconName::KeyRound, "Con tu clave", "Mistral (empresa europea, recomendada), OpenAI, Claude, Gemini, Meta o DeepSeek. Lo que Quill lea para responder va a ese proveedor.", None),
        ];
        if super::service::fake_mode() {
            paths.push((Path::Fake, IconName::Puzzle, "Proveedor de prueba", "Solo en compilaciones de desarrollo: respuestas fijas, sin modelo.", None));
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
                .child("Para construir el índice de la libreta nunca sale nada del equipo, elijas lo que elijas."),
        )
        .into_any_element()
    }

    fn setup_engine_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = self.setup.verdict.clone() else {
            return busy_line(t, "Mirando qué puede este equipo…").into_any_element();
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
                        (true, _) => "Este equipo puede",
                        // No hardware read: the engine itself is missing or did not answer.
                        (false, true) => "El motor de Folio no está disponible",
                        (false, false) => "Este equipo no puede, o irá muy lento",
                    }))
                    .child(div().text_color(t.text_muted).child(v.why.clone()))
                    .children((!v.hardware.is_empty()).then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(v.hardware.clone()))),
            ),
        );
        let Some(rec) = v.recommended.clone() else {
            col = col.child(div().text_size(t.text_sm).text_color(t.text_muted).child("Prueba con un servidor que ya tengas o con tu clave de un proveedor."));
            // «Solo en segundo plano»: the search model still runs on the processor.
            if let Some(e) = v.embedding.clone() {
                col = col.child(self.setup_embedding_block(t, &e, cx));
            }
            return col.into_any_element();
        };
        let id = self.setup.engine_model.clone().unwrap_or(rec.id.clone());
        let model = engine_impl::catalog().into_iter().find(|m| m.id == id).unwrap_or(rec.clone());
        col = col.child(model_download_row(t, &model, id == rec.id, cx, "quill-setup-dl"));
        // «Probar» answers here, next to the model it tried (the list below can be scrolled out of sight).
        col = col.child(self.test_line(t));
        // The other chat models of the catalogue (a lighter one, or a bigger one at the user's risk).
        let others: Vec<_> = engine_impl::catalog().into_iter().filter(|m| !m.embedding).collect();
        if others.len() > 1 {
            let mut list = div().flex().flex_col().gap(t.space_1).child(div().text_size(t.text_xs).text_color(t.text_faint).child("Otros modelos"));
            for (i, m) in others.into_iter().enumerate() {
                let mid = m.id.clone();
                let ready = engine_impl::model_ready(&m.id);
                let desc = format!("{} · {}{}", crate::meeting_models::size_label(m.bytes), m.note, if ready { " · descargado" } else { "" });
                let mut card = RadioCard::new(("quill-setup-engine-model", i), IconName::Sparkles, m.name.clone(), desc, m.id == id)
                    .on_select(cx.listener(move |this, _, _, cx| {
                        this.setup.engine_model = Some(mid.clone());
                        this.setup.model = mid.clone();
                        this.setup.test = None;
                        cx.notify();
                    }));
                if m.id == rec.id {
                    card = card.chip("Recomendado");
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
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child("Búsqueda por significado (opcional)"))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child("Con este modelo Quill encuentra notas por lo que dicen, no solo por las palabras exactas. Se ejecuta en este equipo."))
            .child(model_download_row(t, e, false, cx, "quill-setup-dl-emb"))
            .into_any_element()
    }

    fn setup_server_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.setup.scanning {
            return busy_line(t, "Buscando Ollama y LM Studio en este equipo…").into_any_element();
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
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("No encuentro un servidor local"))
                        .child(div().text_color(t.text_muted).child("Ni Ollama (127.0.0.1:11434) ni LM Studio (127.0.0.1:1234) responden. Si está instalado, ábrelo; si no, instálalo desde su web oficial.")),
                ),
            );
            col = col.child(
                div()
                    .flex()
                    .gap(t.space_2)
                    .child(Button::new("quill-setup-rescan", "Buscar de nuevo").sm().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.setup_scan(cx))))
                    .child(Button::new("quill-setup-ollama", "Web de Ollama").sm().ghost().icon(IconName::ExternalLink).on_click(|_, _, cx| cx.open_url("https://ollama.com/download")))
                    .child(Button::new("quill-setup-lmstudio", "Web de LM Studio").sm().ghost().icon(IconName::ExternalLink).on_click(|_, _, cx| cx.open_url("https://lmstudio.ai/download"))),
            );
            return col.into_any_element();
        }
        let mut servers = div().flex().flex_col().gap(t.space_1_5);
        for (i, (kind, url, res)) in self.setup.servers.clone().into_iter().enumerate() {
            let k = kind;
            let addr = url.split("://").nth(1).unwrap_or(&url).trim_end_matches("/v1").to_string();
            let (desc, ok) = match &res {
                Ok(m) if m.is_empty() => (format!("{addr} · en marcha, pero sin modelos"), true),
                Ok(m) => (format!("{addr} · {} {}", m.len(), if m.len() == 1 { "modelo" } else { "modelos" }), true),
                Err(_) => (format!("{addr} · no responde"), false),
            };
            let mut card = RadioCard::new(("quill-setup-server", i), IconName::Monitor, kind.label(), desc, self.setup.server == Some(kind));
            if super::service::recommended(kind) {
                card = card.chip("Recomendada");
            }
            if ok {
                card = card.on_select(cx.listener(move |this, _, _, cx| this.setup_server(k, cx)));
            }
            servers = servers.child(div().when(!ok, |d| d.opacity(0.55)).child(card));
        }
        col = col.child(servers);
        if self.setup.server.is_some() {
            if self.setup.models.is_empty() {
                col = col.child(div().text_size(t.text_sm).text_color(t.text_muted).child("Este servidor no tiene modelos. Descarga uno con su propia aplicación (por ejemplo, «ollama pull qwen3:8b») y pulsa «Buscar de nuevo»."));
            } else {
                col = col.child(self.setup_models_list(t, cx));
            }
        }
        col = col.child(div().flex().child(Button::new("quill-setup-rescan", "Buscar de nuevo").sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.setup_scan(cx)))));
        col.into_any_element()
    }

    fn setup_key_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let kinds = super::service::cloud_kinds();
        let sel = kinds.iter().position(|k| Some(*k) == self.setup.key_kind).unwrap_or(0);
        let kind = kinds[sel];
        // Two cards per row: the provider, its «Recomendada» badge, and the European note.
        let mut grid = div().flex().flex_col().gap(t.space_1_5);
        for (r, pair) in kinds.chunks(2).enumerate() {
            let mut row = div().flex().gap(t.space_1_5);
            for (c, k) in pair.iter().copied().enumerate() {
                let desc = match k {
                    ProviderKind::Mistral => "Mistral AI, Francia. Con región UE.",
                    ProviderKind::OpenAi => "OpenAI, Estados Unidos. Con región UE.",
                    ProviderKind::Anthropic => "Anthropic, Estados Unidos. Sin versión para la UE.",
                    ProviderKind::Gemini => "Google, Estados Unidos. Sin versión para la UE.",
                    ProviderKind::Meta => "Meta, Estados Unidos. Sin versión para la UE.",
                    ProviderKind::DeepSeek => "DeepSeek, China. Procesa y guarda en China.",
                    _ => "",
                };
                let mut card = RadioCard::new(("quill-setup-keykind", r * 2 + c), IconName::Cloud, super::service::short_label(k), desc, k == kind)
                    .on_select(cx.listener(move |this, _, _, cx| this.setup_key_kind(k, cx)));
                if super::service::recommended(k) {
                    card = card.chip("Recomendada");
                }
                row = row.child(div().flex_1().min_w_0().child(card));
            }
            if pair.len() == 1 {
                row = row.child(div().flex_1());
            }
            grid = grid.child(row);
        }
        let mut col = div().flex().flex_col().gap(t.space_3).child(grid).child(self.setup_region_block(kind, t, cx));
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
                                .child(div().text_color(t.text_strong).font_weight(FontWeight::SEMIBOLD).child(if place == KeyPlace::Keyring { "Clave guardada" } else { "Clave solo en esta sesión" }))
                                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(keys::place_text(place))),
                        )
                        .child(Button::new("quill-setup-unkey", "Quitar").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.setup_forget_key(cx)))),
                );
                if self.setup.models_busy {
                    col = col.child(busy_line(t, &format!("Pidiendo a {} sus modelos…", kind.label())));
                } else {
                    if let Some(e) = self.setup.models_error.clone().filter(|_| !self.setup.eu_refused) {
                        col = col.child(Callout::new().tone(CalloutTone::Danger).icon(IconName::CircleAlert).text(format!("{e} Comprueba la clave, la región o la dirección.")));
                    }
                    if !self.setup.models.is_empty() {
                        col = col.child(self.setup_models_list(t, cx));
                    }
                }
            }
            None => {
                let field = self.key_field.clone();
                col = col
                    .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(format!("Clave de {}", kind.label())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(div().flex_1().child(field))
                            .child(Button::new("quill-setup-savekey", if self.setup.key_busy { "Guardando…" } else { "Guardar" }).primary().disabled(self.setup.key_busy).on_click(cx.listener(|this, _, _, cx| this.setup_save_key(cx)))),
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
                                self.setup.key_error.clone().unwrap_or_else(|| format!("Se guarda en {}. Después no se puede ver, solo reemplazar o quitar.", crate::wording::key_store())),
                            )),
                    );
            }
        }
        // («Probar» answers under the model list, `setup_models_list`.)
        col.child(self.setup_advanced_block(kind, t, cx)).into_any_element()
    }

    /// The region selector (providers with several) and what is true about where the provider processes.
    fn setup_region_block(&mut self, kind: ProviderKind, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let custom = self.setup.key_url(kind).map(|u| !super::prefs::is_official(kind, &u)).unwrap_or(true);
        let note = if custom {
            Some("Con una dirección propia, Folio no sabe dónde se procesa.")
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
                .child(div().text_size(t.text_sm).text_color(t.text_secondary).child("Región"))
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
                            .child(div().text_size(t.text_sm).text_color(t.text).child(super::service::EU_KEY_REFUSED))
                            .child(Button::new("quill-setup-use-global", "Usar la región Global").sm().on_click(cx.listener(|this, _, _, cx| this.setup_region(Region::Global, cx)))),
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
        let head = div()
            .id("quill-setup-advanced")
            .flex()
            .items_center()
            .gap(t.space_1)
            .cursor_pointer()
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .hover(|s| s.text_color(t.text))
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(t.icon_sm).color(t.text_faint))
            .child("Avanzado")
            .on_click(cx.listener(|this, _, _, cx| {
                this.setup.advanced = !this.setup.advanced;
                cx.notify();
            }));
        let mut col = div().flex().flex_col().gap(t.space_1_5).child(head);
        if open {
            let official = self.setup.official_url(kind);
            let is_custom = self.setup.custom_url.trim().trim_end_matches('/') != official;
            let hint = self.setup.url_error.clone().unwrap_or_else(|| {
                format!("Solo para un proxy o una pasarela que hable la API de {}. Pulsa Intro para comprobarla.", kind.label())
            });
            let body = div()
                .flex()
                .flex_col()
                .gap(t.space_1_5)
                .child(div().text_size(t.text_sm).text_color(t.text_secondary).child("Dirección del servidor"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(div().flex_1().child(self.url_field.clone()))
                        .child(Button::new("quill-setup-url-reset", "Restablecer").sm().ghost().disabled(!is_custom).on_click(cx.listener(|this, _, _, cx| this.setup_reset_url(cx)))),
                )
                .child(div().text_size(t.text_xs).text_color(if self.setup.url_error.is_some() { t.danger } else { t.text_faint }).child(hint));
            col = col.child(fade_in(body, replay_id("quill-setup-adv", 0), t));
        }
        col.into_any_element()
    }

    /// The models to pick from (radio rows).
    fn setup_models_list(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().id("quill-setup-models").flex().flex_col().max_h(px(220.)).overflow_y_scroll().rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface_sunken);
        let recommended = self.setup.recommended.clone();
        let header = |text: &'static str| {
            div().flex_none().px(t.space_3).pt(t.space_2).pb(t.space_1).text_size(t.text_2xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(text)
        };
        for (i, m) in self.setup.models.clone().into_iter().enumerate() {
            if i == recommended.len() && !recommended.is_empty() {
                list = list.child(header("OTROS MODELOS"));
            }
            let note = recommended.get(i).filter(|(r, _)| *r == m).map(|(_, n)| *n);
            let on = self.setup.model == m;
            let pick = m.clone();
            list = list.child(
                div()
                    .id(("quill-setup-model", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_2_5)
                    .px(t.space_3)
                    .h(t.control_lg)
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.accent_soft))
                    .hover(|s| s.bg(t.surface_hover))
                    .child(Radio::new(("quill-setup-model-r", i), on))
                    .child(div().flex_1().min_w_0().text_color(if on { t.text_strong } else { t.text }).child(m))
                    .children(note.map(|n| div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(n)))
                    .children((i == 0 && note.is_some()).then(|| StatusChip::new("Recomendado").tone(Tone::Accent).icon(IconName::Sparkles)))
                    .on_click(cx.listener(move |this, _, _, cx| this.setup_pick_model(pick.clone(), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child("Modelo"))
            .child(list)
            .child(self.test_line(t))
            .into_any_element()
    }

    fn test_line(&self, t: &folio_ui::Tokens) -> AnyElement {
        if self.setup.testing {
            return busy_line(t, &self.setup.test_step).into_any_element();
        }
        match &self.setup.test {
            Some(Ok(msg)) => line(t, IconName::CircleCheck, t.success, format!("Funciona. {msg}")),
            Some(Err(e)) => line(t, IconName::CircleAlert, t.danger, format!("No funciona: {e}")),
            None => div().into_any_element(),
        }
    }
}

/// A row with a model, its size and its download (progress, pause, resume).
pub(crate) fn model_download_row(t: &folio_ui::Tokens, m: &engine_impl::ModelChoice, recommended: bool, cx: &mut Context<QuillHub>, id: &'static str) -> AnyElement {
    let state = engine_impl::dl_state(&m.id);
    let size = crate::meeting_models::size_label(m.bytes);
    let mid = m.id.clone();
    let control: AnyElement = match &state {
        DlView::Ready => line(t, IconName::CircleCheck, t.success, "Descargado".to_string()),
        DlView::Downloading(..) | DlView::Verifying => Button::new((id, 1usize), "Pausar").sm().icon(IconName::Pause).on_click(cx.listener(|this, _, _, cx| this.setup_pause(cx))).into_any_element(),
        DlView::Paused(..) => Button::new((id, 2usize), "Reanudar").sm().primary().icon(IconName::Play).on_click(cx.listener(move |this, _, _, cx| this.setup_download(mid.clone(), cx))).into_any_element(),
        _ => Button::new((id, 3usize), format!("Descargar ({size})")).sm().primary().icon(IconName::Download).on_click(cx.listener(move |this, _, _, cx| this.setup_download(mid.clone(), cx))).into_any_element(),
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
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(format!(
                        "{} de {} · {} %{}",
                        crate::meeting_models::size_label(*a),
                        crate::meeting_models::size_label(*b),
                        (f * 100.).round() as u32,
                        if paused { " · en pausa" } else { "" }
                    )))
                    .into_any_element(),
            )
        }
        DlView::Verifying => Some(busy_line(t, "Comprobando el archivo…").into_any_element()),
        DlView::DiskLow { need_mb, free_mb } => Some(line(t, IconName::TriangleAlert, t.warning, format!("No hay espacio: hacen falta {need_mb} MB y quedan {free_mb} MB."))),
        DlView::Failed(e) => Some(line(t, IconName::CircleAlert, t.danger, format!("La descarga falló: {e}"))),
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
                                .children(recommended.then(|| StatusChip::new("Recomendado para tu equipo").tone(Tone::Accent).icon(IconName::Sparkles))),
                        )
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(format!("{size} · {}", m.note))),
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
