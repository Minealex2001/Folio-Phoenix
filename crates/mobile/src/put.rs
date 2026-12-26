//! What is put in a page besides text: webs, other pages, the index, the way to a page.

use anyhow::{Context as _, Result as Res, ensure};
use folio_interop::page_embed::{self, EmbedSpec, Part};
use folio_store::attachments::attachment_hash_from_path;
use folio_store::{BlockPatch, Store};
use folio_web::preview;
use serde_json::{Map, Value};

use crate::Result;
use crate::notebook::Notebook;
use crate::page::{self, BlockRow};
use crate::rich::block_of;

/// The most blocks of another page that are shown inside one.
const MOST: usize = 60;

/// Another page, as it is seen inside one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Embedded {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
    /// The heading or the kind of block, when it is only a part.
    pub part: Option<String>,
    pub rows: Vec<BlockRow>,
    /// There are more than these.
    pub more: bool,
    pub expanded: bool,
}

/// A picture that was at an address.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WebPicture {
    pub bytes: Vec<u8>,
    pub name: String,
}

/// What was typed as an address, as it is opened. `None`: it is not one.
#[uniffi::export]
pub fn web_address(typed: String) -> Option<String> {
    preview::typed_address(&typed)
}

/// The kind of picture these bytes are, if Android draws it.
fn ending(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xFF, 0xD8, 0xFF, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'B', b'M', ..] => "bmp",
        [0, 0, 1, 0, ..] => "ico",
        _ => return None,
    })
}

/// The picture at `url`. It goes to the network: not on the thread of the notebook.
#[uniffi::export]
pub fn web_picture(url: String) -> Result<WebPicture> {
    let bytes = preview::picture(&url).map_err(|_| anyhow::anyhow!(folio_i18n::tr("mobile-picture-none")))?;
    let end = ending(&bytes).with_context(|| folio_i18n::tr("mobile-picture-none"))?;
    Ok(WebPicture { bytes, name: format!("web.{end}") })
}

/// Today as it is written in a text.
#[uniffi::export]
pub fn today_words(today: String) -> String {
    // With its year always: the page will be read in another one.
    folio_interop::dates::short_date(crate::more::day(&today), i64::MIN)
}

/// The empty paragraph something was put after goes: it was only where to put it.
pub fn drop_empty(s: &mut Store, page: &str, after: Option<&str>) -> Res<()> {
    let Some(a) = after else { return Ok(()) };
    if s.load_blocks(page)?.iter().any(|b| b.id == a && b.kind == "paragraph" && b.text.trim().is_empty()) {
        s.delete_block(page, a)?;
    }
    Ok(())
}

#[uniffi::export]
impl Notebook {
    /// A web as a card (`bookmark`) or shown (`embed`). What a card says of it comes with [`Notebook::keep_web`].
    pub fn add_web(&self, page: String, after: Option<String>, kind: String, url: String, id: String) -> Result<()> {
        self.change(&page, None, |s| {
            ensure!(matches!(kind.as_str(), "bookmark" | "embed"), "not a web");
            ensure!(preview::is_http_url(&url), "not an address");
            let text = if kind == "bookmark" { preview::host_of(&url).unwrap_or(&url).to_string() } else { String::new() };
            let extra = Map::from_iter([("url".to_string(), Value::from(url))]);
            page::put_with(s, &page, after.as_deref(), &kind, &text, &id, extra)?;
            drop_empty(s, &page, after.as_deref())
        })
    }

    /// Ask the web of a bookmark, once, for its title, what it is about, its icon and its picture, and keep them.
    /// It goes to the network: not on the thread of the notebook.
    pub fn keep_web(&self, page: String, block: String) -> Result<()> {
        let of = |b: &folio_core::Block| b.extra.get("url").and_then(Value::as_str).map(str::to_string);
        let Some(url) = self.read(|s| Ok(of(&block_of(s, &page, &block)?)))? else { return Ok(()) };
        let got = match preview::keep(&url, |b| ending(b).is_some()) {
            Ok(k) => k,
            Err(e) => {
                folio_log::debug("phone: a web said nothing of itself", &[("host", folio_log::text(preview::host_for_log(&url))), ("error", folio_log::text(e.to_string()))]);
                return Ok(());
            }
        };
        self.write(|s| {
            let b = block_of(s, &page, &block)?;
            // Changed to another one meanwhile.
            if of(&b).as_deref() != Some(url.as_str()) {
                return Ok(());
            }
            let mut extra = b.extra.clone();
            let mut keep = |s: &mut Store, key: &str, bytes: Option<Vec<u8>>| -> Res<()> {
                extra.remove(key);
                if let Some((bytes, end)) = bytes.and_then(|b| ending(&b).map(|e| (b, e))) {
                    let path = crate::more::store_picture(s, &bytes, &format!("web.{end}"))?;
                    if let Some(h) = attachment_hash_from_path(&path) {
                        s.add_attachment_ref(&h, &page, &block)?;
                    }
                    extra.insert(key.into(), path.into());
                }
                Ok(())
            };
            keep(s, "image", got.image)?;
            keep(s, "icon", got.icon)?;
            match got.preview.detail {
                Some(d) => extra.insert("description".into(), d.into()),
                None => extra.remove("description"),
            };
            let untitled = b.text.trim().is_empty() || Some(b.text.as_str()) == preview::host_of(&url);
            let text = got.preview.title.filter(|_| untitled);
            s.update_block_fields(&page, &block, &BlockPatch { text, extra: Some(extra), ..Default::default() })?;
            Ok(())
        })
    }

    /// Another page, inside this one.
    pub fn add_page_embed(&self, page: String, after: Option<String>, of: String, id: String) -> Result<()> {
        self.change(&page, None, |s| {
            page::put(s, &page, after.as_deref(), page_embed::KIND, &EmbedSpec::for_page(&of, &Part::Whole).encode(), &id)?;
            drop_empty(s, &page, after.as_deref())
        })
    }

    /// A new page under this one, and the block that leads to it. The page.
    pub fn add_child(&self, page: String, after: Option<String>, id: String) -> Result<String> {
        self.change(&page, None, |s| {
            let child = s.create_page(Some(&page), "")?.id;
            page::put(s, &page, after.as_deref(), "child_page", &child, &id)?;
            drop_empty(s, &page, after.as_deref())?;
            Ok(child)
        })
    }

    /// What the page a block shows has. `None`: it is not there, or it is this one.
    pub fn embedded(&self, page: String, block: String) -> Result<Option<Embedded>> {
        self.read(|s| {
            let spec = EmbedSpec::parse(&block_of(s, &page, &block)?.text);
            let Some(of) = spec.page_id().filter(|p| *p != page).map(str::to_string) else { return Ok(None) };
            let Some(row) = s.page_tree()?.into_iter().find(|e| e.meta.id == of) else { return Ok(None) };
            let all = s.load_blocks(&of)?;
            let part = spec.part();
            let Some(range) = page_embed::part_range(&all, &part) else { return Ok(None) };
            let more = range.len() > MOST;
            Ok(Some(Embedded {
                page: of,
                title: row.meta.title.clone(),
                icon: crate::more::icon(row.meta.emoji.clone()),
                part: page_embed::part_label(&all, &part),
                rows: page::rows(&all[range.start..range.end.min(range.start + MOST)], false),
                more,
                expanded: spec.expanded(),
            }))
        })
    }

    pub fn expand_embed(&self, page: String, block: String, on: bool) -> Result<()> {
        self.write(|s| {
            let b = block_of(s, &page, &block)?;
            let mut spec = EmbedSpec::parse(&b.text);
            spec.set_expanded(on);
            s.update_block_fields(&page, &block, &BlockPatch { text: Some(spec.encode()), ..Default::default() })?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_picture_is() {
        assert_eq!(ending(b"\x89PNG\r\n\x1a\n"), Some("png"));
        assert_eq!(ending(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(ending(b"<html>"), None);
        assert_eq!(today_words("2026-12-26".into()), "26 de diciembre de 2026");
        assert_eq!(web_address("folio.com.es/a".into()).as_deref(), Some("https://folio.com.es/a"));
        assert_eq!(web_address("dos palabras.es".into()), None);
    }
}
