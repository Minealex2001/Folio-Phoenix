//! Ajustes › Quill › Web (mockup `crates/ui/mockup/quill/web.html`, frame 1; the engine list is the owner's: like a
//! browser's search-engine picker). «Dejar que Quill use la web» (off by default), then the engine: «Solo leer
//! enlaces» or one of the catalogue (`folio_web::engines`, by group), each with its tile, name, a small line and a
//! radio. The chosen one opens its key field (kept only in the keychain, `quill/web/<id>`) or, for SearXNG, its
//! address, with «Probar» and «Conseguir una clave». The logic is `web_tools.rs`; this is only the page.
//!
//! Motion: the page fades in (`render_settings`), the rows have animated hover and press (`folio_ui::tap`), the radio's
//! dot glides, the key panel slides in when the engine changes and the test result fades in. Under «Reducir
//! movimiento» the tokens shorten all of it.

use std::collections::HashMap;

use folio_i18n::tr;
use folio_ui::forms::{SettingsGroup, SettingsRow};
use folio_ui::motion::{Edge, Presence, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_web::engines::{Engine, Group, Needs, not_offered};
use gpui::prelude::*;
use gpui::{AnyElement, App, AppContext, Context, Entity, FontWeight, Global, SharedString, StyledImage, Subscription, Window, div, px, relative, rgb};

use super::QuillHub;
use super::web_tools::{self, WebPrefs};
use crate::field::{FieldEvent, TextField};

/// One row of the engine list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    /// «Solo leer enlaces».
    ReadOnly,
    /// «La búsqueda de tu proveedor de Quill».
    Provider,
    Engine(Engine),
}

impl Choice {
    /// The `WebPrefs::engine` value.
    fn id(self) -> Option<&'static str> {
        match self {
            Choice::ReadOnly => None,
            Choice::Provider => Some(web_tools::PROVIDER),
            Choice::Engine(e) => Some(e.id()),
        }
    }
}

enum Test {
    Running,
    Ok(usize),
    Failed(String),
}

pub struct WebSettings {
    hub: Entity<QuillHub>,
    f_key: Entity<TextField>,
    f_url: Entity<TextField>,
    /// Engines with a key saved, as last read from the keychain (read once, off the UI thread).
    keys: HashMap<Engine, bool>,
    keys_loading: bool,
    /// The last «Probar» of the chosen engine.
    test: Option<(Engine, Test)>,
    /// A note under the key field («Clave guardada…» or an error).
    note: Option<(bool, String)>,
    /// Bumped when the engine changes (replays the key panel's entrance).
    epoch: usize,
    /// «Comprobar de nuevo» of Gemini's search: running (`None` inside) or its result.
    gemini_check: Option<Option<Result<(), String>>>,
    /// The engine dropdown, where it opens and where its button was drawn.
    menu: Presence,
    menu_pos: gpui::Point<gpui::Pixels>,
    /// The dropdown's highlighted row (index in `choices()`), its focus (for the keys) and its scroll.
    hi: usize,
    menu_focus: gpui::FocusHandle,
    menu_scroll: gpui::ScrollHandle,
    at: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    _subs: Vec<Subscription>,
}

struct Pane(Entity<WebSettings>);
impl Global for Pane {}

/// Called by `Quill::new`.
pub(crate) fn install<V: 'static>(hub: Entity<QuillHub>, cx: &mut Context<V>) {
    let pane = cx.new(|cx| WebSettings::new(hub, cx));
    cx.set_global(Pane(pane));
}

/// The section, for Ajustes › Quill › Web.
pub fn section(cx: &App) -> AnyElement {
    match cx.try_global::<Pane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => div().into_any_element(),
    }
}

/// Something of this came from another device: read it again.
pub(crate) fn came(cx: &mut App) {
    let Some(p) = cx.try_global::<Pane>().map(|p| p.0.clone()) else { return };
    p.update(cx, |this, cx| {
        this.keys.clear();
        let url = this.prefs(cx).searxng_url;
        if *this.f_url.read(cx).value() != url {
            this.f_url.update(cx, |f, cx| f.set_value(&url, cx));
        }
        cx.notify();
    });
}

/// The line under an engine's name: «Francia y Alemania · …», or only the blurb when it has no country.
pub fn engine_line(e: Engine) -> String {
    if e.country().is_empty() { e.blurb().to_string() } else { format!("{} · {}", e.country(), e.blurb()) }
}

impl WebSettings {
    fn new(hub: Entity<QuillHub>, cx: &mut Context<Self>) -> Self {
        let f_key = cx.new(|cx| TextField::secret("quill-web-key", &tr!("quillset-webset-paste-key"), cx).max_chars(400));
        let f_url = cx.new(|cx| TextField::plain("quill-web-url", "https://searx.example.org", cx).max_chars(400));
        let subs = vec![
            cx.subscribe(&f_key, |this, _, ev: &FieldEvent, cx| {
                if let FieldEvent::Submit = ev {
                    this.save_key(false, cx);
                }
            }),
            cx.subscribe(&f_url, |this, _, ev: &FieldEvent, cx| {
                if let FieldEvent::Submit = ev {
                    this.save_url(cx);
                }
            }),
        ];
        let url = hub.read(cx).prefs.web.searxng_url.clone();
        f_url.update(cx, |f, cx| f.set_value(&url, cx));
        Self { hub, f_key, f_url, keys: HashMap::new(), keys_loading: false, test: None, note: None, epoch: 0, gemini_check: None, menu: Presence::new(false), menu_pos: Default::default(), hi: 1, menu_focus: cx.focus_handle(), menu_scroll: gpui::ScrollHandle::new(), at: Default::default(), _subs: subs }
    }

    fn prefs(&self, cx: &App) -> WebPrefs {
        self.hub.read(cx).prefs.web.clone()
    }

    fn change(&mut self, f: impl FnOnce(&mut WebPrefs), cx: &mut Context<Self>) {
        self.hub.update(cx, |h, cx| h.change_prefs(|p| f(&mut p.web), cx));
        cx.notify();
    }

    /// Which engines have a key: read once, in the background (the keychain can block).
    fn load_keys(&mut self, cx: &mut Context<Self>) {
        if self.keys_loading || !self.keys.is_empty() {
            return;
        }
        self.keys_loading = true;
        let task = cx.background_spawn(async move { Engine::ALL.into_iter().filter(|e| e.needs() == Needs::Key).map(|e| (e, web_tools::load_key(e).is_some())).collect::<HashMap<_, _>>() });
        cx.spawn(async move |this, cx| {
            let keys = task.await;
            this.update(cx, |this, cx| {
                this.keys = keys;
                this.keys_loading = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pick(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let id = choice.id();
        if self.prefs(cx).engine.as_deref() == id {
            return;
        }
        crate::diag::info("quill: web: engine chosen", &[("engine", id.unwrap_or("none").into())]);
        self.change(|w| (w.engine, w.basic) = (id.map(str::to_string), false), cx);
        self.f_key.update(cx, |f, cx| f.clear(cx));
        self.test = None;
        self.note = None;
        self.epoch += 1;
    }

    /// Save the typed key; with `then_test`, try the engine after.
    fn save_key(&mut self, then_test: bool, cx: &mut Context<Self>) {
        let Some(engine) = self.prefs(cx).engine().filter(|e| e.needs() == Needs::Key) else { return };
        let key = self.f_key.read(cx).value().trim().to_string();
        if key.is_empty() {
            if then_test {
                self.run_test(cx);
            }
            return;
        }
        let task = cx.background_spawn(async move { web_tools::save_key(engine, &key) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(place) => {
                        this.keys.insert(engine, true);
                        this.f_key.update(cx, |f, cx| f.clear(cx));
                        this.note = Some((false, match place {
                            super::keys::KeyPlace::Keyring => tr!("quillset-webset-key-saved"),
                            super::keys::KeyPlace::Session => tr!("quillset-webset-key-session"),
                        }));
                        if then_test {
                            this.run_test(cx);
                        }
                    }
                    Err(e) => this.note = Some((true, e)),
                }
                this.epoch += 1;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_url(&mut self, cx: &mut Context<Self>) {
        let url = self.f_url.read(cx).value().trim().to_string();
        self.change(|w| w.searxng_url = url, cx);
        self.test = None;
    }

    /// «Probar»: one search for "Folio" with what is saved.
    fn run_test(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs(cx);
        let Some(engine) = prefs.engine() else { return };
        self.test = Some((engine, Test::Running));
        cx.notify();
        let task = cx.background_spawn(async move {
            match web_tools::search_config(&prefs) {
                Some(cfg) => web_tools::try_engine(&cfg),
                None if engine.needs() == Needs::Url => Err(tr!("quillset-webset-need-url")),
                None => Err(tr!("quillset-webset-need-key")),
            }
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                this.test = Some((engine, match r {
                    Ok(n) => Test::Ok(n),
                    Err(e) => Test::Failed(e),
                }));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The chat's Gemini connection, when «La búsqueda de tu proveedor» means Google through Gemini.
    fn gemini_setup(&self, cx: &App) -> Option<super::backend::ProviderSetup> {
        let prefs = &self.hub.read(cx).prefs;
        super::backend::ProviderSetup::from_prefs(prefs).filter(|s| s.kind == folio_llm::ProviderKind::Gemini)
    }

    /// Google refused that connection's searches (web_tools::is_no_grounding).
    fn gemini_refused(&self, cx: &App) -> bool {
        self.gemini_setup(cx).is_some_and(|s| web_tools::search_refused(&s.key.id))
    }

    /// «Comprobar de nuevo»: one grounded search with the chat's Gemini connection.
    fn recheck_gemini(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = self.gemini_setup(cx) else { return };
        self.gemini_check = Some(None);
        cx.notify();
        let task = crate::threads::job_for("folio-quill-recheck", move || web_tools::recheck_search(setup));
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                this.gemini_check = Some(Some(r));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Under «La búsqueda de tu proveedor» with Gemini, once Google refused the key: why, and «Comprobar de nuevo».
    fn gemini_details(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.gemini_setup(cx)?;
        // only once Google refused the key (or while/after «Comprobar de nuevo»): the dropdown's line says the rest
        if !self.gemini_refused(cx) && self.gemini_check.is_none() {
            return None;
        }
        let mut col = div().flex().flex_col().gap(t.space_2);
        // the reason, unless «Comprobar de nuevo» is saying it (or that it works now)
        if self.gemini_refused(cx) && !matches!(self.gemini_check, Some(Some(_))) {
            let (icon, color, text) = (IconName::CircleAlert, t.danger_text, tr!("quillset-web-gemini-no-grounding"));
            col = col.child(div().flex().items_start().gap(t.space_1_5).text_size(t.text_xs).text_color(color).line_height(relative(t.line_normal)).child(div().pt(px(1.)).child(Icon::new(icon).size(t.icon_xs).color(color))).child(div().flex_1().min_w_0().child(text)));
        }
        let running = matches!(self.gemini_check, Some(None));
        let mut buttons = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        buttons = buttons.child(
            Button::new("quill-web-gemini-check", tr!("quillset-webset-gemini-recheck"))
                .sm()
                .outline()
                .icon(IconName::RefreshCw)
                .disabled(running)
                .on_click(cx.listener(|this, _, _, cx| this.recheck_gemini(cx))),
        );
        buttons = buttons.child(Button::new("quill-web-gemini-billing", tr!("quillset-webset-gemini-billing-open")).sm().ghost().icon(IconName::ExternalLink).on_click(|_, _, cx| crate::kinds::open_url(cx, "https://aistudio.google.com/docs/pricing")));
        col = col.child(buttons);
        if let Some(check) = &self.gemini_check {
            let (icon, color, text, n) = match check {
                None => (IconName::LoaderCircle, t.text_faint, tr!("quillset-webset-testing"), 0),
                Some(Ok(())) => (IconName::CircleCheck, t.accent_text, tr!("quillset-webset-gemini-works"), 1),
                Some(Err(m)) => (IconName::CircleAlert, t.danger_text, m.clone(), 2),
            };
            col = col.child(fade_in(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(color).child(Icon::new(icon).size(t.icon_xs).color(color)).child(text), replay_id("quill-web-gemini-res", self.epoch * 3 + n), t));
        }
        Some(slide_in(col, replay_id("quill-web-gemini", self.epoch), t, Edge::Top, px(4.), t.motion_base).into_any_element())
    }

    // -- drawing

    /// The name, small line and whether it can be chosen (the provider's search needs a provider that has one).
    fn label(&self, choice: Choice, cx: &App) -> (String, String, bool) {
        match choice {
            Choice::Engine(e) => (e.name().into(), engine_line(e), true),
            Choice::ReadOnly => (tr!("quillset-webset-read-only"), tr!("quillset-webset-read-only-desc"), true),
            Choice::Provider => match self.hub.read(cx).prefs.provider.and_then(|k| web_tools::native_name(k).map(|n| (k, n))) {
                // Google Search through Gemini is not in the Gemini API's free tier (web_tools::grounded_error)
                Some((folio_llm::ProviderKind::Gemini, _)) if self.gemini_refused(cx) => (tr!("quillset-webset-provider-search"), tr!("quillset-webset-gemini-refused"), true),
                Some((folio_llm::ProviderKind::Gemini, n)) => (tr!("quillset-webset-provider-search"), tr!("quillset-webset-gemini-billing", name = n), true),
                Some((_, n)) => (tr!("quillset-webset-provider-search"), tr!("quillset-webset-no-extra-key", name = n), true),
                None => (tr!("quillset-webset-provider-search"), tr!("quillset-webset-provider-no-search"), false),
            },
        }
    }

    /// The choice's mark: the engine's logo (its two letters on its colour if the file doesn't load), Google's for
    /// Gemini's search, else an icon.
    fn mark(&self, choice: Choice, side: f32, t: &folio_ui::Tokens, cx: &App) -> AnyElement {
        let c = t.text_muted;
        let icon = move |name: IconName| Icon::new(name).size(px(side - 2.)).color(c).into_any_element();
        match choice {
            // two services, no logo of its own
            Choice::Engine(Engine::Basic) => icon(IconName::Search),
            Choice::Engine(e) => {
                let (letters, colour) = e.mark();
                let size = t.text_2xs;
                logo_img(e.logo(), side, move || {
                    div().size_full().rounded(px(3.)).bg(rgb(colour)).flex().items_center().justify_center().text_size(size).font_weight(FontWeight::SEMIBOLD).text_color(gpui::white()).child(letters).into_any_element()
                })
                .flex_none()
                .into_any_element()
            }
            Choice::Provider if self.hub.read(cx).prefs.provider == Some(folio_llm::ProviderKind::Gemini) => {
                logo_img(folio_web::engines::BrowserEngine::Google.logo(), side, move || icon(IconName::Sparkles)).flex_none().into_any_element()
            }
            Choice::Provider => icon(IconName::Sparkles),
            Choice::ReadOnly => icon(IconName::Link),
        }
    }

    fn chosen(&self, cx: &App) -> Choice {
        let p = self.prefs(cx);
        match p.engine() {
            Some(e) => Choice::Engine(e),
            None if p.provider_search() => Choice::Provider,
            None => Choice::ReadOnly,
        }
    }

    /// One row of the dropdown.
    fn menu_row(&self, ix: usize, choice: Choice, current: Choice, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (name, line, ok) = self.label(choice, cx);
        let on = choice == current;
        let lit = ix == self.hi;
        let eu = matches!(choice, Choice::Engine(e) if e.eu());
        // the engines carry their country in the dropdown's tip line; the two first rows say it themselves
        let small = (!matches!(choice, Choice::Engine(_))).then_some(line);
        let row = folio_ui::tap(SharedString::from(format!("quill-web-pick-{}", choice.id().unwrap_or("none"))))
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .py(t.space_1)
            .min_h(px(32.))
            .rounded(t.radius_sm)
            .when(on, |d| d.bg(t.accent_soft))
            .when(ok && !on, |d| d.cursor_pointer())
            .when(lit && ok && !on, |d| d.bg(t.surface_raised_hover))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over && this.hi != ix {
                    this.hi = ix;
                    cx.notify();
                }
            }))
            .when(!ok, |d| d.opacity(0.5))
            .child(div().flex_none().size(px(18.)).flex().items_center().justify_center().child(self.mark(choice, 18., t, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().flex().items_center().gap(t.space_1_5).child(div().text_size(t.text_sm).text_color(if on { t.text_strong } else { t.text }).whitespace_nowrap().child(name)).when(eu, |d| d.child(crate::settings_browser_search::tag_pill("UE", t))))
                    .children(small.map(|l| div().text_size(t.text_2xs).text_color(t.text_faint).child(l))),
            )
            .children(on.then(|| fade_in(div().flex_none().child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)), SharedString::from(format!("quill-web-pick-on-{}", choice.id().unwrap_or("none"))), t)));
        let row = match choice {
            Choice::Engine(e) => row.tooltip(Tooltip::text(engine_line(e))),
            _ => row,
        };
        if ok { row.on_click(cx.listener(move |this, _, _, cx| {
            this.pick(choice, cx);
            this.close_menu(cx);
        })).into_any_element() } else { row.into_any_element() }
    }

    /// Every row of the dropdown, in order.
    fn choices() -> Vec<Choice> {
        let mut v = vec![Choice::Provider, Choice::ReadOnly];
        v.extend(Group::ALL.into_iter().flat_map(Engine::in_group).map(Choice::Engine));
        v
    }

    /// ↑↓ move (over rows that can be chosen), Enter picks, Esc closes.
    fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let rows = Self::choices();
        match key {
            "up" | "down" => {
                let mut i = self.hi;
                loop {
                    let next = if key == "down" { i + 1 } else { i.wrapping_sub(1) };
                    let Some(c) = rows.get(next) else { break };
                    i = next;
                    if self.label(*c, cx).2 {
                        self.hi = i;
                        break;
                    }
                }
                // the list's children: two rows, then each group's head and its engines
                let (mut child, mut seen) = (self.hi, 2);
                for (heads, g) in Group::ALL.into_iter().enumerate() {
                    let n = Engine::in_group(g).count();
                    if self.hi >= seen && self.hi < seen + n {
                        child = self.hi + heads + 1;
                        break;
                    }
                    seen += n;
                }
                self.menu_scroll.scroll_to_item(child);
            }
            "enter" => {
                if let Some(c) = rows.get(self.hi).copied().filter(|c| self.label(*c, cx).2) {
                    self.pick(c, cx);
                    self.close_menu(cx);
                }
            }
            "escape" => self.close_menu(cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.menu.set(false, hold, cx);
    }

    /// The dropdown: provider's search, «Solo leer enlaces», then the groups; what isn't offered, at the foot.
    fn menu(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.menu.mounted() {
            return None;
        }
        let current = self.chosen(cx);
        let mut list = div().id("quill-web-pick-list").flex().flex_col().max_h(px(340.)).overflow_y_scroll().track_scroll(&self.menu_scroll).p(px(4.));
        list = list.child(self.menu_row(0, Choice::Provider, current, t, cx));
        list = list.child(self.menu_row(1, Choice::ReadOnly, current, t, cx));
        let mut ix = 2;
        for g in Group::ALL {
            list = list.child(div().flex_none().pt(t.space_2).pb(t.space_0_5).px(t.space_2).text_size(t.text_2xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(g.label().to_uppercase()));
            for e in Engine::in_group(g) {
                list = list.child(self.menu_row(ix, Choice::Engine(e), current, t, cx));
                ix += 1;
            }
        }
        let foot = div().flex_none().px(t.space_3).py(t.space_2).border_t_1().border_color(t.border_subtle).text_size(t.text_2xs).text_color(t.text_faint).line_height(relative(t.line_normal)).child(not_offered());
        let card = div()
            .track_focus(&self.menu_focus)
            .capture_any_mouse_down(|_, w, _| w.prevent_default())
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if this.menu_key(ev.keystroke.key.as_str(), cx) {
                    cx.stop_propagation();
                }
            })).child(folio_ui::overlays::Popover::new().width(px(380.)).padding(px(0.)).child(list).child(foot));
        let me = cx.entity().downgrade();
        folio_ui::overlays::floating_presence_passive(self.menu_pos, card, &self.menu, move |_, cx| {
            me.update(cx, |this, cx| this.close_menu(cx)).ok();
        })
    }

    /// The select button: the chosen one's mark and name, and a chevron.
    fn trigger(&self, on: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let current = self.chosen(cx);
        let open = self.menu.is_open();
        let (name, ..) = self.label(current, cx);
        let at = self.at.clone();
        folio_ui::tap("quill-web-pick")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .w(px(240.))
            .h(px(30.))
            .px(t.space_2)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if open { t.accent_border } else { t.border })
            .bg(if open { t.surface_hover } else { t.bg_content })
            .text_size(t.text_sm)
            .text_color(t.text)
            .when(!on, |d| d.opacity(0.5))
            .when(on, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
            .child(crate::settings_browser_search::spot(self.at.clone()))
            .child(fade_in(div().flex().flex_1().min_w_0().items_center().gap(t.space_2).child(div().flex_none().size(px(16.)).flex().items_center().justify_center().child(self.mark(current, 16., t, cx))).child(div().min_w_0().truncate().child(name)), SharedString::from(format!("quill-web-pick-shown-{}", current.id().unwrap_or("none"))), t))
            .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
            .when(on, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    if this.menu.is_open() {
                        this.close_menu(cx);
                        return;
                    }
                    let b = at.get();
                    this.menu_pos = gpui::point(b.origin.x + b.size.width - px(380.), b.origin.y + b.size.height + px(4.));
                    let hold = tokens(cx).motion_base;
                    this.menu.set(true, hold, cx);
                    let current = this.chosen(cx);
                    this.hi = Self::choices().iter().position(|c| *c == current).unwrap_or(1);
                    window.focus(&this.menu_focus, cx);
                }))
            })
            .into_any_element()
    }

    /// Under the chosen engine: its key (or address), «Guardar», «Probar», «Conseguir una clave» and the result.
    fn details(&self, engine: Engine, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_2);
        let mut buttons = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        match engine.needs() {
            Needs::Key => {
                let saved = self.keys.get(&engine).copied().unwrap_or(false);
                col = col.child(
                    div()
                        .text_size(t.text_xs)
                        .text_color(t.text_faint)
                        .child(if saved { tr!("quillset-webset-key-saved-hint") } else { tr!("quillset-webset-key-hint", name = engine.name()) }),
                );
                col = col.child(div().max_w(px(420.)).child(self.f_key.clone()));
                buttons = buttons.child(Button::new("quill-web-save", tr!("quillset-webset-save")).sm().on_click(cx.listener(|this, _, _, cx| this.save_key(false, cx))));
                buttons = buttons.child(Button::new("quill-web-test", tr!("quillset-webset-test")).sm().outline().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.save_key(true, cx))));
                let url = engine.signup_url();
                buttons = buttons.child(Button::new("quill-web-signup", tr!("quillset-webset-get-key")).sm().ghost().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, url)));
            }
            Needs::Nothing => {
                buttons = buttons.child(Button::new("quill-web-test", tr!("quillset-webset-test")).sm().outline().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.run_test(cx))));
            }
            Needs::Url => {
                col = col.child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-webset-searxng-hint")));
                col = col.child(div().max_w(px(420.)).child(self.f_url.clone()));
                buttons = buttons.child(Button::new("quill-web-save", tr!("quillset-webset-save")).sm().on_click(cx.listener(|this, _, _, cx| this.save_url(cx))));
                buttons = buttons.child(Button::new("quill-web-test", tr!("quillset-webset-test")).sm().outline().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| {
                    this.save_url(cx);
                    this.run_test(cx);
                })));
                let url = engine.signup_url();
                buttons = buttons.child(Button::new("quill-web-signup", tr!("quillset-webset-how-enable")).sm().ghost().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, url)));
            }
        }
        col = col.child(buttons);
        if let Some((err, note)) = &self.note {
            col = col.child(fade_in(div().text_size(t.text_xs).text_color(if *err { t.danger_text } else { t.text_secondary }).child(note.clone()), replay_id("quill-web-note", self.epoch), t));
        }
        if let Some((e, test)) = &self.test
            && *e == engine
        {
            let (icon, color, text, n) = match test {
                Test::Running => (IconName::LoaderCircle, t.text_faint, tr!("quillset-webset-testing"), 0),
                Test::Ok(n) => (IconName::CircleCheck, t.accent_text, tr!("quillset-webset-works", count = n), 1),
                Test::Failed(m) => (IconName::CircleAlert, t.danger_text, m.clone(), 2),
            };
            col = col.child(fade_in(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(color).child(Icon::new(icon).size(t.icon_xs).color(color)).child(text), replay_id("quill-web-test-res", self.epoch * 3 + n), t));
        }
        slide_in(col, replay_id("quill-web-details", self.epoch), t, Edge::Top, px(4.), t.motion_base).into_any_element()
    }
}

impl Render for WebSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let prefs = self.prefs(cx);
        let on = prefs.enabled;
        if on {
            self.load_keys(cx);
        }
        let hub = self.hub.clone();
        let top = SettingsGroup::new().row(
            SettingsRow::new(tr!("quillset-webset-enable"))
                .description(tr!("quillset-webset-enable-desc"))
                .control(Switch::new("quill-web-on", on).on_change(move |v, _, cx| {
                    crate::diag::info("quill: web: switched", &[("on", v.into())]);
                    hub.update(cx, |h, cx| h.change_prefs(|p| (p.web.enabled, p.web.asked, p.web.basic) = (v, true, p.web.basic && v), cx));
                })),
        );

        // the engine: one select row; under it only what the chosen one needs (its key or address)
        let mut row = SettingsRow::new(tr!("quillset-webset-search-with"))
            .description(tr!("quillset-webset-search-with-desc"))
            .control(div().child(self.trigger(on, &t, cx)));
        if on && let Some(e) = prefs.engine() {
            row = row.below(self.details(e, &t, cx));
        } else if on && prefs.provider_search() && let Some(d) = self.gemini_details(&t, cx) {
            row = row.below(d);
        }
        let engines = SettingsGroup::new().row(row);
        let menu = self.menu(&t, cx);

        let warn = div()
            .w_full()
            .flex()
            .items_start()
            .gap(t.space_2)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .bg(t.warning_soft)
            .border_1()
            .border_color(t.warning_border)
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .line_height(relative(t.line_normal))
            .child(div().pt(px(2.)).child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.warning)))
            .child(div().flex_1().min_w_0().child(tr!("quillset-webset-injection-note")));

        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(top)
            .children(cfg!(not(target_arch = "wasm32")).then_some(engines))
            .child(warn)
            .children(menu)
            .children(
                cfg!(not(target_arch = "wasm32"))
                    .then(|| div().text_size(t.text_xs).text_color(t.text_faint).line_height(relative(t.line_normal)).child(tr!("quillset-webset-tools-note"))),
            )
    }
}

/// A full-colour logo from folio-ui's assets (`search-engines/<id>.svg`), `fallback` if it doesn't load.
pub fn logo_img(path: String, side: f32, fallback: impl Fn() -> AnyElement + 'static) -> gpui::Img {
    gpui::img(SharedString::from(path)).size(px(side)).object_fit(gpui::ObjectFit::Contain).with_fallback(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_lines_skip_an_empty_country() {
        for e in Engine::ALL {
            let l = engine_line(e);
            assert!(l.ends_with(e.blurb()));
            assert!(!l.starts_with(" · "));
            if e.country().is_empty() {
                assert_eq!(l, e.blurb());
            }
        }
    }
}
