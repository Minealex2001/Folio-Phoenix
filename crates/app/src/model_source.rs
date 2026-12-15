//! Where the public models (Quill's engine and Whisper) are downloaded from: Hugging Face, or a mirror of the
//! user's organisation with the same paths (`<mirror>/<repo>/resolve/<revision>/<file>`, the layout of an
//! Artifactory or Nexus «Hugging Face» remote repository). Whatever the source, every file is checked against the
//! catalogue's SHA-256 before it is used. The speaker models come from GitHub and are not affected.
//!
//! Kept in `<models dir>/origen.json` (the models folder is shared by every notebook, and so is this). The
//! address is the user's: its host is never written to the log (only «réplica»).

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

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
        .and_then(|f| std::fs::read(f).ok())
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
            let _ = std::fs::create_dir_all(d);
        }
        let body = json!({ "useMirror": s.use_mirror, "mirror": s.mirror });
        if let Err(e) = std::fs::write(&f, serde_json::to_vec_pretty(&body).unwrap_or_default()) {
            crate::diag::warn("modelos: no se pudo guardar el origen", &[("ruta", (&f).into()), ("error", crate::diag::err(&e))]);
        }
    }
    if switched {
        crate::diag::info("modelos: origen cambiado", &[("replica", s.use_mirror.into())]);
    }
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
}

/// The address typed, normalised: `http(s)://host[/path]` without a trailing slash, or why it is not one.
pub fn normalize(raw: &str) -> Result<String, &'static str> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err("Escribe la dirección de la réplica.");
    }
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).ok_or("La dirección empieza por https:// (o http://).")?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() || s.chars().any(char::is_whitespace) || s.contains(['?', '#']) {
        return Err("No parece una dirección: https://servidor/ruta.");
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
        crate::diag::warn("modelos: la réplica elegida no tiene una dirección válida", &[("motivo", crate::diag::text(why))]);
        "Falta una dirección válida para la réplica de modelos (en «Origen de los modelos»).".to_string()
    })
}

/// A download's error with, when it looks like the network (and not the disk or the checksum), where to go next.
pub fn explain_failure(e: String) -> String {
    crate::diag::debug("modelos: error de descarga mostrado al usuario", &[("error", crate::diag::text(&e))]);
    let network = ["conexión", "servidor", "cortó"].iter().any(|w| e.contains(w));
    if !network {
        return e;
    }
    let hint = if get().use_mirror {
        "Comprueba la dirección de la réplica en «Origen de los modelos», o importa el fichero."
    } else {
        "Si tu red no deja llegar a Hugging Face, usa «Origen de los modelos»: importar desde un fichero o una réplica de tu organización."
    };
    format!("{} {hint}", e.trim_end_matches('.').to_string() + ".")
}

/// «Probar»: asks the mirror for the first byte of the smallest Whisper model. Blocking.
pub fn probe(endpoint: &str) -> Result<(), String> {
    let started = std::time::Instant::now();
    let r = probe_inner(endpoint);
    match &r {
        Ok(()) => crate::diag::info("modelos: la réplica responde", &[("ms", started.elapsed().into())]),
        Err(e) => crate::diag::warn("modelos: la prueba de la réplica falló", &[("detalle", crate::diag::text(e)), ("ms", started.elapsed().into())]),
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
    let resp = agent.get(&url).header("Range", "bytes=0-0").call().map_err(|e| format!("No hay conexión con la réplica ({}).", short_err(&e.to_string())))?;
    match resp.status().as_u16() {
        200 | 206 => Ok(()),
        401 | 403 => Err(format!("La réplica pide permiso ({}): Folio no envía credenciales a réplicas.", resp.status().as_u16())),
        404 => Err("La réplica responde, pero no tiene los modelos en esa ruta (404). Debe tener las mismas rutas que huggingface.co.".into()),
        s => Err(format!("La réplica respondió {s}.")),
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
