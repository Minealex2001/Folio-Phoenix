//! Notes in and out: pages as Markdown, HTML, text or PDF, files that become pages or a whole notebook, and the article
//! of a web as a page. The reading and the writing are those of the desktop (`folio-interop`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context as _, ensure};
use folio_i18n::tr;
use folio_interop::article::Article;
use folio_interop::{ExportFormat, ExportOptions, ExportScope, ImportOptions, Progress, Tally};
use zeroize::Zeroizing;

use crate::notebook::{Notebook, opts};
use crate::{Folio, Result};
use folio_store::{Store, notebooks};
use std::sync::Arc;

/// Pictures of a web that are kept, at most (as on the desktop).
const PICTURES: usize = 30;

/// One export, import or backup on its way.
#[derive(uniffi::Object)]
pub struct Carrying {
    notes: Progress,
    /// What a backup looks at.
    pub(crate) stop: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

impl Carrying {
    pub(crate) fn told(&self, done: u64, total: u64) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
}

#[uniffi::export]
impl Carrying {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { notes: Progress::new(), stop: AtomicBool::new(false), done: AtomicU64::new(0), total: AtomicU64::new(0) })
    }

    /// Of 1; `None` while it is not known.
    pub fn part(&self) -> Option<f32> {
        let all = self.total.load(Ordering::Relaxed);
        let (done, total) = if all > 0 { (self.done.load(Ordering::Relaxed), all) } else { let (d, t, _) = self.notes.snapshot(); (d as u64, t as u64) };
        (total > 0).then(|| (done as f32 / total as f32).min(1.))
    }

    /// Nothing is left half done.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.notes.cancel();
    }

    pub fn stopped(&self) -> bool {
        self.notes.is_cancelled()
    }
}

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Carried {
    /// What was written, to give to another app.
    pub file: Option<String>,
    /// The page to open: the first that came in.
    pub page: Option<String>,
    /// «3 páginas · 40 bloques», and what was left out or is not the same.
    pub lines: Vec<String>,
}

fn told(pages: usize, blocks: usize, attachments: usize, about: [(String, &Tally); 2]) -> Vec<String> {
    let mut out = vec![format!(
        "{} · {} · {}",
        tr!("data-impex-n-pages", count = pages as i64),
        tr!("data-impex-n-blocks", count = blocks as i64),
        tr!("data-impex-n-attachments", count = attachments as i64)
    )];
    for (title, t) in about {
        if !t.is_empty() {
            out.push(title);
            out.extend(t.lines().into_iter().map(|l| format!("· {l}")));
        }
    }
    out
}

fn told_in(r: &folio_interop::ImportReport) -> Vec<String> {
    let mut out = told(r.pages, r.blocks, r.attachments, [(tr!("data-impex-import-approx"), &r.approximations), (tr!("data-impex-import-skipped"), &r.skipped)]);
    let more = [
        r.notion.then(|| tr!("data-impex-is-notion")),
        r.obsidian.then(|| tr!("data-impex-is-obsidian")),
        (r.evernote > 0).then(|| tr!("data-impex-n-evernote", count = r.evernote as i64)),
        (r.keep > 0).then(|| tr!("data-impex-n-keep", count = r.keep as i64)),
        (r.trello > 0).then(|| tr!("data-impex-n-trello", count = r.trello as i64)),
    ];
    out.splice(1..1, more.into_iter().flatten().chain(r.vault_notes.iter().cloned()));
    out
}

fn empty(dir: &std::path::Path) -> anyhow::Result<()> {
    for e in std::fs::read_dir(dir)?.flatten() {
        let p = e.path();
        if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }?;
    }
    Ok(())
}

/// Whether all of these go into the open notebook as pages; otherwise they are a notebook of their own.
#[uniffi::export]
pub fn loose_pages(files: Vec<String>) -> bool {
    !files.is_empty() && files.iter().all(|f| PathBuf::from(f).is_file() && folio_interop::loose_page(f))
}

#[uniffi::export]
impl Notebook {
    /// `page` (with what hangs from it, `under`) or the whole notebook, written in `dir`, an empty folder of the app.
    /// One page is a file; with pictures or with others, a ZIP. `password`: that of the notebook, if it has one.
    pub fn export_pages(&self, page: Option<String>, under: bool, format: String, dir: String, password: Option<String>, job: Arc<Carrying>) -> Result<Carried> {
        let format = match format.as_str() {
            "markdown" => ExportFormat::Markdown,
            "html" => ExportFormat::Html,
            "pdf" => ExportFormat::Pdf,
            "text" => ExportFormat::Text,
            _ => Err(anyhow::anyhow!("not a format"))?,
        };
        if self.has_password() {
            self.store().verify_password(&Zeroizing::new(password.unwrap_or_default()))?;
        }
        // Its own reader: what is being written meanwhile does not wait.
        let s = self.open_store("folio-phone-export")?;
        let name = match &page {
            Some(p) => crate::page::plain(&s.page_meta(p)?.context("the page is gone")?.title),
            None => self.info().name.clone(),
        };
        let stem = folio_interop::names::safe_stem(&name, &tr!("common-untitled"));
        let dir = PathBuf::from(dir);
        let one = page.clone().filter(|_| !under);
        let run = |zip: bool| {
            let dest = dir.join(format!("{stem}{}", if zip { ".zip" } else { format.ext() }));
            let scope = match (&page, &one) {
                (_, Some(p)) => ExportScope::Page(p.clone()),
                (Some(p), _) => ExportScope::PageTree(p.clone()),
                _ => ExportScope::Notebook,
            };
            folio_interop::export(&s, &ExportOptions { format, scope, dest: dest.clone(), zip, notebook_name: self.info().name.clone() }, &job.notes).map(|r| (r, dest))
        };
        let (r, file) = if one.is_none() {
            run(true)?
        } else {
            let (r, file) = run(false)?;
            // Its pictures went to a folder beside it: all in one.
            if std::fs::read_dir(&dir).map_err(anyhow::Error::from)?.count() > 1 {
                empty(&dir)?;
                run(true)?
            } else {
                (r, file)
            }
        };
        Ok(Carried { file: Some(file.to_string_lossy().into_owned()), page: None, lines: told(r.pages, r.blocks, r.attachments, [(tr!("data-impex-export-approx"), &r.approximations), (tr!("data-impex-export-skipped"), &r.skipped)]) })
    }

    /// Files that are pages, into this notebook, under `parent` if there is one. `scratch`: a folder of the app.
    pub fn import_pages(&self, files: Vec<String>, parent: Option<String>, scratch: String, job: Arc<Carrying>) -> Result<Carried> {
        if !loose_pages(files.clone()) {
            Err(anyhow::anyhow!("not loose pages"))?;
        }
        let o = ImportOptions { sources: files.into_iter().map(Into::into).collect(), parent, temp_dir: Some(scratch.into()), ..Default::default() };
        // Only what is written waits for the page that is open.
        let ready = folio_interop::import::prepare(&o, &job.notes)?;
        let r = self.write(|s| folio_interop::import::commit(s, ready, &o.limits, &job.notes))?;
        Ok(Carried { file: None, lines: told_in(&r), page: r.first_page })
    }

    /// The article of `url` as a page under `parent`. It asks the web: never on the thread of the screen. Its id.
    pub fn save_web(&self, url: String, parent: Option<String>) -> Result<String> {
        let other = |text: String| crate::Problem::Other { text };
        let never = || false;
        let art = folio_web::fetch::page(&url, &never).map_err(|e| other(e.message()))?;
        let mut images = HashMap::new();
        for u in art.images.iter().take(PICTURES) {
            // One that does not come keeps its address.
            if let Ok((bytes, _)) = folio_web::fetch::image(u, &never)
                && let Some(end) = crate::put::ending(&bytes)
            {
                images.insert(u.clone(), (bytes, format!("image.{end}")));
            }
        }
        let day = folio_store::notebooks::now_ms() as i64 / 86_400_000 * 86_400_000;
        let art = Article { url: art.url, site: art.site, title: art.title, byline: art.byline, markdown: art.markdown };
        self.write(|s| folio_interop::article::save(s, parent.as_deref(), &art, &images, day)).map(|s| s.id).map_err(|_| other(tr!("views-web-err-save")))
    }
}

#[uniffi::export]
impl Folio {
    /// A notebook made of what others wrote (OneNote, Evernote, Notion, Obsidian, a folder, a ZIP). Its id: it is not opened.
    pub fn import_notebook(&self, files: Vec<String>, name: String, scratch: String, job: Arc<Carrying>) -> Result<Imported> {
        let n = notebooks::create(&self.0.data, name.trim()).map_err(anyhow::Error::from)?;
        let made = (|| {
            let mut s = Store::create(&n.db, opts("folio-phone"))?;
            let o = ImportOptions { sources: files.into_iter().map(Into::into).collect(), temp_dir: Some(scratch.into()), ..Default::default() };
            let r = folio_interop::import(&mut s, &o, &job.notes)?;
            ensure!(r.pages > 0, tr!("data-impex-no-page-made"));
            s.checkpoint()?;
            Ok(r)
        })();
        match made {
            Ok(r) => Ok(Imported { notebook: n.id, lines: told_in(&r) }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&n.dir);
                Err(e)?
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Imported {
    pub notebook: String,
    pub lines: Vec<String>,
}
