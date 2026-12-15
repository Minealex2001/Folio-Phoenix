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
    /// Looks for the CLI and asks it for its models: that also says whether it is signed in.
    pub(crate) fn setup_copilot_check(&mut self, cx: &mut Context<Self>) {
        self.setup.copilot.stop_login();
        self.setup.copilot.step = Step::Checking;
        self.setup.models.clear();
        self.setup.recommended.clear();
        self.setup.test = None;
        let epoch = self.setup.epoch;
        self.setup.work = Some(cx.spawn(async move |this, cx| {
            let res = run_blocking(|| match folio_llm::acp::find_cli() {
                None => Err(None),
                Some(_) => backend::list_models(ProviderKind::Copilot, "", None).map_err(Some),
            })
            .await;
            this.update(cx, |this, cx| {
                if this.setup.epoch != epoch {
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
                    Err(Some(e)) => Step::Failed(e.message),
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
        let mut child = match folio_llm::acp::start_login(&cli) {
            Ok(c) => c,
            Err(_) => {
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
                            Ok(Some(st)) => Some(st.success()),
                            Ok(None) => None,
                            Err(_) => Some(false),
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
        let again = |id: &'static str, cx: &mut Context<Self>| Button::new(id, "Buscar de nuevo").sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.setup_copilot_check(cx)));
        match self.setup.copilot.step.clone() {
            Step::Checking => return busy_line(t, "Buscando GitHub Copilot CLI en este equipo…").into_any_element(),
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
                        "Inicia sesión con tu cuenta de GitHub (la de la empresa si tu licencia es de empresa). Se abre el navegador; la sesión la guarda Copilot en {}, no Folio.",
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
                col = col.child(line(t, IconName::CircleCheck, t.success, "Sesión iniciada en GitHub Copilot.".to_string()));
                col = col.child(self.setup_models_list(t, cx));
                if let Some(n) = super::service::provider_note(ProviderKind::Copilot, None) {
                    col = col.child(div().text_size(t.text_xs).text_color(t.text_faint).child(n));
                }
            }
        }
        col.into_any_element()
    }
}
