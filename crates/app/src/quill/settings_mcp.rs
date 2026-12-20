//! Ajustes › Quill › «Conectar otras apps (MCP)»: the switch, the server's state, the token (hidden, copy,
//! regenerate), the configuration for Claude Desktop, Cursor or any client, the apps that asked (allowed or
//! denied, with their rules per kind of change, revocable), the notebook's read list (add with a page
//! picker, remove, empty) and «Avanzado» (the port). The server itself is `mcp_glue.rs`.
//!
//! `settings.rs` draws it with [`section`].

use std::path::PathBuf;

use folio_i18n::tr;
use folio_mcp::ClientKind;
use folio_quill::tools::{Action, Rule};
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, Presence, fade_in, present, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, AppContext, Context, Entity, Global, Task, Window, div, px};

use super::mcp_glue::{FolioHost, McpGlue, Status};
use crate::field::{FieldEvent, TextField};

/// A page of the read list or of the picker: id, title, the titles of its ancestors.
#[derive(Clone, Debug, PartialEq)]
struct PageItem {
    id: String,
    title: String,
    path: Vec<String>,
}

pub struct McpSettings {
    glue: Entity<McpGlue>,
    port_field: Entity<TextField>,
    pick_field: Entity<TextField>,
    show_token: bool,
    adv: Presence,
    picker: Presence,
    /// The client whose rules are open.
    open_client: Option<String>,
    rules_presence: Presence,
    readable: Vec<PageItem>,
    pages: Vec<PageItem>,
    /// (read list revision, notebook) the lists were loaded for.
    loaded: Option<(u64, Option<PathBuf>)>,
    port_error: Option<String>,
    confirm_clear: bool,
    load_task: Option<Task<()>>,
    _subs: Vec<gpui::Subscription>,
}

struct Pane(Entity<McpSettings>);
impl Global for Pane {}

/// Called by `mcp_glue::create`.
pub(crate) fn install<V: 'static>(glue: Entity<McpGlue>, cx: &mut Context<V>) {
    let pane = cx.new(|cx| McpSettings::new(glue, cx));
    cx.set_global(Pane(pane));
}

/// The section, for Ajustes › Quill.
pub fn section(cx: &App) -> AnyElement {
    match cx.try_global::<Pane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => div().into_any_element(),
    }
}

impl McpSettings {
    fn new(glue: Entity<McpGlue>, cx: &mut Context<Self>) -> Self {
        let port = glue.read(cx).prefs().port;
        let port_field = cx.new(|cx| {
            let mut f = TextField::plain("mcp-port", "45831", cx).max_chars(5);
            f.set_value(&port.to_string(), cx);
            f
        });
        let pick_field = cx.new(|cx| TextField::plain("mcp-pick", &tr!("quillset-mcpset-search-page"), cx).icon(IconName::Search).max_chars(120));
        let subs = vec![
            cx.observe(&glue, |_, _, cx| cx.notify()),
            cx.subscribe(&port_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.apply_port(cx),
                FieldEvent::Changed => {
                    this.port_error = None;
                    cx.notify();
                }
                FieldEvent::Escape => {}
            }),
            cx.subscribe(&pick_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Escape => this.picker.set(false, tokens(cx).motion_base, cx),
                _ => cx.notify(),
            }),
        ];
        Self {
            glue,
            port_field,
            pick_field,
            show_token: false,
            adv: Presence::new(false),
            picker: Presence::new(false),
            open_client: None,
            rules_presence: Presence::new(false),
            readable: Vec::new(),
            pages: Vec::new(),
            loaded: None,
            port_error: None,
            confirm_clear: false,
            load_task: None,
            _subs: subs,
        }
    }

    fn apply_port(&mut self, cx: &mut Context<Self>) {
        let raw = self.port_field.read(cx).value().trim().to_string();
        let Ok(port) = raw.parse::<u16>() else {
            self.port_error = Some(tr!("quillset-mcpset-need-port"));
            cx.notify();
            return;
        };
        if port < 1024 {
            self.port_error = Some(tr!("quillset-mcpset-port-range"));
            cx.notify();
            return;
        }
        self.port_error = None;
        self.glue.update(cx, |g, cx| {
            if g.prefs().port == port && !matches!(g.status, Status::Failed(_)) {
                return;
            }
            g.change(|p| p.port = port, cx);
            if g.prefs().enabled {
                g.start(cx);
            }
        });
        cx.notify();
    }

    /// Load the read list and the pages for the picker when the notebook or the list changed.
    fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        let g = self.glue.read(cx);
        let nb = if g.locked() { None } else { g.notebook() };
        let key = (g.readable_rev, nb.as_ref().map(|n| n.db.clone()));
        if self.loaded.as_ref() == Some(&key) {
            return;
        }
        self.loaded = Some(key);
        let Some(nb) = nb else {
            self.readable.clear();
            self.pages.clear();
            return;
        };
        let task = cx.background_spawn(async move {
            let store = crate::opener::open_reader(&nb.db).ok()?;
            let readable = store
                .quill_mcp_readable_list()
                .ok()?
                .into_iter()
                .filter(|(id, _)| store.quill_page_info(id).ok().flatten().is_some_and(|p| !p.trashed))
                .map(|(id, _)| {
                    let (title, path) = FolioHost::page_line(&store, &id);
                    PageItem { id, title, path }
                })
                .collect::<Vec<_>>();
            let tree = store.page_tree().ok()?;
            let mut stack: Vec<String> = Vec::new();
            let pages = tree
                .into_iter()
                .map(|e| {
                    stack.truncate(e.depth as usize);
                    let title = if e.meta.title.trim().is_empty() { tr!("common-untitled") } else { e.meta.title.clone() };
                    let item = PageItem { id: e.meta.id.clone(), title: title.clone(), path: stack.clone() };
                    stack.push(title);
                    item
                })
                .collect::<Vec<_>>();
            Some((readable, pages))
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                if let Some((readable, pages)) = r {
                    this.readable = readable;
                    this.pages = pages;
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Run a change of the read list on the notebook's writer, then reload it.
    fn readable_job(&mut self, name: &'static str, f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<()> + Send + 'static, cx: &mut Context<Self>) {
        let Some(nb) = self.glue.read(cx).notebook() else { return };
        let rx = nb.writer.run_job(name, move |s| f(s));
        let task = cx.background_spawn(async move { rx.recv().ok().and_then(Result::ok).is_some() });
        cx.spawn(async move |this, cx| {
            let ok = task.await;
            this.update(cx, |this, cx| {
                this.glue.update(cx, |g, cx| {
                    g.readable_rev += 1;
                    if !ok {
                        g.toast(tr!("quillset-mcpset-reading-list-failed"), true, cx);
                    }
                    cx.notify();
                });
            })
            .ok();
        })
        .detach();
    }

    fn copy_config(&mut self, kind: ClientKind, cx: &mut Context<Self>) {
        let g = self.glue.read(cx);
        let Some((token, _)) = g.token.clone() else {
            self.glue.update(cx, |g, cx| g.ensure_token(cx));
            return;
        };
        let text = folio_mcp::client_config(kind, &g.url(), &token);
        super::mcp_glue::copy_text(&text, cx);
        let what = match kind {
            ClientKind::ClaudeDesktop => tr!("quillset-mcpset-copied-claude-desktop"),
            ClientKind::Cursor => tr!("quillset-mcpset-copied-cursor"),
            ClientKind::ClaudeCode => tr!("quillset-mcpset-copied-claude-code"),
            ClientKind::Copilot => tr!("quillset-mcpset-copied-copilot"),
            ClientKind::Generic => tr!("quillset-mcpset-copied-generic"),
        };
        self.glue.update(cx, |g, cx| g.toast(what, false, cx));
    }
}

/// «1 tipo de cambio», «3 tipos de cambio».
fn kinds(n: usize) -> String {
    tr!("quillset-mcpset-kinds", count = n)
}

fn rule_index(r: Rule) -> usize {
    match r {
        Rule::Ask => 0,
        Rule::Always => 1,
        Rule::Never => 2,
    }
}

impl Render for McpSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_loaded(cx);
        let t = tokens(cx).clone();
        let glue = self.glue.clone();
        let g = self.glue.read(cx);
        let p = g.prefs();
        let status = g.status.clone();
        let status_epoch = g.status_epoch;
        let token = g.token.clone();
        let nb = g.notebook();
        let locked = g.locked();
        let url = g.url();
        let ent = cx.entity();

        // -- the switch and the server's state
        let gl = glue.clone();
        let mut main = SettingsGroup::new().row(
            SettingsRow::new(tr!("quillset-mcpset-local-server"))
                .description(tr!("quillset-mcpset-local-server-desc"))
                .control(Switch::new("mcp-on", p.enabled).on_change(move |on, _, cx| gl.update(cx, |g, cx| g.set_enabled(on, cx)))),
        );
        let (s_title, s_desc, chip): (String, String, Option<StatusChip>) = match &status {
            Status::Off => (tr!("quillset-mcpset-off"), tr!("quillset-mcpset-off-desc"), None),
            Status::Starting => (tr!("quillset-mcpset-starting-title"), url.clone(), Some(StatusChip::new(tr!("quillset-mcpset-starting")).tone(Tone::Accent).icon(IconName::LoaderCircle))),
            Status::Running { url } => (
                tr!("quillset-mcpset-running"),
                match &nb {
                    Some(n) if !locked => tr!("quillset-mcpset-running-uses", url = url.as_str(), name = n.name.as_str()),
                    Some(_) => tr!("quillset-mcpset-running-locked", url = url.as_str()),
                    None => tr!("quillset-mcpset-running-none", url = url.as_str()),
                },
                Some(StatusChip::new(tr!("quillset-mcpset-running")).tone(Tone::Success).icon(IconName::CircleCheck)),
            ),
            Status::Failed(e) => (tr!("quillset-mcpset-failed"), e.clone(), Some(StatusChip::new(tr!("common-error")).tone(Tone::Danger).icon(IconName::CircleAlert))),
        };
        let mut srow = SettingsRow::new(s_title).description(s_desc);
        if let Some(c) = chip {
            srow = srow.badge(c);
        }
        if matches!(status, Status::Failed(_)) {
            let gl = glue.clone();
            srow = srow.control(Button::new("mcp-retry", tr!("quillset-mcpset-retry")).sm().icon(IconName::RefreshCw).on_click(move |_, _, cx| gl.update(cx, |g, cx| g.start(cx))));
        }
        main = main.row(fade_in(div().child(srow), replay_id("mcp-status", status_epoch), &t));

        // -- the token
        let tok_text = match (&token, self.show_token) {
            (Some((tk, _)), true) => tk.clone(),
            (Some((tk, _)), false) => format!("••••••••••••{}", &tk[tk.len().saturating_sub(4)..]),
            (None, _) => tr!("quillset-mcpset-token-none"),
        };
        let in_memory = token.as_ref().is_some_and(|t| t.1);
        let place = match &token {
            None => tr!("quillset-mcpset-token-created", store = crate::wording::key_store()),
            Some(_) if in_memory => tr!("quillset-mcpset-token-memory"),
            Some(_) => tr!("quillset-mcpset-token-saved", store = crate::wording::key_store()),
        };
        let gl = glue.clone();
        let tok_controls = div()
            .flex()
            .gap(t.space_2)
            .child(Button::new("mcp-token-show", if self.show_token { tr!("quillset-mcpset-hide") } else { tr!("quillset-mcpset-show") }).sm().ghost().icon(IconName::Eye).on_click(cx.listener(|this, _, _, cx| {
                this.show_token = !this.show_token;
                this.glue.update(cx, |g, cx| g.ensure_token(cx));
                cx.notify();
            })))
            .child(Button::new("mcp-token-copy", tr!("quillset-mcpset-copy")).sm().ghost().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| {
                match this.glue.read(cx).token.clone() {
                    Some((tk, _)) => {
                        super::mcp_glue::copy_text(&tk, cx);
                        this.glue.update(cx, |g, cx| g.toast(tr!("quillset-mcpset-token-copied"), false, cx));
                    }
                    None => this.glue.update(cx, |g, cx| g.ensure_token(cx)),
                }
            })))
            .child(Button::new("mcp-token-new", tr!("quillset-mcpset-regenerate")).sm().ghost().icon(IconName::RefreshCw).on_click(move |_, _, cx| gl.update(cx, |g, cx| g.regenerate(cx))));
        main = main.row(
            {
                let row = SettingsRow::new(tr!("quillset-mcpset-token")).description(place).control(tok_controls);
                // Before the first start there is nothing to show: the description says when it is made.
                if token.is_some() {
                    row.below(fade_in(div().font_family(t.mono.clone()).text_size(t.text_sm).text_color(t.text_secondary).child(tok_text), replay_id("mcp-token", self.show_token as usize), &t))
                } else {
                    row
                }
            },
        );
        let cfg_buttons = div()
            .flex()
            .flex_wrap()
            .gap(t.space_2)
            .child(Button::new("mcp-copy-claude", tr!("quillset-mcpset-copy-claude")).sm().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy_config(ClientKind::ClaudeDesktop, cx))))
            .child(Button::new("mcp-copy-cursor", tr!("quillset-mcpset-copy-cursor")).sm().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy_config(ClientKind::Cursor, cx))))
            .child(Button::new("mcp-copy-claude-code", tr!("quillset-mcpset-copy-claude-code")).sm().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy_config(ClientKind::ClaudeCode, cx))))
            .child(Button::new("mcp-copy-copilot", tr!("quillset-mcpset-copy-copilot")).sm().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy_config(ClientKind::Copilot, cx))))
            .child(Button::new("mcp-copy-generic", tr!("quillset-mcpset-copy-generic")).sm().icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy_config(ClientKind::Generic, cx))));
        main = main.row(
            SettingsRow::new(tr!("quillset-mcpset-apps-config"))
                .description(tr!("quillset-mcpset-apps-config-desc"))
                .below(cfg_buttons),
        );

        // -- clients
        let mut apps = SettingsGroup::new();
        if p.clients.is_empty() {
            apps = apps.row(SettingsRow::new(tr!("quillset-mcpset-no-apps")).description(tr!("quillset-mcpset-no-apps-desc")));
        }
        for (i, (name, c)) in p.clients.iter().enumerate() {
            let label = if c.label.is_empty() { if name.is_empty() { tr!("quillset-mcpset-unnamed-app") } else { name.clone() } } else { c.label.clone() };
            let always = c.rules.values().filter(|r| **r == Rule::Always).count();
            let never = c.rules.values().filter(|r| **r == Rule::Never).count();
            let desc = if c.allowed {
                match (always, never) {
                    (0, 0) => tr!("quillset-mcpset-allowed-ask"),
                    (a, 0) => tr!("quillset-mcpset-allowed-always", a = kinds(a)),
                    (0, n) => tr!("quillset-mcpset-allowed-never", n = kinds(n)),
                    (a, n) => tr!("quillset-mcpset-allowed-both", a = kinds(a), n = kinds(n)),
                }
            } else {
                tr!("quillset-mcpset-denied-desc")
            };
            let chip = if c.allowed { StatusChip::new(tr!("quillset-mcpset-allowed")).tone(Tone::Success) } else { StatusChip::new(tr!("quillset-mcpset-denied")).tone(Tone::Danger) };
            let open = self.open_client.as_deref() == Some(name.as_str());
            let mut ctl = div().flex().gap(t.space_2);
            if c.allowed {
                let n = name.clone();
                ctl = ctl.child(
                    Button::new(("mcp-client-rules", i), tr!("quillset-mcpset-permissions"))
                        .sm()
                        .ghost()
                        .icon(if open { IconName::ChevronUp } else { IconName::ChevronDown })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let motion = tokens(cx).motion_base;
                            if this.open_client.as_deref() == Some(n.as_str()) {
                                this.open_client = None;
                                this.rules_presence.set(false, motion, cx);
                            } else {
                                this.open_client = Some(n.clone());
                                this.rules_presence = Presence::new(false);
                                this.rules_presence.set(true, motion, cx);
                            }
                        })),
                );
            }
            let n = name.clone();
            ctl = ctl.child(Button::new(("mcp-client-forget", i), if c.allowed { tr!("quillset-mcpset-revoke") } else { tr!("quillset-mcpset-remove") }).sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
                if this.open_client.as_deref() == Some(n.as_str()) {
                    this.open_client = None;
                }
                let n2 = n.clone();
                this.glue.update(cx, |g, cx| g.forget(&n2, cx));
            })));
            let mut row = SettingsRow::new(label).badge(chip).description(desc).control(ctl);
            if open && c.allowed {
                let mut rules = div().flex().flex_col().gap(t.space_2);
                for (j, a) in Action::ALL.into_iter().enumerate() {
                    let ctl: AnyElement = if a == Action::DeleteForever {
                        div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-mcpset-always-asks")).into_any_element()
                    } else {
                        let gl = glue.clone();
                        let n = name.clone();
                        Segmented::new(("mcp-rule", i * 16 + j), vec![(tr!("quillset-mcpset-rule-ask").into(), None), (tr!("quillset-mcpset-rule-always").into(), None), (tr!("quillset-mcpset-rule-never").into(), None)], rule_index(p.rule(name, a)))
                            .on_select(move |k, _, cx| {
                                let r = [Rule::Ask, Rule::Always, Rule::Never][k.min(2)];
                                let n = n.clone();
                                gl.update(cx, |g, cx| g.change(|p| p.set_rule(&n, a, r), cx));
                            })
                            .into_any_element()
                    };
                    rules = rules.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.space_3)
                            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(a.label()))
                            .child(ctl),
                    );
                }
                if let Some(el) = present(&self.rules_presence, rules, "mcp-rules", &t, Edge::Top, px(6.), cx) {
                    row = row.below(el);
                }
            }
            apps = apps.row(fade_in(div().child(row), replay_id(format!("mcp-client-{name}"), status_epoch), &t));
        }

        // -- the read list
        let mut reads = SettingsGroup::new();
        match (&nb, locked) {
            (None, _) => reads = reads.row(SettingsRow::new(tr!("quillset-mcpset-no-notebook")).description(tr!("quillset-mcpset-no-notebook-desc"))),
            (Some(_), true) => reads = reads.row(SettingsRow::new(tr!("quillset-mcpset-locked")).description(tr!("quillset-mcpset-locked-desc"))),
            (Some(n), false) => {
                let has = !self.readable.is_empty();
                let mut head = SettingsRow::new(tr!("quillset-mcpset-can-read", name = n.name.as_str())).description(if has {
                    tr!("quillset-mcpset-reads-some")
                } else {
                    tr!("quillset-mcpset-reads-none")
                });
                let mut ctl = div().flex().gap(t.space_2).child(Button::new("mcp-read-add", tr!("quillset-mcpset-add-page")).sm().icon(IconName::Plus).on_click(cx.listener(|this, _, window, cx| {
                    let motion = tokens(cx).motion_base;
                    let open = !this.picker.is_open();
                    this.picker.set(open, motion, cx);
                    if open {
                        this.pick_field.update(cx, |f, cx| f.clear(cx));
                        this.pick_field.update(cx, |f, cx| f.focus(window, cx));
                    }
                })));
                if has {
                    ctl = ctl.child(Button::new("mcp-read-clear", if self.confirm_clear { tr!("quillset-mcpset-confirm-clear") } else { tr!("quillset-mcpset-clear") }).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                        if !this.confirm_clear {
                            this.confirm_clear = true;
                            cx.notify();
                            return;
                        }
                        this.confirm_clear = false;
                        this.readable_job("quill-mcp-readable-clear", |s| s.quill_mcp_readable_clear().map(|_| ()), cx);
                    })));
                }
                head = head.control(ctl);
                // The picker: type to filter the notebook's pages.
                let q = self.pick_field.read(cx).value().trim().to_lowercase();
                let listed: std::collections::HashSet<&str> = self.readable.iter().map(|r| r.id.as_str()).collect();
                let matches: Vec<PageItem> = self
                    .pages
                    .iter()
                    .filter(|pg| !listed.contains(pg.id.as_str()))
                    .filter(|pg| q.is_empty() || pg.title.to_lowercase().contains(&q))
                    .take(8)
                    .cloned()
                    .collect();
                let mut list = div().flex().flex_col().gap(t.space_0_5);
                if matches.is_empty() {
                    list = list.child(div().px(t.space_2).py(t.space_1).text_size(t.text_sm).text_color(t.text_faint).child(tr!("quillset-mcpset-no-match")));
                }
                for (k, pg) in matches.into_iter().enumerate() {
                    let id = pg.id.clone();
                    let where_ = if pg.path.is_empty() { String::new() } else { pg.path.join(" › ") };
                    list = list.child(
                        div()
                            .id(("mcp-pick-row", k))
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .px(t.space_2)
                            .py(t.space_1)
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint))
                            .child(div().text_size(t.text_sm).text_color(t.text).child(pg.title.clone()))
                            .child(div().flex_1().min_w_0().text_size(t.text_xs).text_color(t.text_faint).child(where_))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let id = id.clone();
                                this.picker.set(false, tokens(cx).motion_base, cx);
                                this.readable_job("quill-mcp-readable-add", move |s| s.quill_mcp_readable_add(&id).map(|_| ()), cx);
                            })),
                    );
                }
                let picker = div().flex().flex_col().gap(t.space_2).child(self.pick_field.clone()).child(list);
                if let Some(el) = present(&self.picker, picker, "mcp-picker", &t, Edge::Top, px(6.), cx) {
                    head = head.below(el);
                }
                reads = reads.row(head);
                for (k, r) in self.readable.iter().enumerate() {
                    let id = r.id.clone();
                    let where_ = if r.path.is_empty() { tr!("quillset-mcpset-at-root") } else { tr!("quillset-mcpset-at-path", path = r.path.join(" › ")) };
                    let row = SettingsRow::new(r.title.clone()).description(where_).control(Button::new(("mcp-read-remove", k), tr!("quillset-mcpset-remove")).sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.readable_job("quill-mcp-readable-remove", move |s| s.quill_mcp_readable_remove(&id).map(|_| ()), cx);
                    })));
                    reads = reads.row(fade_in(div().child(row), replay_id(format!("mcp-read-{}", r.id), 0), &t));
                }
            }
        }

        // -- advanced
        let adv_open = self.adv.is_open();
        let mut adv = SettingsRow::new(tr!("quillset-mcpset-advanced")).description(tr!("quillset-mcpset-port", port = p.port.to_string())).control(
            Button::new("mcp-adv", if adv_open { tr!("quillset-mcpset-hide") } else { tr!("quillset-mcpset-show") }).sm().ghost().icon(if adv_open { IconName::ChevronUp } else { IconName::ChevronDown }).on_click(cx.listener(
                |this, _, _, cx| {
                    let motion = tokens(cx).motion_base;
                    this.adv.toggle(motion, cx);
                },
            )),
        );
        let port_box = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-mcpset-port-hint")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().w(px(120.)).child(self.port_field.clone()))
                    .child(Button::new("mcp-port-apply", tr!("quillset-mcpset-apply")).sm().on_click(cx.listener(|this, _, _, cx| this.apply_port(cx))))
                    .child(Button::new("mcp-port-reset", tr!("quillset-mcpset-reset")).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                        this.port_field.update(cx, |f, cx| f.set_value(&folio_mcp::DEFAULT_PORT.to_string(), cx));
                        this.apply_port(cx);
                    }))),
            )
            .children(self.port_error.clone().map(|e| fade_in(div().text_size(t.text_sm).text_color(t.danger_text).child(e), "mcp-port-error", &t)));
        if let Some(el) = present(&self.adv, port_box, "mcp-adv-box", &t, Edge::Top, px(6.), cx) {
            adv = adv.below(el);
        }
        let _ = ent;

        // Ajustes draws the page title («Conectar otras apps»); here only group headings.
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(SettingsSection::new(tr!("quillset-mcpset-server")).child(main))
            .child(SettingsSection::new(tr!("quillset-mcpset-apps")).child(apps))
            .child(SettingsSection::new(tr!("quillset-mcpset-reading")).child(reads))
            .child(SettingsSection::new(tr!("quillset-mcpset-advanced")).child(SettingsGroup::new().row(adv)))
    }
}
