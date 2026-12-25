//! Where the public models (Quill's engine and Whisper) are downloaded from: Hugging Face, or a mirror of the
//! user's organisation with the same paths (`<mirror>/<repo>/resolve/<revision>/<file>`, the layout of an
//! Artifactory or Nexus «Hugging Face» remote repository). Whatever the source, every file is checked against the
//! catalogue's SHA-256 before it is used. The speaker models come from GitHub and are not affected.
//!
//! Kept in `<models dir>/origen.json` (the models folder is shared by every notebook, and so is this). The
//! address is the user's: its host is never written to the log (only «réplica»).

use std::path::PathBuf;
use std::sync::Mutex;
use web_time::Duration;

use serde_json::json;

pub const HF: &str = folio_llm::catalog::HF_ENDPOINT;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    /// Download from `mirror` instead of Hugging Face.
    pub use_mirror: bool,
    /// The mirror's address as typed (kept when switching back to Hugging Face).
    pub mirror: String,
}

static CACHE: Mutex<Option<Source>> = Mutex::new(None);

fn file() -> Option<PathBuf> {
    crate::meeting_models::dir().map(|d| d.join("origen.json"))
}

pub fn get() -> Source {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = c.as_ref() {
        return s.clone();
    }
    let s = file()
        .and_then(|f| folio_store::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .map(|v| Source { use_mirror: v["useMirror"].as_bool().unwrap_or(false), mirror: v["mirror"].as_str().unwrap_or_default().to_string() })
        .unwrap_or_default();
    if file().is_some() {
        *c = Some(s.clone());
    }
    s
}

pub fn set(s: Source) {
    let switched = get().use_mirror != s.use_mirror;
    if let Some(f) = file() {
        if let Some(d) = f.parent() {
            let _ = folio_store::fs::create_dir_all(d);
        }
        let body = json!({ "useMirror": s.use_mirror, "mirror": s.mirror });
        if let Err(e) = folio_store::fs::write(&f, serde_json::to_vec_pretty(&body).unwrap_or_default()) {
            crate::diag::warn("models: could not save source", &[("path", (&f).into()), ("error", crate::diag::err(&e))]);
        }
    }
    if switched {
        crate::diag::info("models: source changed", &[("mirror", s.use_mirror.into())]);
    }
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
}

/// The address typed, normalised: `http(s)://host[/path]` without a trailing slash, or why it is not one.
pub fn normalize(raw: &str) -> Result<String, &'static str> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err(folio_i18n::tr_static!("meet-models-addr-empty"));
    }
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).ok_or_else(|| folio_i18n::tr_static!("meet-models-addr-scheme"))?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() || s.chars().any(char::is_whitespace) || s.contains(['?', '#']) {
        return Err(folio_i18n::tr_static!("meet-models-addr-invalid"));
    }
    Ok(s.to_string())
}

/// The endpoint downloads use now: Hugging Face, or the mirror; an error (in the user's words) when the mirror is
/// chosen but its address is not valid (never a silent fall-back to Hugging Face).
pub fn endpoint() -> Result<String, String> {
    let s = get();
    if !s.use_mirror {
        return Ok(HF.to_string());
    }
    normalize(&s.mirror).map_err(|why| {
        crate::diag::warn("models: chosen mirror has no valid address", &[("reason", crate::diag::text(why))]);
        folio_i18n::tr!("meet-models-addr-missing")
    })
}

/// A download's error with, when it looks like the network (and not the disk or the checksum), where to go next.
pub fn explain_failure(e: String) -> String {
    crate::diag::debug("models: download error shown to user", &[("error", crate::diag::text(&e))]);
    // (the download errors come from `folio_meeting::models` / `folio_llm` in whichever language is on)
    let network = ["conexión", "servidor", "cortó", "reach", "server", "interrupted"].iter().any(|w| e.contains(w));
    if !network {
        return e;
    }
    let hint = if get().use_mirror {
        folio_i18n::tr!("meet-models-hint-mirror")
    } else {
        folio_i18n::tr!("meet-models-hint-hf")
    };
    format!("{} {hint}", e.trim_end_matches('.').to_string() + ".")
}

/// «Probar»: asks the mirror for the first byte of the smallest Whisper model. Blocking.
pub fn probe(endpoint: &str) -> Result<(), String> {
    let started = web_time::Instant::now();
    let r = probe_inner(endpoint);
    match &r {
        Ok(()) => crate::diag::info("models: mirror responds", &[("ms", started.elapsed().into())]),
        Err(e) => crate::diag::warn("models: mirror test failed", &[("detail", crate::diag::text(e)), ("ms", started.elapsed().into())]),
    }
    r
}

fn probe_inner(endpoint: &str) -> Result<(), String> {
    let m = &folio_meeting::models::CATALOG[0];
    let url = m.url(&folio_meeting::models::base_url_at(endpoint));
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .max_redirects(8)
            .user_agent("Folio")
            .http_status_as_error(false)
            .build(),
    );
    let resp = agent.get(&url).header("Range", "bytes=0-0").call().map_err(|e| folio_i18n::tr!("meet-models-probe-offline", error = short_err(&e.to_string())))?;
    match resp.status().as_u16() {
        200 | 206 => Ok(()),
        401 | 403 => Err(folio_i18n::tr!("meet-models-probe-auth", status = resp.status().as_u16() as i64)),
        404 => Err(folio_i18n::tr!("meet-models-probe-404")),
        s => Err(folio_i18n::tr!("meet-models-probe-status", status = s as i64)),
    }
}

fn short_err(e: &str) -> String {
    e.chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirror_address_is_checked_and_normalised() {
        assert_eq!(normalize(" https://art.example.com/artifactory/api/huggingfaceml/hf/ ").unwrap(), "https://art.example.com/artifactory/api/huggingfaceml/hf");
        assert_eq!(normalize("http://10.0.0.5:8081").unwrap(), "http://10.0.0.5:8081");
        assert!(normalize("").is_err());
        assert!(normalize("art.example.com").is_err());
        assert!(normalize("https://").is_err());
        assert!(normalize("https://a b").is_err());
        assert!(normalize("https://a/x?y").is_err());
    }

    #[test]
    fn a_network_failure_says_where_to_go_and_others_stay_as_they_are() {
        let e = explain_failure("Sin conexión con el servidor de modelos: timeout".into());
        assert!(e.contains("Origen de los modelos"), "{e}");
        let disk = "No hay espacio: hacen falta 3 MB y quedan 1 MB.".to_string();
        assert_eq!(explain_failure(disk.clone()), disk);
    }
}
