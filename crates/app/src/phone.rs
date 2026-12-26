//! Folio on a phone (mockup `crates/ui/mockup/movil/index.html`, chosen by the owner on 2026-12-20): in a window this
//! narrow the sidebar, the tab strip and the side panel do not fit beside the page. The four sections go at the top,
//! the tree and the page's panel are drawers, and the tools are in a bar at the bottom: tree, search, «+», tabs and
//! Quill. While a text is edited the bar has the editor's buttons instead. Only the frame changes: every screen in it
//! is the same one. Today it is the web on a phone that gets here (a desktop window cannot be this narrow).
//!
//! What fingers do besides touching (`folio_ui::touch`) is here too, also for a computer with a touch screen.

use std::time::Duration;

use folio_ui::motion::{Edge, Presence, present, tween};
use folio_ui::prelude::*;
use folio_ui::tap;
use folio_ui::touch::Gesture;
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Edges, FontWeight, MouseButton, Pixels, Point, SharedString, Window, div, point, px, relative};

use crate::app::{Dest, FolioApp, MenuKind};
use crate::page::{BlockChoice, Format};
use crate::prefs::{PhonePull, PhoneTool};
use crate::screens::MainView;
use crate::writer::SaveState;

/// Narrower than this, Folio is on a phone.
const NARROW: f32 = 600.;
/// The bars, without what the system covers.
const TOP: f32 = 52.;
const SECTIONS: f32 = 54.;
pub(crate) const TOOLS: f32 = 56.;
/// How far from the side a finger can start to pull a drawer.
const SIDE: f32 = 36.;
/// How far to pull the screen down.
const PULL: f32 = 90.;

/// What only a phone has open.
pub(crate) struct Phone {
    tree: Presence,
    tabs: Presence,
    plus: Presence,
    /// What was shown in the last frame: going somewhere else puts everything away.
    at: Option<(usize, Option<String>)>,
    /// The finger that is pulling the screen down: where it started and how far it is (`None`: it started where
    /// that only scrolls).
    pull: Option<(Point<Pixels>, Option<f32>)>,
}

impl Phone {
    pub(crate) fn new() -> Self {
        Self { tree: Presence::new(false), tabs: Presence::new(false), plus: Presence::new(false), at: None, pull: None }
    }
}

/// Follow the window: everything that asks the tokens for a size gets the phone's.
pub(crate) fn follow(window: &Window, cx: &mut Context<FolioApp>) {
    let w = f32::from(window.viewport_size().width);
    let phone = (w > 0. && w < NARROW).then_some(px(w));
    if tokens(cx).phone != phone {
        let mut t = tokens(cx).clone();
        t.set_phone(phone);
        cx.set_global(t);
        cx.refresh_windows();
    }
}

/// The sections the finger goes through, in their order.
const SECTION: [MainView; 4] = [MainView::Home, MainView::Tasks, MainView::Calendar, MainView::Meetings];

fn section(view: MainView) -> Option<usize> {
    SECTION.iter().position(|v| *v == view)
}

/// A button of the bars: all of its place answers to the finger.
fn tool(id: &'static str, icon: IconName, tip: &'static str, on: bool, t: &Tokens) -> folio_ui::Tap {
    tap(id)
        .relative()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius_md)
        .text_color(if on { t.accent } else { t.text_secondary })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .tooltip(Tooltip::text(tip))
        .child(Icon::new(icon).size(px(22.)))
}

impl FolioApp {
    /// What the system covers: the notch, the bar at the bottom, the keyboard.
    pub(crate) fn phone_insets(window: &Window) -> Edges<Pixels> {
        folio_ui::touch::covered(window)
    }

    /// Home, with nothing open over it.
    pub(crate) fn phone_at_home(&self) -> bool {
        self.screens.main == MainView::Home && ![&self.phone.tree, &self.phone.tabs, &self.phone.plus].iter().any(|p| p.is_open())
    }

    pub(crate) fn phone_put_away(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_slow;
        self.phone.tree.set(false, hold, cx);
        self.phone.tabs.set(false, hold, cx);
        self.phone.plus.set(false, hold, cx);
        if self.panel.is_open() {
            self.set_panel(false, cx);
        }
    }

    pub(crate) fn phone_tree(&mut self, open: bool, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_slow;
        if open {
            self.phone_put_away(cx);
        }
        self.phone.tree.set(open, hold, cx);
    }

    /// How many of the app's dialogs and full screens are over it.
    fn phone_overlays(&mut self, cx: &mut Context<Self>) -> usize {
        let notes = self.render_sticky_toasts(cx).iter().count();
        self.security_overlays(cx).len() - notes
    }

    /// A dialog is over the screen. (`modal_shown` alone only knows it while something is being drawn.)
    fn phone_covered(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        folio_ui::overlays::modal_shown(window, cx)
            || self.phone_overlays(cx) > 0
            || self.trash_target.is_some()
            || self.quill.hub.update(cx, |h, cx| h.render_overlays(window, cx).is_some())
    }

    /// Something of the phone's is over the screen, and going back closes it.
    pub(crate) fn phone_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.menu.is_open() {
            self.close_menu(cx);
        } else if self.search.is_some() {
            self.close_search(window, cx);
        } else if self.phone_covered(window, cx) {
            // A dialog leaves with Escape.
            window.defer(cx, |window, cx| {
                window.dispatch_keystroke(gpui::Keystroke { key: "escape".into(), ..Default::default() }, cx);
            });
        } else if self.phone.tree.is_open() || self.phone.tabs.is_open() || self.phone.plus.is_open() || self.panel.is_open() {
            self.phone_put_away(cx);
        } else if self.screens.main == MainView::Settings && self.sec.settings.clone().is_some_and(|s| s.update(cx, |s, cx| s.step_back(cx))) {
            // (from a page of Ajustes to its list)
        } else if self.screens.main == MainView::Quill && self.quill.hub.read(cx).memory_shown() {
            self.quill.hub.update(cx, |h, cx| h.memory_close(cx));
        } else if self.nav.can_back() || (self.nav_here().is_none() && self.nav.current().is_some()) {
            self.nav_step(-1, window, cx);
        } else if self.screens.main != MainView::Home {
            self.show_main(MainView::Home, cx);
        } else {
            return false;
        }
        true
    }

    /// What a finger did that a mouse does not.
    pub(crate) fn touched(&mut self, g: Gesture, window: &mut Window, cx: &mut Context<Self>) {
        self.sec.touch();
        match g {
            Gesture::Lifted => {
                #[cfg(target_arch = "wasm32")]
                crate::web::vibrate();
            }
            Gesture::Swipe { at, dx } => {
                let (x, y) = (f32::from(at.x), f32::from(at.y));
                let w = f32::from(window.viewport_size().width);
                let edge = tokens(cx).phone.is_some() && (x < SIDE || x > w - SIDE);
                let used = (!edge && self.over_page(window, cx) && self.page.update(cx, |p, cx| p.swiped(at, window, cx))) || self.phone_swipe(x, y, dx, window, cx);
                if used {
                    folio_ui::touch::still(window, cx);
                }
            }
            Gesture::Pull { at, dy } => {
                if tokens(cx).phone.is_none() {
                    return;
                }
                if self.phone.pull.is_none_or(|(from, _)| from != at) {
                    let top = self.pulls_from(at, window, cx) && crate::prefs::phone(cx).1 != PhonePull::Nothing;
                    self.phone.pull = Some((at, top.then_some(0.)));
                }
                if let Some((_, Some(d))) = &mut self.phone.pull {
                    let was = std::mem::replace(d, dy.max(0.));
                    if was != *d {
                        cx.notify();
                    }
                }
            }
            Gesture::Pulled { at, dy } => {
                let Some((from, Some(_))) = self.phone.pull.take() else { return };
                cx.notify();
                if from == at && dy >= PULL {
                    folio_ui::touch::still(window, cx);
                    match crate::prefs::phone(cx).1 {
                        PhonePull::Search => self.open_search(window, cx),
                        PhonePull::Page => self.new_page(None, Dest::NewTab, cx),
                        PhonePull::Task => self.quick_task_action(window, cx),
                        PhonePull::Nothing => {}
                    }
                }
            }
        }
    }

    /// The page is what is on the screen, with nothing over it.
    fn over_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let drawer = tokens(cx).phone.is_some() && (self.phone.tree.is_open() || self.phone.tabs.is_open() || self.phone.plus.is_open() || self.panel.is_open());
        self.page_chrome() && !drawer && !self.menu.is_open() && self.search.is_none() && !self.phone_covered(window, cx)
    }

    /// A finger that goes down from here does not scroll anything: it is over the bars, or what it is on is at its top.
    fn pulls_from(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.menu.is_open() || self.search.is_some() || self.phone.tree.is_open() || self.phone.tabs.is_open() || self.phone.plus.is_open() || self.panel.is_open() || self.phone_covered(window, cx) {
            return false;
        }
        let bars = TOP + if section(self.screens.main).is_some() { SECTIONS } else { 0. } + f32::from(Self::phone_insets(window).top);
        f32::from(at.y) < bars
            || match self.screens.main {
                MainView::Home => self.screens.home.read(cx).at_top(),
                _ => self.page_chrome() && self.page.read(cx).scroll_state().is_some_and(|(ix, off)| ix == 0 && off < 1.),
            }
    }

    /// What pulling will do, coming down with the finger.
    fn render_phone_pull(&self, top: Pixels, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.phone.pull.and_then(|(_, d)| d).filter(|d| *d > 8.)?;
        let icon = match crate::prefs::phone(cx).1 {
            PhonePull::Search => IconName::Search,
            PhonePull::Page => IconName::FileText,
            PhonePull::Task => IconName::CircleCheck,
            PhonePull::Nothing => return None,
        };
        let (v, ready) = ((d / PULL).min(1.), d >= PULL);
        let disc = div()
            .size(px(44.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(if ready { t.accent } else { t.border })
            .bg(if ready { t.accent } else { t.surface_raised })
            .shadow(t.shadow_raised())
            .opacity(v)
            .child(Icon::new(icon).size(px(20.)).color(if ready { t.on_accent } else { t.text_muted }));
        Some(div().absolute().left_0().right_0().top(top + px(56. * v - 40.)).flex().justify_center().child(disc).into_any_element())
    }

    /// A finger went sideways across the screen: a drawer, the next section or the next tab.
    /// `false`: it does nothing there.
    pub(crate) fn phone_swipe(&mut self, x: f32, y: f32, dx: f32, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let size = window.viewport_size();
        if tokens(cx).phone.is_none() || self.menu.is_open() || self.search.is_some() || self.phone.tabs.is_open() || self.phone.plus.is_open() || self.phone_covered(window, cx) {
            return false;
        }
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let covered = Self::phone_insets(window);
        let right = dx > 0.;
        if self.phone.tree.is_open() {
            if right {
                return false;
            }
            self.phone_tree(false, cx);
        } else if self.panel.is_open() && self.side_panel_shown() {
            if !right {
                return false;
            }
            self.set_panel(false, cx);
        } else if x < SIDE && right {
            self.phone_tree(true, cx);
        } else if x > w - SIDE && !right && self.page_chrome() {
            self.set_panel(true, cx);
        } else if y > h - TOOLS - f32::from(covered.bottom) {
            self.cycle_tab(if right { -1 } else { 1 }, cx);
        } else if let Some(at) = section(self.screens.main) {
            // The calendar and a board go sideways themselves: there, only over the sections.
            let over = y < TOP + SECTIONS + f32::from(covered.top);
            if !over && !matches!(self.screens.main, MainView::Home | MainView::Meetings) {
                return false;
            }
            match (at, right) {
                (0, true) => self.phone_tree(true, cx),
                (_, true) => self.show_main(SECTION[at - 1], cx),
                (_, false) if at + 1 < SECTION.len() => self.show_main(SECTION[at + 1], cx),
                _ => return false,
            }
        } else {
            return false;
        }
        true
    }

    /// The window on a phone: the bars around `content`, and over them what is open.
    pub(crate) fn render_phone(&mut self, content: AnyElement, sidebar: AnyElement, panel: Option<AnyElement>, status: AnyElement, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let at = Some((self.screens.epoch(), self.current_page_id().map(str::to_string)));
        if self.phone.at != at {
            if self.phone.at.is_some() {
                cx.defer_in(window, |this, _, cx| this.phone_put_away(cx));
            }
            self.phone.at = at;
        }
        let covered = Self::phone_insets(window);
        let typing = f32::from(folio_ui::touch::keyboard_height(window)) > 0.;
        let editing = self.page_chrome() && self.page.read(cx).editing_block().is_some();
        let sections = section(self.screens.main).map(|at| self.render_phone_sections(at, t, window, cx));
        // Something not saved is never out of sight.
        let failed = matches!(self.save_state, SaveState::Error(_));
        let selecting = self.page_chrome() && self.page.read(cx).selecting();
        let tools = if selecting {
            Some(self.render_phone_selection(t, cx))
        } else if editing {
            Some(self.render_phone_editor(t, cx))
        } else if typing {
            None // the keyboard is for a field of the screen
        } else {
            Some(self.render_phone_tools(t, cx))
        };
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .pt(covered.top)
            .pb(covered.bottom)
            .child(self.render_phone_top(t, cx))
            .children(sections)
            .child(div().flex_1().min_h_0().w_full().flex().flex_col().child(content))
            .children(self.meet_bar(cx).map(|bar| div().flex_none().w_full().flex().justify_center().py(t.space_1).child(bar)))
            .children(failed.then_some(status))
            .children(tools);
        let mut root = div().flex_1().min_h_0().w_full().relative().overflow_hidden().child(body);
        if let Some(scrim) = self.phone_scrim("phone-tree-scrim", self.phone.tree.is_open(), t, |this, cx| this.phone_tree(false, cx), cx) {
            root = root.child(scrim);
        }
        let tree = div().h_full().pt(covered.top).pb(covered.bottom).bg(t.bg_chrome).border_r_1().border_color(t.border_subtle).shadow(t.shadow_raised()).occlude().child(sidebar);
        if let Some(tree) = present(&self.phone.tree, tree, "phone-tree", t, Edge::Left, t.sidebar, cx) {
            root = root.child(div().absolute().top_0().bottom_0().left_0().child(tree));
        }
        if let Some(panel) = panel {
            if let Some(scrim) = self.phone_scrim("phone-panel-scrim", self.panel.is_open(), t, |this, cx| this.set_panel(false, cx), cx) {
                root = root.child(scrim);
            }
            let page = self.page_chrome() && self.panel_tab != crate::quill::TAB_QUILL;
            let column = div()
                .h_full()
                .flex()
                .flex_col()
                .items_end()
                .overflow_hidden()
                .pt(covered.top)
                .pb(covered.bottom)
                .bg(t.bg_chrome)
                .when(self.panel.is_open(), |d| d.shadow(t.shadow_raised()))
                .occlude()
                .children((page && self.panel.mounted()).then(|| self.render_phone_panel_tabs(t, cx)))
                .child(div().flex_1().min_h_0().child(panel));
            root = root.child(div().absolute().top_0().bottom_0().right_0().child(column));
        }
        root = root.children(self.render_phone_pull(covered.top + px(TOP), t, cx));
        if let Some(plus) = self.render_phone_plus(covered.bottom, t, cx) {
            root = root.child(plus);
        }
        if let Some(tabs) = self.render_phone_tabs(covered, t, cx) {
            root = root.child(tabs);
        }
        root.into_any_element()
    }

    /// The dark behind a drawer: a touch on it closes the drawer.
    fn phone_scrim(&self, id: &'static str, open: bool, t: &Tokens, close: fn(&mut Self, &mut Context<Self>), cx: &mut Context<Self>) -> Option<AnyElement> {
        let mounted = open || self.phone.tree.mounted() || self.panel.mounted() || self.phone.plus.mounted();
        if !mounted {
            return None;
        }
        let scrim = div()
            .id(id)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(t.backdrop)
            .when(open, |d| d.occlude().on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| close(this, cx))));
        Some(tween(scrim, SharedString::from(id), t, if open { 1. } else { 0. }, t.motion_slow, 0., |d, v: f32| d.opacity(v.clamp(0., 1.))).into_any_element())
    }

    /// Over everything: which notebook this is, or the way back and the name of the page.
    fn render_phone_top(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let bar = div().flex_none().w_full().h(px(TOP)).flex().items_center().gap(t.space_1).px(t.space_2);
        if section(self.screens.main).is_some() {
            let name: SharedString = if self.notebook_name.is_empty() { "…".into() } else { self.notebook_name.clone() };
            return bar
                .child(div().flex_1().min_w_0().child(NotebookSwitcher::new("phone-notebook", name).encrypted(self.current_is_encrypted()).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                    let at = point(px(12.), ev.position().y + px(16.));
                    this.open_menu(MenuKind::Notebooks, at, cx);
                }))))
                .child(tool("phone-settings", IconName::Settings, folio_i18n::tr_static!("shell-phone-settings"), false, t).w(px(44.)).on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))))
                .into_any_element();
        }
        let title: SharedString = match self.screens.main {
            MainView::Trash => folio_i18n::tr_static!("shell-phone-trash").into(),
            MainView::Graph => folio_i18n::tr_static!("shell-search-graph-view").into(),
            MainView::Quill => "Quill".into(),
            MainView::Settings => self.sec.settings.as_ref().map(|s| s.read(cx).phone_title()).unwrap_or_default().into(),
            MainView::Notebooks => folio_i18n::tr_static!("shell-notebooks-title").into(),
            MainView::Templates => folio_i18n::tr_static!("tpl-title").into(),
            MainView::Music => folio_i18n::tr_static!("music-title").into(),
            _ => self.current_page_id().and_then(|id| self.rows.iter().find(|r| r.id == id)).map(|r| r.display_title()).unwrap_or_default(),
        };
        let page = self.page_chrome();
        bar.child(tool("phone-back", IconName::ArrowLeft, folio_i18n::tr_static!("shell-phone-back"), false, t).w(px(44.)).on_click(cx.listener(|this, _, window, cx| {
            this.phone_back(window, cx);
        })))
        .child(div().flex_1().min_w_0().truncate().text_color(t.text_secondary).font_weight(FontWeight::MEDIUM).child(title))
        .children(self.cloud_share_bar(cx).filter(|_| page))
        .when(page, |d| {
            d.child(
                tool("phone-panel", IconName::PanelRight, folio_i18n::tr_static!("shell-phone-panel"), false, t)
                    .w(px(44.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.panel_tab == crate::quill::TAB_QUILL {
                            this.set_panel_tab(0, cx);
                        }
                        this.set_panel(true, cx)
                    })),
            )
            .child(tool("phone-more", IconName::Ellipsis, folio_i18n::tr_static!("shell-chrome-more-options"), false, t).w(px(44.)).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| {
                let x = window.viewport_size().width - tokens(cx).menu_width - px(12.);
                this.open_menu(MenuKind::PageMore, point(x, ev.position().y + px(16.)), cx);
            })))
        })
        .into_any_element()
    }

    /// The four sections, with one mark that slides to the current one.
    fn render_phone_sections(&self, at: usize, t: &Tokens, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex_none().relative().w_full().h(px(SECTIONS)).flex().border_b_1().border_color(t.border_subtle);
        for (i, (label, icon, view)) in crate::chrome::nav().into_iter().enumerate() {
            let on = i == at;
            row = row.child(
                tap(("phone-section", i))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .text_size(t.text_xs)
                    .text_color(if on { t.text_strong } else { t.text_muted })
                    .child(Icon::new(icon).size(px(20.)).color(if on { t.accent } else { t.text_muted }))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.show_main(view, cx))),
            );
        }
        let mark = div().absolute().bottom_0().w(relative(0.25)).h(px(2.)).flex().justify_center().child(div().w(px(44.)).h_full().rounded_full().bg(t.accent));
        row.child(tween(mark, "phone-section-mark", t, at as f32, t.motion_slow, 0.1, |d, v: f32| d.left(relative(v * 0.25)))).into_any_element()
    }

    /// The bar at the bottom, with what the user chose for it in Ajustes.
    fn render_phone_tools(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = div().flex_none().w_full().h(px(TOOLS)).flex().items_center().px(t.space_2).bg(t.bg_chrome).border_t_1().border_color(t.border_subtle);
        for what in crate::prefs::phone(cx).0 {
            let button = |id, icon, on| tool(id, icon, what.label(), on, t).flex_1();
            bar = match what {
                PhoneTool::Tree => bar.child(button("phone-tree-open", IconName::PanelLeft, false).on_click(cx.listener(|this, _, _, cx| this.phone_tree(true, cx)))),
                PhoneTool::Search => bar.child(button("phone-search", IconName::Search, false).on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)))),
                PhoneTool::Task => bar.child(button("phone-task", IconName::CircleCheck, false).on_click(cx.listener(|this, _, window, cx| this.quick_task_action(window, cx)))),
                PhoneTool::Home => bar.child(button("phone-home", IconName::House, self.screens.main == MainView::Home).on_click(cx.listener(|this, _, _, cx| this.show_main(MainView::Home, cx)))),
                PhoneTool::Quill if !self.quill_available(cx) => bar,
                PhoneTool::Quill => bar.child(button("phone-quill", IconName::Quill, self.screens.main == MainView::Quill).on_click(cx.listener(|this, _, _, cx| this.quill_toggle(cx)))),
                PhoneTool::Tabs => {
                    let tabs = self.tabs.len();
                    let count = div().absolute().inset_0().flex().items_center().justify_center().text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).child(if tabs > 99 { "99".to_string() } else { tabs.to_string() });
                    bar.child(button("phone-tabs-open", IconName::Square, false).child(count).on_click(cx.listener(|this, _, _, cx| {
                        let hold = tokens(cx).motion_slow;
                        this.phone.tabs.set(true, hold, cx)
                    })))
                }
                PhoneTool::New => {
                    let open = self.phone.plus.is_open();
                    let plus = tap("phone-plus")
                        .w(px(52.))
                        .h(px(40.))
                        .rounded(t.radius_lg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t.accent)
                        .text_color(t.on_accent)
                        .tooltip(Tooltip::text(what.label()))
                        .child(Icon::new(if open { IconName::X } else { IconName::Plus }).size(px(22.)).color(t.on_accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let hold = tokens(cx).motion_slow;
                            this.phone.plus.toggle(hold, cx)
                        }))
                        // Held: a page, without asking what.
                        .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.phone.plus.set(false, Duration::ZERO, cx);
                            this.new_page(None, Dest::NewTab, cx)
                        }));
                    bar.child(div().flex_1().flex().justify_center().child(plus))
                }
            };
        }
        bar.into_any_element()
    }

    /// While whole blocks are selected: what can be done with them.
    fn render_phone_selection(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page.clone();
        let mut row = div().id("phone-selection-row").flex_1().min_w_0().h_full().flex().items_center().map(folio_ui::touch::sideways);
        for (id, icon, tip, run) in crate::page_float::BLOCK_TOOLS {
            let page = page.clone();
            row = row.child(tool(id, icon, tip(), false, t).flex_none().w(px(44.)).on_click(move |ev, window, cx| page.update(cx, |p, cx| run(p, ev, window, cx))));
        }
        let n = self.page.read(cx).sel_block_count();
        div()
            .flex_none()
            .w_full()
            .h(px(TOOLS))
            .flex()
            .items_center()
            .gap(t.space_2)
            .pl(t.space_4)
            .pr(t.space_2)
            .bg(t.bg_chrome)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(t.accent_text).child(n.to_string()))
            .child(row)
            .child(tool("phone-selection-end", IconName::X, folio_i18n::tr_static!("common-close"), false, t).flex_none().w(px(44.)).on_click(cx.listener(|this, _, _, cx| this.page.update(cx, |p, cx| p.clear_selection(cx)))))
            .into_any_element()
    }

    /// While a text is edited: what a keyboard on glass cannot do. It scrolls sideways.
    fn render_phone_editor(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page.read(cx);
        let (undo, redo) = (page.can_undo(), page.can_redo());
        let kind = page.editing_block().map(|(_, k)| k);
        let text = kind.as_ref().is_some_and(|k| k.is_text());
        let is = |c: BlockChoice| kind.as_ref().is_some_and(|k| k.same_family(&c.kind()));
        let button = |id: &'static str, icon: IconName, tip: &'static str, on: bool, can: bool| tool(id, icon, tip, on, t).flex_none().w(px(44.)).when(!can, |d| d.opacity(t.disabled_opacity));
        let list = |choice: BlockChoice| {
            let on = is(choice);
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                let Some((uid, _)) = this.page.read(cx).editing_block() else { return };
                let to = if on { BlockChoice::Text } else { choice };
                this.page.update(cx, |p, cx| p.set_block_kind(uid, to, window, cx));
            })
        };
        let format = |what: Format| cx.listener(move |this, _: &ClickEvent, window, cx| this.page.update(cx, |p, cx| p.format(what, window, cx)));
        let mut row = div()
            .id("phone-editor-row")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .map(folio_ui::touch::sideways)
            .child(button("pe-undo", IconName::Undo2, folio_i18n::tr_static!("common-undo"), false, undo).on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.run_undo(window, cx)))))
            .child(button("pe-redo", IconName::Redo2, folio_i18n::tr_static!("common-redo"), false, redo).on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.run_redo(window, cx)))));
        if text {
            row = row
                .child(button("pe-type", IconName::Type, folio_i18n::tr_static!("shell-phone-block"), false, true).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                    let at = point(px(12.), ev.position().y - px(16.));
                    this.open_menu(MenuKind::BlockType, at, cx);
                })))
                .child(button("pe-list", IconName::List, folio_i18n::tr_static!("shell-chrome-bulleted-list"), is(BlockChoice::Bullet), true).on_click(list(BlockChoice::Bullet)))
                .child(button("pe-todo", IconName::SquareCheck, folio_i18n::tr_static!("shell-chrome-to-do"), is(BlockChoice::Todo), true).on_click(list(BlockChoice::Todo)))
                .child(button("pe-out", IconName::IndentDecrease, folio_i18n::tr_static!("shell-phone-outdent"), false, true).on_click(|_, window, cx| window.dispatch_action(Box::new(crate::editor::Outdent), cx)))
                .child(button("pe-in", IconName::IndentIncrease, folio_i18n::tr_static!("shell-phone-indent"), false, true).on_click(|_, window, cx| window.dispatch_action(Box::new(crate::editor::Indent), cx)))
                .child(button("pe-bold", IconName::Bold, folio_i18n::tr_static!("shell-chrome-bold"), false, true).on_click(format(Format::Bold)))
                .child(button("pe-italic", IconName::Italic, folio_i18n::tr_static!("shell-chrome-italic"), false, true).on_click(format(Format::Italic)))
                .child(button("pe-link", IconName::Link, folio_i18n::tr_static!("shell-chrome-link"), false, true).on_click(format(Format::Link)));
        }
        div()
            .flex_none()
            .w_full()
            .h(px(48.))
            .flex()
            .items_center()
            .px(t.space_1)
            .bg(t.bg_chrome)
            .border_t_1()
            .border_color(t.border_subtle)
            // The block being edited keeps the keys.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(row)
            .child(button("pe-done", IconName::Check, folio_i18n::tr_static!("common-done"), true, true).on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.end_editing(Some(window), cx)))))
            .into_any_element()
    }

    /// Outline (with the links at its foot) and history: the side rail of a wide window, lying down.
    fn render_phone_panel_tabs(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex_none().w(t.side_panel).h(px(TOP)).flex().items_center().gap(t.space_1).px(t.space_2).border_b_1().border_color(t.border_subtle);
        let names = [
            ("pp-outline", IconName::List, folio_i18n::tr_static!("shell-chrome-outline")),
            ("pp-history", IconName::History, folio_i18n::tr_static!("shell-chrome-history")),
        ];
        let share = self.can_share(cx).then(|| ("pp-share", IconName::Users, folio_i18n::tr_static!("shell-chrome-share")));
        for (i, (id, icon, name)) in names.into_iter().chain(share).enumerate() {
            let on = self.panel_tab == i;
            row = row.child(tool(id, icon, name, on, t).w(px(48.)).h(px(40.)).when(on, |d| d.bg(t.accent_soft)).on_click(cx.listener(move |this, _, _, cx| {
                if this.panel_tab != i {
                    this.rail_select(i, cx);
                }
            })));
        }
        row.into_any_element()
    }

    /// What «+» offers, over the dark.
    fn render_phone_plus(&self, bottom: Pixels, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.phone.plus.mounted() {
            return None;
        }
        type Do = fn(&mut FolioApp, &mut Window, &mut Context<FolioApp>);
        let mut offers: Vec<(&'static str, IconName, &'static str, Do)> = vec![
            ("plus-event", IconName::Calendar, folio_i18n::tr_static!("shell-phone-event"), |this, _, cx| {
                this.show_main(MainView::Calendar, cx);
                if let Some(c) = this.screens.calendar.clone() {
                    c.update(cx, |c, cx| c.compose_event(cx));
                }
            }),
            ("plus-task", IconName::CircleCheck, folio_i18n::tr_static!("shell-phone-task"), |this, window, cx| this.quick_task_action(window, cx)),
            ("plus-page", IconName::FileText, folio_i18n::tr_static!("shell-phone-page"), |this, _, cx| this.new_page(None, Dest::NewTab, cx)),
        ];
        // Recording is only on the desktop (`desktop_only.rs`).
        if !cfg!(target_arch = "wasm32") {
            offers.insert(0, ("plus-meeting", IconName::Mic, folio_i18n::tr_static!("shell-phone-meeting"), |this, _, cx| this.meet_open_sheet(cx)));
        }
        let mut fan = div().w_full().flex().flex_col().items_center().gap(t.space_2_5);
        for (id, icon, name, run) in offers {
            fan = fan.child(
                tap(id)
                    .h(px(46.))
                    .px(t.space_4)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .bg(t.surface_raised)
                    .border_1()
                    .border_color(t.border)
                    .text_color(t.text_strong)
                    .font_weight(FontWeight::MEDIUM)
                    .child(Icon::new(icon).size(px(18.)).color(t.accent))
                    .child(name)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.phone.plus.set(false, Duration::ZERO, cx);
                        run(this, window, cx);
                    })),
            );
        }
        let fan = present(&self.phone.plus, fan.id("phone-fan"), "phone-fan", t, Edge::Bottom, px(24.), cx)?;
        let scrim = self.phone_scrim("phone-plus-scrim", self.phone.plus.is_open(), t, |this, cx| {
            let hold = tokens(cx).motion_slow;
            this.phone.plus.set(false, hold, cx)
        }, cx);
        // The bar stays in sight: its «+» is what closes this.
        Some(div().absolute().top_0().left_0().right_0().bottom(bottom + px(TOOLS)).children(scrim).child(div().absolute().left_0().right_0().bottom(t.space_4).child(fan)).into_any_element())
    }

    /// The pages open, as cards.
    fn render_phone_tabs(&self, covered: Edges<Pixels>, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.phone.tabs.mounted() {
            return None;
        }
        let active = self.tabs.active_index();
        let mut cards = div().w_full().flex().flex_wrap().gap(t.space_3);
        let w = (t.phone.unwrap_or(px(NARROW)) - t.space_4 * 2. - t.space_3) / 2.;
        let card = |id: gpui::ElementId, on: bool| {
            tap(id).w(w).h(px(132.)).flex_none().flex().flex_col().p(t.space_3).rounded(t.radius_lg).bg(t.surface_raised).border_1().border_color(if on { t.accent } else { t.border_subtle })
        };
        for (i, tab) in self.tabs.iter().enumerate() {
            let emoji = self.rows.iter().find(|r| r.id == tab.page_id).and_then(|r| r.emoji.clone());
            let name: SharedString = if tab.title.trim().is_empty() { folio_i18n::tr_static!("common-untitled").into() } else { tab.title.to_string().into() };
            let mark = match emoji {
                Some(e) => div().text_size(px(20.)).child(folio_ui::Glyph::new(e).size(px(20.))).into_any_element(),
                None => Icon::new(IconName::FileText).size(px(20.)).color(t.text_muted).into_any_element(),
            };
            let close = tap(("phone-tab-close", tab.uid as usize))
                .size(px(36.))
                .mt(px(-8.))
                .mr(px(-8.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child(Icon::new(IconName::X).size(px(16.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    // Closing the page in sight shows another: that is no reason to leave here.
                    this.close_tab(i, cx);
                    this.phone.at = None;
                }));
            cards = cards.child(
                card(("phone-tab", tab.uid as usize).into(), active == Some(i))
                    .child(div().w_full().flex().justify_between().child(mark).child(close))
                    .child(div().flex_1())
                    .child(div().w_full().font_family(t.title_family()).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).line_clamp(2).child(name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switch_tab(i, cx);
                        this.phone_put_away(cx);
                    })),
            );
        }
        cards = cards.child(
            card("phone-tab-new".into(), false)
                .items_center()
                .justify_center()
                .gap(t.space_2)
                .bg(t.bg_content)
                .text_color(t.text_muted)
                .child(Icon::new(IconName::Plus).size(px(20.)))
                .child(folio_i18n::tr_static!("shell-phone-new-tab"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.phone_put_away(cx);
                    this.new_page(None, Dest::NewTab, cx);
                })),
        );
        let head = div()
            .flex_none()
            .w_full()
            .h(px(TOP))
            .flex()
            .items_center()
            .justify_between()
            .px(t.space_4)
            .child(div().text_size(t.text_lg).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr!("shell-phone-tabs-open", count = self.tabs.len())))
            .child(Button::new("phone-tabs-done", folio_i18n::tr_static!("common-done")).on_click(cx.listener(|this, _, _, cx| {
                let hold = tokens(cx).motion_slow;
                this.phone.tabs.set(false, hold, cx)
            })));
        let sheet = div()
            .id("phone-tabs")
            .size_full()
            .flex()
            .flex_col()
            .pt(covered.top)
            .pb(covered.bottom)
            .bg(t.bg_window)
            .occlude()
            .child(head)
            .child(div().id("phone-tabs-list").flex_1().min_h_0().flex().flex_col().overflow_y_scroll().px(t.space_4).pb(t.space_4).child(cards.flex_none()));
        let sheet = present(&self.phone.tabs, sheet, "phone-tabs-in", t, Edge::Bottom, px(40.), cx)?;
        Some(div().absolute().top_0().left_0().size_full().child(sheet).into_any_element())
    }
}
