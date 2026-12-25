//! Sections of a notebook (like Notion's teamspaces): top-level pages marked `isSection: true` in
//! their `extra`, whose children are the section's pages. No table of their own, so backups,
//! export, history and Quill see them as pages.
//!
//! Rules, once a notebook has a section:
//! - a section stays at the top level (`move_page` refuses to put it inside anything);
//! - every other page lives inside a section: `create_page(None, …)` puts it in the first
//!   section and `move_page(…, None, …)` refuses it.
//! - Creating the first section moves the pages that were at the top into a section of their own
//!   (`ensure_sections`), so nothing is left outside.
//!
//! A page can still end up at the top outside a section (restored from the trash after its section
//! was deleted, an older copy of Folio): the sidebar shows it before the sections.

use crate::roles::Action;
use anyhow::{Result, bail};
use folio_core::PageMeta;
use rusqlite::params;
use serde_json::Value;

use crate::store::Store;

/// The name of the section that takes the pages already at the top when the first section is made.
pub const FIRST_SECTION: &str = "Páginas";

/// [`FIRST_SECTION`] in the current language (what a new section is created with).
pub fn first_section_name() -> String {
    folio_i18n::tr!("store-first-section")
}

/// Live pages at the top level (the same notion of root as `move_page`).
const ROOT: &str = "trashed_at IS NULL AND (parent_id IS NULL OR parent_id = '' OR parent_id = id
    OR NOT EXISTS (SELECT 1 FROM pages q WHERE q.id = pages.parent_id AND q.trashed_at IS NULL))";
const IS_SECTION: &str = "json_extract(extra, '$.isSection') = 1";

impl Store {
    /// The live sections, in order.
    pub fn sections(&self) -> Result<Vec<PageMeta>> {
        let ids: Vec<String> = self
            .conn
            .prepare(&format!("SELECT id FROM pages WHERE {ROOT} AND {IS_SECTION} ORDER BY sort_key, id"))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(m) = self.page_meta(&id)? {
                out.push(m);
            }
        }
        Ok(out)
    }

    pub fn has_sections(&self) -> Result<bool> {
        Ok(self.conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pages WHERE {ROOT} AND {IS_SECTION})"), [], |r| r.get(0))?)
    }

    /// Whether a page is a section (false if it does not exist).
    pub fn is_section(&self, page_id: &str) -> Result<bool> {
        Ok(self.conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 AND {IS_SECTION})"), [page_id], |r| r.get(0))?)
    }

    /// The first live section: where a page "at the top" goes once there are sections.
    pub(crate) fn first_section(&self) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .conn
            .query_row(&format!("SELECT id FROM pages WHERE {ROOT} AND {IS_SECTION} ORDER BY sort_key, id LIMIT 1"), [], |r| r.get(0))
            .optional()?)
    }

    /// Before the first section: the pages at the top (if any) move, in order, into a new section
    /// `name`, placed first. Does nothing once there are sections. Returns the section made.
    pub fn ensure_sections(&mut self, name: &str) -> Result<Option<String>> {
        if self.has_sections()? {
            return Ok(None);
        }
        let roots: Vec<String> = self
            .conn
            .prepare(&format!("SELECT id FROM pages WHERE {ROOT} ORDER BY sort_key, id"))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if roots.is_empty() {
            return Ok(None);
        }
        self.require(Action::Edit)?;
        let sec = self.new_section(name)?;
        self.move_page(&sec.id, None, None)?;
        let mut after: Option<String> = None;
        for id in roots {
            self.move_page(&id, Some(&sec.id), after.as_deref())?;
            after = Some(id);
        }
        Ok(Some(sec.id))
    }

    /// A new section, last. The pages already at the top go first into «Páginas» (`ensure_sections`).
    pub fn create_section(&mut self, title: &str) -> Result<PageMeta> {
        self.require(Action::Edit)?;
        self.ensure_sections(&first_section_name())?;
        self.new_section(title)
    }

    fn new_section(&mut self, title: &str) -> Result<PageMeta> {
        let mut meta = self.create_page_raw(None, title)?;
        self.set_page_field(&meta.id, "isSection", Some(Value::Bool(true)))?;
        meta.extra.insert("isSection".into(), Value::Bool(true));
        Ok(meta)
    }

    /// Delete a section: its pages move, in order, to the end of section `to`, or (`None`) go to the
    /// trash with it.
    pub fn delete_section(&mut self, id: &str, to: Option<&str>) -> Result<()> {
        self.require(Action::Edit)?;
        if !self.is_section(id)? {
            bail!("not a section");
        }
        let Some(to) = to else {
            self.trash_page(id)?;
            return Ok(());
        };
        if to == id || !self.is_section(to)? {
            bail!("the pages must go to another section");
        }
        let kids = |s: &Self, p: &str| -> Result<Vec<String>> {
            Ok(s.conn
                .prepare("SELECT id FROM pages WHERE parent_id = ?1 AND trashed_at IS NULL AND id <> ?1 ORDER BY sort_key, id")?
                .query_map(params![p], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        };
        let mut after = kids(self, to)?.pop();
        for k in kids(self, id)? {
            self.move_page(&k, Some(to), after.as_deref())?;
            after = Some(k);
        }
        self.trash_page(id)?;
        Ok(())
    }

    /// `move_page`'s rules for sections (see the module comment).
    pub(crate) fn check_section_move(&self, page_id: &str, new_parent: Option<&str>) -> Result<()> {
        let section = self.is_section(page_id)?;
        if section && new_parent.is_some() {
            bail!("a section stays at the top level");
        }
        if !section && new_parent.is_none() && self.has_sections()? {
            bail!("in a notebook with sections, a page goes inside a section");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Store, StoreOptions};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(dir.path().join("t.folio"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    fn tree(s: &Store) -> Vec<(u32, String)> {
        s.page_tree().unwrap().into_iter().map(|e| (e.depth, e.meta.title)).collect()
    }

    #[test]
    fn first_section_gathers_the_pages_at_the_top() {
        let (_d, mut s) = store();
        assert!(!s.has_sections().unwrap());
        let a = s.create_page(None, "A").unwrap();
        s.create_page(Some(&a.id), "a1").unwrap();
        s.create_page(None, "B").unwrap();
        let sec = s.create_section("Equipo").unwrap();
        assert!(s.has_sections().unwrap() && s.is_section(&sec.id).unwrap());
        assert_eq!(tree(&s), [(0, "Páginas".into()), (1, "A".into()), (2, "a1".into()), (1, "B".into()), (0, "Equipo".into())]);
        // A second section does not make another «Páginas».
        s.create_section("Otra").unwrap();
        assert_eq!(s.sections().unwrap().iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), ["Páginas", "Equipo", "Otra"]);
    }

    #[test]
    fn empty_notebook_gets_no_extra_section() {
        let (_d, mut s) = store();
        s.create_section("Solo").unwrap();
        assert_eq!(tree(&s), [(0, "Solo".into())]);
    }

    #[test]
    fn pages_live_inside_sections_and_sections_stay_on_top() {
        let (_d, mut s) = store();
        let x = s.create_section("X").unwrap();
        let y = s.create_section("Y").unwrap();
        // «At the top» means the first section.
        let p = s.create_page(None, "P").unwrap();
        assert_eq!(p.parent_id.as_deref(), Some(x.id.as_str()));
        assert!(s.move_page(&p.id, None, None).is_err());
        assert!(s.move_page(&y.id, Some(&x.id), None).is_err());
        s.move_page(&p.id, Some(&y.id), None).unwrap();
        // Sections reorder among themselves.
        s.move_page(&y.id, None, None).unwrap();
        assert_eq!(s.sections().unwrap()[0].id, y.id);
    }

    #[test]
    fn deleting_a_section_moves_or_trashes_its_pages() {
        let (_d, mut s) = store();
        let x = s.create_section("X").unwrap();
        let y = s.create_section("Y").unwrap();
        s.create_page(Some(&x.id), "x1").unwrap();
        s.create_page(Some(&y.id), "y1").unwrap();
        s.create_page(Some(&y.id), "y2").unwrap();
        assert!(s.delete_section(&y.id, Some(&y.id)).is_err());
        s.delete_section(&y.id, Some(&x.id)).unwrap();
        assert_eq!(tree(&s), [(0, "X".into()), (1, "x1".into()), (1, "y1".into()), (1, "y2".into())]);
        s.delete_section(&x.id, None).unwrap();
        assert!(tree(&s).is_empty() && !s.has_sections().unwrap());
    }
}
