//! "Exportar" of the canvas editor: the drawing as SVG or PNG (the same drawing the page's
//! HTML/PDF/Markdown exports carry, `folio_interop::canvas`). The pictures inside go embedded.
//! Native "Guardar como…" dialog; in debug builds `FOLIO_DEBUG_SAVE_DIR` skips it (tests).

use folio_i18n::tr;
use std::path::PathBuf;

use gpui::{AppContext, Context};

use crate::canvas_view::CanvasView;

/// File name suggested for an export.
pub fn file_name(svg: bool) -> String {
    format!("lienzo.{}", if svg { "svg" } else { "png" })
}

impl CanvasView {
    /// Export the whole canvas as SVG (`svg`) or PNG.
    pub(crate) fn export(&mut self, svg: bool, cx: &mut Context<Self>) {
        self.popup = None;
        if self.doc.data.nodes.is_empty() && self.doc.data.strokes.is_empty() {
            self.flash(folio_i18n::tr_static!("views-canvas-export-empty"), cx);
            return;
        }
        let text = self.doc.data.encode();
        let images: Vec<(String, Vec<u8>)> = self.images.iter().map(|(k, v)| (k.clone(), v.bytes().to_vec())).collect();
        let name = file_name(svg);
        let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(PathBuf::from) } else { None };
        let ask = forced.is_none().then(|| {
            let dir = dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
            crate::picker::new_path(cx, &dir, Some(&name))
        });
        cx.spawn(async move |this, cx| {
            let dest = match (forced, ask) {
                (Some(dir), _) => Some(dir.join(&name)),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(dest) = dest else { return };
            let result = cx
                .background_spawn(async move {
                    let mut find = |u: &str| images.iter().find(|(k, _)| k == u).map(|(_, b)| b.clone());
                    let drawing = folio_interop::canvas::svg(&text, &Default::default(), &mut find).ok_or_else(|| folio_i18n::tr!("views-canvas-export-unreadable"))?;
                    let bytes = if svg { drawing.into_bytes() } else { folio_interop::canvas::png(&drawing, 4096).map_err(|e| format!("{e:#}"))? };
                    folio_store::fs::write(&dest, bytes).map_err(|e| e.to_string())?;
                    Ok::<_, String>(dest)
                })
                .await;
            this.update(cx, |v, cx| match result {
                Ok(p) => {
                    let shown = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    v.flash(tr!("views-canvas-export-done", name = shown.as_str()), cx);
                }
                Err(_) => v.flash(folio_i18n::tr_static!("views-canvas-export-failed"), cx),
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::file_name(true), "lienzo.svg");
        assert_eq!(super::file_name(false), "lienzo.png");
    }
}
