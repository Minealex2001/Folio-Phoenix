//! The blocks of a page that are more than words: files, tables, databases, columns and what is drawn from a source.

use std::io::copy;
use std::path::Path;

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_core::table::Table;
use folio_formula::{Lang, Palette, Rgba};
use folio_store::Store;
use folio_store::attachments::attachment_hash_from_path;
use serde_json::{Map, Value};

use crate::Result;
use crate::notebook::Notebook;
use crate::page;

pub fn block_of(s: &Store, page: &str, block: &str) -> Res<Block> {
    s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the block is gone")
}

// ------------------------------------------------------------------------------------------------ files

/// The kind of block a file of this name is, as on the desktop.
fn kind_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => "image",
        "mp3" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "flac" | "opus" | "wma" => "audio",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" => "video",
        _ => "file",
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FileLook {
    pub bytes: u64,
    /// It is in this phone; otherwise it is still on its way.
    pub here: bool,
}

/// The name, the address in the notebook and the size of the file at `path`, which is now in it.
pub fn keep_file(s: &mut Store, path: &Path) -> Res<(String, String, u64)> {
    let name = path.file_name().and_then(|n| n.to_str()).context("no name")?;
    let a = s.add_attachment_file(path)?;
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let at = ext.map_or_else(|| format!("attachments/{}", a.hash), |e| format!("attachments/{}.{e}", a.hash));
    let size = s.attachment_info(&a.hash)?.map_or(0, |i| i.size);
    Ok((name.into(), at, size))
}

fn put_file(s: &mut Store, page: &str, after: Option<&str>, path: &Path, id: &str) -> Res<()> {
    let (name, at, _) = keep_file(s, path)?;
    match kind_of(&name) {
        "image" => page::put(s, page, after, "image", &at, id),
        kind => page::put_with(s, page, after, kind, &name, id, Map::from_iter([("url".to_string(), Value::from(at))])),
    }
}

// ------------------------------------------------------------------------------------------------ tables

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Grid {
    pub cols: u32,
    /// Every row has `cols` cells, with Folio's inline marks.
    pub rows: Vec<Vec<String>>,
    /// The first row is that of the names.
    pub header: bool,
}

/// What is done to a table besides writing in it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum GridAct {
    /// An empty one that becomes row `at`.
    AddRow { at: u32 },
    AddCol { at: u32 },
    DropRow { at: u32 },
    DropCol { at: u32 },
}

// ------------------------------------------------------------------------------------------------- drawn

/// `0xAARRGGBB`, as Android says them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Inks {
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub background: u32,
    pub surface: u32,
    pub border: u32,
    pub dark: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Drawing {
    pub png: Vec<u8>,
    /// Its size before the scale.
    pub width: f32,
    pub height: f32,
}

/// An equation (LaTeX) or a diagram (Mermaid). What is wrong with it, if it cannot be drawn.
#[uniffi::export]
pub fn draw_source(diagram: bool, source: String, em: f32, scale: f32, inks: Inks) -> Result<Drawing> {
    let c = |v: u32| Rgba::new((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8);
    let pal = Palette { text: c(inks.text), muted: c(inks.muted), accent: c(inks.accent), background: c(inks.background), surface: c(inks.surface), border: c(inks.border), dark: inks.dark };
    let lang = if diagram { Lang::Mermaid } else { Lang::Tex { display: true } };
    let src = folio_formula::clean_source(lang, &source);
    let (r, b) = folio_formula::render(lang, src, em, &pal, Some(scale)).map_err(|p| anyhow::anyhow!(p.summary()))?;
    let png = b.and_then(|b| b.to_png()).context("nothing to draw")?;
    Ok(Drawing { png, width: r.width, height: r.height })
}

#[uniffi::export]
impl Notebook {
    /// `None`: nobody knows of it here yet.
    pub fn file(&self, hash: String) -> Result<Option<FileLook>> {
        self.read(|s| Ok(s.attachment_info(&hash)?.map(|i| FileLook { bytes: i.size, here: s.open_attachment_reader(&hash).is_ok() })))
    }

    /// Written whole, and readable, at `path`: for another app to open.
    pub fn file_out(&self, hash: String, path: String) -> Result<()> {
        self.read(|s| {
            let mut from = s.open_attachment_reader(&hash)?;
            let mut to = std::fs::File::create(&path)?;
            copy(&mut from, &mut to)?;
            Ok(())
        })
    }

    /// The file at `path`, a block called `id` after `after` or at the end.
    pub fn add_file(&self, page: String, after: Option<String>, path: String, id: String) -> Result<()> {
        self.change(&page, None, |s| {
            put_file(s, &page, after.as_deref(), Path::new(&path), &id)?;
            crate::put::drop_empty(s, &page, after.as_deref())
        })
    }

    /// The file at `path` that another app shared, at the end of `page` or of the inbox. Says which page.
    pub fn keep_file(&self, page: Option<String>, path: String) -> Result<String> {
        let page = page.map_or_else(|| self.inbox_page(), Ok)?;
        self.change(&page, None, |s| put_file(s, &page, None, Path::new(&path), &folio_cloud_proto::Uuid::new_v4().to_string()))?;
        Ok(page)
    }

    pub fn grid(&self, page: String, block: String) -> Result<Grid> {
        self.read(|s| {
            let t = Table::parse(&block_of(s, &page, &block)?.text);
            Ok(Grid { cols: t.cols as u32, header: t.header, rows: t.rows })
        })
    }

    /// A cell that said `base` says `text`.
    pub fn grid_write(&self, page: String, block: String, row: u32, col: u32, base: String, text: String) -> Result<()> {
        self.change(&page, Some(&format!("{block}/{row}/{col}")), |s| {
            let b = block_of(s, &page, &block)?;
            let mut t = Table::parse(&b.text);
            let now = t.cell(row as usize, col as usize).to_string();
            if t.set_cell(row as usize, col as usize, &folio_store::merge::merge_block_text("paragraph", &base, &now, &text)) {
                s.edit_block_text(&page, &block, &b.text, &t.encode())?;
            }
            Ok(())
        })
    }

    pub fn grid_act(&self, page: String, block: String, what: GridAct) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let mut t = Table::parse(&b.text);
            match what {
                GridAct::AddRow { at } => t.insert_row(at as usize),
                GridAct::AddCol { at } => t.insert_col(at as usize),
                GridAct::DropRow { at } => ensure!(t.remove_row(at as usize), "the last row"),
                GridAct::DropCol { at } => ensure!(t.remove_col(at as usize), "the last column"),
            }
            s.edit_block_text(&page, &block, &b.text, &t.encode())?;
            Ok(())
        })
    }
}

/// The attachment a file, a sound or a film is.
pub fn file_of(b: &Block) -> Option<String> {
    if !matches!(b.kind.as_str(), "file" | "audio" | "video") {
        return None;
    }
    b.extra.get("url").and_then(Value::as_str).and_then(attachment_hash_from_path).or_else(|| attachment_hash_from_path(&b.text))
}

/// Where a block that is a way to somewhere goes.
pub fn way_of(b: &Block) -> Option<String> {
    if b.kind == "pageEmbed" {
        let v: Value = serde_json::from_str(&b.text).ok()?;
        return v.get("pageId")?.as_str().filter(|p| !p.trim().is_empty()).map(|p| format!("folio://open/{p}"));
    }
    if b.kind == "child_page" {
        return Some(b.text.trim()).filter(|p| !p.is_empty()).map(|p| format!("folio://open/{p}"));
    }
    // A picture that was left where it is, on the web.
    if b.kind == "image" {
        return Some(b.text.trim()).filter(|u| u.starts_with("https://") || u.starts_with("http://")).map(str::to_string);
    }
    if !matches!(b.kind.as_str(), "bookmark" | "embed" | "spotify" | "systemMedia" | "file" | "audio" | "video") {
        return None;
    }
    b.extra.get("url").and_then(Value::as_str).filter(|u| u.starts_with("https://") || u.starts_with("http://")).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_equation_is_drawn() {
        let inks = Inks { text: 0xFFFFFFFF, muted: 0xFF888888, accent: 0xFF8FA86E, background: 0xFF000000, surface: 0xFF111111, border: 0xFF333333, dark: true };
        let d = draw_source(false, r"\frac{a}{b}".into(), 18., 2., inks.clone()).unwrap();
        assert!(d.png.starts_with(b"\x89PNG") && d.width > 1.);
        assert!(draw_source(false, r"\frac{a".into(), 18., 2., inks.clone()).is_err());
        assert!(draw_source(true, "graph TD; A-->B".into(), 16., 2., inks).is_ok());
    }
}
