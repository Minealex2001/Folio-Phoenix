//! Pictures as icons of pages and callouts («Importar…» in the emoji picker): a PNG, JPEG, WebP, GIF or
//! SVG kept in the notebook as an attachment, and named by the icon itself (`attachments/…`,
//! `folio_core::icon`). `folio_ui::Glyph` asks here for each one it draws.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use gpui::{App, Global, Image, ImageFormat};
use web_time::{Duration, Instant};

use crate::app::WriterGlobal;
use crate::attach;
use crate::writer::WriterHandle;

/// An icon is small: more than this is a photo.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Side of an SVG once drawn: enough for the header of a page on any screen.
const SIDE: f32 = 256.;
/// One that is not here (it has not come yet from another device) is looked for again after this.
const AGAIN: Duration = Duration::from_secs(20);

enum State {
    Loading,
    Ready(Arc<Image>),
    Missing(Instant),
}

#[derive(Default)]
struct Pictures(RefCell<HashMap<String, State>>);
impl Global for Pictures {}

/// At start-up: `Glyph` knows whom to ask.
pub fn init(cx: &mut App) {
    cx.set_global(Pictures::default());
    folio_ui::emoji::set_pictures(get, cx);
}

/// Another notebook, or none: nothing of the last one stays.
pub fn clear(cx: &mut App) {
    if let Some(p) = cx.try_global::<Pictures>() {
        p.0.borrow_mut().clear();
    }
}

fn writer(cx: &App) -> Option<WriterHandle> {
    cx.try_global::<WriterGlobal>()?.0.borrow().clone()
}

/// The picture of `icon`, once it is loaded (whatever shows it is drawn again then).
fn get(icon: &str, cx: &mut App) -> Option<Arc<Image>> {
    let pics = cx.try_global::<Pictures>()?;
    match pics.0.borrow().get(icon) {
        Some(State::Ready(i)) => return Some(i.clone()),
        Some(State::Loading) => return None,
        Some(State::Missing(at)) if at.elapsed() < AGAIN => return None,
        _ => {}
    }
    let w = writer(cx)?;
    cx.global::<Pictures>().0.borrow_mut().insert(icon.to_string(), State::Loading);
    let icon = icon.to_string();
    cx.spawn(async move |cx| {
        let source = crate::image::classify(&icon);
        let read = cx.background_executor().spawn(async move { attach::on_writer(&w, move |s| attach::read_source(s, &source)).and_then(drawable) }).await;
        cx.update(|cx| {
            // (cleared meanwhile: it is of a notebook that closed)
            if let Some(s) = cx.global::<Pictures>().0.borrow_mut().get_mut(&icon) {
                *s = match read {
                    Ok(i) => State::Ready(Arc::new(i)),
                    Err(_) => State::Missing(Instant::now()),
                };
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

fn is_svg(b: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&b[..b.len().min(1024)]);
    head.trim_start_matches('\u{feff}').trim_start().starts_with('<') && head.contains("<svg")
}

/// An SVG as a square PNG. What it links to, inside or outside this computer, is not read.
fn svg_to_png(b: &[u8]) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let mut opt = usvg::Options { fontdb: crate::canvas_raster::fontdb(), ..Default::default() };
    opt.image_href_resolver = usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _| None), resolve_string: Box::new(|_, _| None) };
    let tree = usvg::Tree::from_data(b, &opt).context("not an SVG Folio can draw")?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let k = SIDE / w.max(h);
    let mut map = tiny_skia::Pixmap::new(SIDE as u32, SIDE as u32).context("no room for the picture")?;
    let at = tiny_skia::Transform::from_scale(k, k).post_translate((SIDE - w * k) / 2., (SIDE - h * k) / 2.);
    resvg::render(&tree, at, &mut map.as_mut());
    map.encode_png().context("could not write the picture")
}

fn drawable(b: Vec<u8>) -> Result<Image> {
    if is_svg(&b) {
        return Ok(Image::from_bytes(ImageFormat::Png, svg_to_png(&b)?));
    }
    let Some(f) = attach::format_of(&b) else { bail!("not a picture Folio can show") };
    Ok(Image::from_bytes(f, b))
}

/// Keep `path` in the notebook as an icon, and give its name. Blocking.
fn import(w: &WriterHandle, path: &Path) -> Result<String> {
    if folio_store::fs::metadata(path)?.len() > MAX_BYTES {
        bail!("the picture is too large for an icon");
    }
    let mut b = folio_store::fs::read(path)?;
    if is_svg(&b) {
        b = svg_to_png(&b)?;
    } else if attach::format_of(&b).is_none() {
        bail!("not a picture Folio can show");
    }
    let stored = attach::on_writer(w, move |s| attach::add_bytes(s, &b, None))?;
    Ok(stored.path)
}

/// [`import`] off the interface.
pub fn import_later(path: std::path::PathBuf, cx: &mut App) -> gpui::Task<Result<String>> {
    let Some(w) = writer(cx) else { return gpui::Task::ready(Err(anyhow::anyhow!("no notebook open"))) };
    cx.background_executor().spawn(async move { import(&w, &path) })
}

/// The imported icons this notebook uses already.
pub fn used_later(cx: &mut App) -> gpui::Task<Vec<String>> {
    let Some(w) = writer(cx) else { return gpui::Task::ready(Vec::new()) };
    cx.background_executor().spawn(async move { attach::on_writer(&w, |s| s.picture_icons()).unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_svg_is_drawn_square_and_reads_nothing_else() {
        let svg = br##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"><rect width="24" height="12" fill="#f00"/><image href="/etc/hostname" width="9" height="9"/></svg>"##;
        assert!(is_svg(svg));
        let png = svg_to_png(svg).unwrap();
        assert_eq!(crate::image::natural_size(&png), Some((256, 256)));
        assert!(drawable(svg.to_vec()).is_ok());
        for bad in [&b"<svg"[..], b"hello", b""] {
            assert!(drawable(bad.to_vec()).is_err());
        }
    }
}
