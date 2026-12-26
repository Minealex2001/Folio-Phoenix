//! Templates and copies of pages: the same as the desktop's.

use folio_i18n::tr;
use folio_interop::builtin;

use crate::{Notebook, Result};

/// A template to choose.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Stencil {
    pub id: String,
    pub name: String,
    pub about: String,
    pub icon: Option<String>,
    /// Made in this notebook; the others come with Folio.
    pub mine: bool,
}

#[uniffi::export]
impl Notebook {
    /// The notebook's own, then Folio's.
    pub fn templates(&self) -> Result<Vec<Stencil>> {
        let own = self.read(|s| s.templates())?;
        let own = own.into_iter().map(|t| Stencil {
            about: tr!("tpl-blocks", count = t.blocks as i64),
            name: if t.name.is_empty() { tr!("common-untitled") } else { t.name },
            id: t.id,
            icon: t.emoji,
            mine: true,
        });
        let ours = builtin::ALL.iter().map(|b| Stencil { id: b.id.into(), name: b.name(), about: b.description(), icon: Some(b.emoji.into()), mine: false });
        Ok(own.chain(ours).collect())
    }

    /// Make the pages of a template (`day`: today, for the title of those of a day). Returns the first one.
    pub fn use_template(&self, id: String, mine: bool, parent: Option<String>, day: String) -> Result<String> {
        self.write(|s| {
            let body = if mine { s.template_body(&id)? } else { builtin::ALL.iter().find(|b| b.id == id).map(|b| b.body(&day)) };
            let Some(body) = body else { anyhow::bail!("{}", tr!("tpl-err-open")) };
            s.use_template(&body, parent.as_deref(), None)
        })
    }

    /// Keep a page as a template.
    pub fn save_template(&self, page: String, name: String) -> Result<()> {
        self.write(|s| {
            let mut body = s.template_from_page(&page, false)?;
            body.pages[0].title = name.trim().into();
            let icon = body.pages[0].emoji.clone();
            s.put_template(None, &name, icon.as_deref(), "personal", "", &body).map(drop)
        })
    }

    pub fn delete_template(&self, id: String) -> Result<()> {
        self.write(|s| s.delete_template(&id).map(drop))
    }

    /// A copy of a page, with those under it, right after it. Returns the new one.
    pub fn duplicate_page(&self, id: String) -> Result<String> {
        self.write(|s| {
            let name = s.page_meta(&id)?.map(|m| m.title).unwrap_or_default();
            let name = if name.trim().is_empty() { tr!("common-untitled") } else { name };
            s.duplicate_page(&id, true, &tr!("common-copy-of", name = name.as_str()))
        })
    }
}
