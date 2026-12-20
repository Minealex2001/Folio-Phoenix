//! The floating format bar: once some text of a block is selected (and the mouse let go), a small bar
//! pops up just above it with Quill and the inline formats, as in the approved mockup
//! (`crates/ui/mockup/quill/editor.html`, frame 1). The fixed toolbar at the top stays as it was.
//! Over a selection of whole blocks it shows only Quill (on all of them).

use folio_i18n::tr;
use folio_ui::motion::{pop_in, replay_id};
use folio_ui::navigation::{ToolbarButton, ToolbarSeparator};
use folio_ui::{Icon, IconName, tokens};
use gpui::{Anchor, AnyElement, Context, Edges, anchored, deferred, div, point, prelude::*, px};

use crate::page::{Format, PageView};

impl PageView {
    /// Over a selection of whole blocks (once the drag is let go): only Quill, as the formats are of text.
    fn render_blocks_float(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.sel.drag.is_some() || self.quill.busy() || self.ext.menu.is_some() || !crate::quill::inline_view::status(cx).on() {
            return None;
        }
        let blocks = self.quill_sel_blocks()?;
        let first = *blocks.first()?;
        let top = self.list_state.bounds_for_item(self.row_for_block(first)?)?;
        let t = tokens(cx).clone();
        let n = blocks.len();
        let button = folio_ui::tap("bf-quill")
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .h(px(28.))
            .px(t.space_2)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(t.accent_text)
            .cursor_pointer()
            .hover(|d| d.bg(t.surface_hover))
            .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-blocks-ask-quill", shortcut = crate::wording::shortcut("Mod+J"))))
            .child(Icon::new(IconName::Quill).size(t.icon_md).color(t.accent_text))
            .child(if n == 1 { "Quill".to_string() } else { tr!("editor-blocks-quill-blocks", n = n as i64) })
            .on_click(cx.listener(|this, _, window, cx| this.quill_invoke(window, cx)));
        let bar = div()
            .flex()
            .items_center()
            .p(t.space_1)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .rounded(t.radius_md)
            .shadow(t.shadow_raised())
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(button);
        let key = self.doc.blocks[first].uid as usize ^ (n << 24);
        let body = pop_in(bar, replay_id("blocks-float", key), &t);
        let at = point(top.left() + px(48.), top.top() - px(4.));
        Some(
            deferred(anchored().position(at).anchor(Anchor::BottomLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body))
                .with_priority(1)
                .into_any_element(),
        )
    }

    pub(crate) fn render_format_float(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !crate::prefs::FormatBar::current(cx).floating() {
            return None;
        }
        if self.selecting() {
            return self.render_blocks_float(cx);
        }
        // Only on text blocks, never on the title, and not while a menu or Quill's own UI is up.
        if !self.editing_block().is_some_and(|(_, k)| k.is_text()) || self.quill.busy() || self.ext.slash.is_some() || self.ext.menu_presence.is_open() {
            return None;
        }
        let editor = self.editor.as_ref()?.0.read(cx);
        let sel = editor.selection_bounds()?;
        let t = tokens(cx).clone();
        let fmt = |what: Format| cx.listener(move |this: &mut Self, _, window, cx| this.format(what, window, cx));
        let quill = crate::quill::inline_view::status(cx).on().then(|| {
            folio_ui::tap("ff-quill")
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .h(px(28.))
                .px(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(t.accent_text)
                .cursor_pointer()
                .hover(|d| d.bg(t.surface_hover))
                .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-blocks-ask-quill", shortcut = crate::wording::shortcut("Mod+J"))))
                .child(Icon::new(IconName::Quill).size(t.icon_md).color(t.accent_text))
                .child("Quill")
                .on_click(cx.listener(|this, _, window, cx| this.quill_invoke(window, cx)))
        });
        let has_quill = quill.is_some();
        let bar = div()
            .flex()
            .items_center()
            .gap(t.space_0_5)
            .p(t.space_1)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .rounded(t.radius_md)
            .shadow(t.shadow_raised())
            // clicks and the wheel stop here, not on the blocks underneath
            .occlude()
            // pressing the bar must not take the focus (and the selection) away from the block
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .children(quill)
            .when(has_quill, |d| d.child(ToolbarSeparator))
            .child(ToolbarButton::new("ff-bold", IconName::Bold).tooltip(tr!("editor-blocks-bold")).on_click(fmt(Format::Bold)))
            .child(ToolbarButton::new("ff-italic", IconName::Italic).tooltip(tr!("editor-blocks-italic")).on_click(fmt(Format::Italic)))
            .child(ToolbarButton::new("ff-code", IconName::Code).tooltip(tr!("editor-blocks-inline-code")).on_click(fmt(Format::Code)))
            .child(crate::kinds::highlight_button(
                "ff-mark",
                false,
                fmt(Format::Highlight(None)),
                cx.listener(|this, ev: &gpui::ClickEvent, _, cx| this.open_highlight_menu(ev.position(), cx)),
                cx,
            ))
            .child(ToolbarButton::new("ff-link", IconName::Link).tooltip(tr!("editor-blocks-link")).on_click(fmt(Format::Link)))
            .child(ToolbarButton::new("ff-math", IconName::Sigma).tooltip(tr!("editor-blocks-inline-equation")).on_click(fmt(Format::Math)))
            .child(ToolbarSeparator)
            .child(ToolbarButton::new("ff-kind", IconName::Type).tooltip(tr!("editor-blocks-convert-to")).on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                if let Some((uid, _)) = this.editing_block() {
                    this.open_block_menu(uid, crate::page_ext::MenuKind::Convert, ev.position(), cx);
                }
            })));
        // replays its small jump each time a new selection is made (not on every repaint)
        let key = (f32::from(sel.origin.x) as i64) ^ ((f32::from(sel.origin.y) as i64) << 20);
        let body = pop_in(bar, replay_id("format-float", key as usize), &t);
        let at = point(sel.left(), sel.top() - px(6.));
        Some(
            deferred(anchored().position(at).anchor(Anchor::BottomLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
