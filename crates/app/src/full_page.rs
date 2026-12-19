//! "Ocupar toda la página": a board, canvas, drive or database block that, as in the old app,
//! is the whole page when the page opens. Stored in the block as `fullPage: true` (absent = off);
//! it uses the same full-screen view as the block's "Pantalla completa" button, so "Volver a la
//! página" still shows the page (until it is opened again).

use gpui::{Bounds, Context, Pixels, Window};
use serde_json::Value;

use crate::model::DocBlock;
use crate::page::PageView;

const KEY: &str = "fullPage";

/// The block can take the whole page.
pub fn can(b: &DocBlock) -> bool {
    crate::kanban_view::is_board(b) || crate::canvas_host::is_canvas(b) || crate::drive_glue::is_drive(b) || crate::database::is_database(b)
}

pub fn is_on(b: &DocBlock) -> bool {
    can(b) && b.extra.get(KEY).and_then(Value::as_bool) == Some(true)
}

impl PageView {
    /// The block menu's switch: store it and show the change at once.
    pub(crate) fn toggle_full_page(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if !can(&self.doc.blocks[ix]) {
            return;
        }
        let on = !is_on(&self.doc.blocks[ix]);
        let now = self.now_ms();
        self.doc.history.seal();
        if !self.doc.set_extra(ix, KEY, on.then_some(Value::Bool(true)), now) {
            self.locked_notice(cx);
            return;
        }
        self.doc.history.seal();
        self.rows_dirty = true;
        self.content_changed(cx);
        self.set_block_full(uid, on, window, cx);
    }

    /// Called every frame: right after the page opens, the first block marked "Ocupar toda la
    /// página" fills it, already in place (no growing out of the block).
    pub(crate) fn apply_full_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ext.full_page_pending {
            return;
        }
        let Some(uid) = self.doc.blocks.iter().find(|b| is_on(b)).map(|b| b.uid) else {
            self.ext.full_page_pending = false;
            return;
        };
        // The page area is measured by the full-screen layer once the block's view exists.
        let Some(page) = self.full_page_area(uid).filter(|p| p.size.width > Pixels::ZERO) else {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
            return;
        };
        self.ext.full_page_pending = false;
        cx.defer_in(window, move |this, window, cx| {
            this.set_block_full(uid, true, window, cx);
            // Open from the whole page (so it does not grow), then give back the block's place
            // once the opening is over, so "Volver a la página" still shrinks into it.
            let Some(place) = this.swap_full_from(uid, Bounds::new(gpui::Point::default(), page.size)) else { return };
            let wait = folio_ui::tokens(cx).motion_slow + std::time::Duration::from_millis(50);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, _| this.swap_full_from(uid, place));
            })
            .detach();
            cx.notify();
        });
    }

    /// Put `from` as where block `uid`'s full-screen view grows from; returns what it was.
    fn swap_full_from(&mut self, uid: u64, from: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let k = &mut self.ext.k;
        [&mut k.full, &mut k.drive.full, &mut k.cv.full, &mut self.ext.db.full]
            .into_iter()
            .find_map(|f| f.as_mut().filter(|(u, _)| *u == uid))
            .map(|(_, old)| std::mem::replace(old, from))
    }

    /// The page area as the block's full-screen layer measured it (`None` while it has no view).
    fn full_page_area(&self, uid: u64) -> Option<Bounds<Pixels>> {
        let k = &self.ext.k;
        if k.boards.contains_key(&uid) {
            Some(k.page_bounds.get())
        } else if k.drive.views.contains_key(&uid) {
            Some(k.drive.page_bounds.get())
        } else if k.cv.views.contains_key(&uid) {
            Some(k.cv.page_bounds.get())
        } else if self.ext.db.views.contains_key(&uid) {
            Some(self.ext.db.page_bounds.get())
        } else {
            None
        }
    }

    fn set_block_full(&mut self, uid: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let k = &self.ext.k;
        if k.boards.contains_key(&uid) {
            self.set_board_fullscreen(uid, on, window, cx);
        } else if k.drive.views.contains_key(&uid) {
            self.set_drive_fullscreen(uid, on, window, cx);
        } else if k.cv.views.contains_key(&uid) {
            self.set_canvas_fullscreen(uid, on, window, cx);
        } else if self.ext.db.views.contains_key(&uid) {
            self.set_db_fullscreen(uid, on, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wide_blocks_and_only_when_stored() {
        let mut blocks = crate::model::prepare_blocks(vec![
            serde_json::from_str(r#"{"id":"a","type":"kanban","text":"{}","fullPage":true}"#).unwrap(),
            serde_json::from_str(r#"{"id":"b","type":"paragraph","text":"x","fullPage":true}"#).unwrap(),
            serde_json::from_str(r#"{"id":"c","type":"canvas","text":"{}"}"#).unwrap(),
        ]);
        assert!(is_on(&blocks[0]));
        assert!(!is_on(&blocks[1]) && !can(&blocks[1]));
        assert!(can(&blocks[2]) && !is_on(&blocks[2]));
        blocks[0].extra.remove(KEY);
        assert!(!is_on(&blocks[0]));
    }
}
