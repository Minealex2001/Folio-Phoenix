//! Publishing a page, as in the desktop (`crates/app/src/cloud/publish.rs`; mockup `crates/ui/mockup/publicar/`), and taking
//! a copy of one somebody published.

use folio_cloud_proto::page::{About, Link, is_slug, random_slug, slug_of};
use folio_interop::web::{self, Asked, Ready};
use folio_store::Store;
use folio_sync::{Published as Out, ToPublish};

use super::share::uuid;

use super::*;

/// How a page is published, or is to be.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageWant {
    /// Anybody may read it; if not, only with its link.
    pub open: bool,
    pub slug: String,
    pub find: bool,
    pub subpages: bool,
    pub copy: bool,
    pub author: Option<String>,
    pub auto: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageOut {
    pub id: String,
    /// Of the page in its notebook. `None`: somebody else's.
    pub page: Option<String>,
    pub title: Option<String>,
    /// It is of the open notebook.
    pub here: bool,
    pub want: PageWant,
    pub link: Option<String>,
    pub at_ms: i64,
    pub bytes: u64,
    /// Whoever runs the server took it down.
    pub withdrawn: bool,
    /// Who published it, if it was not this person.
    pub by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PagesOut {
    /// The plan lets this account publish.
    pub allowed: bool,
    /// This person may publish pages of the open notebook.
    pub may: bool,
    /// What goes before the address of an open one.
    pub base: String,
    pub pages: Vec<PageOut>,
}

/// A page somebody published, before taking a copy.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageSeen {
    pub title: String,
    pub icon: Option<String>,
    pub pages: u32,
    pub author: Option<String>,
    pub copy: bool,
}

fn want(p: &Out) -> PageWant {
    let a = p.about.clone().unwrap_or_default();
    PageWant { open: p.open, slug: p.slug.clone(), find: p.find, subpages: a.subpages, copy: a.copy, author: a.author, auto: a.auto }
}

fn out(p: &Out, here: Option<Uuid>) -> PageOut {
    PageOut {
        id: p.id.to_string(),
        page: p.about.as_ref().map(|a| a.page.clone()),
        title: p.about.as_ref().map(|a| a.title.clone()),
        here: here == Some(p.notebook),
        want: want(p),
        link: p.link.clone(),
        at_ms: p.at_ms,
        bytes: p.bytes,
        withdrawn: p.withdrawn,
        by: p.by.clone(),
    }
}

/// An address for a page called `title`.
#[uniffi::export]
pub fn address_of(title: String) -> String {
    slug_of(&title)
}

#[uniffi::export]
pub fn is_address(slug: String) -> bool {
    is_slug(&slug)
}

/// The link of a published page, and not of an invitation.
#[uniffi::export]
pub fn is_page_link(link: String) -> bool {
    let l = link.trim();
    folio_sync::read_link(l).is_none() && folio_sync::read_team_link(l).is_none() && Link::parse(l).is_some()
}

fn prepare(n: &Notebook, page: &str, w: &PageWant) -> Res<(Ready, Store)> {
    let s = n.open_store("folio-phone")?;
    let r = web::prepare(&s, &Asked { page, subpages: w.subpages, copy: w.copy, author: w.author.clone() })?;
    Ok((r, s))
}

impl Inner {
    fn published_list(&self) -> Res<folio_sync::PublishedPages> {
        let a = self.account().ok_or_else(Problem::again)?;
        self.rt.block_on(a.pages())
    }

    fn put_page(&self, page: &str, old: Option<&Out>, w: PageWant) -> Res<u32> {
        let (a, nb, n) = self.shared_now()?;
        let (ready, store) = prepare(&n, page, &w)?;
        let title = store.page_meta(page)?.map(|m| m.title).unwrap_or_default();
        let kept = old.filter(|p| !p.open && !w.open).and_then(|p| Some((p.slug.clone(), p.about.as_ref()?.key.clone()))).filter(|k| k.1.len() == 32);
        let (slug, key) = match kept {
            _ if w.open => (w.slug.clone(), Vec::new()),
            Some(k) => k,
            None => (random_slug(), folio_cloud_proto::crypto::random::<32>().to_vec()),
        };
        let about = About { title, page: page.into(), subpages: w.subpages, copy: w.copy, author: w.author, auto: w.auto, sum: ready.sum.to_vec(), key };
        let p = ToPublish { id: old.map_or_else(Uuid::new_v4, |p| p.id), notebook: nb, slug, open: w.open, find: w.find && w.open, about, manifest: ready.manifest };
        let (store, files) = (Mutex::new(store), ready.files);
        let read: folio_sync::pages::Read = Arc::new(move |n| files.get(n as usize - 1).context("no such file")?.read(&lock(&store)));
        self.rt.block_on(a.publish_page(p, read, Arc::new(|_, _| {})))?;
        Ok(ready.left_out as u32)
    }
}

#[uniffi::export]
impl Folio {
    /// What this account has published, and what others did from the notebooks it leads.
    pub fn published(&self) -> Result<PagesOut> {
        let me = &self.0;
        let l = me.published_list()?;
        let now = me.shared_now().ok();
        let may = match &now {
            Some((a, nb, _)) => l.editors.contains(nb) || me.rt.block_on(a.sharing(*nb, None))?.owned,
            None => false,
        };
        let here = now.map(|n| n.1);
        Ok(PagesOut { allowed: l.allowed, may, base: l.base.clone(), pages: l.pages.iter().map(|p| out(p, here)).collect() })
    }

    /// Publish a page of the open notebook, or another version of `id`. How many files were too big to go.
    pub fn publish_page(&self, page: String, id: Option<String>, want: PageWant) -> Result<u32> {
        let me = &self.0;
        let old = match id {
            Some(id) => {
                let id = uuid(&id)?;
                Some(me.published_list()?.pages.into_iter().find(|p| p.id == id).ok_or(folio_sync::AccountError::PageGone).map_err(anyhow::Error::from)?)
            }
            None => None,
        };
        Ok(me.put_page(&page, old.as_ref(), want)?)
    }

    pub fn unpublish_page(&self, id: String) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        Ok(me.rt.block_on(a.unpublish_page(uuid(&id)?))?)
    }

    /// Whether it updates by itself.
    pub fn page_by_itself(&self, id: String, on: bool) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let id = uuid(&id)?;
        if let Some(mut about) = me.published_list()?.pages.into_iter().find(|p| p.id == id).and_then(|p| p.about) {
            about.auto = on;
            me.rt.block_on(a.put_page_about(id, &about))?;
        }
        Ok(())
    }

    /// What is published is what the notebook has now.
    pub fn page_up_to_date(&self, id: String) -> Result<bool> {
        let me = &self.0;
        let id = uuid(&id)?;
        let (_, _, n) = me.shared_now()?;
        let Some((p, a)) = me.published_list()?.pages.into_iter().find(|p| p.id == id).and_then(|p| Some((p.clone(), p.about?))) else { return Ok(false) };
        Ok(prepare(&n, &a.page, &want(&p))?.0.sum[..] == a.sum[..])
    }

    /// Update the pages of the open notebook that do it by themselves. Whether there was any.
    pub fn freshen_pages(&self) -> Result<bool> {
        let me = &self.0;
        let Ok((_, nb, n)) = me.shared_now() else { return Ok(false) };
        let mut any = false;
        for p in me.published_list()?.pages.iter().filter(|p| p.notebook == nb && !p.withdrawn) {
            let Some(a) = p.about.as_ref().filter(|a| a.auto) else { continue };
            match prepare(&n, &a.page, &want(p)) {
                Ok((r, _)) if r.sum[..] != a.sum[..] => {
                    me.put_page(&a.page, Some(p), want(p))?;
                    any = true;
                }
                Ok(_) => {}
                // It is not in the notebook any more: what is published stays until somebody takes it out.
                Err(e) => folio_log::info("phone: a published page is not updated", &[("error", folio_log::err(&e))]),
            }
        }
        Ok(any)
    }

    /// The page of a link, which [`Folio::copy_page`] brings.
    pub fn page_of(&self, link: String) -> Result<PageSeen> {
        let me = &self.0;
        let server = me.account().map(|a| a.base.clone());
        let f = me.rt.block_on(folio_sync::Found::look(link.trim(), server.as_deref()))?;
        let m = &f.manifest;
        let first = m.pages.first().context("a published page with nothing in it")?;
        let seen = PageSeen { title: first.title.clone(), icon: first.emoji.clone(), pages: m.pages.len() as u32, author: m.author.clone(), copy: m.copy.is_some() };
        *lock(&me.found) = Some(f);
        Ok(seen)
    }

    /// Put the page of [`Folio::page_of`] in the open notebook: its id there.
    pub fn copy_page(&self) -> Result<String> {
        let me = &self.0;
        let n = lock(&me.open).clone().ok_or_else(Problem::again)?;
        let f = lock(&me.found).take().ok_or_else(Problem::again)?;
        let got = me.rt.block_on(f.copy(web::needs, Arc::new(|_, _| {})));
        let (copy, files) = match got {
            Ok(v) => v,
            Err(e) => {
                *lock(&me.found) = Some(f);
                return Err(e.into());
            }
        };
        n.write(|s| web::adopt(s, &copy, None, &files.into_iter().map(|(n, name, b)| (n, (name, b))).collect()))
    }
}

#[uniffi::export]
impl Notebook {
    /// The pages under `page`, at any depth.
    pub fn subpages(&self, page: String) -> Result<u32> {
        self.read(|s| Ok(web::subpages(s, &page)? as u32))
    }
}
