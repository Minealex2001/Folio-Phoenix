//! The `pageEmbed` blocks of a page: one [`PageEmbedView`] per block, kept in step with the
//! document (its JSON, the notebook's pages, the page lock), and what the views ask for: the
//! block's JSON written back as one undo step, opening, removing, converting to text.

use std::collections::HashMap;

use gpui::{AppContext, Context, Entity, Subscription, Window};

use crate::model::Kind;
use crate::page::{PageEvent, PageView};
use crate::page_embed::{EmbedEvent, EmbedOptions, PageEmbedView};
use crate::page_embed_data::KIND;

/// The views of one page's embeds (a field of `KindsState`).
#[derive(Default)]
pub struct EmbedState {
    pub views: HashMap<u64, (Entity<PageEmbedView>, Subscription)>,
}

pub fn is_embed(k: &Kind) -> bool {
    matches!(k, Kind::Other(n) if &**n == KIND)
}

impl PageView {
    /// Create, update and drop the embed views so they match the page.
    pub(crate) fn refresh_embeds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let blocks: Vec<(u64, String)> = self.doc.blocks.iter().filter(|b| is_embed(&b.kind)).map(|b| (b.uid, b.source.clone())).collect();
        self.ext.k.embeds.views.retain(|u, _| blocks.iter().any(|b| b.0 == *u));
        let (dir, locked) = (self.ext.dir.clone(), self.hdr.locked);
        for (uid, text) in blocks {
            match self.ext.k.embeds.views.get(&uid).map(|(v, _)| v.clone()) {
                Some(v) => v.update(cx, |v, cx| {
                    v.set_spec(&text, window, cx);
                    v.set_dir(dir.clone(), window, cx);
                    v.set_host_locked(locked, cx);
                }),
                None => {
                    let up: Vec<String> = self.page_id.iter().cloned().collect();
                    let w = self.writer.clone();
                    let v = cx.new(|cx| {
                        let mut v = PageEmbedView::new(&text, EmbedOptions { block_menu: true, clip: true }, up, w, window, cx);
                        v.set_dir(dir.clone(), window, cx);
                        v.set_host_locked(locked, cx);
                        v
                    });
                    let sub = cx.subscribe_in(&v, window, move |this, _, ev: &EmbedEvent, window, cx| this.on_embed_event(uid, ev, window, cx));
                    self.ext.k.embeds.views.insert(uid, (v, sub));
                }
            }
        }
    }

    /// Each frame: an embed still editing although its editor lost focus stops.
    pub(crate) fn sync_embed_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing: Vec<_> = self.ext.k.embeds.views.values().filter(|(v, _)| v.read(cx).is_editing()).map(|(v, _)| v.clone()).collect();
        for v in editing {
            v.update(cx, |v, cx| v.sync_focus(window, cx));
        }
    }

    /// The notebook's pages changed (a rename, the trash): the embeds show the new titles.
    pub(crate) fn embeds_dir_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.ext.dir.clone();
        for (v, _) in self.ext.k.embeds.views.values().map(|(v, s)| (v.clone(), s)).collect::<Vec<_>>() {
            v.update(cx, |v, cx| v.set_dir(dir.clone(), window, cx));
        }
    }

    /// A new embed made from `/`: the caret goes to its page search.
    pub(crate) fn embed_focus_picker(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_embeds(window, cx);
        if let Some((v, _)) = self.ext.k.embeds.views.get(&uid) {
            let v = v.clone();
            self.end_editing(Some(window), cx);
            v.update(cx, |v, cx| v.focus_picker(window, cx));
        }
    }

    /// «Pegar como › Página incrustada»: this empty block becomes an embed of `page_id`.
    pub(crate) fn link_to_embed(&mut self, page_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        self.close_slash(cx);
        let spec = crate::page_embed_data::EmbedSpec::for_page(&page_id, &crate::page_embed_data::Part::Whole).encode();
        self.structural(window, cx, move |doc, now| {
            let j = crate::kinds::replace_with(doc, ix, KIND, spec.clone(), &|_| {}, now)?;
            Some(crate::kinds::trailing_paragraph(doc, j, now))
        });
    }

    fn on_embed_event(&mut self, uid: u64, ev: &EmbedEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            EmbedEvent::Spec(text) => {
                if self.hdr.locked {
                    self.locked_notice(cx);
                    return;
                }
                let Some(ix) = self.doc.index_of(uid) else { return };
                let now = self.now_ms();
                self.doc.history.seal();
                if self.doc.edit_text(ix, text, 0..0, 0..0, false, now) {
                    self.doc.history.seal();
                    self.doc.blocks[ix].refresh();
                    self.remeasure_block(ix);
                    self.rows_dirty = true;
                    self.content_changed(cx);
                }
            }
            EmbedEvent::Open { page_id, new_tab } => {
                let page_id = page_id.clone();
                cx.emit(if *new_tab { PageEvent::OpenPageInNewTab { page_id } } else { PageEvent::OpenPage { page_id } });
            }
            EmbedEvent::Remove => {
                self.structural(window, cx, move |doc, now| doc.delete_subtree(doc.index_of(uid)?, now));
                cx.emit(PageEvent::Notice { message: "Bloque quitado. La página sigue en su sitio.".into(), error: false, open: None });
            }
            EmbedEvent::ConvertToText(blocks) => {
                let blocks = blocks.clone();
                self.structural(window, cx, move |doc, now| {
                    let ix = doc.index_of(uid)?;
                    let depth = doc.blocks[ix].depth;
                    doc.insert_copies(ix, 1, &blocks, depth, now).map(|(e, _)| e)
                });
            }
            EmbedEvent::PagesChanged => cx.emit(PageEvent::PageCreated),
            EmbedEvent::Notice(message) => cx.emit(PageEvent::Notice { message: message.clone(), error: false, open: None }),
            EmbedEvent::Resized => self.remeasure_uid(uid),
            EmbedEvent::Focused => {
                if self.editing.is_some() || self.editing_title {
                    self.end_editing(None, cx);
                }
                self.sel_forget();
                cx.notify();
            }
            EmbedEvent::Done => {
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
        }
    }
}

/// How the page history shows an embed (no titles there: the part, or the missing name).
pub fn history_label(source: &str) -> String {
    use crate::page_embed_data::{EmbedSpec, Part};
    let s = EmbedSpec::parse(source);
    match (s.page_id(), s.missing(), s.part()) {
        (None, Some(name), _) => format!("Página incrustada · «{name}» no existe"),
        (None, None, _) => "Página incrustada · sin página".into(),
        (Some(_), _, Part::Heading(h)) => format!("Página incrustada › {h}"),
        (Some(_), _, Part::Block(_)) => "Página incrustada › un bloque".into(),
        (Some(_), _, Part::Whole) => "Página incrustada".into(),
    }
}
