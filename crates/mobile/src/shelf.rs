//! Taking notebooks away: off the phone, to the same trash as on a computer (thirty days), or out of the cloud.

use folio_store::notebooks::TRASH_DAYS;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Shelved {
    pub id: String,
    pub name: String,
    pub at_ms: i64,
    /// When it goes for good.
    pub goes_ms: i64,
}

impl Inner {
    /// To the trash of notebooks. The open one is shut first.
    fn shelve(&self, id: &str) -> Result<()> {
        if self.hearing.busy() {
            return Err(Problem::Other { text: folio_i18n::tr!("data-backup-meeting-running") });
        }
        if lock(&self.open).as_ref().is_some_and(|n| n.info().id == id) {
            self.close();
        }
        Ok(notebooks::move_to_trash(&self.data, id, notebooks::now_ms()).map_err(anyhow::Error::from)?)
    }

    /// The copy of the cloud's `id` that was taken off this phone goes back to its place.
    pub(crate) fn unshelve(&self, id: Uuid) -> Option<notebooks::NotebookInfo> {
        let t = notebooks::list_trash(&self.data).into_iter().find(|t| notebook::read_link(&t.dir) == Some(id))?;
        notebooks::restore_from_trash(&self.data, &t.id).ok()?;
        notebooks::list(&self.data).into_iter().find(|n| n.id == t.id)
    }
}

#[uniffi::export]
impl Folio {
    /// Take a notebook off this phone. If it is in the cloud, it stays there.
    pub fn remove_notebook(&self, id: String) -> Result<()> {
        self.0.shelve(&id)
    }

    /// Delete a notebook from the cloud, and take it off this phone. `id`, as in its row. Other devices keep their copy.
    pub fn delete_notebook(&self, id: String, password: String) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let password = Zeroizing::new(password);
        let here = me.here().into_iter().find(|(_, n)| n.id == id);
        let cloud = match &here {
            Some((l, _)) => l.context("the notebook is not in the cloud")?,
            None => id.parse().context("not a notebook")?,
        };
        if me.hearing.busy() {
            return Err(Problem::Other { text: folio_i18n::tr!("data-backup-meeting-running") });
        }
        me.rt.block_on(a.confirm_password(password.as_bytes()))?;
        // The engine does not put it back.
        if here.is_some() && lock(&me.open).as_ref().is_some_and(|n| n.info().id == id) {
            me.close();
        }
        me.rt.block_on(a.delete_notebook(cloud))?;
        if let Some((_, n)) = here {
            notebook::gone(&n.dir);
            me.shelve(&n.id)?;
        }
        Ok(())
    }

    /// Out of a notebook somebody shares with this person, by the id of its row.
    pub fn quit_notebook(&self, id: String) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let here = me.here().into_iter().find(|(_, n)| n.id == id);
        let cloud = match &here {
            Some((l, _)) => l.context("the notebook is not in the cloud")?,
            None => id.parse().context("not a notebook")?,
        };
        me.rt.block_on(a.leave_notebook(cloud))?;
        if let Some((_, n)) = here {
            notebook::gone(&n.dir);
            me.shelve(&n.id)?;
        }
        Ok(())
    }

    /// The notebooks taken off this phone, until they go for good.
    pub fn shelved(&self) -> Vec<Shelved> {
        let me = &self.0;
        notebooks::purge_expired(&me.data, notebooks::now_ms());
        notebooks::list_trash(&me.data).into_iter().map(|t| Shelved { goes_ms: (t.trashed_ms + TRASH_DAYS * 86_400_000) as i64, id: t.id, name: t.name, at_ms: t.trashed_ms as i64 }).collect()
    }

    pub fn restore_notebook(&self, id: String) -> Result<()> {
        Ok(notebooks::restore_from_trash(&self.0.data, &id).map_err(anyhow::Error::from)?)
    }

    /// For good.
    pub fn purge_notebook(&self, id: String) -> Result<()> {
        Ok(notebooks::purge(&self.0.data, &id).map_err(anyhow::Error::from)?)
    }
}
