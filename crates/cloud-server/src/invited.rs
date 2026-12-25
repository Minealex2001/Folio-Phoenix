//! `/i`: where the link of an invitation goes when it is opened in a browser. The link's secret stays after the `#`, so
//! this server does not see it: the page only says how to go on in Folio.

use axum::http::HeaderMap;
use axum::response::Response;

use crate::desktop::{Lang, accept_lang, asset};

const ES: &[(&str, &str)] = &[
    ("title", "Te han invitado a una libreta"),
    ("team", "Te han invitado a un equipo"),
    ("how", "Copia el enlace y pégalo en Folio: Libretas › Importar › Tengo un enlace."),
    ("team_how", "Copia el enlace y pégalo en Folio: Ajustes › Folio Cloud › Equipo."),
    ("copy", "Copiar enlace"),
    ("copied", "Copiado"),
    ("get", "Descargar Folio"),
    ("broken_title", "Falta parte del enlace"),
    ("broken", "Cópialo entero o pide otro."),
];
const EN: &[(&str, &str)] = &[
    ("title", "You are invited to a notebook"),
    ("team", "You are invited to a team"),
    ("how", "Copy the link and paste it in Folio: Notebooks › Import › I have a link."),
    ("team_how", "Copy the link and paste it in Folio: Settings › Folio Cloud › Team."),
    ("copy", "Copy link"),
    ("copied", "Copied"),
    ("get", "Download Folio"),
    ("broken_title", "Part of the link is missing"),
    ("broken", "Copy all of it, or ask for another one."),
];

pub async fn page(headers: HeaderMap) -> Response {
    let lang = accept_lang(&headers);
    let mut t = include_str!("web/invited.html").replace("{{lang}}", lang.code());
    for (k, v) in if matches!(lang, Lang::Es) { ES } else { EN } {
        t = t.replace(&format!("{{{{{k}}}}}"), v);
    }
    asset("text/html; charset=utf-8", t)
}

pub async fn script() -> Response {
    asset("text/javascript; charset=utf-8", include_str!("web/invited.js").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_page_has_all_its_texts() {
        for l in ["es", "en"] {
            let r = page(HeaderMap::from_iter([(axum::http::header::ACCEPT_LANGUAGE, l.parse().unwrap())])).await;
            let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
            let b = std::str::from_utf8(&b).unwrap();
            assert!(!b.contains("{{") && b.contains(&format!("lang=\"{l}\"")));
        }
    }
}
