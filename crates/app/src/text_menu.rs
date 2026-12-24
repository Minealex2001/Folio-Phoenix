//! Cut, copy, paste and select all over a text, with the right button or a finger held on it. The same menu for
//! every text of Folio: what is chosen is done by the text itself, as if its keys had been pressed.

use folio_i18n::tr;
use folio_ui::motion::Presence;
use folio_ui::overlays::{Menu, MenuItem, MenuSeparator, floating_presence_passive};
use folio_ui::{IconName, tokens};
use gpui::prelude::*;
use gpui::{App, Context, Entity, Global, Keystroke, Modifiers, Pixels, Point, Window, div};

/// What can be done to the text now.
#[derive(Clone, Copy)]
pub(crate) struct Can {
    /// Something is selected (and it is not a password).
    pub selected: bool,
    pub write: bool,
    pub all: bool,
}

pub(crate) struct TextMenu {
    at: Point<Pixels>,
    can: Can,
    presence: Presence,
}

struct Shown(Entity<TextMenu>);
impl Global for Shown {}

impl TextMenu {
    /// The one of the main window, which draws it over everything.
    pub(crate) fn new(cx: &mut App) -> Entity<Self> {
        let menu = cx.new(|_| Self { at: Point::default(), can: Can { selected: false, write: false, all: false }, presence: Presence::new(false) });
        cx.set_global(Shown(menu.clone()));
        menu
    }

    /// Escape closes it. (It never has the focus: the text keeps it.)
    pub(crate) fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.presence.is_open();
        if open {
            self.close(cx);
        }
        open
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        cx.notify();
    }
}

/// Open the menu at `at`, for the text that has the focus.
pub(crate) fn open(at: Point<Pixels>, can: Can, cx: &mut App) {
    let Some(menu) = cx.try_global::<Shown>().map(|s| s.0.clone()) else { return };
    menu.update(cx, |m, cx| {
        let hold = tokens(cx).motion_base;
        (m.at, m.can) = (at, can);
        m.presence.set(false, Default::default(), cx);
        m.presence.set(true, hold, cx);
        cx.notify();
    });
}

/// Press the system's command key and `key` in the text that has the focus.
pub(crate) fn press(key: &'static str, window: &mut Window, cx: &mut App) {
    let mac = crate::keys::mac();
    let modifiers = Modifiers { platform: mac, control: !mac, ..Default::default() };
    window.defer(cx, move |window, cx| {
        window.dispatch_keystroke(Keystroke { key: key.into(), modifiers, ..Default::default() }, cx);
    });
}

/// Paste. A browser only says what is in the clipboard when it is asked, and it may ask the user first.
pub(crate) fn paste(window: &mut Window, cx: &mut App) {
    #[cfg(target_arch = "wasm32")]
    {
        let read = cx.read_from_clipboard_async();
        window
            .spawn(cx, async move |cx| {
                match read.await {
                    Ok(Some(item)) => crate::web::fetched(item),
                    Ok(None) => {}
                    Err(e) => {
                        crate::diag::warn("clipboard: the browser did not say what is in it", &[("err", crate::diag::err(&e))]);
                        crate::web::unread();
                    }
                }
                cx.update(|window, cx| press("v", window, cx)).ok();
            })
            .detach();
    }
    #[cfg(not(target_arch = "wasm32"))]
    press("v", window, cx);
}

impl Render for TextMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().absolute().size_0();
        if !self.presence.mounted() {
            return root;
        }
        let Can { selected, write, all } = self.can;
        let item = |label: String, icon: IconName, keys: &'static str, can: bool, run: fn(&mut Window, &mut App), cx: &mut Context<Self>| {
            MenuItem::new(label).icon(icon).shortcut(crate::wording::shortcut(keys)).disabled(!can).on_click(cx.listener(move |this, _, window, cx| {
                this.close(cx);
                run(window, cx);
            }))
        };
        let menu = Menu::new()
            .width(tokens(cx).menu_width)
            .entry(item(tr!("common-cut"), IconName::Scissors, "Mod+X", selected && write, |w, cx| press("x", w, cx), cx))
            .entry(item(tr!("common-copy"), IconName::Copy, "Mod+C", selected, |w, cx| press("c", w, cx), cx))
            .entry(item(tr!("common-paste"), IconName::ClipboardPaste, "Mod+V", write, paste, cx))
            .entry(MenuSeparator)
            .entry(item(tr!("shell-menu-select-all"), IconName::TextSelect, "Mod+A", all, |w, cx| press("a", w, cx), cx));
        let me = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |m, cx| m.close(cx)).ok();
        };
        // The text keeps the focus: it is where the keys go.
        let menu = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(menu);
        root.children(floating_presence_passive(self.at, menu, &self.presence, dismiss))
    }
}
