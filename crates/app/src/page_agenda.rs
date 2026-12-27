//! The agenda of a meeting's page: the list under «Orden del día» (what `cal_meet::note_blocks` writes).

use gpui::Context;

use crate::model::Kind;
use crate::page::PageView;

impl PageView {
    /// (block, text, done) of each point.
    pub(crate) fn agenda(&self) -> Vec<(String, String, bool)> {
        let blocks = &self.doc.blocks;
        let Some(at) = blocks.iter().position(|b| matches!(b.kind, Kind::H1 | Kind::H2 | Kind::H3) && folio_core::meeting::is_agenda(&b.source)) else { return Vec::new() };
        blocks[at + 1..]
            .iter()
            .skip_while(|b| matches!(b.kind, Kind::Paragraph) && b.source.trim().is_empty())
            .take_while(|b| matches!(b.kind, Kind::Bullet | Kind::Numbered(_) | Kind::Todo))
            .filter(|b| !b.source.trim().is_empty())
            .map(|b| (b.id.clone(), crate::tasks::plain_text(&b.source), matches!(b.kind, Kind::Todo) && b.checked))
            .collect()
    }

    /// Tick a point (or not): one that is a bullet becomes a box, as the page shows it.
    pub(crate) fn tick_agenda(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.blocks.iter().position(|b| b.id == id) else { return };
        if !matches!(self.doc.blocks[ix].kind, Kind::Todo) {
            let (now, text) = (self.now_ms(), self.doc.blocks[ix].source.clone());
            if self.hdr.locked || self.doc.convert_to(ix, Kind::Todo, text, now).is_none() {
                return;
            }
        }
        let uid = self.doc.blocks[ix].uid;
        self.remeasure_uid(uid);
        self.toggle_todo(uid, cx);
    }
}
