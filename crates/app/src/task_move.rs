//! «Mover a otra página» of a task: from the block's menu, from its sheet on a board and from Tareas. The task goes
//! to the end of the other page with what hangs from it, and the notice offers to open that page or to bring it back.

use folio_core::Block;
use folio_store::Store;
use folio_ui::overlays::ToastTone;
use gpui::prelude::*;
use gpui::{Context, SharedString};
use web_time::Duration;

use crate::app::FolioApp;
use crate::move_dialog::{Candidate, MoveDialog, MoveEvent};
use crate::toasts::ToastFn;

/// Move block `id` of page `from`, and the deeper blocks under it, to the end of `to`. Returns the id it has there
/// (ids are of one page), or `None` when it is gone. What is in the other page is written before anything is removed:
/// a failure half way leaves the task twice, never nowhere.
fn move_blocks(s: &mut Store, from: &str, id: &str, to: &str) -> anyhow::Result<Option<String>> {
    let blocks = s.load_blocks(from)?;
    let Some(ix) = blocks.iter().position(|b| b.id == id) else { return Ok(None) };
    let depth = blocks[ix].depth;
    let end = blocks[ix + 1..].iter().position(|b| b.depth <= depth).map_or(blocks.len(), |n| ix + 1 + n);
    let mut first = None;
    for b in &blocks[ix..end] {
        let nb = Block { id: crate::ids::new_block_id(to), depth: b.depth - depth, ..b.clone() };
        s.insert_block(to, None, None, &nb)?;
        first.get_or_insert(nb.id);
    }
    // From the last: a block never loses the one it hangs from first.
    for b in blocks[ix..end].iter().rev() {
        s.delete_block(from, &b.id)?;
    }
    Ok(first)
}

impl FolioApp {
    /// Ask where the task goes.
    pub(crate) fn open_move_task(&mut self, page: String, block: String, title: String, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) || self.writer.is_none() {
            return;
        }
        // Sections and folders only hold pages.
        let all: Vec<Candidate> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.section && !r.folder)
            .map(|(ix, r)| Candidate {
                id: Some(r.id.clone()),
                title: r.title.clone(),
                emoji: r.emoji.clone(),
                folder: false,
                section: false,
                depth: r.depth,
                path: crate::tree::ancestors(&self.depths, ix).into_iter().map(|a| self.rows[a].display_title().to_string()).collect::<Vec<_>>().join(" › ").into(),
                current: r.id == page,
            })
            .collect();
        let title: SharedString = if title.trim().is_empty() { folio_i18n::tr!("common-untitled").into() } else { title.trim().to_string().into() };
        let view = cx.new(|cx| MoveDialog::new(title, all, cx).subtitle(folio_i18n::tr!("views-tasks-move-sub")));
        let sub = cx.subscribe(&view, move |this, _, ev: &MoveEvent, cx| match ev {
            MoveEvent::Pick(Some(to)) if *to != page => this.move_task(page.clone(), block.clone(), to.clone(), true, cx),
            MoveEvent::Pick(_) => {}
            MoveEvent::Closed => {
                this.tree_ui.move_dlg = None;
                cx.notify();
            }
        });
        self.tree_ui.move_dlg = Some((view, sub));
        cx.notify();
    }

    /// Move it, bring the open page and the screens up to date, and say so (`say`: not when it is being undone).
    fn move_task(&mut self, from: String, block: String, to: String, say: bool, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let (f, t) = (from.clone(), to.clone());
        let rx = writer.run_job("move-task", move |s| move_blocks(s, &f, &block, &t));
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| {
                this.page.update(cx, |p, cx| p.live_refresh(cx));
                this.refresh_screens(Duration::from_millis(60), cx);
                match r {
                    Ok(Ok(Some(id))) if say => {
                        let name = this.rows.iter().find(|r| r.id == to).map(|r| r.display_title().to_string()).unwrap_or_default();
                        let undo: ToastFn = std::rc::Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| this.move_task(to.clone(), id.clone(), from.clone(), false, cx));
                        this.toast(folio_i18n::tr!("views-tasks-moved", page = name.as_str()), ToastTone::Neutral, Some((folio_i18n::tr_static!("common-undo"), undo)), cx);
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => this.toast_error(folio_i18n::tr!("views-tasks-move-failed", error = e), cx),
                    Err(e) => this.toast_error(folio_i18n::tr!("views-tasks-move-failed", error = e.to_string()), cx),
                }
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_moves_with_what_hangs_from_it_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(&dir.path().join("n.db"), Default::default()).unwrap();
        let (a, b) = (s.create_page(None, "A").unwrap().id, s.create_page(None, "B").unwrap().id);
        let put = |s: &mut Store, text: &str, depth: u32| {
            let b = Block { id: crate::ids::new_block_id(&a), kind: "task".into(), text: text.into(), depth, checked: None, extra: Default::default() };
            s.insert_block(&a, None, None, &b).unwrap();
            b.id
        };
        let first = put(&mut s, "uno", 1);
        put(&mut s, "dentro", 2);
        put(&mut s, "otra", 1);
        let texts = |s: &Store, p: &str| s.load_blocks(p).unwrap().into_iter().filter(|b| !b.text.is_empty()).map(|b| (b.text, b.depth)).collect::<Vec<_>>();
        let there = move_blocks(&mut s, &a, &first, &b).unwrap().unwrap();
        assert_eq!(texts(&s, &a), [("otra".to_string(), 1)]);
        assert_eq!(texts(&s, &b), [("uno".to_string(), 0), ("dentro".to_string(), 1)]);
        assert_eq!(move_blocks(&mut s, &a, &first, &b).unwrap(), None, "it is not there any more");
        move_blocks(&mut s, &b, &there, &a).unwrap().unwrap();
        assert_eq!((texts(&s, &a).len(), texts(&s, &b).len()), (3, 0));
    }
}
