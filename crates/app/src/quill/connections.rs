//! Several connections and models (owner, 2026-12-14: «podemos permitir varios y que desde aquí podamos cambiar
//! entre ellos o ir a Ajustes y añadir, modificar o eliminarlos»). The model chip at the top of the chat opens a
//! menu with the models of every connection, grouped, with where each one sends what Quill reads; picking one
//! changes the model of the next question. «Añadir conexión…» opens the set-up flow; «Gestionar en Ajustes…»
//! opens Ajustes › Quill e IA › Modelo y proveedor, where connections are changed, used and removed
//! (`settings.rs`). The data is `prefs.rs` (`Connection`, `Active`); keys are per connection (`keys.rs`).

use std::collections::HashMap;

use folio_i18n::tr;
use folio_llm::ProviderKind;
use folio_ui::motion::{Presence, fade_in, replay_id};
use folio_ui::overlays::{ConfirmDialog, Popover, floating_presence};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, Pixels, Point, SharedString, div, point, px};

use super::prefs::{Connection, ENGINE_ID, QuillPrefs, Where};
use super::service::{QuillEvent, QuillHub, Surface};
use crate::field::TextField;

/// The state of the chip menu and of removing a connection.
pub struct ConnUi {
    pub menu: Presence,
    pub menu_pos: Point<Pixels>,
    pub menu_surface: Surface,
    /// The models each local server offers (connection id → list, or why not), asked when the menu opens.
    pub servers: HashMap<String, Result<Vec<String>, String>>,
    /// Bumped when the active model changes (replays the check's entrance).
    pub active_epoch: usize,
    /// «Eliminar»: the connection asked about, and its confirmation.
    pub delete: Option<Connection>,
    pub delete_presence: Presence,
    /// The connection just removed, drawn leaving its place in Ajustes (and where it was).
    pub leaving: Option<(Connection, usize, Presence)>,
    /// The set-up flow's «Nombre» field.
    pub name_field: Entity<TextField>,
    /// «Qué usa cada cosa» (`settings_tasks.rs`): the picker open, where, for which task; bumped per change.
    pub task_menu: Presence,
    pub task_menu_pos: Point<Pixels>,
    pub task_menu_for: super::prefs::Task,
    pub task_epoch: usize,
}

impl ConnUi {
    pub fn new(cx: &mut Context<QuillHub>) -> Self {
        Self {
            menu: Presence::new(false),
            menu_pos: point(px(0.), px(0.)),
            menu_surface: Surface::Panel,
            servers: HashMap::new(),
            active_epoch: 0,
            delete: None,
            delete_presence: Presence::new(false),
            leaving: None,
            name_field: cx.new(|cx| TextField::plain("quill-conn-name", &tr!("quillset-conn-name"), cx).max_chars(60)),
            task_menu: Presence::new(false),
            task_menu_pos: point(px(0.), px(0.)),
            task_menu_for: super::prefs::Task::Chat,
            task_epoch: 0,
        }
    }
}

/// One group of the chip menu: a connection and the models offered for it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChipGroup {
    pub connection: String,
    pub title: String,
    pub kind: ProviderKind,
    pub hint: Where,
    pub models: Vec<String>,
    /// Said under the title (a local server that does not answer).
    pub note: Option<String>,
}

/// The chip menu's groups: Folio's engine (its downloaded models), then every saved connection in order. Local
/// servers list what the server offers when it answered, else the models saved for them. A connection with no
/// model to offer is left out, except the active one (its model is always there to see it checked).
pub fn chip_groups(p: &QuillPrefs, engine_models: &[String], servers: &HashMap<String, Result<Vec<String>, String>>) -> Vec<ChipGroup> {
    let mut out = Vec::new();
    for c in p.all_connections() {
        let (mut models, note) = if c.id == ENGINE_ID {
            (engine_models.to_vec(), None)
        } else if c.is_local_server() {
            match servers.get(&c.id) {
                Some(Ok(list)) if !list.is_empty() => (list.clone(), None),
                Some(Err(_)) => (c.models.clone(), Some(tr!("quillset-conn-no-response"))),
                _ => (c.models.clone(), None),
            }
        } else {
            (c.models.clone(), None)
        };
        if let Some(a) = p.active.as_ref().filter(|a| a.connection == c.id && !a.model.is_empty())
            && !models.contains(&a.model)
        {
            models.insert(0, a.model.clone());
        }
        if models.is_empty() {
            continue;
        }
        let title = match (c.kind, super::backend::fake_as()) {
            (ProviderKind::Fake, Some(k)) => tr!("quillset-conn-test-name", name = k.label()),
            _ => c.display_name(),
        };
        out.push(ChipGroup { connection: c.id.clone(), title, kind: c.kind, hint: c.where_(), models, note });
    }
    out
}

/// The chat models of Folio's engine on this computer.
pub fn engine_models() -> Vec<String> {
    super::engine_impl::catalog().into_iter().filter(|m| !m.embedding && super::engine_impl::model_ready(&m.id)).map(|m| m.id).collect()
}

/// What the chip says: «modelo · conexión».
pub fn chip_label(p: &QuillPrefs) -> String {
    let (true, Some(k)) = (p.configured(), p.provider) else {
        return if !p.enabled { tr!("quillset-conn-off") } else { tr!("quillset-conn-no-model") };
    };
    let m = p.model_for(k);
    match (k, super::backend::fake_as()) {
        (ProviderKind::Fake, Some(pk)) => tr!("quillset-conn-chip-test-as", model = short_model(&m), name = pk.label()),
        (ProviderKind::Fake, None) => tr!("quillset-conn-chip-test", model = short_model(&m)),
        (ProviderKind::Embedded, _) => tr!("quillset-conn-chip-local", model = short_model(&super::service::model_display(k, &m))),
        _ => {
            let name = p.active_connection().map(|c| c.display_name()).unwrap_or_else(|| k.label().to_string());
            format!("{} · {name}", short_model(&m))
        }
    }
}

pub fn short_model(m: &str) -> String {
    let m = m.rsplit('/').next().unwrap_or(m);
    if m.chars().count() > 22 { format!("{}…", m.chars().take(21).collect::<String>()) } else { m.to_string() }
}

impl QuillHub {
    /// The chip was clicked: open (or close) its menu under it.
    pub(crate) fn toggle_chip_menu(&mut self, ev: &ClickEvent, surface: Surface, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if self.conns.menu.is_open() {
            self.conns.menu.set(false, hold, cx);
            return;
        }
        let pos = ev.position();
        self.conns.menu_pos = point(pos.x - px(12.), pos.y + px(16.));
        self.conns.menu_surface = surface;
        self.conns.menu.set(true, hold, cx);
        self.refresh_servers(cx);
    }

    pub(crate) fn close_chip_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.conns.menu.set(false, hold, cx);
    }

    /// Ask each local server for its models (off the UI thread).
    pub(crate) fn refresh_servers(&mut self, cx: &mut Context<Self>) {
        for c in self.prefs.connections.iter().filter(|c| c.is_local_server()).cloned() {
            cx.spawn(async move |this, cx| {
                let (kind, url) = (c.kind, c.base_url());
                let res = crate::threads::job_for("folio-quill-io", move || async move { super::backend::list_models(kind, &url, None).await.map_err(|e| e.message) }).await;
                this.update(cx, |this, cx| {
                    this.conns.servers.insert(c.id.clone(), res);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Use `model` of `connection` for the next questions (a question being answered keeps its model).
    pub(crate) fn use_model(&mut self, connection: &str, model: &str, cx: &mut Context<Self>) {
        if self.prefs.is_active(connection, model) {
            return;
        }
        let (c, m) = (connection.to_string(), model.to_string());
        let mut ok = false;
        self.change_prefs(
            |p| {
                ok = p.set_active(&c, &m);
                if ok {
                    p.enabled = true;
                }
            },
            cx,
        );
        if ok {
            self.conns.active_epoch += 1;
            let name = self.prefs.active_connection().map(|c| c.display_name()).unwrap_or_default();
            crate::diag::info("quill: model changed", &[("provider", self.prefs.provider.map(|k| k.id()).unwrap_or("none").into())]);
            cx.emit(QuillEvent::Toast { message: tr!("quillset-conn-now-using", model = super::service::model_display(self.prefs.provider.unwrap_or(ProviderKind::Fake), model), name = name.as_str()), error: false });
        }
        cx.notify();
    }

    /// «Usar» in Ajustes: the connection's model in use, or its first one (Folio's engine: a downloaded one).
    pub(crate) fn use_connection(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(c) = self.prefs.connection(id) else { return };
        let model = if id == ENGINE_ID {
            engine_models().into_iter().next()
        } else {
            c.models.first().cloned().or_else(|| self.conns.servers.get(id).and_then(|r| r.as_ref().ok()).and_then(|l| l.first().cloned()))
        };
        match model {
            Some(m) => self.use_model(id, &m, cx),
            // Nothing to use yet: its set-up says what is missing (a model to download, a server without models).
            None => self.open_edit_connection(id, cx),
        }
    }

    /// «Añadir conexión…» (chip menu, Ajustes): the set-up flow from its first step, adding.
    pub(crate) fn open_add_connection(&mut self, cx: &mut Context<Self>) {
        self.close_chip_menu(cx);
        self.setup = super::setup::Setup::start(None, &self.prefs, None);
        self.show_setup(cx);
    }

    /// «Cambiar…» of one connection: the set-up flow on that connection.
    pub(crate) fn open_edit_connection(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(c) = self.prefs.connection(id) else { return };
        self.setup = super::setup::Setup::start(None, &self.prefs, Some(&c));
        self.show_setup(cx);
    }

    // -- removing ---------------------------------------------------------------------------------

    pub(crate) fn ask_delete_connection(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(c) = self.prefs.connections.iter().find(|c| c.id == id).cloned() else { return };
        self.conns.delete = Some(c);
        let hold = tokens(cx).motion_base;
        self.conns.delete_presence.set(true, hold, cx);
    }

    pub(crate) fn cancel_delete_connection(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.conns.delete_presence.set(false, hold, cx);
    }

    /// Removes the connection and its key (keyring), and plays its row leaving.
    pub(crate) fn confirm_delete_connection(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.conns.delete_presence.set(false, hold, cx);
        let Some(c) = self.conns.delete.take() else { return };
        let index = self.prefs.connections.iter().position(|x| x.id == c.id).unwrap_or(0);
        let was_active = self.prefs.active.as_ref().is_some_and(|a| a.connection == c.id);
        let id = c.id.clone();
        self.change_prefs(
            |p| {
                p.remove_connection(&id);
            },
            cx,
        );
        if c.kind.needs_key() {
            let r = super::keys::KeyRef::of(&c);
            crate::threads::spawn(move || super::keys::delete(&r));
        }
        self.conns.servers.remove(&c.id);
        crate::diag::info("quill: connection removed", &[("provider", c.kind.id().into())]);
        let name = c.display_name();
        let mut p = Presence::new(true);
        p.set(false, hold, cx);
        self.conns.leaving = Some((c, index, p));
        if was_active {
            self.conns.active_epoch += 1;
        }
        let msg = match (was_active, self.prefs.active_connection()) {
            (true, Some(a)) => tr!("quillset-conn-removed-now", name = name.as_str(), other = a.display_name()),
            (true, None) => tr!("quillset-conn-removed-pick", name = name.as_str()),
            _ => tr!("quillset-conn-removed", name = name.as_str()),
        };
        cx.emit(QuillEvent::Toast { message: msg, error: false });
        cx.notify();
    }

    /// The confirmation of «Eliminar» (drawn with the other sheets, over Ajustes).
    pub(crate) fn render_conn_delete(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.conns.delete_presence.mounted() {
            return None;
        }
        let c = self.conns.delete.clone().or_else(|| self.conns.leaving.as_ref().map(|l| l.0.clone()))?;
        let key = if c.kind.needs_key() { tr!("quillset-conn-delete-key", store = crate::wording::key_store()) } else { String::new() };
        Some(
            ConfirmDialog::new(tr!("quillset-conn-delete-title", name = c.display_name()), tr!("quillset-conn-delete-body", key = key.as_str()))
                .confirm_label(tr!("common-remove"))
                .danger(true)
                .layer(true)
                .leaving(!self.conns.delete_presence.is_open())
                .epoch(self.conns.delete_presence.epoch())
                .on_confirm(cx.listener(|this, _, _, cx| this.confirm_delete_connection(cx)))
                .on_cancel(cx.listener(|this, _, _, cx| this.cancel_delete_connection(cx)))
                .into_any_element(),
        )
    }

    // -- the chip and its menu ------------------------------------------------------------------

    /// «Modelo · conexión» with its menu (`surface`: where the chip is).
    pub(crate) fn render_model_chip(&mut self, surface: Surface, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let label = chip_label(&self.prefs);
        let open = self.conns.menu.is_open() && self.conns.menu_surface == surface;
        let id: SharedString = match surface {
            Surface::Panel => "quill-model-chip-p".into(),
            Surface::Full => "quill-model-chip-f".into(),
        };
        let chip = folio_ui::tap(id)
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .min_w_0()
            .h(px(28.))
            .px(t.space_2)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .when(open, |d| d.bg(t.surface_hover))
            .hover(|s| s.bg(t.surface_hover))
            .text_size(t.text_xs)
            .text_color(t.text_secondary)
            .child(Icon::new(IconName::Sparkles).size(t.icon_xs).color(t.accent_text))
            .child(fade_in(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label), replay_id("quill-chip-label", self.conns.active_epoch), &t))
            .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
            // (no tooltip over its own open menu)
            .when(!open, |d| d.tooltip(Tooltip::text(tr!("quillset-conn-switch-model"))))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.toggle_chip_menu(ev, surface, cx)));
        let menu = (self.conns.menu_surface == surface).then(|| self.render_chip_menu(&t, cx)).flatten();
        div().min_w_0().flex().child(chip).children(menu).into_any_element()
    }

    fn render_chip_menu(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.conns.menu.mounted() {
            return None;
        }
        let groups = chip_groups(&self.prefs, &engine_models(), &self.conns.servers);
        let mut list = div().id("quill-chip-list").flex().flex_col().max_h(px(360.)).overflow_y_scroll();
        if groups.is_empty() {
            list = list.child(div().px(t.space_2).py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-conn-none")));
        }
        for (gi, g) in groups.into_iter().enumerate() {
            let hint_color = match g.hint {
                Where::Local | Where::Eu => t.text_faint,
                _ => t.warning,
            };
            let head = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2)
                .pt(if gi == 0 { t.space_1 } else { t.space_2 })
                .pb(t.space_1)
                .child(Icon::new(kind_icon(g.kind)).size(t.icon_xs).color(t.text_faint))
                .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_muted).child(g.title.clone()))
                .child(div().flex_none().text_size(t.text_2xs).text_color(hint_color).child(match &g.hint {
                    Where::Own(h) => format!("{} ({h})", g.hint.label()),
                    w => w.label().to_string(),
                }));
            list = list.child(head);
            if let Some(n) = &g.note {
                list = list.child(div().px(t.space_2).pb(t.space_1).text_size(t.text_2xs).text_color(t.warning).child(n.clone()));
            }
            for (mi, m) in g.models.iter().enumerate() {
                let on = self.prefs.is_active(&g.connection, m);
                let (cid, mid) = (g.connection.clone(), m.clone());
                let shown = super::service::model_display(g.kind, m);
                list = list.child(
                    folio_ui::tap(SharedString::from(format!("quill-chip-m-{gi}-{mi}")))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(t.space_2)
                        .h(t.tree_row)
                        .pl(t.space_5)
                        .pr(t.space_2)
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .text_size(t.text_sm)
                        .text_color(if on { t.text_strong } else { t.text })
                        .when(on, |d| d.bg(t.accent_soft))
                        .when(!on, |d| d.hover(|s| s.bg(t.surface_raised_hover)))
                        .child(div().flex_1().min_w_0().truncate().child(shown))
                        .children(on.then(|| fade_in(div().flex_none().child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)), replay_id("quill-chip-check", self.conns.active_epoch), t)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_chip_menu(cx);
                            this.use_model(&cid, &mid, cx);
                        })),
                );
            }
        }
        let action = |id: &'static str, icon: IconName, label: String| {
            folio_ui::tap(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .h(t.tree_row)
                .px(t.space_2)
                .rounded(t.radius_sm)
                .cursor_pointer()
                .text_size(t.text_sm)
                .text_color(t.text)
                .hover(|s| s.bg(t.surface_raised_hover))
                .child(Icon::new(icon).size(t.icon_md).color(t.text_secondary))
                .child(label)
        };
        let card = Popover::new()
            .width(px(320.))
            .padding(t.space_1)
            .child(list)
            .child(div().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle))
            .child(action("quill-chip-add", IconName::Plus, tr!("quillset-conn-add")).on_click(cx.listener(|this, _, _, cx| this.open_add_connection(cx))))
            .child(action("quill-chip-manage", IconName::Settings, tr!("quillset-conn-manage")).on_click(cx.listener(|this, _, _, cx| {
                this.close_chip_menu(cx);
                cx.emit(QuillEvent::OpenSettingsPage(super::SettingsPage::Model));
            })));
        let me = cx.entity();
        floating_presence(self.conns.menu_pos, card, &self.conns.menu, move |_, cx| me.update(cx, |this, cx| this.close_chip_menu(cx)), cx)
    }
}

/// The icon of a kind of connection.
pub fn kind_icon(kind: ProviderKind) -> IconName {
    match kind {
        ProviderKind::Embedded => IconName::Zap,
        ProviderKind::Ollama | ProviderKind::LmStudio => IconName::Monitor,
        ProviderKind::Fake => IconName::Puzzle,
        ProviderKind::Copilot => IconName::BrandCopilot,
        _ => IconName::Cloud,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::prefs::{Active, Connection};
    use folio_llm::Region;

    fn conn(id: &str, kind: ProviderKind, models: &[&str]) -> Connection {
        Connection { id: id.into(), kind, name: String::new(), region: None, url: String::new(), models: models.iter().map(|m| m.to_string()).collect(), legacy_key: false }
    }

    /// The chip lists the models grouped by connection: the engine's downloaded ones first, then the saved
    /// connections in order, each with where it sends; a server that answered lists its own models.
    #[test]
    fn chip_groups_by_connection() {
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        let mut eu = conn("m", ProviderKind::Mistral, &["mistral-medium-latest", "mistral-small-latest"]);
        eu.region = Some(Region::Eu);
        p.connections.push(eu);
        p.connections.push(conn("g", ProviderKind::Gemini, &["gemini-3.5-flash-lite"]));
        p.connections.push(conn("o", ProviderKind::Ollama, &["qwen3:8b"]));
        p.connections.push(conn("empty", ProviderKind::OpenAi, &[]));
        assert!(p.set_active("g", "gemini-3.5-flash-lite"));
        let mut servers = HashMap::new();
        servers.insert("o".to_string(), Ok(vec!["llama3:8b".to_string(), "qwen3:8b".to_string()]));
        let g = chip_groups(&p, &["qwen3.5-0.8b".to_string()], &servers);
        let ids: Vec<&str> = g.iter().map(|g| g.connection.as_str()).collect();
        assert_eq!(ids, ["engine", "m", "g", "o"], "a connection with no model is left out");
        assert_eq!(g[0].title, "Motor de Folio");
        assert_eq!(g[0].hint, Where::Local);
        assert_eq!(g[1].title, "Mistral (UE)");
        assert_eq!(g[1].hint, Where::Eu);
        assert_eq!(g[1].models, ["mistral-medium-latest", "mistral-small-latest"]);
        assert_eq!(g[2].title, "Gemini");
        assert_eq!(g[2].hint, Where::OutsideEu);
        assert_eq!(g[3].models, ["llama3:8b", "qwen3:8b"]);
        assert!(p.is_active("g", "gemini-3.5-flash-lite"));
        assert_eq!(chip_label(&p), "gemini-3.5-flash-lite · Gemini");
        // A server that does not answer keeps its saved models and says so.
        servers.insert("o".to_string(), Err("no".into()));
        let g = chip_groups(&p, &[], &servers);
        assert_eq!(g.iter().find(|g| g.connection == "o").unwrap().models, ["qwen3:8b"]);
        assert!(g.iter().find(|g| g.connection == "o").unwrap().note.is_some());
        assert!(!g.iter().any(|g| g.connection == "engine"), "no engine model on disk: no engine group");
        // The active model is always listed in its group.
        p.active = Some(Active { connection: "engine".into(), model: "qwen3.5-2b".into() });
        let g = chip_groups(&p, &[], &servers);
        assert_eq!(g[0].models, ["qwen3.5-2b"]);
        // An own address says so, never a region.
        let mut own = conn("x", ProviderKind::OpenAi, &["gpt-x"]);
        own.url = "https://proxy.empresa.com/v1".into();
        assert_eq!(own.where_(), Where::Own("proxy.empresa.com".into()));
        assert_eq!(own.display_name(), "OpenAI");
    }
}
