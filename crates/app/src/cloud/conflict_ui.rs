//! The cards that ask, in the page: above the block two devices disagree about (deleted there and edited
//! here, or two values in one field), or in the page's header when it is about the page itself or a block that
//! has no row of its own (a card of a board). Settled, a card folds away. `conflicts.rs` has the data.

use folio_store::ConflictKind;
use folio_ui::motion::{Ease, anim, replay_id};
use folio_ui::prelude::*;
use folio_ui::surfaces::{Callout, CalloutTone};
use folio_ui::Tokens;
use gpui::prelude::*;
use gpui::{AnimationExt as _, AnyElement, App, Context, FontWeight, MouseButton, div, px};

use super::conflicts::{Answer, Conflicts, Shown, answer, of_page};
use folio_interop::conflicts::Choice;
use crate::page::PageView;

const MAX_W: f32 = 560.;
/// More than a card's height (its clip while it folds).
const TALL: f32 = 130.;

impl PageView {
    /// The list changed: the rows with cards are measured again.
    pub(crate) fn conflicts_changed(&mut self, cx: &mut Context<Self>) {
        self.list_state.remeasure();
        cx.notify();
    }

    /// `el` (the row of a block) under the cards about that block.
    pub(crate) fn conflict_row(&self, block: &str, el: AnyElement, pad: gpui::Pixels, tk: &Tokens, cx: &App) -> AnyElement {
        let mut mine = of_page(cx, self.page_id()).filter(|c| c.block_id.as_deref() == Some(block)).peekable();
        if mine.peek().is_none() {
            return el;
        }
        let mut col = div().w_full().flex().flex_col();
        let mut gone = false;
        for c in mine {
            gone |= c.kind == ConflictKind::Block && !c.leaving;
            col = col.child(div().px(pad).child(card(c, tk, cx)));
        }
        let el = if gone {
            // What was deleted elsewhere is there, but not quite.
            div()
                .relative()
                .child(div().opacity(0.55).child(el))
                .child(div().absolute().left(pad - px(10.)).top_0().bottom_0().w(px(2.)).bg(tk.warning_border))
                .into_any_element()
        } else {
            el
        };
        col.child(el).into_any_element()
    }

    /// The header, with the cards about the page and about blocks without a row on screen.
    pub(crate) fn conflict_header(&self, el: AnyElement, tk: &Tokens, cx: &App) -> AnyElement {
        let page = self.page_id();
        let rowless = |id: &str| !self.visible.iter().any(|&ix| self.doc.blocks[ix].id == id);
        let mut mine = of_page(cx, page).filter(|c| c.block_id.as_deref().is_none_or(rowless)).peekable();
        if mine.peek().is_none() {
            return el;
        }
        div().w_full().flex().flex_col().child(el).children(mine.map(|c| card(c, tk, cx))).into_any_element()
    }
}

fn card(c: &Shown, tk: &Tokens, cx: &App) -> AnyElement {
    let id = c.id;
    let g = cx.global::<Conflicts>();
    let mut acts = div().flex().flex_wrap().gap(tk.space_2);
    if c.kind == ConflictKind::Value {
        for (i, ch) in c.choices.iter().enumerate() {
            acts = acts.child(pick(id, i, ch, g.may_edit && !c.leaving, tk));
        }
    } else if g.may_edit {
        let button = |name: &'static str, label: String, a: Answer| Button::new((name, id as usize), label).sm().disabled(c.leaving).on_click(move |_, _, cx| answer(id, a.clone(), cx));
        acts = acts
            .child(button("conflict-keep", folio_i18n::tr!("cloud-conflict-keep"), Answer::Keep))
            .child(button("conflict-delete", folio_i18n::tr!("cloud-conflict-delete"), Answer::Delete).outline());
    }
    let body = Callout::new().tone(CalloutTone::Warning).child(div().text_size(tk.text_md).child(c.text.clone())).child(acts);
    let el = div()
        .id(("conflict", id as usize))
        .max_w(px(MAX_W))
        .pt(px(8.))
        .pb(px(10.))
        // The block being written in keeps the cursor (a button would take it), and it is not a press on the page.
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(body);
    let entering = !c.leaving && g.just_came(id, tk.motion_slow);
    if !c.leaving && !entering {
        return el.into_any_element();
    }
    let (open, still) = (!c.leaving, tk.reduce_motion);
    el.overflow_hidden()
        .with_animation(replay_id(format!("conflict-fold-{id}"), usize::from(open)), anim(tk, tk.motion_slow, if open { Ease::Out } else { Ease::In }), move |e, v| {
            let p = if open { v } else { 1. - v };
            let e = e.opacity(p);
            if (still && open) || p >= 1. { e } else { e.max_h(px(TALL * p)) }
        })
        .into_any_element()
}

/// «Aquí» over «23 dic».
fn pick(id: i64, ix: usize, ch: &Choice, live: bool, tk: &Tokens) -> AnyElement {
    let value = ch.value.clone();
    folio_ui::tap(("conflict-pick", id as usize * 16 + ix))
        .flex()
        .flex_col()
        .items_start()
        .max_w(px(260.))
        .px(tk.space_2_5)
        .py(tk.space_1_5)
        .rounded(tk.radius_md)
        .border_1()
        .border_color(tk.border_strong)
        .bg(tk.surface)
        .when(live, |d| {
            d.cursor_pointer().hover(|s| s.bg(tk.surface_hover)).on_click(move |_, _, cx| answer(id, Answer::Value(value.clone()), cx))
        })
        .child(div().text_size(tk.text_md).font_weight(FontWeight::MEDIUM).text_color(tk.text_strong).child(ch.who.clone()))
        .child(div().max_w_full().truncate().text_size(tk.text_sm).text_color(tk.text_muted).child(ch.label.clone()))
        .into_any_element()
}
