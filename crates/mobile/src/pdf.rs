//! Files seen inside a page: which ones, and PDFs (`folio-pdf`). Films and sounds are played by Android (`Media.kt`).

use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_i18n::tr;
use folio_pdf::{Doc, Mark, PageText, Rect};
use folio_store::{BlockPatch, attachment_hash_from_path};
use serde_json::{Map, Value};

use crate::notebook::Notebook;
use crate::page;
use crate::{Problem, Result};

/// As the desktop's (`media_host.rs`): not said, a film or a sound is seen in the page and a PDF is not.
const KEY: &str = "inPage";
/// Larger than this does not fit in the memory of a phone: it opens with another application.
const MAX_BYTES: u64 = 120 << 20;

fn address(b: &Block) -> &str {
    b.extra.get("url").and_then(Value::as_str).unwrap_or("").trim()
}

fn is_pdf(b: &Block) -> bool {
    let named = |n: &str| n.to_lowercase().ends_with(".pdf");
    b.kind == "file" && attachment_hash_from_path(address(b)).is_some() && (named(address(b)) || named(&b.text))
}

fn is_movie(b: &Block) -> bool {
    matches!(b.kind.as_str(), "video" | "audio") && attachment_hash_from_path(address(b)).is_some()
}

/// `None`: it is only a card.
pub fn seen(b: &Block) -> Option<bool> {
    (is_pdf(b) || is_movie(b)).then(|| b.extra.get(KEY).and_then(Value::as_bool).unwrap_or(is_movie(b)))
}

/// In points, as every measure here.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PdfSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PdfBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Four bytes a pixel, as a bitmap of Android has them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PdfPicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Once that something is written: a box for each line it takes.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PdfHit {
    pub page: u32,
    pub boxes: Vec<PdfBox>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PdfPick {
    pub text: String,
    pub boxes: Vec<PdfBox>,
}

/// What people left on it.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PdfMarks {
    pub marks: u32,
    pub notes: u32,
}

fn boxes(all: &[Rect]) -> Vec<PdfBox> {
    all.iter().map(|r| PdfBox { x: r.x, y: r.y, w: r.w, h: r.h }).collect()
}

/// One that is open. Nothing here waits for the notebook, but all of it takes its time.
#[derive(uniffi::Object)]
pub struct Pdf {
    doc: Doc,
    text: OnceLock<Vec<PageText>>,
    marks: OnceLock<Vec<Mark>>,
}

impl Pdf {
    fn text(&self) -> &[PageText] {
        self.text.get_or_init(|| (0..self.doc.len()).map(|i| self.doc.text(i)).collect())
    }

    fn left(&self) -> &[Mark] {
        self.marks.get_or_init(|| self.doc.marks())
    }

    /// What goes to the page: the marks, or all the text.
    fn written(&self, marks: bool) -> Vec<(&'static str, String)> {
        if marks {
            folio_pdf::written(self.left(), |page| tr!("media-pdf-at-page", page = page))
        } else {
            self.text().iter().flat_map(|t| t.paragraphs()).map(|p| ("paragraph", folio_pdf::as_is(&p))).collect()
        }
    }
}

#[uniffi::export]
impl Pdf {
    /// Of each page.
    pub fn sizes(&self) -> Vec<PdfSize> {
        (0..self.doc.len()).map(|i| self.doc.size(i)).map(|(width, height)| PdfSize { width, height }).collect()
    }

    /// Page `page` (from 0), `scale` pixels a point. `None`: it cannot be drawn.
    pub fn draw(&self, page: u32, scale: f32) -> Option<PdfPicture> {
        let mut p = self.doc.draw(page as usize, scale).ok()?;
        p.bgra.chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
        Some(PdfPicture { width: p.width, height: p.height, rgba: p.bgra })
    }

    pub fn find(&self, words: String) -> Vec<PdfHit> {
        self.text().iter().enumerate().flat_map(|(i, t)| t.find(&words).into_iter().map(move |b| PdfHit { page: i as u32, boxes: boxes(&b) })).collect()
    }

    /// What a finger chooses from one point of a page to another. `None`: there are no letters.
    pub fn pick(&self, page: u32, from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> Option<PdfPick> {
        let (text, all) = self.text().get(page as usize)?.between((from_x, from_y), (to_x, to_y));
        (!text.trim().is_empty()).then(|| PdfPick { text: text.trim().into(), boxes: boxes(&all) })
    }

    pub fn left_on_it(&self) -> PdfMarks {
        let notes = self.left().iter().filter(|m| m.kind == folio_pdf::MarkKind::Note).count() as u32;
        PdfMarks { marks: self.left().len() as u32 - notes, notes }
    }
}

#[uniffi::export]
impl Notebook {
    /// «Ver en la página» or «Como archivo».
    pub fn see_in_page(&self, page: String, block: String, on: bool) -> Result<()> {
        self.change(&page, None, |s| {
            let b = s.load_blocks(&page)?.into_iter().find(|b| b.id == block).context("the block is gone")?;
            let was = seen(&b).context("it cannot be seen in the page")?;
            if was == on {
                return Ok(());
            }
            let mut extra = b.extra;
            extra.remove(KEY);
            if on == (b.kind == "file") {
                extra.insert(KEY.into(), on.into());
            }
            s.update_block_fields(&page, &block, &BlockPatch { extra: Some(extra), ..Default::default() })?;
            Ok(())
        })
    }

    /// Read whole and opened. It takes its time.
    pub fn pdf(&self, hash: String) -> Result<Arc<Pdf>> {
        let bytes = self.read(|s| {
            let size = s.attachment_info(&hash)?.map_or(0, |i| i.size);
            ensure!(size <= MAX_BYTES, "too large to be seen here: {size}");
            let mut out = Vec::with_capacity(size as usize);
            std::io::Read::read_to_end(&mut s.open_attachment_reader(&hash)?, &mut out)?;
            Ok(out)
        })?;
        match Doc::open(bytes) {
            Ok(doc) => Ok(Arc::new(Pdf { doc, text: OnceLock::new(), marks: OnceLock::new() })),
            Err(e) => {
                folio_log::warn("pdf: could not open a file", &[("error", folio_log::err(&e))]);
                Err(Problem::Other { text: if e == folio_pdf::Problem::Locked { tr!("media-pdf-locked") } else { tr!("media-pdf-damaged") } })
            }
        }
    }

    /// Its marks, or all its text, under block `block`. How many blocks were written.
    pub fn bring_pdf(&self, page: String, block: String, pdf: Arc<Pdf>, marks: bool) -> Result<u32> {
        let all = pdf.written(marks);
        self.change(&page, None, |s| -> Res<u32> {
            let mut after = block;
            for (kind, text) in &all {
                let id = folio_cloud_proto::Uuid::new_v4().to_string();
                page::put_with(s, &page, Some(&after), kind, text, &id, Map::new())?;
                after = id;
            }
            Ok(all.len() as u32)
        })
    }
}
