//! What is put in a page besides text: webs, other pages, the index, the way to a page.

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::emoji;
use folio_interop::code;
use folio_interop::page_embed::{self, EmbedSpec, Part};
use folio_store::attachments::attachment_hash_from_path;
use folio_store::{BlockPatch, Store};
use folio_web::preview;
use serde_json::{Map, Value};

use crate::Result;
use crate::notebook::Notebook;
use crate::page::{self, BlockRow};
use crate::props::Named;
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
pub(crate) fn ending(bytes: &[u8]) -> Option<&'static str> {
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

/// The least of the width a picture takes, as on the desktop.
pub const NARROW: f32 = 0.2;

/// A run of code with its colour: `keyword`, `string`, `number`, `comment`, `literal`, `type` or `removed`. Where it is,
/// counted as Kotlin counts letters.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CodeRun {
    pub start: u32,
    pub end: u32,
    pub look: String,
}

/// The languages a block of code can say it is in.
#[uniffi::export]
pub fn code_languages() -> Vec<Named> {
    code::LANGUAGES.iter().map(|(id, _)| Named { id: id.to_string(), name: code::language_label(id).to_string() }).collect()
}

/// Its name, also of one that is not in the list.
#[uniffi::export]
pub fn code_language(id: String) -> String {
    code::language_label(&id).to_string()
}

#[uniffi::export]
pub fn code_runs(language: String, text: String) -> Vec<CodeRun> {
    let (mut byte, mut unit) = (0, 0u32);
    let mut at = |to: usize| {
        unit += text[byte..to].encode_utf16().count() as u32;
        byte = to;
        unit
    };
    let look = |t: code::Tok| match t {
        code::Tok::Keyword => "keyword",
        code::Tok::String => "string",
        code::Tok::Number => "number",
        code::Tok::Comment => "comment",
        code::Tok::Literal => "literal",
        code::Tok::Type => "type",
        code::Tok::Removed => "removed",
    };
    code::highlight(&language, &text).into_iter().map(|t| CodeRun { start: at(t.range.start), end: at(t.range.end), look: look(t.tok).into() }).collect()
}

/// Whether what is pasted is several blocks written as Markdown.
#[uniffi::export]
pub fn is_markdown(text: String) -> bool {
    folio_interop::looks_like_markdown(&text)
}

/// A group of the emojis, with the one that names it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EmojiTab {
    pub name: String,
    pub glyph: String,
    pub all: Vec<String>,
}

#[uniffi::export]
pub fn emoji_tabs() -> Vec<EmojiTab> {
    // The first is that of the recent ones, which the phone keeps: here, those that are used most.
    emoji::CATEGORIES.iter().enumerate().map(|(i, c)| EmojiTab { name: c.label().into(), glyph: c.glyph.into(), all: if i == 0 { emoji::QUICK.iter().map(|e| e.to_string()).collect() } else { emoji::group_emojis(i).into_iter().map(Into::into).collect() } }).collect()
}

#[uniffi::export]
pub fn emoji_find(ask: String) -> Vec<String> {
    emoji::search(&ask, 200).into_iter().map(Into::into).collect()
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

    /// A song at the end of a page, with its name.
    pub fn add_song(&self, page: String, name: String, url: String, id: String) -> Result<()> {
        self.change(&page, None, |s| {
            ensure!(folio_music::spotify_ref(&url).is_some(), "not of Spotify");
            page::put_with(s, &page, None, "spotify", &name, &id, Map::from_iter([("url".to_string(), Value::from(url))]))?;
            Ok(())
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

    /// Markdown pasted after `after`, as blocks. The last one.
    pub fn paste_markdown(&self, page: String, after: Option<String>, text: String) -> Result<Option<String>> {
        self.change(&page, None, |s| {
            let all = s.load_blocks(&page)?;
            let mut last = after.clone().or_else(|| all.last().map(|b| b.id.clone()));
            let under = all.iter().find(|b| Some(&b.id) == after.as_ref()).map_or(0, |b| b.depth);
            let mut put = None;
            for mut b in folio_interop::markdown_to_blocks(&text) {
                b.id = folio_cloud_proto::Uuid::new_v4().to_string();
                b.depth += under;
                page::insert(s, &page, last.as_deref(), b.clone())?;
                last = Some(b.id.clone());
                put = Some(b.id);
            }
            if put.is_some() {
                drop_empty(s, &page, after.as_deref())?;
            }
            Ok(put)
        })
    }

    /// These blocks, or the whole page, as Markdown for another app.
    pub fn as_markdown(&self, page: String, blocks: Vec<String>) -> Result<String> {
        self.read(|s| {
            let mut all = folio_core::columns::gather(s.load_blocks(&page)?);
            all.retain(|b| blocks.is_empty() || blocks.contains(&b.id));
            Ok(folio_interop::blocks_to_markdown(&all))
        })
    }

    pub fn set_language(&self, page: String, block: String, language: String) -> Result<()> {
        self.put_extra(&page, &block, "code", "codeLanguage", Some(language.into()))
    }

    pub fn set_picture_width(&self, page: String, block: String, wide: f32) -> Result<()> {
        // Two decimals: 0.8, not 0.800000011920929.
        let w = (f64::from(wide.clamp(NARROW, 1.)) * 100.).round() / 100.;
        self.put_extra(&page, &block, "image", "imageWidth", (w < 1.).then(|| w.into()))
    }

    /// The icon of a callout.
    pub fn set_block_icon(&self, page: String, block: String, icon: Option<String>) -> Result<()> {
        self.put_extra(&page, &block, "callout", "icon", icon.map(Into::into))
    }

    /// A picture to be an icon: how it is called. It is small, or it is not one.
    pub fn keep_icon(&self, bytes: Vec<u8>) -> Result<String> {
        let end = ending(&bytes).with_context(|| folio_i18n::tr("mobile-picture-none"))?;
        self.write(|s| crate::more::store_picture(s, &bytes, &format!("icon.{end}")))
    }

    /// The pictures this notebook has as icons already.
    pub fn picture_icons(&self) -> Result<Vec<String>> {
        self.read(|s| s.picture_icons())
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

impl Notebook {
    fn put_extra(&self, page: &str, block: &str, kind: &str, key: &str, value: Option<Value>) -> Result<()> {
        self.change(page, None, |s| {
            let b = block_of(s, page, block)?;
            ensure!(b.kind == kind, "it is another kind of block");
            let mut extra = b.extra;
            match value {
                Some(v) => extra.insert(key.into(), v),
                None => extra.remove(key),
            };
            s.update_block_fields(page, block, &BlockPatch { extra: Some(extra), ..Default::default() })?;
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
        // «🌱» is two of the letters Kotlin counts.
        let runs = code_runs("rust".into(), "// 🌱\nfn a() {}".into());
        assert_eq!(runs.iter().map(|r| (r.start, r.end, r.look.as_str())).collect::<Vec<_>>()[..2], [(0, 5, "comment"), (6, 8, "keyword")]);
        assert!(emoji_find("cohete".into()).contains(&"🚀".to_string()) && emoji_tabs().iter().all(|t| !t.all.is_empty()));
    }
}
