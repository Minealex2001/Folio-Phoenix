//! Code blocks on the page: the editor mode, the language picker, the wrap
//! toggle and the copy button (the block itself is drawn by `blocks::code_body`).

use std::time::Duration;

use gpui::{ClipboardItem, Context, Window};
use serde_json::Value;

use crate::model::Kind;
use crate::page::PageView;

impl PageView {
    /// Ctrl+D: copy the block being edited, with the blocks nested under it, right after it
    /// (the caret moves to the copy). One undo step.
    ///
    /// The old app also duplicates a multi-block selection; this editor has no block
    /// selection yet, so only the edited block is copied. `Doc::duplicate_blocks` already
    /// takes any set of blocks, so a selection only has to pass its indices here.
    pub(crate) fn duplicate_current_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix().filter(|_| !self.editing_title) else { return };
        // While a table cell is edited the whole table is copied, not the cell text.
        let sel = if self.ext.editing_cell.is_some() { 0..0 } else { self.editor_state(cx).map(|(_, s)| s).unwrap_or(0..0) };
        self.duplicate_block_at(ix, sel, window, cx);
    }

    /// Copy block `ix` (see `duplicate_current_block`); the caret lands in the copy at `sel`.
    pub(crate) fn duplicate_block_at(&mut self, ix: usize, sel: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.doc.blocks.len() {
            return;
        }
        let before = self.doc.blocks.len();
        let mut copies = 0..0;
        let ok = self.structural(window, cx, |doc, now| {
            let (edited, range) = doc.duplicate_blocks(&[ix], sel, now)?;
            copies = range;
            Some(edited)
        });
        if !ok {
            return;
        }
        debug_assert_eq!(self.doc.blocks.len(), before + copies.len());
        // A copied picture is one more user of its attachment.
        if let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) {
            for b in &self.doc.blocks[copies] {
                if matches!(b.kind, Kind::Image)
                    && let crate::image::Source::Attachment(hash) = crate::image::resolve(&b.source, &b.extra).source
                {
                    crate::attach::record_ref(&writer, hash, page.clone(), b.id.clone());
                }
            }
        }
    }

    /// How the text editor must behave while it holds block `ix`: `Some((language, wrap,
    /// horizontal scroll))` for a code block, `None` for anything else.
    pub(crate) fn code_mode_of(&self, ix: usize) -> Option<(String, bool, Option<gpui::ScrollHandle>)> {
        let b = self.doc.blocks.get(ix)?;
        if let Some(mode) = crate::formula_view::code_mode(&b.kind) {
            return Some(mode);
        }
        matches!(b.kind, Kind::Code { .. })
            .then(|| (b.code_language().to_string(), b.code_wrap(), Some(self.table_scroll_handle(b.uid))))
    }

    /// Re-point the editor's code mode at block `uid` after its language or wrapping changed.
    fn restyle_code_editor(&mut self, uid: u64, cx: &mut Context<Self>) {
        if self.editing != Some(uid) {
            return;
        }
        let Some(ix) = self.doc.index_of(uid) else { return };
        let mode = self.code_mode_of(ix);
        if let Some((editor, _)) = &self.editor {
            editor.update(cx, |e, cx| {
                e.set_code(mode);
                e.restyle(cx);
            });
        }
    }

    /// The language picker chose `id` for code block `uid` (one undo step).
    pub(crate) fn set_code_language(&mut self, uid: u64, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let now = self.now_ms();
        self.doc.history.seal();
        if self.doc.set_code_language(ix, id, now) {
            self.doc.history.seal();
            self.content_changed(cx);
        }
        // The menu took the focus: give it back to the code.
        let end = self.doc.blocks[ix].source.len();
        self.start_editing(uid, end..end, false, false, window, cx);
        self.restyle_code_editor(uid, cx);
    }

    /// Toggle soft wrapping of code block `uid` (stored as `codeWrap`; absent = off, like the old app).
    pub(crate) fn toggle_code_wrap(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let on = !self.doc.blocks[ix].code_wrap();
        let now = self.now_ms();
        self.doc.history.seal();
        if self.doc.set_extra(ix, "codeWrap", on.then_some(Value::Bool(true)), now) {
            self.doc.history.seal();
            self.rows_dirty = true;
            self.remeasure_block(ix);
            self.content_changed(cx);
        }
        if self.editing == Some(uid) {
            self.restyle_code_editor(uid, cx);
        }
        let _ = window;
    }

    /// Copy the whole code block to the clipboard and show the tick for a moment.
    pub(crate) fn copy_code(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        // While the block is edited the editor holds the newest text (it is the same as the model's).
        cx.write_to_clipboard(ClipboardItem::new_string(crate::code::copy_text(&self.doc.blocks[ix].source).to_string()));
        self.ext.copied = Some(uid);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            this.update(cx, |p, cx| {
                if p.ext.copied == Some(uid) {
                    p.ext.copied = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
