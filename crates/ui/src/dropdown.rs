//! A button with what is chosen that opens the list of all under it: for a choice with too many options for a
//! [`crate::forms::Segmented`].

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, Bounds, ElementId, Pixels, SharedString, Window, canvas, div, point, px};

use crate::motion::Presence;
use crate::overlays::{Menu, MenuItem, floating_presence};
use crate::{Icon, IconName, tap, tokens};

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

struct State {
    presence: Presence,
    at: Rc<Cell<Bounds<Pixels>>>,
}

impl State {
    fn set(&mut self, open: bool, cx: &mut gpui::Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.presence.set(open, hold, cx);
    }
}

/// See the module.
#[derive(IntoElement)]
pub struct Dropdown {
    id: SharedString,
    options: Vec<SharedString>,
    chosen: usize,
    icon: Option<IconName>,
    quiet: bool,
    width: Option<Pixels>,
    on_select: Option<SelectHandler>,
}

impl Dropdown {
    pub fn new(id: impl Into<SharedString>, options: Vec<SharedString>, chosen: usize) -> Self {
        Self { id: id.into(), options, chosen, icon: None, quiet: false, width: None, on_select: None }
    }
    /// Before the name of what is chosen.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Without a border: for a corner of a window.
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
    /// Of the button (by default, what the name needs).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
    /// Called with the option chosen.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let state = window.use_keyed_state(ElementId::from(SharedString::from(format!("{}-state", self.id))), cx, |_, _| State { presence: Presence::new(false), at: Default::default() });
        let at = state.read(cx).at.clone();
        let open = state.read(cx).presence.is_open();
        let spot = {
            let at = at.clone();
            canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()
        };
        let toggle = state.clone();
        let quiet = self.quiet;
        let button = tap(self.id.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .when_some(self.width, |d, w| d.w(w))
            .h(t.control_sm)
            .px(t.space_2)
            .rounded(t.radius_md)
            .when(!quiet, |d| d.border_1().border_color(if open { t.accent_border } else { t.border }).bg(if open { t.surface_hover } else { t.bg_content }))
            .when(quiet && open, |d| d.bg(t.surface_hover))
            .hover(|s| s.bg(t.surface_hover))
            .cursor_pointer()
            .text_size(t.text_sm)
            .text_color(if quiet { t.text_secondary } else { t.text })
            .child(spot)
            .children(self.icon.map(|i| Icon::new(i).size(t.icon_sm).color(t.text_secondary)))
            .child(div().flex_1().min_w_0().truncate().child(self.options.get(self.chosen).cloned().unwrap_or_default()))
            .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
            .on_click(move |_, _, cx| {
                toggle.update(cx, |s, cx| {
                    let open = !s.presence.is_open();
                    s.set(open, cx)
                })
            });
        let list = state.read(cx).presence.mounted().then(|| {
            let mut menu = Menu::new().width(at.get().size.width.max(px(180.)));
            for (i, o) in self.options.iter().enumerate() {
                let (state, chosen) = (state.clone(), self.on_select.clone());
                menu = menu.entry(MenuItem::new(o.clone()).id(ElementId::from(SharedString::from(format!("{}-{i}", self.id)))).checked(i == self.chosen).on_click(move |_, window, cx| {
                    state.update(cx, |s, cx| s.set(false, cx));
                    if let Some(f) = &chosen {
                        f(i, window, cx);
                    }
                }));
            }
            let b = at.get();
            let away = state.clone();
            floating_presence(point(b.origin.x, b.origin.y + b.size.height + px(4.)), menu, &state.read(cx).presence, move |_, cx| away.update(cx, |s, cx| s.set(false, cx)), cx)
        });
        div().flex_none().child(button).children(list.flatten())
    }
}
