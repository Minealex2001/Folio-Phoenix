//! Pages published in the web (C8; `folio_cloud_proto::page`): putting them there, and bringing one that somebody
//! published to make it one's own. What a page is made of comes ready from `folio_interop::web`.

use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{PageFile, PageStart, Pages, PutPage};
use folio_cloud_proto::page::{self, About, Link, MAX_FILE, MAX_FILES, Manifest};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use sha2::{Digest as _, Sha256};

use crate::account::{Account, AccountError};
use crate::space::{Progress, insist, work};
use crate::transport::{WsTransport, http_status};

/// Files on their way at once.
const AT_ONCE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub id: Uuid,
    pub notebook: Uuid,
    pub slug: String,
    /// Anybody may read it: it is not encrypted.
    pub open: bool,
    pub find: bool,
    pub at_ms: i64,
    pub bytes: u64,
    /// `None`: somebody else's, or it cannot be read.
    pub about: Option<About>,
    pub withdrawn: bool,
    /// The address of who published it, if it was not this account.
    pub by: Option<String>,
    /// To give to people. `None`: only who published it has the key.
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublishedPages {
    /// The account's plan lets it publish.
    pub allowed: bool,
    /// What goes before the slug.
    pub base: String,
    pub pages: Vec<Published>,
    /// Notebooks whose editors may publish.
    pub editors: Vec<Uuid>,
}

/// Something to publish, new (another `id`) or in the place of what there was.
pub struct ToPublish {
    pub id: Uuid,
    pub notebook: Uuid,
    pub slug: String,
    pub open: bool,
    pub find: bool,
    /// Its `key` empty if it is open.
    pub about: About,
    pub manifest: Manifest,
}

/// Reads file `n` (from 1 on) of the page.
pub type Read = Arc<dyn Fn(u32) -> Result<Vec<u8>> + Send + Sync>;

/// A file as it is sent.
fn ready(p: &ToPublish, manifest: &[u8], read: &Read, n: u32) -> Result<Vec<u8>> {
    let (data, text) = if n == 0 { (manifest.to_vec(), true) } else { (read(n)?, p.manifest.file(n).is_some_and(|f| f.mime == page::HTML) || p.manifest.copy == Some(n)) };
    if p.open {
        return Ok(data);
    }
    let key: &[u8; 32] = p.about.key.as_slice().try_into().context("a private page without its key")?;
    // (As long as it stays a file the server takes.)
    let data = if text && data.len() + 4096 < MAX_FILE { page::pad(data) } else { data };
    Ok(page::seal(key, &p.slug, n, &data))
}

fn why(e: anyhow::Error) -> anyhow::Error {
    match http_status(&e) {
        Some(409) => AccountError::PageTaken.into(),
        Some(410) => AccountError::PageWithdrawn.into(),
        _ => e,
    }
}

impl Account {
    /// What this account published, and what others did from the notebooks it leads.
    pub async fn pages(&self) -> Result<PublishedPages> {
        let p: Pages = self.t.cbor::<(), _>("GET", "/pages", None, true).await?;
        let base = p.base.unwrap_or_else(|| format!("{}/p/", self.base.split('#').next().unwrap_or_default().trim_end_matches('/')));
        let pages = p
            .pages
            .into_iter()
            .map(|r| {
                let about = if r.by.is_none() { About::open(&self.keys().ak, self.account, r.id, &r.about).ok() } else { None };
                let link = if r.open { Some(page::address(&base, &r.slug, &[])) } else { about.as_ref().filter(|a| a.key.len() == 32).map(|a| page::address(&base, &r.slug, &a.key)) };
                Published { id: r.id, notebook: r.notebook, slug: r.slug, open: r.open, find: r.find, at_ms: r.at_ms, bytes: r.bytes, about, withdrawn: r.withdrawn, by: r.by, link }
            })
            .collect();
        Ok(PublishedPages { allowed: p.allowed, base, pages, editors: p.editors })
    }

    /// Publish. Until it ends, whoever reads the page sees what there was. `progress`: files sent, of how many.
    pub async fn publish_page(&self, p: ToPublish, read: Read, progress: Progress) -> Result<()> {
        let count = p.manifest.files.len() + 1;
        if count > MAX_FILES || !p.manifest.is_sound(count) || p.open != p.about.key.is_empty() {
            return Err(anyhow!("that is not a page to publish"));
        }
        let manifest = serde_json::to_vec(&p.manifest)?;
        let about = p.about.seal(&self.keys().ak, self.account, p.id).map_err(|e| anyhow!("{e}"))?;
        let p = Arc::new(p);
        let (p2, read2, m2) = (p.clone(), read.clone(), manifest.clone());
        let files = work(move || {
            (0..count as u32)
                .map(|n| {
                    let b = ready(&p2, &m2, &read2, n)?;
                    Ok(PageFile { bytes: b.len() as u64, sum: Sha256::digest(&b).to_vec() })
                })
                .collect::<Result<Vec<_>>>()
        })
        .await?;
        let req = PutPage { id: p.id, notebook: p.notebook, slug: p.slug.clone(), open: p.open, find: p.find, about, files };
        let PageStart { missing } = self.t.cbor("POST", "/pages", Some(&req), true).await.map_err(why)?;
        let (all, done) = (missing.len() as u64, std::sync::atomic::AtomicU64::new(0));
        progress(0, all);
        stream::iter(missing)
            .map(|n| {
                let (p, read, manifest, progress, done) = (p.clone(), read.clone(), manifest.clone(), &progress, &done);
                async move {
                    let b = work(move || ready(&p, &manifest, &read, n)).await?;
                    let at = format!("/pages/{}/file/{n}", req.id);
                    insist(|| async {
                        let (s, r) = self.t.call("PUT", &at, Some(("application/octet-stream", b.clone())), true).await?;
                        WsTransport::check(s, &r)
                    })
                    .await?;
                    progress(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, all);
                    anyhow::Ok(())
                }
            })
            .buffer_unordered(AT_ONCE)
            .try_collect::<()>()
            .await?;
        let at = format!("/pages/{}/done", req.id);
        insist(|| self.t.cbor::<(), ()>("POST", &at, None, true)).await.map_err(why)?;
        folio_log::info("sync: a page published", &[("files", (count as u64).into()), ("sent", all.into()), ("open", req.open.into())]);
        Ok(())
    }

    /// Change what this account keeps of a page (`auto`, for one), without publishing it again.
    pub async fn put_page_about(&self, id: Uuid, about: &About) -> Result<()> {
        let b = about.seal(&self.keys().ak, self.account, id).map_err(|e| anyhow!("{e}"))?;
        let (s, r) = self.t.call("PUT", &format!("/pages/{id}/about"), Some(("application/octet-stream", b)), true).await?;
        WsTransport::check(s, &r)
    }

    /// Let the editors of a notebook publish its pages, or stop. Only for who leads it.
    pub async fn let_editors_publish(&self, notebook: Uuid, on: bool) -> Result<()> {
        self.t.cbor("PUT", &format!("/notebooks/{notebook}/pages"), Some(&on), true).await
    }

    pub async fn unpublish_page(&self, id: Uuid) -> Result<()> {
        self.t.cbor::<(), ()>("DELETE", &format!("/pages/{id}"), None, true).await
    }
}

/// A page somebody published, found by its link.
pub struct Found {
    pub manifest: Manifest,
    link: Link,
    t: WsTransport,
}

impl Found {
    /// `server`: the account's, whose certificate may be known only by its fingerprint.
    pub async fn look(link: &str, server: Option<&str>) -> Result<Found> {
        let link = Link::parse(link).ok_or(AccountError::PageGone)?;
        let host = |b: &str| b.split_once("://").map(|(_, r)| r.split(['/', '#']).next().unwrap_or_default().to_ascii_lowercase());
        let print = server.filter(|s| host(s) == host(&link.base)).and_then(|s| s.split_once('#')).map_or(String::new(), |(_, p)| format!("#{p}"));
        let t = WsTransport::new(&format!("{}{print}", link.base), "");
        let mut found = Found { manifest: Manifest::default(), link, t };
        let m = found.file(0).await?;
        found.manifest = serde_json::from_slice(&m).ok().filter(|m: &Manifest| m.is_sound(m.files.len() + 1)).ok_or(AccountError::PageGone)?;
        Ok(found)
    }

    async fn file(&self, n: u32) -> Result<Vec<u8>> {
        let at = format!("/f/{n}");
        let (s, b) = insist(|| self.t.call("GET", &at, None, false)).await?;
        if s == 404 || s == 410 {
            return Err(AccountError::PageGone.into());
        }
        WsTransport::check(s, &b)?;
        match &self.link.key {
            Some(k) => Ok(page::open(k, &self.link.slug, n, &b).map_err(|_| AccountError::PageGone)?),
            None => Ok(b),
        }
    }

    /// The pages as blocks, and the files `needs` says they use.
    #[allow(clippy::type_complexity)]
    pub async fn copy(&self, needs: impl Fn(&[u8]) -> Result<Vec<u32>>, progress: Progress) -> Result<(Vec<u8>, Vec<(u32, String, Vec<u8>)>)> {
        let copy = self.file(self.manifest.copy.ok_or(AccountError::PageNotCopied)?).await?;
        let wanted: Vec<u32> = needs(&copy)?.into_iter().filter(|n| self.manifest.file(*n).is_some()).collect();
        let (all, done) = (wanted.len() as u64, std::sync::atomic::AtomicU64::new(0));
        progress(0, all);
        let files = stream::iter(wanted)
            .map(|n| {
                let (progress, done) = (&progress, &done);
                async move {
                    let b = self.file(n).await?;
                    progress(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, all);
                    anyhow::Ok((n, self.manifest.file(n).map(|f| f.name.clone()).unwrap_or_default(), b))
                }
            })
            .buffer_unordered(AT_ONCE)
            .try_collect()
            .await?;
        Ok((copy, files))
    }
}
