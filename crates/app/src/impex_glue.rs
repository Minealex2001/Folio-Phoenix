//! Opening the import/export dialog from the app (menus, onboarding) and what happens after an
//! import (reload the tree, open the first imported page).

use gpui::{AppContext, Context, Entity, Subscription};

use crate::app::{Dest, FolioApp, OpenAfter};
use crate::impex_ui::{ImpexEvent, ImpexView, Job};

/// The dialog (kept after closing, so the last summary can be shown again).
#[derive(Default)]
pub(crate) struct Impex {
    view: Option<(Entity<ImpexView>, Subscription)>,
}

impl FolioApp {
    fn start_impex(&mut self, job: Job, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.impex.view
            && v.read(cx).is_running()
        {
            v.update(cx, |v, cx| v.reopen(cx));
            return;
        }
        self.only_flow(crate::ask::Flow::Impex, cx);
        let db = self.db.clone().unwrap_or_default();
        if db.as_os_str().is_empty() && !matches!(job, Job::ImportNew { .. }) {
            return;
        }
        // Imports may make a new notebook («Folio anterior»): it goes to this data folder.
        let data = (!matches!(job, Job::Export { .. })).then(|| self.data_dir_for_menu()).flatten();
        let view = cx.new(|cx| ImpexView::new(job, db, self.writer.clone(), self.notebook_name.to_string(), cx).with_data(data));
        let over_app = self.sec.onboarding.is_none();
        view.update(cx, |v, _| v.over_app = over_app);
        let sub = cx.subscribe(&view, |this, _, ev: &ImpexEvent, cx| match ev {
            ImpexEvent::Imported(open) => {
                let then = open.clone().map(|id| OpenAfter { id, dest: Dest::Current, block: None, edit_title: false });
                this.reload_tree(then, cx);
            }
            ImpexEvent::NewNotebook(id) => {
                let id = id.clone();
                this.leave_create_flow(cx);
                this.switch_notebook(&id, cx);
            }
            ImpexEvent::Restore(path) => this.start_restore(path.clone(), cx),
        });
        self.impex.view = Some((view, sub));
        cx.notify();
    }

    /// «Exportar…» for a page of the tree (None: the whole notebook).
    pub(crate) fn open_export(&mut self, page_id: Option<&str>, cx: &mut Context<Self>) {
        let page = page_id.and_then(|id| {
            let ix = self.rows.iter().position(|r| r.id == id)?;
            let kids = self.rows.get(ix + 1).is_some_and(|n| n.depth > self.rows[ix].depth);
            Some((id.to_string(), self.rows[ix].title.to_string(), kids))
        });
        self.start_impex(Job::Export { page }, cx);
    }

    /// «Importar…» into the open notebook: loose pages only, added like new pages (a whole notebook is
    /// offered as a new notebook, see `impex_ui::Phase::IsNotebook`).
    pub(crate) fn open_import(&mut self, cx: &mut Context<Self>) {
        self.start_impex(Job::Import { wrap: false }, cx);
    }

    /// The create screen's «Importar…»: a new notebook made from what is imported.
    pub(crate) fn open_import_new(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        self.start_impex(Job::ImportNew { data }, cx);
    }

    /// «Pasar a una libreta nueva…» of a section: asks first, then makes a notebook with its pages and, once that
    /// worked, sends the section to this notebook's trash.
    pub(crate) fn open_section_to_notebook(&mut self, section_id: &str, cx: &mut Context<Self>) {
        let title = self.rows.iter().find(|r| r.id == section_id).map(|r| r.title.to_string()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| folio_i18n::tr!("data-impex-section-default"));
        self.start_impex(Job::SectionOut { id: section_id.to_string(), title }, cx);
    }

    /// «Folio anterior» from the first use: the guided migration, on the notebook the user chose.
    pub(crate) fn open_import_old(&mut self, dirs: Vec<std::path::PathBuf>, select: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        self.start_impex(Job::ImportNew { data }, cx);
        if let Some((v, _)) = &self.impex.view
            && !v.read(cx).is_running()
        {
            v.update(cx, |v, cx| v.open_old_at(dirs, select, cx));
        }
    }

    pub(crate) fn impex_open(&self, cx: &gpui::App) -> bool {
        self.impex.view.as_ref().is_some_and(|(v, _)| v.read(cx).is_open())
    }

    /// An import or export is running (an update waits for it).
    pub(crate) fn impex_running(&self, cx: &gpui::App) -> bool {
        self.impex.view.as_ref().is_some_and(|(v, _)| v.read(cx).is_running())
    }

    /// The last import or export summary, if there is one.
    pub(crate) fn impex_summary_available(&self, cx: &gpui::App) -> bool {
        self.impex.view.as_ref().is_some_and(|(v, _)| v.read(cx).has_summary() && !v.read(cx).is_open())
    }

    pub(crate) fn reopen_impex(&mut self, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.impex.view {
            v.update(cx, |v, cx| v.reopen(cx));
        }
    }

    /// Another notebook opens: what was being filled in was about this one.
    pub(crate) fn impex_leave(&mut self, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.impex.view
            && v.read(cx).is_open()
        {
            v.update(cx, |v, cx| v.close(cx));
        }
    }

    pub(crate) fn impex_overlay(&self) -> Option<gpui::AnyElement> {
        use gpui::IntoElement;
        self.impex.view.as_ref().map(|(v, _)| v.clone().into_any_element())
    }
}
