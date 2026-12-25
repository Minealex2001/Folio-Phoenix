//! What the widgets of the home screen need: the notebooks of the phone without asking the network, and reading or
//! ticking in one that is not the open one.

use super::*;

/// A notebook that is on this phone.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NotebookHere {
    pub id: String,
    pub name: String,
    /// It asks for its password: nothing of it but how many things there are is written outside of it.
    pub locked: bool,
    /// It is in the cloud.
    pub synced: bool,
}

/// A board and the page it is in.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BoardAt {
    pub page: String,
    pub block: String,
    pub title: String,
}

impl Inner {
    /// The one that is open is the same one: it is not opened twice.
    fn aside(self: &Arc<Self>, id: &str) -> Result<Option<Arc<Notebook>>> {
        if let Some(n) = lock(&self.open).as_ref().filter(|n| n.info().id == id) {
            return Ok(Some(n.clone()));
        }
        let Some(n) = notebooks::list(&self.data).into_iter().find(|n| n.id == id && !is_encrypted(&n.db)) else { return Ok(None) };
        let store = folio_store::Store::open(&n.db, notebook::opts("folio-phone"))?;
        Notebook::open(self, n, store, None).map(Some)
    }
}

#[uniffi::export]
impl Folio {
    /// Those on this phone, the one opened last first.
    pub fn notebooks_here(&self) -> Vec<NotebookHere> {
        self.0.here().into_iter().map(|(link, n)| NotebookHere { locked: is_encrypted(&n.db), id: n.id, name: n.name, synced: link.is_some() }).collect()
    }

    /// The open notebook, if it is this one, or this one for a moment: it is neither the open one nor the last one
    /// after this. `None`: it is not on this phone, or it has a password.
    pub fn aside(&self, id: String) -> Result<Option<Arc<Notebook>>> {
        self.0.aside(&id)
    }

    /// The same, open and synchronising until another one is or [`Folio::close_notebook`]. It is still not the last one.
    pub fn visit(&self, id: String) -> Result<Option<Arc<Notebook>>> {
        let me = &self.0;
        let Some(n) = me.aside(&id)? else { return Ok(None) };
        if !lock(&me.open).as_ref().is_some_and(|o| Arc::ptr_eq(o, &n)) {
            me.close();
            *lock(&me.open) = Some(n.clone());
            n.sync();
        }
        Ok(Some(n))
    }
}

#[uniffi::export]
impl Notebook {
    /// All its boards, as its pages come in the tree.
    pub fn boards(&self) -> Result<Vec<BoardAt>> {
        self.read(|s| {
            let mut out = Vec::new();
            for p in s.page_tree()? {
                for b in s.load_blocks(&p.meta.id)?.into_iter().filter(|b| b.kind == "kanban") {
                    out.push(BoardAt { page: p.meta.id.clone(), block: b.id, title: page::plain(&p.meta.title) });
                }
            }
            Ok(out)
        })
    }
}
