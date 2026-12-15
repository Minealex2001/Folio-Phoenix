//! «GitHub Copilot» in the set-up flow: Quill asks through the user's own Copilot CLI (`folio_llm::acp`), with
//! the sign-in and the licence they already have (a company one included). Steps: look for the CLI, see whether it
//! is signed in (a session that answers lists its models), sign in (`copilot login`: the browser opens; the CLI
//! keeps the token in the system credential store, never Folio), pick a model.
//!
//! What the CLI prints while signing in (seen with 1.0.126, no terminal): «Opening your browser to authenticate...»,
//! «If it doesn't open automatically, visit:», the link, «Waiting for authorization...»; it ends with status 0 once
//! the browser sign-in is done. The link is offered here in case the browser did not open.

use std::io::{BufRead, BufReader};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use folio_llm::{ErrorKind, ProviderKind};
use folio_ui::forms::Segmented;
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::surfaces::CalloutTone;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div};

use super::backend;
use super::service::QuillHub;
use super::setup::{busy_line, line};
use super::view::run_blocking;

/// Where Copilot's install is explained (read 2026-12-15).
const INSTALL_DOCS: &str = "https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Checking,
    /// No Copilot CLI found.
    Missing,
    /// Installed, no sign-in.
    SignedOut,
    /// `copilot login` running.
    SigningIn,
    /// Signed in: the models are in `Setup::models`.
    Ready,
    /// It did not answer: why.
    Failed(String),
    /// «GitHub Enterprise» chosen and its domain not written (or not valid) yet.
    NeedHost,
}

#[derive(Default)]
pub struct CopilotState {
    pub step: Step,
    /// The `copilot login` running (killed when the flow is left).
    login: Option<Arc<Mutex<Option<Child>>>>,
    /// The sign-in link the CLI printed.
    pub link: Option<String>,
    /// Why the last sign-in did not end well.
    pub note: Option<String>,
    /// The account is on a GitHub Enterprise Cloud with data residency (`*.ghe.com`), not on github.com.
    pub enterprise: bool,
    /// Its host, normalized (`https://empresa.ghe.com`); empty: github.com.
    pub host: String,
    /// Why the domain written cannot be used.
    pub host_error: Option<String>,
    /// Bumped by every check, to drop the answer of an older one (another domain).
    check_epoch: usize,
}

impl CopilotState {
    pub fn stop_login(&mut self) {
        if let Some(slot) = self.login.take()
            && let Some(mut c) = slot.lock().ok().and_then(|mut g| g.take())
        {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.link = None;
    }
}

enum LoginMsg {
    Link(String),
    Done(bool),
}

impl QuillHub {
    /// Entering the Copilot step: the account of the saved connection (github.com or its enterprise domain), then
    /// the check.
    pub(crate) fn setup_copilot_enter(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .setup
            .editing
            .clone()
            .filter(|c| c.kind == ProviderKind::Copilot)
            .or_else(|| self.prefs.connections.iter().find(|c| c.kind == ProviderKind::Copilot).cloned())
            .and_then(|c| c.custom_url())
            .unwrap_or_default();
        let st = &mut self.setup.copilot;
        st.host = saved.clone();
        st.enterprise = !saved.is_empty();
        st.host_error = None;
        let shown = saved.strip_prefix("https://").unwrap_or(&saved).to_string();
        self.ghe_field.update(cx, |f, cx| f.set_value(&shown, cx));
        self.setup_copilot_check(cx);
    }

    /// «github.com» | «GitHub Enterprise».
    pub(crate) fn setup_copilot_enterprise(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.setup.copilot.enterprise == on {
            return;
        }
        self.setup.copilot.enterprise = on;
        self.setup_copilot_host_edited(true, cx);
    }

    /// The domain field changed (`submit`: Intro, or the account switch: check again with it).
    pub(crate) fn setup_copilot_host_edited(&mut self, submit: bool, cx: &mut Context<Self>) {
        let st = &mut self.setup.copilot;
        st.host_error = None;
        if !submit {
            cx.notify();
            return;
        }
        let typed = self.ghe_field.read(cx).value().to_string();
        let st = &mut self.setup.copilot;
        if !st.enterprise {
            st.host.clear();
        } else {
            match folio_llm::acp::normalize_host(&typed) {
                Some(h) if !h.is_empty() => st.host = h,
                Some(_) if typed.trim().is_empty() => {
                    st.host.clear();
                    st.stop_login();
                    st.step = Step::NeedHost;
                    cx.notify();
                    return;
                }
                // «github.com» typed as the enterprise domain: that is the other option
                Some(_) => {
                    st.enterprise = false;
                    st.host.clear();
                }
                None => {
                    st.host_error = Some("Escribe solo el dominio, por ejemplo «empresa.ghe.com».".into());
                    st.stop_login();
                    st.step = Step::NeedHost;
                    cx.notify();
                    return;
                }
            }
        }
        self.setup_copilot_check(cx);
    }

    /// Looks for the CLI and asks it for its models: that also says whether it is signed in.
    pub(crate) fn setup_copilot_check(&mut self, cx: &mut Context<Self>) {
        self.setup.copilot.stop_login();
        self.setup.copilot.step = Step::Checking;
        self.setup.models.clear();
        self.setup.recommended.clear();
        self.setup.test = None;
        if self.setup.copilot.enterprise && self.setup.copilot.host.is_empty() {
            self.setup.copilot.step = Step::NeedHost;
            cx.notify();
            return;
        }
        let epoch = self.setup.epoch;
        self.setup.copilot.check_epoch += 1;
        let check = self.setup.copilot.check_epoch;
        let host = self.setup.copilot.host.clone();
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let res = run_blocking(move || match folio_llm::acp::find_cli() {
                None => {
                    crate::diag::warn("quill: GitHub Copilot CLI no encontrado", &[("variable_FOLIO_COPILOT_CLI", std::env::var_os("FOLIO_COPILOT_CLI").is_some().into())]);
                    Err(None)
                }
                Some(cli) => {
                    crate::diag::info("quill: comprobar GitHub Copilot", &[("cli", (&cli).into()), ("versión", folio_llm::acp::cli_version(&cli).map(|v| crate::diag::text(v)).into()), ("enterprise", (!host.is_empty()).into())]);
                    backend::list_models(ProviderKind::Copilot, &host, None).map_err(Some)
                }
            })
            .await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch || this.setup.copilot.check_epoch != check {
                    return;
                }
                this.setup.copilot.step = match res {
                    Ok(mut list) => {
                        if list.is_empty() {
                            list.push(folio_llm::acp::DEFAULT_MODEL.to_string());
                        }
                        let saved = this.prefs.model_for(ProviderKind::Copilot);
                        this.setup.model = [this.setup.model.clone(), saved].into_iter().find(|m| list.contains(m)).unwrap_or_else(|| list[0].clone());
                        this.setup.models = list;
                        this.setup.copilot.note = None;
                        Step::Ready
                    }
                    Err(None) => Step::Missing,
                    Err(Some(e)) if e.kind == ErrorKind::Auth => Step::SignedOut,
                    Err(Some(e)) => {
                        crate::diag::warn("quill: GitHub Copilot no está listo", &[("tipo", "copilot".into()), ("detalle", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]);
                        Step::Failed(e.message)
                    }
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// «Iniciar sesión»: `copilot login`; when it ends well, check again.
    pub(crate) fn setup_copilot_login(&mut self, cx: &mut Context<Self>) {
        self.setup.copilot.stop_login();
        self.setup.copilot.note = None;
        let Some(cli) = folio_llm::acp::find_cli() else {
            self.setup.copilot.step = Step::Missing;
            cx.notify();
            return;
        };
        let mut child = match folio_llm::acp::start_login(&cli, &self.setup.copilot.host) {
            Ok(c) => c,
            Err(e) => {
                crate::diag::warn("quill: no se pudo abrir el inicio de sesión de Copilot", &[("error", crate::diag::err(&e))]);
                self.setup.copilot.note = Some("No se pudo abrir el inicio de sesión de Copilot.".into());
                cx.notify();
                return;
            }
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<LoginMsg>();
        if let Some(out) = child.stdout.take() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(out).lines().map_while(Result::ok) {
                    let l = l.trim();
                    if l.starts_with("https://github.com/") || l.starts_with("https://") && l.contains("/login/") {
                        let _ = tx.unbounded_send(LoginMsg::Link(l.to_string()));
                    }
                }
            });
        }
        let slot = Arc::new(Mutex::new(Some(child)));
        let waiter = slot.clone();
        std::thread::spawn(move || {
            loop {
                let done = match waiter.lock() {
                    Ok(mut g) => match g.as_mut() {
                        Some(c) => match c.try_wait() {
                            Ok(Some(st)) => {
                                crate::diag::info("quill: terminó el inicio de sesión de Copilot", &[("ok", st.success().into()), ("salida", st.code().into())]);
                                Some(st.success())
                            }
                            Ok(None) => None,
                            Err(e) => {
                                crate::diag::warn("quill: no se pudo leer el estado del inicio de sesión de Copilot", &[("error", crate::diag::err(&e))]);
                                Some(false)
                            }
                        },
                        None => return, // stopped from the flow
                    },
                    Err(_) => Some(false),
                };
                if let Some(ok) = done {
                    let _ = tx.unbounded_send(LoginMsg::Done(ok));
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
        self.setup.copilot.login = Some(slot);
        self.setup.copilot.step = Step::SigningIn;
        let epoch = self.setup.epoch;
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            use futures::StreamExt;
            while let Some(m) = rx.next().await {
                let stop = this
                    .update(cx, |this, cx| {
                        if this.setup.epoch != epoch || this.setup.copilot.step != Step::SigningIn {
                            return true;
                        }
                        let stop = match m {
                            LoginMsg::Link(l) => {
                                this.setup.copilot.link = Some(l);
                                false
                            }
                            LoginMsg::Done(ok) => {
                                this.setup.copilot.login = None;
                                this.setup.copilot.link = None;
                                if ok {
                                    this.setup_copilot_check(cx);
                                } else {
                                    this.setup.copilot.step = Step::SignedOut;
                                    this.setup.copilot.note =
                                        Some("No se completó el inicio de sesión. Si sigue fallando, inicia sesión desde un terminal con «copilot login».".into());
                                }
                                true
                            }
                        };
                        cx.notify();
                        stop
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(crate) fn setup_copilot_cancel_login(&mut self, cx: &mut Context<Self>) {
        self.setup.copilot.stop_login();
        self.setup.copilot.step = Step::SignedOut;
        cx.notify();
    }

    pub(crate) fn setup_copilot_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_3);
        let callout = |tone: CalloutTone, icon: IconName, title: &str, text: String| {
            Callout::new().tone(tone).icon(icon).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title.to_string()))
                    .child(div().text_color(t.text_muted).child(text)),
            )
        };
        col = col.child(self.setup_copilot_account(t, cx));
        let again = |id: &'static str, cx: &mut Context<Self>| Button::new(id, "Buscar de nuevo").sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.setup_copilot_check(cx)));
        match self.setup.copilot.step.clone() {
            Step::NeedHost => {}
            Step::Checking => col = col.child(busy_line(t, "Buscando GitHub Copilot CLI en este equipo…")),
            Step::Missing => {
                col = col.child(callout(
                    CalloutTone::Warning,
                    IconName::TriangleAlert,
                    "No encuentro GitHub Copilot CLI",
                    "Quill usa el Copilot CLI de este equipo, con tu cuenta y tu licencia. Instálalo (por ejemplo, «npm install -g @github/copilot») y pulsa «Buscar de nuevo».".into(),
                ));
                col = col.child(
                    div()
                        .flex()
                        .gap(t.space_2)
                        .child(again("quill-copilot-rescan", cx))
                        .child(Button::new("quill-copilot-docs", "Cómo instalarlo").sm().ghost().icon(IconName::ExternalLink).on_click(|_, _, cx| cx.open_url(INSTALL_DOCS))),
                );
            }
            Step::SignedOut => {
                col = col.child(callout(
                    CalloutTone::Accent,
                    IconName::LogIn,
                    "Copilot está instalado, pero sin sesión iniciada",
                    format!(
                        "Inicia sesión con tu cuenta de {}. Se abre el navegador; la sesión la guarda Copilot en {}, no Folio.",
                        self.setup_copilot_where(),
                        crate::wording::key_store()
                    ),
                ));
                if let Some(n) = self.setup.copilot.note.clone() {
                    col = col.child(line(t, IconName::CircleAlert, t.danger, n));
                }
                col = col.child(
                    div()
                        .flex()
                        .gap(t.space_2)
                        .child(Button::new("quill-copilot-login", "Iniciar sesión").sm().primary().icon(IconName::LogIn).on_click(cx.listener(|this, _, _, cx| this.setup_copilot_login(cx))))
                        .child(again("quill-copilot-recheck", cx)),
                );
            }
            Step::SigningIn => {
                col = col.child(busy_line(t, "Termina de iniciar sesión en el navegador. Quill espera aquí…"));
                let mut row = div().flex().gap(t.space_2);
                if let Some(link) = self.setup.copilot.link.clone() {
                    row = row.child(Button::new("quill-copilot-link", "Abrir el enlace").sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| cx.open_url(&link)));
                }
                row = row.child(Button::new("quill-copilot-cancel", "Cancelar").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.setup_copilot_cancel_login(cx))));
                col = col.child(row);
                if self.setup.copilot.link.is_some() {
                    col = col.child(div().text_size(t.text_xs).text_color(t.text_faint).child("Si el navegador no se ha abierto, «Abrir el enlace» lleva a la página de GitHub."));
                }
            }
            Step::Failed(why) => {
                col = col.child(callout(CalloutTone::Warning, IconName::TriangleAlert, "GitHub Copilot no responde", why));
                col = col.child(div().flex().child(again("quill-copilot-retry", cx)));
            }
            Step::Ready => {
                col = col.child(line(t, IconName::CircleCheck, t.success, format!("Sesión iniciada en GitHub Copilot ({}).", self.setup_copilot_where())));
                col = col.child(self.setup_models_list(t, cx));
                if let Some(n) = super::service::provider_note(ProviderKind::Copilot, None) {
                    col = col.child(div().text_size(t.text_xs).text_color(t.text_faint).child(n));
                }
            }
        }
        col.into_any_element()
    }
}

impl QuillHub {
    /// «github.com» or the enterprise domain, for sentences.
    fn setup_copilot_where(&self) -> String {
        let h = &self.setup.copilot.host;
        if h.is_empty() { "github.com".into() } else { h.trim_start_matches("https://").to_string() }
    }

    /// Where the Copilot licence lives: github.com, or a GitHub Enterprise Cloud with data residency (`*.ghe.com`).
    fn setup_copilot_account(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ent = self.setup.copilot.enterprise;
        let hub = cx.entity();
        let mut col = div().flex().flex_col().gap(t.space_1_5).child(
            div().flex().items_center().gap(t.space_3).child(div().text_size(t.text_sm).text_color(t.text_secondary).child("Cuenta de GitHub")).child(
                Segmented::new("quill-copilot-account", vec![("github.com".into(), None), ("Empresa".into(), None)], usize::from(ent))
                    .on_select(move |i, _, cx| hub.update(cx, |this, cx| this.setup_copilot_enterprise(i == 1, cx))),
            ),
        );
        if ent {
            let err = self.setup.copilot.host_error.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(div().text_size(t.text_sm).text_color(t.text_secondary).child("Dominio de GitHub Enterprise de tu empresa"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(div().flex_1().child(self.ghe_field.clone()))
                        .child(Button::new("quill-copilot-host-ok", "Comprobar").sm().on_click(cx.listener(|this, _, _, cx| this.setup_copilot_host_edited(true, cx)))),
                )
                .child(div().text_size(t.text_xs).text_color(if err.is_some() { t.danger } else { t.text_faint }).child(err.unwrap_or_else(|| {
                    "El de GitHub Enterprise con residencia de datos, el que ves en la barra del navegador al entrar en GitHub (por ejemplo, empresa.ghe.com). Pulsa Intro para comprobarlo.".into()
                })));
            col = col.child(fade_in(body, replay_id("quill-copilot-host", 0), t));
        }
        col.into_any_element()
    }
}
