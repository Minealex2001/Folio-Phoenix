//! Folio for Android at this server: it may use the passkeys made here, and open the links of invitations by itself.
//! Android asks for it at `/.well-known/assetlinks.json` (https://developers.google.com/digital-asset-links/v1/getting-started):
//! which apps, by the certificate they are signed with. The file has to be at the domain of the passkeys (`--rp-id`);
//! when that is not this server's own host, whoever keeps the domain copies it there.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use folio_cloud_proto::crypto::{b64url, hex};
use serde_json::json;

use crate::App;

/// SHA-256 of the certificate Folio is signed with, as `keytool -list` says it. Public. Empty until there is one.
const FOLIOS: &str = include_str!("../android-cert.txt");
const APPS: [&str; 2] = ["app.folio", "app.folio.nightly"];

pub type Cert = [u8; 32];

pub fn parse(s: &str) -> Result<Cert> {
    let s: String = s.chars().filter(|c| !matches!(c, ':' | ' ')).collect();
    let bytes: Option<Vec<u8>> = (s.len() == 64 && s.is_ascii()).then(|| (0..32).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()).flatten();
    bytes.and_then(|b| b.try_into().ok()).context("not the SHA-256 of a certificate")
}

pub(crate) fn folios() -> Vec<Cert> {
    FOLIOS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| parse(l).expect("android-cert.txt")).collect()
}

/// Where a passkey says it was used, when the app itself asked for it.
pub(crate) fn origin(c: &Cert) -> String {
    format!("android:apk-key-hash:{}", b64url(c))
}

pub(crate) async fn links(State(app): State<Arc<App>>) -> Response {
    let certs = &app.cfg.android_certs;
    if certs.is_empty() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let prints: Vec<String> = certs.iter().map(|c| hex(c).to_uppercase().as_bytes().chunks(2).map(|p| std::str::from_utf8(p).unwrap_or_default()).collect::<Vec<_>>().join(":")).collect();
    let all: Vec<_> = APPS
        .iter()
        .map(|a| {
            json!({
                "relation": ["delegate_permission/common.handle_all_urls", "delegate_permission/common.get_login_creds"],
                "target": { "namespace": "android_app", "package_name": a, "sha256_cert_fingerprints": prints },
            })
        })
        .collect();
    axum::Json(all).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_as_keytool_says_it() {
        let c = parse(&["AB"; 32].join(":")).unwrap();
        assert_eq!(c, [0xAB; 32]);
        assert_eq!(parse(&"ab".repeat(32)).unwrap(), c);
        assert!(origin(&c).starts_with("android:apk-key-hash:q6ur"));
        for bad in ["", "AB:CD", &"zz".repeat(32), &"ñ".repeat(32)] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        folios();
    }
}
