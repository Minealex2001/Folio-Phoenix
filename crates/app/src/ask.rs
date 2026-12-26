//! What cannot be undone is asked in its own row, never in a window that covers the app (owner, 2026-12-24;
//! `crates/ui/mockup/sin-ventanas/NOTAS.md`). What can be undone is just done, with «Deshacer» in the notice.

use crate::app::FolioApp;
use folio_ui::Tokens;
use folio_ui::motion::fade_in;
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div};

/// The question, in the place of the row it is about. `stacked`: the buttons below the text (a narrow column).
pub(crate) fn ask_row(id: impl Into<SharedString>, title: impl Into<SharedString>, detail: impl Into<SharedString>, no: Button, yes: Button, stacked: bool, t: &Tokens) -> AnyElement {
    let stacked = stacked || t.phone.is_some();
    let (title, detail) = (title.into(), detail.into());
    let text = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(t.space_0_5)
        .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
        .children((!detail.is_empty()).then(|| div().text_size(t.text_xs).text_color(t.text_muted).child(detail)));
    let buttons = div().flex().flex_none().gap(t.space_2).child(no).child(yes);
    let row = div().w_full().flex().gap(t.space_2_5).px(t.space_3).py(t.space_2_5).rounded(t.radius_md).bg(t.danger_soft);
    let row = if stacked { row.flex_col().child(text).child(buttons.justify_end()) } else { row.items_center().child(text.flex_1()).child(buttons) };
    fade_in(row, id.into(), t).into_any_element()
}

/// A flow of the whole app in the right column, between the tab strip and the status bar: the app behind can be
/// used. Not `over_app` (the first use, where there is nothing behind): in the middle, as before.
pub(crate) fn aside(d: Dialog, over_app: bool, t: &Tokens) -> Dialog {
    if over_app { d.side(t.tab_strip_height + t.space_2, t.status_bar_height + t.space_2) } else { d }
}

/// The flows drawn with [`aside`]: they share one place, so only one is there at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Flow {
    Meeting,
    Setup,
    Impex,
    Restore,
    Space,
    Template,
    Link,
}

const FLOWS: [Flow; 7] = [Flow::Meeting, Flow::Setup, Flow::Impex, Flow::Restore, Flow::Space, Flow::Template, Flow::Link];

impl FolioApp {
    fn flow_open(&self, f: Flow, cx: &gpui::App) -> bool {
        match f {
            Flow::Meeting => self.meet_sheet_open(),
            Flow::Setup => self.quill.hub.read(cx).setup_presence.is_open(),
            Flow::Impex => self.impex_open(cx),
            Flow::Restore => self.bk.restore_presence.is_open(),
            Flow::Space => self.cloud_space_open(),
            Flow::Template => self.tpl_open(),
            Flow::Link => self.link_panel_open(cx),
        }
    }

    /// Something is under way in it: it is not closed from outside.
    fn flow_busy(&self, f: Flow, cx: &gpui::App) -> bool {
        match f {
            Flow::Meeting | Flow::Space => false,
            Flow::Setup => self.quill.hub.read(cx).setup.working(),
            Flow::Impex => self.impex_running(cx),
            Flow::Restore => self.restore_running(),
            Flow::Template => self.tpl_busy(),
            Flow::Link => self.link_panel_busy(cx),
        }
    }

    fn flow_close(&mut self, f: Flow, cx: &mut Context<Self>) {
        match f {
            Flow::Meeting => self.meet_close_sheet(cx),
            Flow::Setup => self.quill.hub.update(cx, |h, cx| h.close_setup(cx)),
            Flow::Impex => self.impex_leave(cx),
            Flow::Restore => self.close_restore(cx),
            Flow::Space => self.cloud_space_close(cx),
            Flow::Template => self.tpl_close(cx),
            Flow::Link => self.link_panel_close(cx),
        }
    }

    /// `keep` opens: the others leave, except one that is at work.
    pub(crate) fn only_flow(&mut self, keep: Flow, cx: &mut Context<Self>) {
        for f in FLOWS {
            if f != keep && self.flow_open(f, cx) && !self.flow_busy(f, cx) {
                self.flow_close(f, cx);
            }
        }
    }

    /// Escape nobody else used: closes the flow in the column. What is at work goes on, with its own button to stop it.
    pub(crate) fn escape_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(f) = FLOWS.into_iter().find(|f| self.flow_open(*f, cx) && !self.flow_busy(*f, cx)) {
            self.flow_close(f, cx);
            return true;
        }
        // What the calendar asks, when the card that had the keyboard is gone.
        let cal = self.screens.calendar.clone().filter(|_| self.screens.main == crate::screens::MainView::Calendar);
        cal.is_some_and(|c| c.update(cx, |c, cx| c.escape(window, cx)))
    }
}
