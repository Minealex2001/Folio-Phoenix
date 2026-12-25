//! The certificate of a server with a name of its own, from Let's Encrypt (ACME, RFC 8555), proved over the same
//! port Folio uses (TLS-ALPN-01, RFC 8737): port 443 of the router comes to it and nothing else is needed.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType, Error, HttpClient, Identifier, LetsEncrypt, NewAccount, NewOrder, OrderStatus, RetryPolicy,
};

use super::tls::{Certs, write_private};

/// Renewed when it has less than this left.
pub const RENEW_MS: i64 = 30 * 24 * 3600 * 1000;

/// What failed, in the words the page has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// The name does not exist or leads nowhere.
    Name,
    /// The name exists, and what answers there is not this server.
    Reach,
    /// Let's Encrypt asks to wait: too many tries.
    Wait,
    Other,
}

/// HTTPS with the certificates the program carries: a container has none.
struct Web;

impl HttpClient for Web {
    fn request(&self, req: axum::http::Request<BodyWrapper<axum::body::Bytes>>) -> Pin<Box<dyn Future<Output = Result<BytesResponse, Error>> + Send>> {
        Box::pin(async move {
            let (parts, body) = req.into_parts();
            let other = |e: Box<dyn std::error::Error + Send + Sync>| Error::Other(e);
            let body = axum::body::to_bytes(axum::body::Body::new(body), 1 << 20).await.map_err(|e| other(e.into()))?;
            let r = tokio::task::spawn_blocking(move || super::web::agent().run(axum::http::Request::from_parts(parts, body.to_vec()))).await;
            let (parts, mut body) = r.map_err(|e| other(e.into()))?.map_err(|e| other(e.into()))?.into_parts();
            let bytes = body.read_to_vec().map_err(|e| other(e.into()))?;
            Ok(axum::http::Response::from_parts(parts, axum::body::Body::from(bytes)).into())
        })
    }
}

fn why(kind: Option<&str>) -> Fail {
    match kind.unwrap_or_default().rsplit(':').next().unwrap_or_default() {
        "dns" | "rejectedIdentifier" => Fail::Name,
        "connection" | "tls" | "unauthorized" | "incorrectResponse" => Fail::Reach,
        "rateLimited" => Fail::Wait,
        _ => Fail::Other,
    }
}

fn of(e: Error) -> Fail {
    let say = |why| folio_log::warn("home: the certificate was not given", &[("error", why)]);
    match e {
        // Only its kind: the rest has the server's name.
        Error::Api(p) => {
            say(folio_log::text(p.r#type.clone().unwrap_or_default()));
            why(p.r#type.as_deref())
        }
        e => {
            say(folio_log::err(&e));
            Fail::Other
        }
    }
}

/// `directory`: where to ask, for tests; `None`: Let's Encrypt.
pub async fn obtain(certs: &Arc<Certs>, dir: &std::path::Path, domain: &str, directory: Option<&str>) -> Result<(), Fail> {
    let r = ask(certs, dir, domain, directory).await;
    certs.unprove(domain);
    if r.is_ok() {
        folio_log::info("home: certificate given", &[]);
    }
    r
}

async fn account(dir: &std::path::Path, url: &str) -> Result<Account, Fail> {
    let file = dir.join("acme.json");
    let client = || Account::builder_with_http(Box::new(Web));
    // (where it is an account, its credentials).
    let kept = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<(String, AccountCredentials)>(&b).ok());
    if let Some((at, c)) = kept.filter(|k| k.0 == url) {
        debug_assert_eq!(at, url);
        return client().from_credentials(c).await.map_err(of);
    }
    let (a, c) = client().create(&NewAccount { contact: &[], terms_of_service_agreed: true, only_return_existing: false }, url.into(), None).await.map_err(of)?;
    let keep = serde_json::to_vec(&(url, c)).context("the account").and_then(|b| write_private(&file, &b));
    if let Err(e) = keep {
        folio_log::error("home: the certificate account could not be kept", &[("error", folio_log::err(&e))]);
    }
    Ok(a)
}

async fn ask(certs: &Arc<Certs>, dir: &std::path::Path, domain: &str, directory: Option<&str>) -> Result<(), Fail> {
    let account = account(dir, directory.unwrap_or(LetsEncrypt::Production.url())).await?;
    let name = [Identifier::Dns(domain.to_string())];
    let mut order = account.new_order(&NewOrder::new(&name)).await.map_err(of)?;
    let mut all = order.authorizations();
    while let Some(a) = all.next().await {
        let mut a = a.map_err(of)?;
        if a.status == AuthorizationStatus::Valid {
            continue;
        }
        let mut c = a.challenge(ChallengeType::TlsAlpn01).ok_or(Fail::Other)?;
        certs.prove(domain, c.key_authorization().digest().as_ref()).map_err(|_| Fail::Other)?;
        c.set_ready().await.map_err(of)?;
    }
    let patience = RetryPolicy::new().initial_delay(Duration::from_millis(500)).backoff(1.5).timeout(Duration::from_secs(45));
    if order.poll_ready(&patience).await.map_err(of)? != OrderStatus::Ready {
        let mut all = order.authorizations();
        while let Some(a) = all.next().await {
            let mut a = a.map_err(of)?;
            let state = a.refresh().await.map_err(of)?;
            if let Some(p) = state.challenges.iter().find_map(|c| c.error.as_ref()) {
                folio_log::warn("home: the name could not be proved", &[("kind", folio_log::text(p.r#type.clone().unwrap_or_default()))]);
                return Err(why(p.r#type.as_deref()));
            }
        }
        return Err(Fail::Other);
    }
    let key = order.finalize().await.map_err(of)?;
    let chain = order.poll_certificate(&patience).await.map_err(of)?;
    certs.keep(domain, &chain, &key).map_err(|e| {
        folio_log::error("home: the certificate could not be kept", &[("error", folio_log::err(&e))]);
        Fail::Other
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lets_encrypt_says_is_told_in_our_words() {
        let k = |s: &str| why(Some(&format!("urn:ietf:params:acme:error:{s}")));
        assert_eq!([k("dns"), k("connection"), k("unauthorized"), k("rateLimited"), k("serverInternal"), why(None)], [Fail::Name, Fail::Reach, Fail::Reach, Fail::Wait, Fail::Other, Fail::Other]);
    }
}
