//! The whole window assembled from folio-ui components only: `./x.ps1 run -p folio-ui --example shell`.
//! Keys: T dark/light, F serif/sans titles, A accent, M reduced motion, D confirm dialog, Esc closes layers.
//! Env: FOLIO_SHELL_W / FOLIO_SHELL_H (window size), FOLIO_SHELL_LIGHT=1.

use std::time::Duration;

use folio_ui::data::{
    IntegrationRow, IntegrationState, IssueRow, IssueStatus, MediaPlayer, PlaybackState, RecordingIndicator,
    RecordingState,
};
use folio_ui::motion::Presence;
use folio_ui::prelude::*;
use folio_ui::{Appearance, Assets, TitleFont};
use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Point, Pixels, Render, StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, point, prelude::*, px, rgb, size,
};

const ACCENTS: [u32; 4] = [0xa9c06a, 0xd9a066, 0x8fb6d9, 0xb9a5e6];
/// Below this window width the side panel collapses by itself.
const PANEL_MIN_WINDOW: f32 = 1100.;

/// One row of the "Espacios" tree.
struct Node {
    label: &'static str,
    depth: usize,
    folder: bool,
    parent: Option<usize>,
}

const TREE: [Node; 7] = [
    Node { label: "Personal", depth: 0, folder: true, parent: None },
    Node { label: "Ideas", depth: 1, folder: false, parent: Some(0) },
    Node { label: "Proyectos", depth: 1, folder: true, parent: Some(0) },
    Node { label: "Plan de migración a Rust", depth: 2, folder: false, parent: Some(2) },
    Node { label: "Sistema de diseño", depth: 2, folder: false, parent: Some(2) },
    Node { label: "Trabajo", depth: 0, folder: true, parent: None },
    Node { label: "Universidad", depth: 0, folder: true, parent: None },
];

const NAV: [(&str, IconName); 6] = [
    ("Inicio", IconName::House),
    ("Notas", IconName::FileText),
    ("Tareas", IconName::CircleCheck),
    ("Calendario", IconName::Calendar),
    ("Reuniones", IconName::Video),
    ("Quill", IconName::Sparkles),
];

const PANEL_TABS: [(&str, IconName); 4] = [
    ("Quill", IconName::Sparkles),
    ("Esquema", IconName::List),
    ("Enlaces", IconName::Link),
    ("Apps", IconName::Puzzle),
];

const TASKS: [&str; 4] = [
    "Prototipo en GPUI con página de 10.000 bloques",
    "Almacén nativo en SQLite con búsqueda",
    "Transcripción local con GPU",
    "Sistema de diseño y galería de componentes",
];

/// An open tab: `doc` is a tree index, `usize::MAX` is the daily page, 1000+ are new notes.
#[derive(Clone, Copy, PartialEq)]
struct TabRef(usize);

const DAILY: usize = usize::MAX;

struct Shell {
    focus: FocusHandle,
    accent: usize,
    nav: usize,
    selected: usize,
    expanded: [bool; 7],
    tabs: Vec<TabRef>,
    active_tab: usize,
    new_notes: usize,
    panel_tab: usize,
    panel_open: bool,
    auto_collapsed: bool,
    tasks: [bool; 4],
    playing: bool,
    toast: Presence,
    toast_text: &'static str,
    menu: Presence,
    menu_at: Point<Pixels>,
    dialog: Presence,
}

impl Shell {
    fn tab_title(&self, tab: TabRef) -> String {
        match tab.0 {
            DAILY => "Hoy, 10 de diciembre".into(),
            n if n >= 1000 => "Nota sin título".into(),
            n => TREE[n].label.into(),
        }
    }

    fn open_doc(&mut self, node: usize) {
        self.selected = node;
        match self.tabs.iter().position(|t| t.0 == node) {
            Some(i) => self.active_tab = i,
            None => {
                self.tabs.push(TabRef(node));
                self.active_tab = self.tabs.len() - 1;
            }
        }
    }

    fn visible(&self, ix: usize) -> bool {
        let mut p = TREE[ix].parent;
        while let Some(i) = p {
            if !self.expanded[i] {
                return false;
            }
            p = TREE[i].parent;
        }
        true
    }

    fn show_toast(&mut self, text: &'static str, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.toast_text = text;
        self.toast.set(true, hold, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            this.update(cx, |this, cx| {
                let hold = tokens(cx).motion_base;
                this.toast.set(false, hold, cx);
            })
            .ok();
        })
        .detach();
    }

    fn key(&mut self, ev: &KeyDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        match ev.keystroke.key.as_str() {
            "t" => {
                let next = match tokens(cx).appearance {
                    Appearance::Dark => Appearance::Light,
                    Appearance::Light => Appearance::Dark,
                };
                folio_ui::set_appearance(cx, next);
                self.accent = 0;
            }
            "f" => {
                let t = cx.global_mut::<folio_ui::Tokens>();
                t.title_font = if t.title_font == TitleFont::Serif { TitleFont::Sans } else { TitleFont::Serif };
                cx.refresh_windows();
            }
            "a" => {
                self.accent = (self.accent + 1) % ACCENTS.len();
                cx.global_mut::<folio_ui::Tokens>().set_accent(rgb(ACCENTS[self.accent]).into());
                cx.refresh_windows();
            }
            "m" => {
                let on = !tokens(cx).reduce_motion;
                folio_ui::set_reduce_motion(cx, on);
            }
            "d" => self.dialog.set(true, hold, cx),
            "escape" => {
                self.dialog.set(false, hold, cx);
                self.menu.set(false, hold, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn sidebar(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let nav = div().flex().flex_col().gap(t.space_0_5).children(NAV.iter().enumerate().map(|(i, (label, icon))| {
            let item = NavItem::new(("nav", i), *icon, *label).selected(self.nav == i).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.nav = i;
                    cx.notify();
                },
            ));
            if i == 2 { item.counter("3") } else { item }
        }));
        let mut shell = SidebarShell::new()
            .header(BrandRow::new("Folio"))
            .header(NotebookSwitcher::new("notebook", "Libreta personal"))
            .header(SearchButton::new("search", "Buscar o crear…").hint("Ctrl K"))
            .header(nav)
            .header(SidebarSeparator)
            .body(SectionHeader::new("Espacios").action("new-space", |_, _, _| {}));
        for (i, n) in TREE.iter().enumerate().filter(|(i, _)| self.visible(*i)) {
            let disclosure = match (n.folder, self.expanded[i]) {
                (false, _) => Disclosure::None,
                (true, true) => Disclosure::Expanded,
                (true, false) => Disclosure::Collapsed,
            };
            let row = TreeRow::new(("tree", i), n.label)
                .depth(n.depth)
                .icon(if n.folder { IconName::Folder } else { IconName::FileText })
                .disclosure(disclosure)
                .selected(self.selected == i && !n.folder)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if TREE[i].folder {
                        this.expanded[i] = !this.expanded[i];
                    } else {
                        this.open_doc(i);
                    }
                    cx.notify();
                }))
                .on_toggle(cx.listener(move |this, _, _, cx| {
                    this.expanded[i] = !this.expanded[i];
                    cx.notify();
                }));
            shell = shell.body(row);
        }
        let state = if self.playing { PlaybackState::Playing } else { PlaybackState::Paused };
        shell
            .footer(
                MediaPlayer::new("player", "Amanecer en las colinas")
                    .artist("Los Nogales")
                    .source("Spotify")
                    .state(state)
                    .position(84, Some(222))
                    .on_play_pause(cx.listener(|this, _, _, cx| {
                        this.playing = !this.playing;
                        cx.notify();
                    })),
            )
            .footer(AccountRow::new("account", "Mi cuenta").initial("A").badge("320 de tinta").on_settings(|_, _, _| {}))
            .into_any_element()
    }

    fn page(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.tabs[self.active_tab];
        let title = self.tab_title(tab);
        let tasks = div().flex().flex_col().children(TASKS.iter().enumerate().map(|(i, text)| {
            TaskRow::new(*text).id(("task", i)).done(self.tasks[i]).on_click(cx.listener(move |this, _, _, cx| {
                this.tasks[i] = !this.tasks[i];
                cx.notify();
            }))
        }));
        let crumbs = Breadcrumb::new("crumb").link("Personal", |_, _, _| {}).link("Proyectos", |_, _, _| {}).segment(title.clone());
        let article = div()
            .w_full()
            .max_w(t.content_max_width)
            .flex()
            .flex_col()
            .gap(t.space_3_5)
            .child(crumbs)
            .child(PageHeader::new(title).subtitle("Rediseño, rendimiento y una experiencia con alma propia.").placeholder_cover())
            .child(
                PropertyBar::new()
                    .child(Property::new(IconName::CircleCheck, "Estado").status("En desarrollo"))
                    .child(Property::new(IconName::Clock, "Editada").text("hoy, 09:42"))
                    .child(Property::new(IconName::Tag, "").chips(["#producto", "#rust", "#diseño"])),
            )
            .child(
                Callout::new().child(
                    RichText::new()
                        .text("Folio se reescribe en ")
                        .code("Rust")
                        .text(": local, privado y ligero, con una interfaz propia en lugar de Material Design."),
                ),
            )
            .child(SectionHeading::new("Objetivos").icon(IconName::Target).mt(t.space_1_5))
            .child(tasks)
            .child(SectionHeading::new("Principios de diseño").mt(t.space_1_5))
            .child(
                div()
                    .flex()
                    .gap(t.space_3)
                    .child(FeatureCard::new(IconName::Leaf, "Ligereza", "Arranque inmediato y poco consumo.").flex_1().min_w_0())
                    .child(FeatureCard::new(IconName::Lock, "Privacidad", "Tus datos, en tu equipo y cifrados.").flex_1().min_w_0())
                    .child(FeatureCard::new(IconName::Target, "Concentración", "Menos ruido, más escritura.").flex_1().min_w_0()),
            );
        div()
            .id("page-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().w_full().flex().justify_center().px(t.space_10).pt(t.space_5).pb(t.space_10).child(article))
            .into_any_element()
    }

    fn main_column(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut strip = TabStrip::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let icon = if tab.0 == DAILY { IconName::Calendar } else { IconName::FileText };
            strip = strip.tab(
                Tab::new(("tab", i), self.tab_title(*tab))
                    .icon(icon)
                    .active(i == self.active_tab)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_tab = i;
                        if this.tabs[i].0 < 1000 {
                            this.selected = this.tabs[i].0;
                        }
                        cx.notify();
                    }))
                    .on_close(cx.listener(move |this, _, _, cx| {
                        if this.tabs.len() > 1 {
                            this.tabs.remove(i);
                            if this.active_tab >= this.tabs.len() || this.active_tab > i {
                                this.active_tab = this.active_tab.saturating_sub(1);
                            }
                            this.show_toast("Pestaña cerrada", cx);
                            cx.notify();
                        }
                    })),
            );
        }
        let strip = strip
            .on_new_tab(cx.listener(|this, _, _, cx| {
                this.new_notes += 1;
                this.tabs.push(TabRef(1000 + this.new_notes));
                this.active_tab = this.tabs.len() - 1;
                cx.notify();
            }))
            .trailing(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(RecordingIndicator::new("rec", RecordingState::Recording, 754))
                    .child(AvatarStack::new(["Marta", "Luis"], t.bg_chrome))
                    .child(Button::new("share", "Compartir").outline().sm().on_click(|_, _, _| {})),
            );
        let toolbar = Toolbar::new()
            .child(ToolbarButton::new("tb-undo", IconName::Undo2).on_click(|_, _, _| {}))
            .child(ToolbarSeparator)
            .child(BlockTypeSelect::new("tb-block", "Texto").on_click(|_, _, _| {}))
            .child(ToolbarButton::new("tb-bold", IconName::Bold).on_click(|_, _, _| {}))
            .child(ToolbarButton::new("tb-italic", IconName::Italic).on_click(|_, _, _| {}))
            .child(ToolbarButton::new("tb-link", IconName::Link).on_click(|_, _, _| {}))
            .child(ToolbarButton::new("tb-code", IconName::Code).on_click(|_, _, _| {}))
            .child(ToolbarButton::new("tb-list", IconName::List).on_click(|_, _, _| {}))
            .child(ToolbarButton::new("tb-task", IconName::CircleCheck).on_click(|_, _, _| {}))
            .right(ToolbarButton::new("tb-star", IconName::Star).on_click(|_, _, _| {}))
            .right(ToolbarButton::new("tb-more", IconName::Ellipsis).on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                let hold = tokens(cx).motion_base;
                this.menu_at = point(ev.position().x - px(150.), ev.position().y + px(18.));
                this.menu.toggle(hold, cx);
            })))
            .right(ToolbarButton::new("tb-panel", IconName::PanelRight).selected(self.panel_open).on_click(cx.listener(
                |this, _, _, cx| {
                    this.panel_open = !this.panel_open;
                    this.auto_collapsed = false;
                    cx.notify();
                },
            )));
        let status = StatusBar::new()
            .left(StatusItem::new("Libreta cifrada").icon(IconName::Lock))
            .left(StatusItem::new("Guardado hace 2 s"))
            .left(StatusItem::new("Sincronizado · 2 dispositivos"))
            .right(StatusItem::new("1.240 palabras"))
            .right(StatusItem::new("Español"))
            .right(StatusItem::new("2").icon(IconName::Bell));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .child(strip)
            .child(toolbar)
            .child(self.page(t, cx))
            .child(status)
            .into_any_element()
    }

    fn side_panel(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let header = PanelHeader::new(PANEL_TABS[self.panel_tab].0).on_close(cx.listener(|this, _, _, cx| {
            this.panel_open = false;
            this.auto_collapsed = false;
            cx.notify();
        }));
        let rail = PanelRail::new(PANEL_TABS.iter().map(|(l, i)| RailItem::new(*i, *l)))
            .active(self.panel_open.then_some(self.panel_tab))
            .separate_after(0)
            .on_select(cx.listener_for_select());
        let mut panel = SidePanel::new().animate_width("side-panel-slide", self.panel_open).header(header);
        match self.panel_tab {
            0 => {
                panel = panel
                    .child(div().flex().flex_col().gap(t.space_3_5).p(t.space_3_5)
                        .child(div().flex().justify_end().child(ChatBubble::new("¿Qué falta para cerrar la fase 0?")))
                        .child(
                            ChatReply::new("Según esta nota y «Notas de reunión, 9 dic», quedan tres cosas:")
                                .point(ChatPoint::new(IconName::CircleCheck, "Pasada manual", "Probar atajos, papelera y búsqueda en la ventana real."))
                                .point(ChatPoint::new(IconName::Mic, "Audio del sistema", "Validar la captura con sonido real de una reunión."))
                                .point(ChatPoint::new(IconName::Zap, "Primer fotograma", "Baja a 19 ms; el objetivo son 12 ms."))
                                .footer(IconName::FileText, "2 notas consultadas · modelo local"),
                        ))
                    .footer(
                        ChatComposer::new("Pregunta sobre tus notas…")
                            .label("Local")
                            .can_send(true)
                            .on_attach(|_, _, _| {})
                            .on_dictate(|_, _, _| {})
                            .on_send(|_, _, _| {}),
                    );
            }
            1 => {
                panel = panel.child(
                    div().p(t.space_3_5).child(OutlineList::new([
                        OutlineItem::new("Plan de migración a Rust", 1).current(true),
                        OutlineItem::new("Objetivos", 2),
                        OutlineItem::new("Principios de diseño", 2),
                        OutlineItem::new("Ligereza", 3),
                        OutlineItem::new("Privacidad", 3),
                        OutlineItem::new("Concentración", 3),
                    ])),
                );
            }
            2 => {
                panel = panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .p(t.space_2)
                        .child(ListRow::new("Notas de reunión, 9 dic").id("lk1").icon(IconName::FileText).secondary("Hace 1 día").trailing_icon(IconName::ArrowUpRight).on_click(|_, _, _| {}))
                        .child(ListRow::new("Sistema de diseño").id("lk2").icon(IconName::FileText).secondary("Hace 3 días").trailing_icon(IconName::ArrowUpRight).on_click(|_, _, _| {}))
                        .child(ListRow::new("Ideas sueltas").id("lk3").icon(IconName::FileText).secondary("Personal").trailing_icon(IconName::ArrowUpRight).on_click(|_, _, _| {})),
                );
            }
            _ => {
                panel = panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .p(t.space_2)
                        .child(IntegrationRow::new("app1", "Spotify", t.success).status("Conectado").on_click(|_, _, _| {}))
                        .child(IntegrationRow::new("app2", "Linear", t.violet).status("Conectado").on_click(|_, _, _| {}))
                        .child(IntegrationRow::new("app3", "GitHub", t.info).state(IntegrationState::Disconnected).on_click(|_, _, _| {}))
                        .child(div().px(t.space_2).pt(t.space_3).pb(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child("Incidencias vinculadas"))
                        .child(IssueRow::new("iss1", "FOL-12", "Primer fotograma por debajo de 12 ms").status(IssueStatus::InProgress).on_click(|_, _, _| {}))
                        .child(IssueRow::new("iss2", "FOL-9", "Captura de audio del sistema").status(IssueStatus::Todo).on_click(|_, _, _| {}))
                        .child(IssueRow::new("iss3", "FOL-4", "Almacén en SQLite").status(IssueStatus::Done).on_click(|_, _, _| {})),
                );
            }
        }
        div().h_full().flex().child(panel).child(rail).into_any_element()
    }
}

/// `PanelRail::on_select` needs a `Fn(usize, ..)`; this builds it from the view.
trait SelectListener {
    fn listener_for_select(&self) -> Box<dyn Fn(usize, &mut Window, &mut App) + 'static>;
}

impl SelectListener for Context<'_, Shell> {
    fn listener_for_select(&self) -> Box<dyn Fn(usize, &mut Window, &mut App) + 'static> {
        let this = self.entity();
        Box::new(move |ix, _, cx| {
            this.update(cx, |s, cx| {
                // The open section again closes the panel; another one opens it there.
                if s.panel_open && s.panel_tab == ix {
                    s.panel_open = false;
                } else {
                    s.panel_open = true;
                    s.panel_tab = ix;
                }
                s.auto_collapsed = false;
                cx.notify();
            })
        })
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        // Collapse the panel by itself in narrow windows; reopen when it was auto-collapsed.
        let narrow = window.viewport_size().width < px(PANEL_MIN_WINDOW);
        if narrow && self.panel_open {
            self.panel_open = false;
            self.auto_collapsed = true;
        } else if !narrow && self.auto_collapsed {
            self.panel_open = true;
            self.auto_collapsed = false;
        }
        let this = cx.entity();

        let sidebar = self.sidebar(&t, cx);
        let main = self.main_column(&t, cx);
        let panel = self.side_panel(&t, cx);

        let mut root = div()
            .id("shell")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .flex()
            .bg(t.bg_window)
            .text_color(t.text)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .child(sidebar)
            .child(main)
            .child(panel);

        if let Some(menu) = self.menu_layer(&t, this.clone(), cx) {
            root = root.child(menu);
        }
        if self.toast.mounted() {
            root = root.child(
                ToastStack::new().floating(true).child(
                    Toast::new(self.toast_text)
                        .icon(IconName::CircleCheck)
                        .id("shell-toast")
                        .leaving(!self.toast.is_open())
                        .epoch(self.toast.epoch()),
                ),
            );
        }
        if self.dialog.mounted() {
            let (a, b) = (this.clone(), this);
            root = root.child(
                ConfirmDialog::new("¿Eliminar esta nota?", "Se moverá a la papelera y podrás recuperarla durante 30 días.")
                    .confirm_label("Eliminar")
                    .danger(true)
                    .layer(true)
                    .leaving(!self.dialog.is_open())
                    .epoch(self.dialog.epoch())
                    .on_confirm(move |_, _, cx| {
                        a.update(cx, |s, cx| {
                            let hold = tokens(cx).motion_base;
                            s.dialog.set(false, hold, cx);
                            s.show_toast("Nota eliminada", cx);
                        })
                    })
                    .on_cancel(move |_, _, cx| {
                        b.update(cx, |s, cx| {
                            let hold = tokens(cx).motion_base;
                            s.dialog.set(false, hold, cx);
                        })
                    }),
            );
        }
        root
    }
}

impl Shell {
    fn menu_layer(&self, t: &Tokens, this: gpui::Entity<Shell>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let close = {
            let this = this.clone();
            move |cx: &mut App| {
                this.update(cx, |s, cx| {
                    let hold = tokens(cx).motion_base;
                    s.menu.set(false, hold, cx);
                })
            }
        };
        let item = |label: &'static str, icon: IconName| {
            let close = close.clone();
            MenuItem::new(label).icon(icon).on_click(move |_, _, cx| close(cx))
        };
        let delete = {
            let this = this.clone();
            MenuItem::new("Eliminar").icon(IconName::Trash2).danger(true).on_click(move |_, _, cx| {
                this.update(cx, |s, cx| {
                    let hold = tokens(cx).motion_base;
                    s.menu.set(false, hold, cx);
                    s.dialog.set(true, hold, cx);
                })
            })
        };
        let menu = Menu::new()
            .entry(item("Duplicar", IconName::Copy))
            .entry(item("Exportar", IconName::Download))
            .entry(item("Compartir", IconName::Share2))
            .entry(folio_ui::overlays::MenuSeparator)
            .entry(delete)
            .width(t.menu_width);
        let dismiss = move |_: &mut Window, cx: &mut App| close(cx);
        folio_ui::overlays::floating_presence(self.menu_at, menu, &self.menu, dismiss, cx)
    }
}

fn main() {
    gpui_platform::application().with_assets(Assets).run(|cx: &mut App| {
        folio_ui::init(cx, Appearance::Dark);
        let dim = |name: &str, default: f32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
        if std::env::var("FOLIO_SHELL_LIGHT").is_ok() {
            folio_ui::set_appearance(cx, Appearance::Light);
        }
        let bounds = Bounds::centered(None, size(px(dim("FOLIO_SHELL_W", 1440.)), px(dim("FOLIO_SHELL_H", 900.))), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.), px(560.))),
                titlebar: Some(TitlebarOptions { title: Some("Folio".into()), ..Default::default() }),
                focus: true,
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    Shell {
                        focus,
                        accent: 0,
                        nav: 1,
                        selected: 3,
                        expanded: [true, false, true, false, false, false, false],
                        tabs: vec![TabRef(3), TabRef(DAILY)],
                        active_tab: 0,
                        new_notes: 0,
                        panel_tab: 0,
                        panel_open: true,
                        auto_collapsed: false,
                        tasks: [true, true, true, false],
                        playing: true,
                        toast: Presence::new(false),
                        toast_text: "",
                        menu: Presence::new(false),
                        menu_at: point(px(0.), px(0.)),
                        dialog: Presence::new(false),
                    }
                })
            },
        );
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
