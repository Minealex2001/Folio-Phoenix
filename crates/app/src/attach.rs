//! Pictures and the store: reading the bytes of an image block's source and
//! adding pasted / dropped pictures as attachments.
//!
//! Everything here is blocking and meant to run on a background thread; the
//! store work itself runs on the writer thread (`WriterHandle::run_job`), the
//! only owner of the store connection. Nothing touches the UI thread.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use folio_store::Store;
use gpui::ImageFormat;

use crate::image::{self, MAX_BYTES, Source};
use crate::writer::WriterHandle;

/// How long a background caller waits for the writer thread.
const WAIT: Duration = Duration::from_secs(60);

/// What was stored for a new picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub hash: String,
    /// The `attachments/<hash>.<ext>` path the image block holds in its text.
    pub path: String,
}

/// A picture ready to draw.
pub struct Loaded {
    pub image: Arc<gpui::Image>,
    pub size: Option<(u32, u32)>,
}

pub fn format_of(b: &[u8]) -> Option<ImageFormat> {
    Some(match image::extension_for(b) {
        _ if image::natural_size(b).is_none() && !b.starts_with(b"\x89PNG") => return None,
        "png" => ImageFormat::Png,
        "jpg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        _ => return None,
    })
}

/// Turn bytes into a drawable image (cheap: decoding happens later, in GPUI's loader).
pub fn loaded_from_bytes(bytes: Vec<u8>) -> Result<Loaded> {
    let Some(format) = format_of(&bytes) else { bail!("not a picture Folio can show") };
    let size = image::natural_size(&bytes);
    Ok(Loaded { image: Arc::new(gpui::Image::from_bytes(format, bytes)), size })
}

// ---------------------------------------------------------------- store side

/// Store `bytes` as an attachment (`name` gives the extension) and return its block text.
pub fn add_bytes(store: &mut Store, bytes: &[u8], name: Option<&str>) -> Result<Stored> {
    if bytes.len() as u64 > MAX_BYTES {
        bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
    }
    let owned_name;
    let name = match name {
        Some(n) if !n.is_empty() => n,
        _ => {
            owned_name = format!("image.{}", image::extension_for(bytes));
            &owned_name
        }
    };
    let info = store.add_attachment_bytes(bytes, Some(name), None)?;
    Ok(Stored { path: info.v1_relative_path(), hash: info.hash })
}

/// Store the file at `path` (streamed by the store, never read whole).
pub fn add_file(store: &mut Store, path: &Path) -> Result<Stored> {
    let len = std::fs::metadata(path)?.len();
    if len > MAX_BYTES {
        bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
    }
    let info = store.add_attachment_file(path)?;
    Ok(Stored { path: info.v1_relative_path(), hash: info.hash })
}

/// Bytes of the attachment `hash`, or of the one a v1 path (`attachments/<uuid>.png`) names.
pub fn read_source(store: &Store, source: &Source) -> Result<Vec<u8>> {
    let hash = match source {
        Source::Attachment(h) => h.clone(),
        Source::V1Path(p) => {
            let name = p.strip_prefix("attachments/").unwrap_or(p);
            store
                .list_attachments()?
                .into_iter()
                .find(|a| a.original_name.as_deref() == Some(name) || a.v1_relative_path() == *p)
                .map(|a| a.hash)
                .ok_or_else(|| anyhow!("attachment {p} is not in the notebook"))?
        }
        _ => bail!("not an attachment"),
    };
    if store.attachment_info(&hash)?.is_some_and(|i| i.size > MAX_BYTES) {
        bail!("the picture is too large to show");
    }
    store.read_attachment(&hash)
}

// ---------------------------------------------------------------- background callers

fn on_writer<T: Send + 'static>(
    writer: &WriterHandle,
    f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = channel();
    if !writer.run_job(move |s| {
        let _ = tx.send(f(s));
    }) {
        bail!("the notebook is closed");
    }
    rx.recv_timeout(WAIT).map_err(|_| anyhow!("timed out talking to the store"))?
}

/// Get the picture a block points at. Blocking: run it off the UI thread.
pub fn fetch(source: &Source, writer: Option<&WriterHandle>) -> Result<Loaded> {
    match source {
        Source::Attachment(_) | Source::V1Path(_) => {
            let writer = writer.ok_or_else(|| anyhow!("no notebook open"))?;
            let src = source.clone();
            let bytes = on_writer(writer, move |s| read_source(s, &src))?;
            loaded_from_bytes(bytes)
        }
        Source::File(p) => {
            let path = Path::new(p);
            if !path.is_absolute() {
                bail!("relative file paths are not supported");
            }
            if std::fs::metadata(path)?.len() > MAX_BYTES {
                bail!("the picture is too large to show");
            }
            loaded_from_bytes(std::fs::read(path)?)
        }
        Source::Remote(_) => bail!("remote pictures are not downloaded yet"),
        Source::Empty => bail!("no picture"),
    }
}

/// Where a new picture comes from.
pub enum Incoming {
    Bytes { bytes: Vec<u8>, name: Option<String> },
    File(std::path::PathBuf),
}

/// Store a pasted / dropped picture. Blocking: run it off the UI thread.
pub fn store_incoming(writer: &WriterHandle, incoming: Incoming) -> Result<(Stored, Loaded)> {
    match incoming {
        Incoming::Bytes { bytes, name } => {
            let loaded = loaded_from_bytes(bytes.clone())?;
            let stored = on_writer(writer, move |s| add_bytes(s, &bytes, name.as_deref()))?;
            Ok((stored, loaded))
        }
        Incoming::File(path) => {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !image::is_image_name(name) {
                bail!("{name} is not a picture");
            }
            let len = std::fs::metadata(&path)?.len();
            if len > MAX_BYTES {
                bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
            }
            let loaded = loaded_from_bytes(std::fs::read(&path)?)?;
            let p = path.clone();
            let stored = on_writer(writer, move |s| add_file(s, &p))?;
            Ok((stored, loaded))
        }
    }
}

/// Record that block `block_id` of `page_id` uses attachment `hash` (fire and forget).
pub fn record_ref(writer: &WriterHandle, hash: String, page_id: String, block_id: String) {
    writer.run_job(move |s| {
        let _ = s.add_attachment_ref(&hash, &page_id, &block_id);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::StoreOptions;

    pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        v.extend(w.to_be_bytes());
        v.extend(h.to_be_bytes());
        v.extend([8, 2, 0, 0, 0]);
        v
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(&dir.path().join("n.db"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    #[test]
    fn pasted_bytes_become_an_attachment_with_a_canonical_path_and_a_reference() {
        let (_d, mut s) = store();
        let page = s.create_page(None, "p").unwrap().id;
        let bytes = png(30, 20);
        let st = add_bytes(&mut s, &bytes, None).unwrap();
        assert!(st.path.starts_with("attachments/") && st.path.ends_with(".png"), "{}", st.path);
        assert_eq!(image::classify(&st.path), Source::Attachment(st.hash.clone()));
        s.add_attachment_ref(&st.hash, &page, "blk1").unwrap();
        assert_eq!(s.attachment_refs(&st.hash).unwrap().len(), 1);
        // the same picture again is stored once
        assert_eq!(add_bytes(&mut s, &bytes, Some("again.png")).unwrap().hash, st.hash);
        assert_eq!(s.list_attachments().unwrap().len(), 1);
        // and reads back through the source the block holds
        assert_eq!(read_source(&s, &Source::Attachment(st.hash)).unwrap(), bytes);
    }

    #[test]
    fn dropped_files_are_stored_by_content_and_v1_names_resolve_by_original_name() {
        let (d, mut s) = store();
        let f = d.path().join("cat.png");
        std::fs::write(&f, png(5, 4)).unwrap();
        let st = add_file(&mut s, &f).unwrap();
        let by_name = read_source(&s, &Source::V1Path("attachments/cat.png".into())).unwrap();
        assert_eq!(by_name, png(5, 4));
        assert!(read_source(&s, &Source::V1Path("attachments/missing.png".into())).is_err());
        assert!(read_source(&s, &Source::Remote("https://x".into())).is_err());
        assert_eq!(st.path, format!("attachments/{}.png", st.hash));
    }

    #[test]
    fn loading_checks_the_bytes_and_reads_the_size_from_the_header() {
        let l = loaded_from_bytes(png(640, 480)).unwrap();
        assert_eq!(l.size, Some((640, 480)));
        assert!(loaded_from_bytes(b"not a picture".to_vec()).is_err());
        assert!(fetch(&Source::Remote("https://x/a.png".into()), None).is_err());
        assert!(fetch(&Source::Attachment("0".repeat(64)), None).is_err());
    }

    #[test]
    fn file_sources_must_be_absolute_and_readable() {
        let (d, _s) = store();
        let f = d.path().join("a.png");
        std::fs::write(&f, png(2, 2)).unwrap();
        assert_eq!(fetch(&Source::File(f.to_string_lossy().into()), None).unwrap().size, Some((2, 2)));
        assert!(fetch(&Source::File("a.png".into()), None).is_err());
    }
}
