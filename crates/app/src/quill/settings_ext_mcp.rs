//! Ajustes › Quill › «Herramientas externas (MCP)»: the MCP servers of other apps Quill may use (Jira, the company's
//! own…). A server list with its state, «Añadir servidor» / «Editar» (a program of this computer or a remote
//! address with no authentication, a header or browser sign-in), «Probar» (connects and lists its tools), each tool
//! on/off with its rule (Preguntar / Siempre / Nunca), «Quitar», and «Pegar configuración» (the `mcpServers` JSON of
//! Claude Desktop, Cursor or VS Code). The logic is `ext_mcp.rs`; this is only the page.
//!
//! Not to be confused with «Conectar otras apps» (`settings_mcp.rs`), where Folio is the server.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_mcp::client::ErrorKind;
use folio_quill::tools::Rule;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, Presence, fade_in, present, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, AppContext, Context, Entity, Global, Window, div, px};
use zeroize::Zeroizing;

use super::QuillHub;
use super::ext_mcp::{self, ExtServer, RemoteAuth, Status, Transport};
use super::service::QuillEvent;
use crate::field::TextField;
use crate::textarea::TextArea;

pub struct ExtSettings {
    hub: Entity<QuillHub>,
    form: Presence,
    /// The server being edited (`None`: a new one).
    editing: Option<String>,
    remote: bool,
    /// 0 none, 1 header, 2 sign-in.
    auth: usize,
    f_name: Entity<TextField>,
    f_command: Entity<TextField>,
    f_args: Entity<TextField>,
    f_cwd: Entity<TextField>,
    f_env: Entity<TextArea>,
    f_url: Entity<TextField>,
    f_header_name: Entity<TextField>,
    f_header_value: Entity<TextField>,
    f_client_id: Entity<TextField>,
    form_error: Option<String>,
    /// The server whose tools are open.
    open_tools: Option<String>,
    tools_presence: Presence,
    confirm_remove: Option<String>,
    /// What the last «Pegar configuración» did (error?, text).
    import_note: Option<(bool, String)>,
    /// A browser sign-in waiting (server id, stop).
    signing: Option<(String, Arc<AtomicBool>)>,
    /// Bumped on every state change (replays the fades).
    epoch: usize,
}

struct Pane(Entity<ExtSettings>);
impl Global for Pane {}

/// Called by `Quill::new`.
pub(crate) fn install<V: 'static>(hub: Entity<QuillHub>, cx: &mut Context<V>) {
    let pane = cx.new(|cx| ExtSettings::new(hub, cx));
    cx.set_global(Pane(pane));
}

/// The section, for Ajustes › Quill.
pub fn section(cx: &App) -> AnyElement {
    match cx.try_global::<Pane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => div().into_any_element(),
    }
}

/// Split a line of arguments like a shell does for the simple cases: spaces separate, quotes group.
fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The arguments back as one line (quoted when they have spaces).
fn join_args(a: &[String]) -> String {
    a.iter().map(|x| if x.is_empty() || x.chars().any(char::is_whitespace) { format!("\"{x}\"") } else { x.clone() }).collect::<Vec<_>>().join(" ")
}

/// `NOMBRE=valor` lines: (name, value; empty value = keep the saved one).
fn parse_env(s: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (k, v) = line.split_once('=').unwrap_or((line, ""));
        let k = k.trim();
        if k.is_empty() || k.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '_')) {
            return Err(format!("«{k}» no es un nombre de variable válido (letras, números y _)."));
        }
        out.push((k.to_string(), v.to_string()));
    }
    Ok(out)
}

fn rule_index(r: Rule) -> usize {
    match r {
        Rule::Ask => 0,
        Rule::Always => 1,
        Rule::Never => 2,
    }
}

/// A handler for a control that passes a value (switch, segmented) calling back into the page.
fn on<T: 'static>(cx: &Context<ExtSettings>, f: impl Fn(&mut ExtSettings, T, &mut Context<ExtSettings>) + 'static) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let ent = cx.entity().downgrade();
    move |v, _, cx| {
        ent.update(cx, |this, cx| f(this, v, cx)).ok();
    }
}

fn no_clipboard() -> bool {
    cfg!(debug_assertions) && std::env::var_os("FOLIO_TEST_NO_CLIPBOARD").is_some()
}

impl ExtSettings {
    fn new(hub: Entity<QuillHub>, cx: &mut Context<Self>) -> Self {
        let plain = |id: &str, ph: &str, cx: &mut Context<Self>| cx.new(|cx| TextField::plain(id, ph, cx).max_chars(2000));
        let f_name = plain("ext-name", "Jira, la intranet…", cx);
        let f_command = plain("ext-command", "npx, uvx, /ruta/al/programa…", cx);
        let f_args = plain("ext-args", "-y @empresa/servidor-mcp --modo lectura", cx);
        let f_cwd = plain("ext-cwd", "Opcional", cx);
        let f_url = plain("ext-url", "https://mcp.empresa.com/mcp", cx);
        let f_header_name = plain("ext-header-name", "Authorization", cx);
        let f_header_value = cx.new(|cx| TextField::secret("ext-header-value", "Bearer …", cx).max_chars(8000));
        let f_client_id = plain("ext-client-id", "Opcional: si el administrador te dio uno", cx);
        let f_env = cx.new(|cx| TextArea::new("ext-env", "NOMBRE=valor (una por línea)", cx).multiline().max_lines(8));
        Self {
            hub,
            form: Presence::new(false),
            editing: None,
            remote: false,
            auth: 0,
            f_name,
            f_command,
            f_args,
            f_cwd,
            f_env,
            f_url,
            f_header_name,
            f_header_value,
            f_client_id,
            form_error: None,
            open_tools: None,
            tools_presence: Presence::new(false),
            confirm_remove: None,
            import_note: None,
            signing: None,
            epoch: 0,
        }
    }

    fn servers(&self, cx: &App) -> Vec<ExtServer> {
        self.hub.read(cx).prefs.external.servers.clone()
    }

    fn change(&mut self, f: impl FnOnce(&mut ext_mcp::ExtPrefs), cx: &mut Context<Self>) {
        self.hub.update(cx, |h, cx| h.change_prefs(|p| f(&mut p.external), cx));
        self.epoch += 1;
        cx.notify();
    }

    fn toast(&self, message: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        let message = message.into();
        self.hub.update(cx, |_, cx| cx.emit(QuillEvent::Toast { message, error }));
    }

    // -- the form

    fn open_form(&mut self, server: Option<&ExtServer>, window: &mut Window, cx: &mut Context<Self>) {
        let set = |f: &Entity<TextField>, v: &str, cx: &mut Context<Self>| f.update(cx, |f, cx| f.set_value(v, cx));
        self.form_error = None;
        self.editing = server.map(|s| s.id.clone());
        set(&self.f_header_value.clone(), "", cx);
        self.f_env.update(cx, |f, cx| f.clear(cx));
        match server {
            None => {
                for f in [&self.f_name, &self.f_command, &self.f_args, &self.f_cwd, &self.f_url, &self.f_header_name, &self.f_client_id].map(Clone::clone) {
                    set(&f, "", cx);
                }
                self.remote = false;
                self.auth = 0;
            }
            Some(s) => {
                set(&self.f_name.clone(), &s.name, cx);
                match &s.transport {
                    Transport::Local { command, args, env, cwd } => {
                        self.remote = false;
                        set(&self.f_command.clone(), command, cx);
                        set(&self.f_args.clone(), &join_args(args), cx);
                        set(&self.f_cwd.clone(), cwd, cx);
                        // the names only: an empty value keeps the saved one
                        let lines = env.iter().map(|k| format!("{k}=")).collect::<Vec<_>>().join("\n");
                        self.f_env.update(cx, |f, cx| f.set_value(&lines, cx));
                    }
                    Transport::Remote { url, auth } => {
                        self.remote = true;
                        set(&self.f_url.clone(), url, cx);
                        match auth {
                            RemoteAuth::None => self.auth = 0,
                            RemoteAuth::Header { name } => {
                                self.auth = 1;
                                set(&self.f_header_name.clone(), name, cx);
                            }
                            RemoteAuth::OAuth { client_id } => {
                                self.auth = 2;
                                set(&self.f_client_id.clone(), client_id, cx);
                            }
                        }
                    }
                }
            }
        }
        let motion = tokens(cx).motion_base;
        self.form = Presence::new(false);
        self.form.set(true, motion, cx);
        self.f_name.update(cx, |f, cx| f.focus(window, cx));
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        let motion = tokens(cx).motion_base;
        self.form.set(false, motion, cx);
        self.editing = None;
        self.form_error = None;
    }

    fn save_form(&mut self, cx: &mut Context<Self>) {
        let val = |f: &Entity<TextField>, cx: &Context<Self>| f.read(cx).value().trim().to_string();
        let name = val(&self.f_name, cx);
        let fail = |this: &mut Self, msg: &str, cx: &mut Context<Self>| {
            this.form_error = Some(msg.to_string());
            this.epoch += 1;
            cx.notify();
        };
        if name.is_empty() {
            return fail(self, "Ponle un nombre: es como lo verás en las tarjetas de permiso.", cx);
        }
        let mut env_values: Vec<(String, String)> = Vec::new();
        let mut header_value: Option<String> = None;
        let transport = if self.remote {
            let url = val(&self.f_url, cx);
            let lower = url.to_lowercase();
            let loopback = folio_mcp::client::oauth::is_loopback_url(&url);
            if !(lower.starts_with("https://") || (lower.starts_with("http://") && loopback)) {
                return fail(self, "La dirección tiene que empezar por https:// (http:// solo para este equipo).", cx);
            }
            let auth = match self.auth {
                1 => {
                    let hn = val(&self.f_header_name, cx);
                    if hn.is_empty() || hn.chars().any(|c| c.is_whitespace() || c == ':') {
                        return fail(self, "Escribe el nombre de la cabecera, por ejemplo Authorization.", cx);
                    }
                    let hv = self.f_header_value.read(cx).value().to_string();
                    if !hv.trim().is_empty() {
                        header_value = Some(hv.trim().to_string());
                    }
                    RemoteAuth::Header { name: hn }
                }
                2 => RemoteAuth::OAuth { client_id: val(&self.f_client_id, cx) },
                _ => RemoteAuth::None,
            };
            Transport::Remote { url, auth }
        } else {
            let command = val(&self.f_command, cx);
            if command.is_empty() {
                return fail(self, "Escribe la orden que arranca el servidor.", cx);
            }
            match parse_env(self.f_env.read(cx).value()) {
                Ok(e) => env_values = e,
                Err(e) => return fail(self, &e, cx),
            }
            Transport::Local { command, args: split_args(&val(&self.f_args, cx)), env: env_values.iter().map(|e| e.0.clone()).collect(), cwd: val(&self.f_cwd, cx) }
        };
        let old = self.editing.as_ref().and_then(|id| self.servers(cx).into_iter().find(|s| &s.id == id));
        let server = match &old {
            Some(o) => {
                let same_place = std::mem::discriminant(&o.transport) == std::mem::discriminant(&transport);
                ExtServer { name: name.clone(), transport: transport.clone(), era: None, tools: if same_place { o.tools.clone() } else { Vec::new() }, ..o.clone() }
            }
            None => ExtServer::new(&name, transport.clone()),
        };
        let id = server.id.clone();
        let header_kept = matches!(transport, Transport::Remote { auth: RemoteAuth::Header { .. }, .. });
        let oauth_kept = matches!(transport, Transport::Remote { auth: RemoteAuth::OAuth { .. }, .. }) && old.as_ref().is_some_and(|o| o.transport == transport);
        let header_value = header_value.map(Zeroizing::new);
        let env_values: Vec<(String, Zeroizing<String>)> = env_values.into_iter().map(|(k, v)| (k, Zeroizing::new(v))).collect();
        let s2 = server.clone();
        self.change(
            move |p| match p.get_mut(&s2.id) {
                Some(cur) => *cur = s2,
                None => p.servers.push(s2),
            },
            cx,
        );
        self.close_form(cx);
        ext_mcp::set_status(&id, Status::Working("Guardando…".into()));
        // the secrets: off the UI thread (the keyring may take a moment)
        let task = cx.background_spawn(async move {
            let (cur, _) = ext_mcp::load_secrets(&id);
            let mut next = ext_mcp::Secrets::default();
            for (k, v) in env_values {
                let v = if v.is_empty() { cur.env.get(&k).cloned() } else { Some(v) };
                if let Some(v) = v {
                    next.env.insert(k, v);
                }
            }
            next.header = if header_kept { header_value.or(cur.header) } else { None };
            next.oauth = if oauth_kept { cur.oauth } else { None };
            let r = ext_mcp::save_secrets(&id, &next);
            ext_mcp::forget(&id);
            r
        });
        let id = server.id.clone();
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| match r {
                Ok(_) => this.probe(&id, cx),
                Err(e) => {
                    ext_mcp::set_status(&id, Status::Error(format!("No se pudieron guardar sus claves: {e}")));
                    this.epoch += 1;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // -- per server

    fn probe(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(server) = self.servers(cx).into_iter().find(|s| s.id == id) else { return };
        ext_mcp::set_status(id, Status::Working("Conectando…".into()));
        self.epoch += 1;
        cx.notify();
        let s = server.clone();
        let task = cx.background_spawn(async move { ext_mcp::probe(&s, &|| false) });
        let id = id.to_string();
        let oauth = server.uses_oauth();
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(p) => {
                        let n = p.tools.len();
                        let about = if p.server_name.trim().is_empty() { format!("MCP {}", p.version) } else { format!("{} · MCP {}", p.server_name.trim(), p.version) };
                        let era = p.era.id().to_string();
                        this.change(
                            |prefs| {
                                if let Some(s) = prefs.get_mut(&id) {
                                    s.tools = ext_mcp::merge_tools(&s.tools, &p.tools);
                                    s.era = Some(era);
                                }
                            },
                            cx,
                        );
                        ext_mcp::set_status(&id, Status::Connected { tools: n, about });
                        if this.open_tools.is_none() && n > 0 {
                            this.toggle_tools(&id, cx);
                        }
                    }
                    Err(e) if oauth && e.kind == ErrorKind::Auth => ext_mcp::set_status(&id, Status::NeedsSignIn),
                    Err(e) => ext_mcp::set_status(&id, Status::Error(ext_mcp::error_text(&e))),
                }
                this.epoch += 1;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn sign_in(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(server) = self.servers(cx).into_iter().find(|s| s.id == id) else { return };
        if let Some((_, stop)) = self.signing.take() {
            stop.store(true, Ordering::SeqCst);
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.signing = Some((id.to_string(), stop.clone()));
        ext_mcp::set_status(id, Status::Working("Preparando el inicio de sesión…".into()));
        self.epoch += 1;
        cx.notify();
        let begin = cx.background_spawn(async move { ext_mcp::sign_in_begin(&server) });
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let pending = begin.await;
            let pending = match pending {
                Ok(p) => p,
                Err(e) => {
                    this.update(cx, |this, cx| {
                        this.signing = None;
                        ext_mcp::set_status(&id, Status::Error(ext_mcp::error_text(&e)));
                        this.epoch += 1;
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            let url = pending.url.clone();
            this.update(cx, |this, cx| {
                crate::kinds::open_url(cx, &url);
                ext_mcp::set_status(&id, Status::Working("Termina el inicio de sesión en el navegador…".into()));
                this.epoch += 1;
                cx.notify();
            })
            .ok();
            let s2 = stop.clone();
            let id2 = id.clone();
            let done = cx
                .background_spawn(async move {
                    let stored = pending.finish(&|| s2.load(Ordering::SeqCst), folio_mcp::client::oauth::WAIT)?;
                    ext_mcp::sign_in_keep(&id2, stored).map_err(|e| folio_mcp::client::McpError::new(ErrorKind::Auth, format!("No se pudo guardar la sesión: {e}")))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.signing.as_ref().is_some_and(|(i, _)| *i == id) {
                    this.signing = None;
                }
                match done {
                    Ok(_) => this.probe(&id, cx),
                    Err(e) if e.kind == ErrorKind::Cancelled => {
                        ext_mcp::set_status(&id, Status::NeedsSignIn);
                        this.epoch += 1;
                        cx.notify();
                    }
                    Err(e) => {
                        ext_mcp::set_status(&id, Status::Error(ext_mcp::error_text(&e)));
                        this.epoch += 1;
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some((_, stop)) = self.signing.take() {
            stop.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.confirm_remove.as_deref() != Some(id) {
            self.confirm_remove = Some(id.to_string());
            cx.notify();
            return;
        }
        self.confirm_remove = None;
        if self.open_tools.as_deref() == Some(id) {
            self.open_tools = None;
        }
        let id2 = id.to_string();
        self.change(move |p| p.servers.retain(|s| s.id != id2), cx);
        let id2 = id.to_string();
        cx.background_spawn(async move {
            ext_mcp::forget(&id2);
            ext_mcp::delete_secrets(&id2);
        })
        .detach();
    }

    fn set_enabled(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let id2 = id.to_string();
        self.change(
            move |p| {
                if let Some(s) = p.get_mut(&id2) {
                    s.enabled = on;
                }
            },
            cx,
        );
        if !on {
            let id2 = id.to_string();
            cx.background_spawn(async move { ext_mcp::forget(&id2) }).detach();
        }
    }

    fn toggle_tools(&mut self, id: &str, cx: &mut Context<Self>) {
        let motion = tokens(cx).motion_base;
        if self.open_tools.as_deref() == Some(id) {
            self.open_tools = None;
            self.tools_presence.set(false, motion, cx);
        } else {
            self.open_tools = Some(id.to_string());
            self.tools_presence = Presence::new(false);
            self.tools_presence.set(true, motion, cx);
        }
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let raw = if no_clipboard() { std::env::var_os("FOLIO_TEST_PASTE_TEXT").and_then(|p| std::fs::read_to_string(p).ok()) } else { cx.read_from_clipboard().and_then(|c| c.text()) };
        let raw = raw.unwrap_or_default();
        self.epoch += 1;
        if raw.trim().is_empty() {
            self.import_note = Some((true, "El portapapeles está vacío: copia antes la configuración (el bloque «mcpServers» o «servers»).".into()));
            cx.notify();
            return;
        }
        let found = match ext_mcp::parse_import(&raw) {
            Ok(f) => f,
            Err(e) => {
                self.import_note = Some((true, e));
                cx.notify();
                return;
            }
        };
        let names: Vec<String> = found.iter().map(|i| i.server.label()).collect();
        let notes: Vec<String> = found.iter().filter_map(|i| i.note.as_ref().map(|n| format!("{}: {n}", i.server.label()))).collect();
        let servers: Vec<ExtServer> = found.iter().map(|i| i.server.clone()).collect();
        self.change(move |p| p.servers.extend(servers), cx);
        let secrets: Vec<(String, ext_mcp::Secrets)> = found
            .into_iter()
            .map(|i| {
                let env: BTreeMap<String, Zeroizing<String>> = i.env.into_iter().map(|(k, v)| (k, Zeroizing::new(v))).collect();
                (i.server.id.clone(), ext_mcp::Secrets { header: i.header.map(Zeroizing::new), env, oauth: None })
            })
            .collect();
        let task = cx.background_spawn(async move { secrets.iter().filter_map(|(id, s)| ext_mcp::save_secrets(id, s).err()).next() });
        let mut text = if names.len() == 1 { format!("Añadido «{}».", names[0]) } else { format!("Añadidos {} servidores: {}.", names.len(), names.join(", ")) };
        text.push_str(" Pulsa «Probar» para ver sus herramientas.");
        for n in notes {
            text.push(' ');
            text.push_str(&n);
        }
        self.import_note = Some((false, text));
        cx.spawn(async move |this, cx| {
            if let Some(e) = task.await {
                this.update(cx, |this, cx| this.toast(format!("No se pudieron guardar las claves importadas: {e}"), true, cx)).ok();
            }
        })
        .detach();
        cx.notify();
    }

    // -- drawing

    fn render_form(&self, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let label = |s: &str| div().text_size(t.text_sm).text_color(t.text_secondary).child(s.to_string());
        let hint = |s: &str| div().text_size(t.text_xs).text_color(t.text_faint).child(s.to_string());
        let field = |l: &str, el: AnyElement, h: Option<&str>| div().flex().flex_col().gap(t.space_1).child(label(l)).child(el).children(h.map(hint));
        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .child(div().text_size(t.text_md).text_color(t.text).child(if self.editing.is_some() { "Editar servidor" } else { "Añadir servidor" }))
            .child(field("Nombre", self.f_name.clone().into_any_element(), None))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(label("Dónde está"))
                    .child(Segmented::new("ext-kind", vec![("Local".into(), None), ("Remoto".into(), None)], self.remote as usize).on_select(on(cx, |this, k: usize, cx| {
                        this.remote = k == 1;
                        this.form_error = None;
                        cx.notify();
                    })))
                    .child(hint(if self.remote { "Un servidor en internet o en la red de tu empresa, con su dirección." } else { "Un programa de este equipo que Folio arranca cuando hace falta y para cuando deja de usarlo." })),
            );
        if self.remote {
            body = body.child(field("Dirección (Streamable HTTP)", self.f_url.clone().into_any_element(), Some("La que da el servidor, normalmente acabada en /mcp. El transporte antiguo HTTP+SSE no se admite.")));
            body = body.child(
                div().flex().flex_col().gap(t.space_1).child(label("Autenticación")).child(
                    Segmented::new("ext-auth", vec![("Ninguna".into(), None), ("Cabecera".into(), None), ("Navegador".into(), None)], self.auth).on_select(
                        on(cx, |this, k: usize, cx| {
                            this.auth = k;
                            cx.notify();
                        }),
                    ),
                ),
            );
            match self.auth {
                1 => {
                    let editing_hint = if self.editing.is_some() { Some("Déjalo vacío para conservar el valor guardado.") } else { None };
                    body = body
                        .child(field("Nombre de la cabecera", self.f_header_name.clone().into_any_element(), None))
                        .child(field("Valor", self.f_header_value.clone().into_any_element(), Some(editing_hint.unwrap_or("Se guarda en el llavero del sistema, nunca en los ajustes."))));
                }
                2 => {
                    body = body.child(field(
                        "Identificador de cliente",
                        self.f_client_id.clone().into_any_element(),
                        Some("Inicio de sesión en el navegador (OAuth). Al guardar, pulsa «Iniciar sesión»: se abre el navegador y el servidor te pide entrar. Si no te dieron un identificador, Folio se registra solo (si el servidor lo permite). La sesión se guarda en el llavero del sistema."),
                    ));
                }
                _ => {}
            }
        } else {
            body = body
                .child(field("Orden", self.f_command.clone().into_any_element(), Some("El programa que arranca el servidor. Folio habla con él por su entrada y salida estándar.")))
                .child(field("Argumentos", self.f_args.clone().into_any_element(), Some("Separados por espacios; entre comillas si llevan espacios.")))
                .child(field(
                    "Variables",
                    self.f_env.clone().into_any_element(),
                    Some(if self.editing.is_some() { "NOMBRE=valor, una por línea. Los valores van al llavero; «NOMBRE=» conserva el guardado." } else { "NOMBRE=valor, una por línea (claves, tokens…). Los valores se guardan en el llavero del sistema." }),
                ))
                .child(field("Carpeta de trabajo", self.f_cwd.clone().into_any_element(), None));
        }
        if let Some(e) = &self.form_error {
            body = body.child(fade_in(div().text_size(t.text_sm).text_color(t.danger_text).child(e.clone()), replay_id("ext-form-error", self.epoch), t));
        }
        body.child(
            div()
                .flex()
                .gap(t.space_2)
                .justify_end()
                .child(Button::new("ext-form-cancel", "Cancelar").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.close_form(cx))))
                .child(Button::new("ext-form-save", if self.editing.is_some() { "Guardar y probar" } else { "Añadir y probar" }).sm().primary().on_click(cx.listener(|this, _, _, cx| this.save_form(cx)))),
        )
    }

    fn render_tools(&self, s: &ExtServer, i: usize, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let mut list = div().flex().flex_col().gap(t.space_2);
        if s.tools.is_empty() {
            return list.child(div().text_size(t.text_sm).text_color(t.text_muted).child("Sin herramientas todavía: pulsa «Probar»."));
        }
        list = list.child(div().text_size(t.text_xs).text_color(t.text_faint).child(
            "Quill pregunta antes de cada uso, también con las que el servidor marca como de solo lectura. «Siempre» deja de preguntar para esa herramienta; «Nunca» no se la ofrece al modelo.",
        ));
        for (j, tool) in s.tools.iter().enumerate() {
            let key = i * 1000 + j;
            let sid = s.id.clone();
            let tname = tool.name.clone();
            let sw = Switch::new(("ext-tool-on", key), tool.enabled).on_change(on(cx, move |this, on: bool, cx| {
                let (sid, tname, on) = (sid.clone(), tname.clone(), on);
                this.change(
                    move |p| {
                        if let Some(t) = p.get_mut(&sid).and_then(|s| s.tools.iter_mut().find(|t| t.name == tname)) {
                            t.enabled = on;
                        }
                    },
                    cx,
                );
            }));
            let sid = s.id.clone();
            let tname = tool.name.clone();
            let seg = Segmented::new(("ext-tool-rule", key), vec![("Preguntar".into(), None), ("Siempre".into(), None), ("Nunca".into(), None)], rule_index(tool.rule)).on_select(on(
                cx,
                move |this, k: usize, cx| {
                    let r = [Rule::Ask, Rule::Always, Rule::Never][k.min(2)];
                    let (sid, tname) = (sid.clone(), tname.clone());
                    this.change(
                        move |p| {
                            if let Some(t) = p.get_mut(&sid).and_then(|s| s.tools.iter_mut().find(|t| t.name == tname)) {
                                t.rule = r;
                            }
                        },
                        cx,
                    );
                },
            ));
            let mut hints = Vec::new();
            if tool.read_only {
                hints.push("dice que solo lee");
            }
            if tool.destructive {
                hints.push("puede borrar o cambiar datos");
            }
            let desc = tool.description.lines().next().unwrap_or("").chars().take(160).collect::<String>();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(sw)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .gap(t.space_2)
                                    .items_center()
                                    .child(div().text_size(t.text_sm).text_color(if tool.enabled { t.text } else { t.text_faint }).child(tool.label()))
                                    .children((!hints.is_empty()).then(|| div().text_size(t.text_xs).text_color(if tool.destructive { t.warning } else { t.text_faint }).child(hints.join(" · ")))),
                            )
                            .children((!desc.is_empty()).then(|| div().text_size(t.text_xs).text_color(t.text_muted).child(desc))),
                    )
                    .child(div().flex_none().child(seg)),
            );
        }
        list
    }
}

impl Render for ExtSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let servers = self.servers(cx);
        let copilot_tools = self.hub.read(cx).prefs.copilot_tools;

        // -- intro and actions
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(t.space_2)
            .child(Button::new("ext-add", "Añadir servidor").sm().icon(IconName::Plus).on_click(cx.listener(|this, _, window, cx| this.open_form(None, window, cx))))
            .child(Button::new("ext-import", "Pegar configuración").sm().ghost().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.import(cx))));
        let mut head = SettingsRow::new("Servidores MCP de otras apps")
            .description("Quill puede usar las herramientas de otros servidores MCP (Jira, la intranet de tu empresa…). Te pregunta antes de cada uso y lo que devuelven se trata como datos de fuera. Se definen para esta instalación y se usan con la libreta abierta. «Pegar configuración» lee el bloque «mcpServers» de Claude Desktop o Cursor, o «servers» de VS Code.")
            .below(actions);
        if let Some((err, note)) = &self.import_note {
            head = head.below(fade_in(div().text_size(t.text_sm).text_color(if *err { t.danger_text } else { t.text_secondary }).child(note.clone()), replay_id("ext-import-note", self.epoch), &t));
        }
        let left_out = ext_mcp::turn_tools(&self.hub.read(cx).prefs.external).left_out;
        if left_out > 0 {
            head = head.below(div().text_size(t.text_sm).text_color(t.warning).child(format!(
                "Hay más herramientas en uso de las que Quill ofrece a la vez ({}): {left_out} se quedan fuera en cada pregunta. Apaga las que no necesites.",
                folio_quill::external::MAX_TOOLS
            )));
        }
        let mut top = SettingsGroup::new().row(head);
        let form = self.render_form(&t, cx);
        if let Some(el) = present(&self.form, form, "ext-form", &t, Edge::Top, px(6.), cx) {
            top = top.row(div().child(el));
        }

        // -- the servers
        let mut list = SettingsGroup::new();
        if servers.is_empty() {
            list = list.row(SettingsRow::new("Ningún servidor todavía").description("Añade uno o pega la configuración que ya usas en otra app."));
        }
        for (i, s) in servers.iter().enumerate() {
            let status = ext_mcp::status(&s.id);
            let (chip, detail) = if !s.enabled {
                (StatusChip::new("Desactivado").tone(Tone::Neutral), None)
            } else {
                match &status {
                    Status::Unknown => (StatusChip::new("Sin probar").tone(Tone::Neutral), None),
                    Status::Working(w) => (StatusChip::new("Conectando").tone(Tone::Accent).icon(IconName::LoaderCircle), Some(w.clone())),
                    Status::Connected { tools, about } => (
                        StatusChip::new("Conectado").tone(Tone::Success).icon(IconName::CircleCheck),
                        Some(format!("{about}{}.", if *tools == 0 { ", sin herramientas" } else { "" })),
                    ),
                    Status::Error(e) => (StatusChip::new("Error").tone(Tone::Danger).icon(IconName::CircleAlert), Some(e.clone())),
                    Status::NeedsSignIn => (StatusChip::new("Falta iniciar sesión").tone(Tone::Warning).icon(IconName::LogIn), Some("Pulsa «Iniciar sesión»: se abre el navegador.".into())),
                }
            };
            let in_use = s.tools.iter().filter(|t| t.enabled && t.rule != Rule::Never).count();
            let mut desc = s.place();
            if !s.tools.is_empty() {
                desc.push_str(&format!(" · {in_use} de {} herramientas en uso", s.tools.len()));
            }
            if let Some(d) = detail {
                desc.push_str(". ");
                desc.push_str(&d);
            }
            let open = self.open_tools.as_deref() == Some(s.id.as_str());
            let mut ctl = div().flex().flex_wrap().gap(t.space_1);
            if s.enabled {
                let id = s.id.clone();
                ctl = ctl.child(Button::new(("ext-probe", i), "Probar").sm().ghost().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.probe(&id, cx))));
                if s.uses_oauth() {
                    let signing = self.signing.as_ref().is_some_and(|(x, _)| *x == s.id);
                    let id = s.id.clone();
                    ctl = ctl.child(if signing {
                        Button::new(("ext-signin", i), "Cancelar inicio de sesión").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.cancel_sign_in(cx)))
                    } else {
                        Button::new(("ext-signin", i), "Iniciar sesión").sm().ghost().icon(IconName::LogIn).on_click(cx.listener(move |this, _, _, cx| this.sign_in(&id, cx)))
                    });
                }
            }
            let id = s.id.clone();
            ctl = ctl.child(
                Button::new(("ext-tools", i), "Herramientas").sm().ghost().icon(if open { IconName::ChevronUp } else { IconName::ChevronDown }).on_click(cx.listener(move |this, _, _, cx| this.toggle_tools(&id, cx))),
            );
            let sc = s.clone();
            ctl = ctl.child(Button::new(("ext-edit", i), "Editar").sm().ghost().icon(IconName::Pencil).on_click(cx.listener(move |this, _, window, cx| this.open_form(Some(&sc), window, cx))));
            let id = s.id.clone();
            let confirm = self.confirm_remove.as_deref() == Some(s.id.as_str());
            ctl = ctl.child(Button::new(("ext-remove", i), if confirm { "¿Quitar? Pulsa otra vez" } else { "Quitar" }).sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.remove(&id, cx))));
            let id = s.id.clone();
            let sw = Switch::new(("ext-on", i), s.enabled).on_change(on(cx, move |this, on: bool, cx| this.set_enabled(&id, on, cx)));
            let mut row = SettingsRow::new(s.label()).badge(crate::notebook_prefs::chip_with(chip)).description(desc).control(sw).below(ctl);
            if open {
                let tools = self.render_tools(s, i, &t, cx);
                if let Some(el) = present(&self.tools_presence, tools, "ext-tools-box", &t, Edge::Top, px(6.), cx) {
                    row = row.below(el);
                }
            }
            let line = div().child(row);
            list = list.row(fade_in(line, replay_id(format!("ext-server-{}", s.id), self.epoch), &t));
        }

        // -- GitHub Copilot
        let hub = self.hub.clone();
        let copilot = SettingsGroup::new().row(
            SettingsRow::new("Dejar que GitHub Copilot use herramientas")
                .description("Con Copilot como modelo, Copilot trabaja como Quill: lee la libreta y, si se lo pides, la cambia con las herramientas de Quill, con tus mismos permisos («Permitir siempre», «una vez», «Nunca») y deshacer. También le da los servidores de esta página que estén encendidos. Sus herramientas propias (terminal, ficheros, web) siguen apagadas. No hace falta «Conectar otras apps».")
                .control(Switch::new("ext-copilot", copilot_tools).on_change(move |on, _, cx| hub.update(cx, |h, cx| h.change_prefs(|p| p.copilot_tools = on, cx)))),
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(top)
            .child(SettingsSection::new("Servidores").child(list))
            .child(SettingsSection::new("GitHub Copilot").child(copilot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ext_settings_args_and_env_lines() {
        assert_eq!(split_args(r#"-y @x/server --dir "C:\Mis cosas" ''"#), vec!["-y", "@x/server", "--dir", r"C:\Mis cosas", ""]);
        assert_eq!(split_args(&join_args(&["a b".into(), "c".into()])), vec!["a b", "c"]);
        assert_eq!(parse_env("TOKEN=abc=1\n\nURL=\n").unwrap(), vec![("TOKEN".into(), "abc=1".into()), ("URL".into(), "".into())]);
        assert!(parse_env("MAL NOMBRE=1").is_err());
    }
}
