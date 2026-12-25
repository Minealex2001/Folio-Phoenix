//! The user's own picture for the head of Home. It belongs to this installation and not to a notebook:
//! a copy, scaled down, lives unencrypted in `<data>/home/` under a name of ours. Neither the original's
//! path nor its name is stored or logged.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};

use crate::image::{MAX_BYTES, is_image_name};

/// Longest side of the copy.
const MAX_SIDE: u32 = 2560;
const FOLDER: &str = "home";
const PREFIX: &str = "header-";

pub fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

/// Whether `name` is one this module gives. A settings file edited by hand must not lead anywhere else.
pub fn is_ours(name: &str) -> bool {
    let stem = name.strip_prefix(PREFIX).and_then(|n| n.strip_suffix(".jpg").or_else(|| n.strip_suffix(".png")));
    stem.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Decode a file the right way up.
fn decode(path: &Path) -> Result<DynamicImage> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let turn = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(turn);
    Ok(img)
}

/// Copy the picture at `from` into the data folder, scaled down; the new name. Blocking.
pub fn copy_in(data: &Path, from: &Path) -> Result<String> {
    if !is_image_name(from.file_name().and_then(|n| n.to_str()).unwrap_or("")) {
        bail!("not a kind of picture Folio takes");
    }
    let len = folio_store::fs::metadata(from).context("the picture cannot be read")?.len();
    if len > MAX_BYTES {
        bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
    }
    let mut img = decode(from)?;
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, FilterType::CatmullRom);
    }
    let seen_through = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    let mut id = [0u8; 8];
    getrandom::fill(&mut id).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    let name = format!("{PREFIX}{:016x}.{}", u64::from_le_bytes(id), if seen_through { "png" } else { "jpg" });
    let dir = folder(data);
    folio_store::fs::create_dir_all(&dir)?;
    let mut bytes = Vec::new();
    if seen_through {
        img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)?;
    } else {
        img.to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90))?;
    }
    folio_store::fs::write(dir.join(&name), bytes)?;
    Ok(name)
}

/// Read our copy, no wider than `width` device px (a much larger texture would shimmer). Blocking.
pub fn load(data: &Path, name: &str, width: u32) -> Result<gpui::RenderImage> {
    if !is_ours(name) {
        bail!("not a name of ours");
    }
    let mut img = decode(&folder(data).join(name))?;
    if img.width() > width.max(1) {
        img = img.resize(width.max(1), u32::MAX, FilterType::CatmullRom);
    }
    let mut buf = img.into_rgba8();
    for p in buf.chunks_exact_mut(4) {
        let a = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = (u16::from(*c) * a / 255) as u8;
        }
        gpui::swap_rgba_pa_to_bgra(p);
    }
    Ok(gpui::RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1)))
}

/// Delete one of our copies. Blocking.
pub fn forget(data: &Path, name: &str) {
    if is_ours(name)
        && let Err(e) = folio_store::fs::remove_file(folder(data).join(name))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        crate::diag::warn("home: could not delete an old header picture", &[("file", crate::diag::text(name)), ("error", crate::diag::err(&e))]);
    }
}

/// Delete our copies except `keep`; anything else in the folder stays. Blocking.
pub fn clean(data: &Path, keep: Option<&str>) {
    let Ok(files) = folio_store::fs::read_dir(folder(data)) else { return };
    for f in files.flatten() {
        if let Some(name) = f.file_name().to_str().filter(|n| Some(*n) != keep) {
            forget(data, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(dir: &Path, name: &str, w: u32, h: u32, alpha: u8) -> PathBuf {
        let p = dir.join(name);
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 90, alpha]));
        if name.ends_with("jpg") { DynamicImage::from(img).to_rgb8().save(&p).unwrap() } else { img.save(&p).unwrap() }
        p
    }

    fn names(data: &Path) -> Vec<String> {
        let mut v: Vec<String> = folio_store::fs::read_dir(folder(data)).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_picture_is_copied_scaled_down_under_a_name_of_ours() {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let from = picture(src.path(), "vacaciones privadas.jpg", 3200, 400, 255);
        let name = copy_in(data.path(), &from).unwrap();
        assert!(is_ours(&name) && name.ends_with(".jpg"), "{name}");
        assert_eq!(image::image_dimensions(folder(data.path()).join(&name)).unwrap(), (2560, 320));
        assert!(folio_store::fs::exists(&from), "the original is left alone");
        let shown = load(data.path(), &name, 1000).unwrap();
        assert_eq!((shown.size(0).width.0, shown.size(0).height.0), (1000, 125));
    }

    #[test]
    fn a_small_or_transparent_picture_keeps_its_size_and_its_holes() {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let name = copy_in(data.path(), &picture(src.path(), "a.png", 40, 30, 128)).unwrap();
        assert!(name.ends_with(".png"));
        let shown = load(data.path(), &name, 1000).unwrap();
        assert_eq!((shown.size(0).width.0, shown.size(0).height.0), (40, 30));
    }

    #[test]
    fn what_is_not_a_picture_is_refused_and_leaves_nothing() {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let text = src.path().join("notes.txt");
        folio_store::fs::write(&text, "hello").unwrap();
        let broken = src.path().join("broken.png");
        folio_store::fs::write(&broken, "hello").unwrap();
        for p in [text, broken, src.path().join("missing.png")] {
            assert!(copy_in(data.path(), &p).is_err());
        }
        assert!(!folder(data.path()).exists());
    }

    #[test]
    fn only_our_old_copies_are_deleted() {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let from = picture(src.path(), "a.png", 40, 30, 255);
        let (old, new) = (copy_in(data.path(), &from).unwrap(), copy_in(data.path(), &from).unwrap());
        assert_ne!(old, new);
        folio_store::fs::write(folder(data.path()).join("mine.png"), "x").unwrap();
        clean(data.path(), Some(&new));
        assert_eq!(names(data.path()), [new.clone(), "mine.png".into()]);
        clean(data.path(), None);
        assert_eq!(names(data.path()), ["mine.png"]);
        clean(&data.path().join("nowhere"), None);
        assert!(load(data.path(), &new, 100).is_err(), "gone: the header goes back to the landscape");
    }

    #[test]
    fn a_name_cannot_lead_out_of_the_folder() {
        for n in ["", "header-.jpg", "header-12.gif", "../header-12.jpg", "header-../../a.png", "header-1/2.png", "mine.png"] {
            assert!(!is_ours(n), "{n}");
        }
        assert!(is_ours("header-00ff12.png"));
    }
}
