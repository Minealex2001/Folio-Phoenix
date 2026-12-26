//! The floating format bar: once some text of a block is selected (and the mouse let go), a small bar
//! pops up just above it with Quill and the inline formats, as in the approved mockup
//! (`crates/ui/mockup/quill/editor.html`, frame 1). The fixed toolbar at the top stays as it was.
//! Over a selection of whole blocks it shows only Quill (on all of them).

use folio_i18n::tr;
use folio_ui::motion::{pop_in, replay_id};
use folio_ui::navigation::{ToolbarButton, ToolbarSeparator};
use folio_ui::{Icon, IconName, tokens};
use gpui::{Anchor, AnyElement, ClickEvent, Context, Edges, Pixels, Point, Window, anchored, deferred, div, point, prelude::*, px};

use crate::page::{Format, PageView};

type BlockTool = (&'static str, IconName, fn() -> &'static str, fn(&mut PageView, &ClickEvent, &mut Window, &mut Context<PageView>));

/// What a finger can do with the blocks selected (with a keyboard there are keys, and the menu of the grip).
pub(crate) const BLOCK_TOOLS: [BlockTool; 7] = [
    ("bt-copy", IconName::Copy, || folio_i18n::tr_static!("common-copy"), |p, _, _, cx| {
        p.copy_selection(cx);
    }),
    ("bt-cut", IconName::Scissors, || folio_i18n::tr_static!("common-cut"), |p, _, window, cx| {
        if p.copy_selection(cx) {
            p.delete_selection(window, cx);
        }
    }),
    ("bt-duplicate", IconName::Layers, || folio_i18n::tr_static!("common-duplicate"), |p, _, window, cx| p.duplicate_selection(window, cx)),
    ("bt-out", IconName::IndentDecrease, || folio_i18n::tr_static!("shell-phone-outdent"), |p, _, window, cx| p.indent_selection(-1, window, cx)),
    ("bt-in", IconName::IndentIncrease, || folio_i18n::tr_static!("shell-phone-indent"), |p, _, window, cx| p.indent_selection(1, window, cx)),
    ("bt-delete", IconName::Trash2, || folio_i18n::tr_static!("common-delete"), |p, _, window, cx| p.delete_selection(window, cx)),
    ("bt-more", IconName::Ellipsis, || folio_i18n::tr_static!("shell-chrome-more-options"), |p, ev, _, cx| {
        if let Some(uid) = p.first_selected() {
            p.open_block_menu(uid, crate::page_ext::MenuKind::Block, ev.position(), cx);
        }
    }),
];

impl PageView {
    /// A finger went sideways over the block at `at`: it is selected, or no longer. `false`: there is none
    /// there, or what is there goes sideways itself.
    pub(crate) fn swiped(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.list_state.viewport_bounds().contains(&at) || self.ext.menu_presence.is_open() {
            return false;
        }
        let first = self.list_state.logical_scroll_top().item_ix;
        let row = (first..self.visible.len() + 2).map_while(|r| self.list_state.bounds_for_item(r).map(|b| (r, b))).find(|(_, b)| b.contains(&at));
        let Some(ix) = row.and_then(|(r, _)| r.checked_sub(1)).and_then(|r| self.visible.get(r).copied()) else { return false };
        let kind = &self.doc.blocks[ix].kind;
        if !(kind.is_text() || matches!(kind, crate::model::Kind::Divider | crate::model::Kind::Image)) {
            return false;
        }
        // The one being edited is not part of what is chosen.
        if self.selecting() { self.toggle_block(ix, window, cx) } else { self.select_block(ix, window, cx) }
        true
    }

    fn first_selected(&self) -> Option<u64> {
        self.sel.ranges.first().and_then(|r| self.doc.blocks.get(r.start)).map(|b| b.uid)
    }

    /// Over a selection of whole blocks (once the drag is let go): only Quill, as the formats are of text.
    fn render_blocks_float(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // (a phone has them in its bar)
        let tools = folio_ui::touch::active() && tokens(cx).phone.is_none();
        let ask = crate::quill::inline_view::status(cx).on();
        if self.sel.drag.is_some() || self.quill.busy() || self.ext.menu_presence.is_open() || !(ask || tools) {
            return None;
        }
        let asked = self.quill_sel_blocks().filter(|_| ask);
        let first = match &asked {
            Some(b) => *b.first()?,
            None if tools => self.sel.ranges.first()?.start,
            None => return None,
        };
        let top = self.list_state.bounds_for_item(self.row_for_block(first)?)?;
        let t = tokens(cx).clone();
        let n = asked.as_ref().map_or(0, Vec::len);
        let button = asked.map(|_| folio_ui::tap("bf-quill")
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
            .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-blocks-ask-quill", shortcut = crate::keymap::text("quill"))))
            .child(Icon::new(IconName::Quill).size(t.icon_md).color(t.accent_text))
            .child(if n == 1 { "Quill".to_string() } else { tr!("editor-blocks-quill-blocks", n = n as i64) })
            .on_click(cx.listener(|this, _, window, cx| this.quill_invoke(window, cx))));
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
            .children(button)
            .children(tools.then(|| BLOCK_TOOLS.map(|(id, icon, tip, run)| ToolbarButton::new(id, icon).tooltip(tip()).on_click(cx.listener(move |this, ev, window, cx| run(this, ev, window, cx))))).into_iter().flatten());
        let key = self.doc.blocks[first].uid as usize ^ (n << 24);
        let body = pop_in(bar, replay_id("blocks-float", key), &t);
        let at = point(top.left() + px(48.), top.top() - px(4.));
        Some(
            deferred(anchored().position(at).anchor(Anchor::BottomLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body))
                .with_priority(1)
                .into_any_element(),
        )
    }

    /// The words selected become a link to a page: an `@` before them opens the menu, already looking for them.
    fn mention_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else { return };
        // The menu only opens after a space or at the start.
        let gap = text[..sel.start].chars().next_back().is_some_and(|c| !c.is_whitespace());
        let at = if gap { " @" } else { "@" };
        let new = format!("{}{at}{}", &text[..sel.start], &text[sel.start..]);
        let (uid, pos) = (self.doc.blocks[ix].uid, sel.end + at.len());
        self.structural(window, cx, move |doc, now| {
            doc.edit_text(ix, &new, sel, pos..pos, false, now);
            Some(crate::doc::Edited { caret: crate::history::Caret { uid, sel: pos..pos } })
        });
        self.refresh_slash(cx);
    }

    /// Today's date after the words selected.
    fn date_after_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else { return };
        let secs = (crate::clock::Clock::now().now_ms / 1000).max(0);
        let date = format!(" {}", crate::slash::date_text(secs));
        let new = format!("{}{date}{}", &text[..sel.end], &text[sel.end..]);
        let (uid, pos) = (self.doc.blocks[ix].uid, sel.end + date.len());
        self.structural(window, cx, move |doc, now| {
            doc.edit_text(ix, &new, sel, pos..pos, false, now);
            Some(crate::doc::Edited { caret: crate::history::Caret { uid, sel: pos..pos } })
        });
    }

    fn comment_selection(&mut self, cx: &mut Context<Self>) {
        let (Some((block, ..)), Some((text, sel))) = (self.caret(cx), self.editor_state(cx)) else { return };
        let quote = crate::remarks::shown(&text, sel);
        cx.emit(crate::page::PageEvent::Comment { block, quote });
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
        let comment = self.commentable.then(|| {
            folio_ui::tap("ff-comment")
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .h(px(28.))
                .px(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(t.text)
                .cursor_pointer()
                .hover(|d| d.bg(t.surface_hover))
                .child(Icon::new(IconName::MessageSquare).size(t.icon_md))
                .child(tr!("cloud-talk-comment"))
                .on_click(cx.listener(|this, _, _, cx| this.comment_selection(cx)))
        });
        // Who may only read can say something of it.
        if editor.is_read_only() {
            let bar = div()
                .flex()
                .p(t.space_1)
                .bg(t.surface_raised)
                .border_1()
                .border_color(t.border)
                .rounded(t.radius_md)
                .shadow(t.shadow_raised())
                .occlude()
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .child(comment?);
            let key = (f32::from(sel.origin.x) as i64) ^ ((f32::from(sel.origin.y) as i64) << 20);
            let body = pop_in(bar, replay_id("comment-float", key as usize), &t);
            return Some(
                deferred(anchored().position(point(sel.left(), sel.top() - px(6.))).anchor(Anchor::BottomLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body))
                    .with_priority(1)
                    .into_any_element(),
            );
        }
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
                .tooltip(folio_ui::primitives::Tooltip::text(tr!("editor-blocks-ask-quill", shortcut = crate::keymap::text("quill"))))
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
            .children(comment)
            .when(has_quill || self.commentable, |d| d.child(ToolbarSeparator))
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
            .child(ToolbarButton::new("ff-mention", IconName::FileText).tooltip(tr!("editor-blocks-link-page")).on_click(cx.listener(|this, _, window, cx| this.mention_selection(window, cx))))
            .child(ToolbarButton::new("ff-date", IconName::Calendar).tooltip(tr!("editor-blocks-insert-date")).on_click(cx.listener(|this, _, window, cx| this.date_after_selection(window, cx))))
            .child(ToolbarSeparator)
            .child(ToolbarButton::new("ff-look", IconName::Droplet).tooltip(tr!("editor-blocks-menu-appearance")).on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                if let Some((uid, _)) = this.editing_block() {
                    this.open_appearance_menu(uid, ev.position(), cx);
                }
            })))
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
