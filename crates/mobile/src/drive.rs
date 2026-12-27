//! The `drive` block: files in folders of their own, as on the desktop (`folio_interop::drive_data`).

use anyhow::{Context as _, Result as Res, ensure};
use folio_interop::drive_data::{self as dd, DriveData, Entry, Folder, ViewType};
use folio_store::Store;
use folio_store::attachments::attachment_hash_from_path;

use crate::Result;
use crate::notebook::Notebook;
use crate::rich::block_of;

/// What a folder of a drive holds, or what was found in all of it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Drive {
    /// From the first folder to the one seen.
    pub path: Vec<DrivePlace>,
    pub folders: Vec<DriveFolder>,
    pub files: Vec<DriveFile>,
    /// In rows; otherwise as cards.
    pub list: bool,
    /// Files in all of it.
    pub total: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrivePlace {
    pub id: String,
    pub name: String,
    pub depth: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DriveFolder {
    pub id: String,
    pub name: String,
    /// `#RRGGBB`.
    pub color: Option<String>,
    pub files: u32,
    pub folders: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    /// `file`, `image`, `video` or `audio`.
    pub kind: String,
    /// Where it is in the notebook, and otherwise its address.
    pub hash: Option<String>,
    pub way: Option<String>,
    pub bytes: Option<u64>,
    pub added_ms: Option<i64>,
    /// The folder it is in, said with the ones it is inside of.
    pub inside: String,
}

/// A file of a page that the drive does not have.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DriveFound {
    pub page: String,
    pub page_title: String,
    pub block: String,
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DriveAct {
    Rows { on: bool },
    Folder { parent: Option<String>, name: String },
    /// A folder or a file.
    Rename { id: String, name: String },
    Move { id: String, to: Option<String> },
    /// Of a folder only it goes: its files stay, outside.
    Drop { id: String },
    /// `#RRGGBB`.
    Paint { id: String, color: Option<String> },
    /// The files of these blocks, with their pages.
    Bring { blocks: Vec<DriveFound>, to: Option<String> },
}

fn read(text: &str) -> Res<DriveData> {
    DriveData::parse(text).context(folio_i18n::tr!("views-drive-raw-title"))
}

fn hex(c: i64) -> String {
    format!("#{:06X}", c & 0xFF_FFFF)
}

fn argb(c: &str) -> Res<i64> {
    let n = i64::from_str_radix(c.trim_start_matches('#'), 16)?;
    ensure!((0..=0xFF_FFFF).contains(&n), "not a colour");
    Ok(0xFF00_0000 | n)
}

fn look(d: &DriveData, folder: Option<&str>, find: &str) -> Drive {
    let here = d.valid_folder(folder);
    let l = if find.trim().is_empty() { d.list(here) } else { d.search(find.trim()) };
    let named = |f: &Folder| if f.name.is_empty() { folio_i18n::tr!("views-drive-no-name") } else { f.name.clone() };
    Drive {
        path: d.path(here).iter().enumerate().map(|(i, f)| DrivePlace { id: f.id.clone(), name: named(f), depth: i as u32 }).collect(),
        folders: l
            .folders
            .iter()
            .map(|f| {
                let (files, folders) = d.counts(Some(&f.id));
                DriveFolder { id: f.id.clone(), name: named(f), color: f.color.map(hex), files: files as u32, folders: folders as u32 }
            })
            .collect(),
        files: l
            .entries
            .iter()
            .map(|e| DriveFile {
                id: e.id.clone(),
                name: e.name.clone(),
                kind: e.file_type.name().into(),
                hash: attachment_hash_from_path(&e.url),
                way: Some(e.url.clone()).filter(|u| u.starts_with("https://") || u.starts_with("http://")),
                bytes: e.size,
                added_ms: e.added_ms,
                inside: d.path_label(d.entry_folder(e)),
            })
            .collect(),
        list: d.view == ViewType::List,
        total: d.entries.len() as u32,
    }
}

/// Where `id` can go: the folders, those of one after it, without itself nor what it has inside.
fn places(d: &DriveData, id: &str) -> Vec<DrivePlace> {
    fn walk(d: &DriveData, id: &str, at: Option<&str>, depth: u32, out: &mut Vec<DrivePlace>) {
        for f in d.list(at).folders {
            if f.id != id && depth < 32 {
                out.push(DrivePlace { id: f.id.clone(), name: d.path_label(Some(&f.id)).rsplit(" / ").next().unwrap_or_default().into(), depth });
                walk(d, id, Some(&f.id), depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(d, id, None, 0, &mut out);
    out
}

fn found(s: &Store, d: &DriveData) -> Res<Vec<DriveFound>> {
    let mut pages = Vec::new();
    for p in s.page_tree()? {
        pages.push((p.meta.id.clone(), p.meta.title.clone(), s.load_blocks(&p.meta.id)?));
    }
    Ok(dd::candidates(&pages, d).into_iter().map(|c| DriveFound { page: c.page_id, page_title: c.page_title, block: c.block_id, name: c.name, kind: c.kind }).collect())
}

/// Whether it changed.
fn act(s: &mut Store, page: &str, block: &str, d: &mut DriveData, what: DriveAct) -> Res<bool> {
    Ok(match what {
        DriveAct::Rows { on } => d.set_view(if on { ViewType::List } else { ViewType::Grid }),
        DriveAct::Folder { parent, name } => {
            d.add_folder(parent.as_deref(), &name);
            true
        }
        DriveAct::Rename { id, name } => d.rename_folder(&id, &name) || d.rename_entry(&id, &name),
        DriveAct::Move { id, to } => d.move_folder(&id, to.as_deref()) || d.move_entry(&id, to.as_deref()),
        DriveAct::Drop { id } => !d.delete_folder(&id).is_empty() || d.delete_entry(&id),
        DriveAct::Paint { id, color } => d.set_folder_color(&id, color.as_deref().map(argb).transpose()?),
        DriveAct::Bring { blocks, to } => {
            let mut any = false;
            for f in blocks {
                let Some(b) = s.load_blocks(&f.page)?.into_iter().find(|b| b.id == f.block) else { continue };
                let Some(url) = dd::block_address(&b) else { continue };
                let hash = attachment_hash_from_path(&url);
                let size = hash.as_deref().map(|h| s.attachment_info(h)).transpose()?.flatten().map(|i| i.size);
                let mut e = Entry::new(&f.name, &url, d.valid_folder(to.as_deref()).map(str::to_string), size, folio_store::notebooks::now_ms() as i64);
                (e.source_page, e.source_block) = (Some(f.page), Some(f.block));
                if let Some(h) = hash {
                    s.add_attachment_ref(&h, page, block)?;
                }
                d.entries.push(e);
                any = true;
            }
            any
        }
    })
}

#[uniffi::export]
impl Notebook {
    /// What `folder` holds (all of it, from the start, if `None`); with something in `find`, what is called so anywhere.
    pub fn drive(&self, page: String, block: String, folder: Option<String>, find: String) -> Result<Drive> {
        self.read(|s| Ok(look(&read(&block_of(s, &page, &block)?.text)?, folder.as_deref(), &find)))
    }

    pub fn drive_places(&self, page: String, block: String, id: String) -> Result<Vec<DrivePlace>> {
        self.read(|s| Ok(places(&read(&block_of(s, &page, &block)?.text)?, &id)))
    }

    /// The files of the pages that are not in it yet.
    pub fn drive_found(&self, page: String, block: String) -> Result<Vec<DriveFound>> {
        self.read(|s| found(s, &read(&block_of(s, &page, &block)?.text)?))
    }

    pub fn drive_act(&self, page: String, block: String, what: DriveAct) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let mut d = read(&b.text)?;
            if act(s, &page, &block, &mut d, what)? {
                s.edit_block_text(&page, &block, &b.text, &d.encode())?;
            }
            Ok(())
        })
    }

    /// The file at `path` goes into the notebook, and into `folder`.
    pub fn drive_add(&self, page: String, block: String, folder: Option<String>, path: String) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let mut d = read(&b.text)?;
            let (name, at, size) = crate::rich::keep_file(s, std::path::Path::new(&path))?;
            if let Some(h) = attachment_hash_from_path(&at) {
                s.add_attachment_ref(&h, &page, &block)?;
            }
            let to = d.valid_folder(folder.as_deref()).map(str::to_string);
            d.entries.push(Entry::new(&name, &at, to, Some(size), folio_store::notebooks::now_ms() as i64));
            s.edit_block_text(&page, &block, &b.text, &d.encode())?;
            Ok(())
        })
    }
}
