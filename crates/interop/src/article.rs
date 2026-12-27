//! The article of a web page as a page of the notebook, with its address and the day in its properties. Whoever
//! downloads it (`folio-web`) is somebody else.

use std::collections::HashMap;

use anyhow::{Result, anyhow};
use folio_i18n::tr;
use folio_store::Store;
use serde_json::{Value, json};

/// What was read.
#[derive(Clone, Debug)]
pub struct Article {
    pub url: String,
    pub site: String,
    pub title: String,
    pub byline: Option<String>,
    pub markdown: String,
}

/// The page that was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub id: String,
    pub title: String,
}

/// Make the page in `store`. `images`: what was downloaded, and a file name for it, by the address the Markdown uses. `day_ms`: today (UTC midnight).
pub fn save(store: &mut Store, parent: Option<&str>, art: &Article, images: &HashMap<String, (Vec<u8>, String)>, day_ms: i64) -> Result<Saved> {
    let title = [art.title.trim(), art.site.trim()].into_iter().find(|t| !t.is_empty()).unwrap_or(&tr!("views-web-default-title")).to_string();
    let mut blocks = crate::markdown_to_blocks(&art.markdown);
    let page = store.create_page(parent, &title)?;
    let r = (|| -> Result<()> {
        // Pictures: the block's address (its text, or `url` when it has a caption) becomes the attachment path.
        let mut paths: HashMap<&str, (String, String)> = HashMap::new();
        for (u, (bytes, name)) in images {
            if let Ok(s) = store.add_attachment_bytes(bytes, Some(name), None) {
                paths.insert(u.as_str(), (s.v1_relative_path(), s.hash));
            }
        }
        let mut refs: Vec<(usize, String)> = Vec::new();
        for (i, b) in blocks.iter_mut().enumerate().filter(|(_, b)| b.kind == "image") {
            let from_extra = b.extra.get("url").and_then(Value::as_str).map(str::to_string);
            let addr = from_extra.clone().unwrap_or_else(|| b.text.clone());
            if let Some((path, hash)) = paths.get(addr.as_str()) {
                if from_extra.is_some() {
                    b.extra.insert("url".into(), Value::String(path.clone()));
                } else {
                    b.text = path.clone();
                }
                refs.push((i, hash.clone()));
            }
        }
        let first = format!("{}_b0", page.id);
        let mut prev = first.clone();
        let mut ids = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            if i == 0 {
                let patch = folio_store::BlockPatch { text: Some(b.text.clone()), kind: Some(b.kind.clone()), depth: Some(b.depth), checked: Some(b.checked), extra: Some(b.extra.clone()) };
                store.update_block_fields(&page.id, &first, &patch)?;
                ids.push(first.clone());
            } else {
                let ins = store.insert_block(&page.id, Some(&prev), None, b)?;
                prev = ins.id.clone();
                ids.push(ins.id);
            }
        }
        for (i, hash) in refs {
            store.add_attachment_ref(&hash, &page.id, &ids[i])?;
        }
        let props = json!([
            { "id": "web-source", "name": tr!("views-web-prop-source"), "type": "url", "value": art.url },
            { "id": "web-saved", "name": tr!("views-web-prop-saved"), "type": "date", "value": day_ms },
        ]);
        store.set_page_field(&page.id, "properties", Some(props))?;
        let about = art.byline.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(art.site.trim());
        store.set_page_field(&page.id, "description", Some(Value::String(about.to_string())))?;
        Ok(())
    })();
    if let Err(e) = r {
        // Nothing half made stays behind.
        let _ = store.trash_page(&page.id);
        return Err(anyhow!("{e:#}"));
    }
    Ok(Saved { id: page.id, title })
}


#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::StoreOptions;

    fn art(md: &str) -> Article {
        Article {
            url: "https://example.org/a".into(),
            site: "example.org".into(),
            title: "Un artículo".into(),
            byline: None,
            markdown: md.into(),
        }
    }

    #[test]
    fn markdown_becomes_a_page_with_properties_and_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.db"), StoreOptions::default()).unwrap();
        let parent = s.create_page(None, "Padre").unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(1u32.to_be_bytes());
        png.extend(1u32.to_be_bytes());
        png.extend([8, 2, 0, 0, 0]);
        let imgs = HashMap::from([("https://example.org/i.png".to_string(), (png, "image.png".to_string()))]);
        let a = art("# Hola\n\nTexto **fuerte**.\n\n![Pie](https://example.org/i.png)\n\n![](https://example.org/otra.png)\n");
        let saved = save(&mut s, Some(&parent.id), &a, &imgs, 86_400_000 * 5).unwrap();
        assert_eq!(saved.title, "Un artículo");
        let meta = s.page_meta(&saved.id).unwrap().unwrap();
        assert_eq!(meta.parent_id.as_deref(), Some(parent.id.as_str()));
        assert_eq!(meta.extra["description"], "example.org");
        assert_eq!(meta.extra["properties"][0]["value"], "https://example.org/a");
        assert_eq!(meta.extra["properties"][1]["value"], 86_400_000 * 5);
        let blocks = s.load_blocks(&saved.id).unwrap();
        assert_eq!(blocks[0].kind, "h1");
        let imgs: Vec<_> = blocks.iter().filter(|b| b.kind == "image").collect();
        assert_eq!(imgs.len(), 2);
        // The downloaded one points at the attachment (and is referenced); the other keeps its address.
        let url = imgs[0].extra["url"].as_str().unwrap();
        let hash = folio_store::attachment_hash_from_path(url).expect("attachment path");
        assert_eq!(s.attachment_refs(&hash).unwrap().len(), 1);
        assert_eq!(imgs[1].text, "https://example.org/otra.png");
    }

    #[test]
    fn title_falls_back_to_the_site() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.db"), StoreOptions::default()).unwrap();
        let mut a = art("Solo texto.");
        a.title = "  ".into();
        assert_eq!(save(&mut s, None, &a, &HashMap::new(), 0).unwrap().title, "example.org");
    }
}
