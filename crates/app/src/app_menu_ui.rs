//! The «≡» menu of the title bar on Windows and Linux: the same entries as the macOS menu bar
//! (`app_menu.rs`), drawn with Folio's menus. The top level lists Archivo, Edición, Ver, Ir, Reunión and
//! Ayuda; pointing at one (or Enter, →) shows its entries next to it, with its own submenus (Importar,
//! Tema…) as groups under a heading. The menu never takes the focus: an editor keeps its selection, so
//! Edición › Copiar copies it. Its keys come from the interceptor of `app_menu::install`.

use web_time::{Duration, Instant};

use folio_ui::overlays::{Menu, MenuEntry, MenuItem, MenuLabel, MenuSeparator, floating_presence_passive};
use folio_ui::primitives::IconButton;
use folio_ui::{IconName, tokens};
use gpui::prelude::*;
use gpui::{Action, AnyElement, ClickEvent, Context, Window, div, point, px};

use crate::app::FolioApp;
use crate::app_menu::{Entry, hamburger, shortcut_of};

/// What choosing a row does: run its action, or show the group of the top-level row.
enum Pick {
    Run(Box<dyn Action>),
    Open(usize),
}

impl FolioApp {
    /// The «≡» button of the title bar (Windows and Linux; nothing on macOS).
    pub(crate) fn app_menu_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let tip = folio_i18n::tr!("shell-menu-button-tip", shortcut = shortcut_of(&cx.key_bindings().borrow(), &crate::app_menu::ToggleAppMenu, crate::keys::mac()).unwrap_or_else(|| "F10".into()));
        Some(
            IconButton::new("app-menu", IconName::Menu)
                .tooltip(tip)
                .selected(self.app_menu.presence.is_open())
                .on_click(cx.listener(|this, ev: &ClickEvent, window, cx| {
                    // The press outside that just closed it was on this button: leave it closed.
                    if this.app_menu.dismissed.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                        this.app_menu.dismissed = None;
                        return;
                    }
                    let at = point(ev.position().x - px(14.), ev.position().y + px(18.));
                    this.app_menu_toggle(Some(at), window, cx);
                }))
                .into_any_element(),
        )
    }

    /// Whether a row can be used: the state says so, and the editing rows need a focused element that
    /// answers to them (read when the menu opened).
    fn app_menu_enabled(&self, e: &Entry) -> bool {
        match e {
            Entry::Item(i) => !i.disabled && (i.os.is_none() || self.app_menu.edit_ok.contains(&i.action.as_any().type_id())),
            Entry::Sub(..) => true,
            _ => false,
        }
    }

    /// The rows of the open group: its submenus flattened under a heading.
    fn app_menu_group(entries: Vec<Entry>) -> Vec<Entry> {
        let mut out = Vec::new();
        for e in entries {
            match e {
                Entry::Sub(label, inner) => {
                    out.push(Entry::Sub(label, Vec::new()));
                    out.extend(inner);
                }
                Entry::Services => {}
                e => out.push(e),
            }
        }
        out
    }

    /// (top level, rows of the open group)
    fn app_menu_rows(&self) -> (Vec<Entry>, Vec<Entry>) {
        let mut top = hamburger(&self.app_menu_state());
        let group = self.app_menu.sub.and_then(|ix| match top.get_mut(ix) {
            Some(Entry::Sub(_, inner)) => Some(Self::app_menu_group(std::mem::take(inner))),
            _ => None,
        });
        (top, group.unwrap_or_default())
    }

    fn app_menu_pick(&self, level: u8, ix: usize) -> Option<Pick> {
        let (mut top, mut group) = self.app_menu_rows();
        let rows = if level == 0 { &mut top } else { &mut group };
        let e = rows.get(ix).filter(|e| self.app_menu_enabled(e))?;
        match e {
            Entry::Sub(_, _) if level == 0 => Some(Pick::Open(ix)),
            Entry::Item(_) => match rows.swap_remove(ix) {
                Entry::Item(i) => Some(Pick::Run(i.action)),
                _ => None,
            },
            _ => None,
        }
    }

    fn app_menu_choose(&mut self, level: u8, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.app_menu_pick(level, ix) {
            Some(Pick::Open(i)) => {
                self.app_menu.sub = Some(i);
                self.app_menu.hi = self.app_menu_step(1, None, 1).map(|j| (1, j));
                cx.notify();
            }
            Some(Pick::Run(a)) => self.app_menu_run(a, window, cx),
            None => {}
        }
    }

    /// The next usable row of `level` from `from` in direction `dir` (wrapping).
    fn app_menu_step(&self, level: u8, from: Option<usize>, dir: isize) -> Option<usize> {
        let (top, group) = self.app_menu_rows();
        let rows = if level == 0 { &top } else { &group };
        let n = rows.len() as isize;
        if n == 0 {
            return None;
        }
        let mut i = from.map(|f| f as isize).unwrap_or(if dir > 0 { -1 } else { n });
        for _ in 0..n {
            i = (i + dir).rem_euclid(n);
            let e = &rows[i as usize];
            // (a heading of the group is an empty `Sub`: not a row to stop on)
            let heading = level == 1 && matches!(e, Entry::Sub(..));
            if !heading && self.app_menu_enabled(e) {
                return Some(i as usize);
            }
        }
        None
    }

    /// A key while the menu is open (from the interceptor of `app_menu::install`).
    pub(crate) fn app_menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (level, ix) = match self.app_menu.hi {
            Some((l, i)) => (l, Some(i)),
            None => (if self.app_menu.sub.is_some() { 1 } else { 0 }, None),
        };
        match key {
            "escape" => self.app_menu_close(cx),
            "down" | "up" => {
                let dir = if key == "down" { 1 } else { -1 };
                if let Some(j) = self.app_menu_step(level, ix, dir) {
                    self.app_menu.hi = Some((level, j));
                    if level == 0 {
                        self.app_menu.sub = None;
                    }
                }
            }
            "right" if level == 0 => {
                if let Some(i) = ix {
                    self.app_menu_choose(0, i, window, cx);
                }
            }
            "left" if level == 1 => {
                self.app_menu.hi = self.app_menu.sub.map(|s| (0, s));
                self.app_menu.sub = None;
            }
            "enter" | "space" => {
                if let Some(i) = ix {
                    self.app_menu_choose(level, i, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// The open «≡» menu, as an overlay of the window (added last to the root by `render`).
    pub(crate) fn render_app_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if cfg!(target_os = "macos") || !self.app_menu.presence.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let mac = crate::keys::mac();
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let me = cx.entity();
        let (top, group) = self.app_menu_rows();
        let hi = self.app_menu.hi;
        let open = self.app_menu.sub;

        // How far down the open group's row is: the group starts level with it.
        let sep_h = px(1.) + t.space_1 * 2.;
        let mut offset = px(0.);
        let mut top_menu = Menu::new().width(t.menu_width);
        for (ix, e) in top.iter().enumerate() {
            if open.is_some_and(|o| ix < o) {
                offset += if matches!(e, Entry::Sep) { sep_h } else { t.tree_row };
            }
            top_menu = top_menu.entry(match e {
                Entry::Sep => MenuEntry::from(MenuSeparator),
                Entry::Sub(label, _) => {
                    let (m1, m2) = (me.clone(), me.clone());
                    MenuItem::new(label.clone())
                        .id(("app-menu-top", ix))
                        .submenu(true)
                        .selected(open == Some(ix) || hi == Some((0, ix)))
                        .on_hover(move |on, _, cx| {
                            if on {
                                m1.update(cx, |this, cx| {
                                    if this.app_menu.sub != Some(ix) {
                                        this.app_menu.sub = Some(ix);
                                        this.app_menu.hi = None;
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .on_click(move |_, _, cx| {
                            m2.update(cx, |this, cx| {
                                this.app_menu.sub = Some(ix);
                                cx.notify();
                            });
                        })
                        .into()
                }
                Entry::Item(i) => {
                    let m1 = me.clone();
                    self.app_menu_item(i, ("app-menu-top", ix), hi == Some((0, ix)), e, &keymap, mac, cx)
                        // Pointing at a plain row of the top level closes the open group.
                        .on_hover(move |on, _, cx| {
                            if on {
                                m1.update(cx, |this, cx| {
                                    if this.app_menu.sub.take().is_some() {
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .into()
                }
                // (only in the macOS «Folio» menu)
                Entry::Services => MenuEntry::from(MenuSeparator),
            });
        }

        let group_menu = open.filter(|_| !group.is_empty()).map(|o| {
            let mut m = Menu::new().width(px(288.)).animated(("app-menu-group-in", o));
            for (ix, e) in group.iter().enumerate() {
                m = m.entry(match e {
                    Entry::Sep => MenuEntry::from(MenuSeparator),
                    Entry::Sub(label, _) => MenuEntry::from(MenuLabel::new(label.clone())),
                    Entry::Item(i) => self.app_menu_item(i, gpui::ElementId::NamedInteger(format!("app-menu-{o}-{ix}").into(), ix as u64), hi == Some((1, ix)), e, &keymap, mac, cx).into(),
                    Entry::Services => MenuEntry::from(MenuSeparator),
                });
            }
            div().flex_none().mt(offset).child(m)
        });

        let content = div()
            .flex()
            .items_start()
            .gap(px(2.))
            // Clicks on the menu leave the focus where it is (an editor keeps its selection).
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(top_menu)
            .children(group_menu);
        let dismiss = move |_: &mut Window, cx: &mut gpui::App| {
            me.update(cx, |this, cx| {
                if this.app_menu.presence.is_open() {
                    this.app_menu.dismissed = Some(Instant::now());
                }
                this.app_menu_close(cx);
            });
        };
        floating_presence_passive(self.app_menu.at, content, &self.app_menu.presence, dismiss)
    }

    #[allow(clippy::too_many_arguments)]
    fn app_menu_item(
        &self,
        i: &crate::app_menu::Item,
        id: impl Into<gpui::ElementId>,
        selected: bool,
        e: &Entry,
        keymap: &gpui::Keymap,
        mac: bool,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let action = i.action.boxed_clone();
        let mut item = MenuItem::new(i.label.clone())
            .id(id)
            .checked(i.checked)
            .selected(selected)
            .disabled(!self.app_menu_enabled(e))
            .on_click(cx.listener(move |this, _, window, cx| this.app_menu_run(action.boxed_clone(), window, cx)));
        if let Some(k) = shortcut_of(keymap, i.action.as_ref(), mac) {
            item = item.shortcut(k);
        }
        item
    }
}
