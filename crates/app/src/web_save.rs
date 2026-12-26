//! «Guardar como página»: a web page's article becomes a subpage of the notebook (pasted link menu; Quill's web
//! citations later). Blocking: run it on a background thread, never on the UI thread. The page itself is written by
//! `folio_interop::article`; the pictures are downloaded into the notebook's
//! attachments (encrypted with it when it is). The log gets sizes and counts, never the address, title or text.

use folio_i18n::tr;
use std::collections::HashMap;
use web_time::Duration;

use folio_interop::article::Article;

use crate::writer::WriterHandle;

/// Pictures downloaded per page, at most.
const MAX_IMAGES: usize = 30;
const WAIT: Duration = Duration::from_secs(120);

pub use folio_interop::article::Saved;

/// Download `url`, keep its article and make it a page under `parent` (`None` = top level). Errors are Spanish
/// sentences for the user.
pub fn save_web_page(writer: &WriterHandle, parent: Option<&str>, url: &str, cancel: &dyn Fn() -> bool) -> Result<Saved, String> {
    let started = web_time::Instant::now();
    let art = folio_web::fetch::page(url, cancel).map_err(|e| e.message())?;
    let mut images: HashMap<String, (Vec<u8>, String)> = HashMap::new();
    for u in art.images.iter().take(MAX_IMAGES) {
        if cancel() {
            return Err(folio_web::WebError::Cancelled.message());
        }
        // A picture that does not come is skipped: the page keeps its remote address.
        if let Ok((bytes, _)) = folio_web::fetch::image(u, cancel) {
            let name = format!("image.{}", crate::image::extension_for(&bytes));
            images.insert(u.clone(), (bytes, name));
        }
    }
    let (n_img, words) = (images.len(), art.words);
    let parent = parent.map(str::to_string);
    let rx = writer.run_job("web_save", move |store| folio_interop::article::save(store, parent.as_deref(), &Article { url: art.url, site: art.site, title: art.title, byline: art.byline, markdown: art.markdown }, &images, today_ms()));
    let saved = rx.recv_timeout(WAIT).map_err(|_| folio_i18n::tr!("views-web-timeout").to_string())?.map_err(|e| {
        crate::diag::warn("web_save: could not write the page", &[("error", crate::diag::text(&e))]);
        folio_i18n::tr!("views-web-err-save").to_string()
    })?;
    crate::diag::info("web_save: page saved", &[("images", n_img.into()), ("words", words.into()), ("ms", (started.elapsed().as_millis() as u64).into())]);
    Ok(saved)
}

fn today_ms() -> i64 {
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    now.div_euclid(86_400_000) * 86_400_000
}
