//! Behind a proxy with TLS, as the server is meant to be used: the app over `https://` and `wss://`, and who
//! is calling for the limits per address. Linux only: there the certificates of the system can be given
//! with a variable (`SSL_CERT_FILE`).
#![cfg(target_os = "linux")]

mod common;
mod soft;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use folio_cloud_proto::api::EmailStart;
use folio_cloud_proto::wire;
use folio_sync::{Unreachable, account};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

/// An authority of our own, and a certificate of it for `localhost`.
fn authority() -> (String, ServerConfig) {
    let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    p.distinguished_name.push(rcgen::DnType::CommonName, "Folio test authority");
    let ca_key = KeyPair::generate().unwrap();
    let ca = p.self_signed(&ca_key).unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(vec!["localhost".into()]).unwrap().signed_by(&key, &Issuer::new(p, ca_key)).unwrap();
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], PrivateKeyDer::Pkcs8(key.serialize_der().into()))
        .unwrap();
    (ca.pem(), cfg)
}

/// TLS in front of `base`; its address.
async fn proxy(base: &str, cfg: ServerConfig) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let (to, tls) = (base.trim_start_matches("http://").to_string(), TlsAcceptor::from(Arc::new(cfg)));
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let (to, tls) = (to.clone(), tls.clone());
            tokio::spawn(async move {
                let Ok(mut a) = tls.accept(s).await else { return };
                let mut b = TcpStream::connect(to).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
            });
        }
    });
    format!("https://localhost:{port}")
}

/// One test, so that nothing else runs while the variable is set (it is of the whole process, and read once).
#[test]
fn behind_a_proxy() {
    the_app_works_over_tls_and_only_with_a_trusted_certificate();
    the_limits_count_who_calls_and_not_the_proxy();
}

fn the_app_works_over_tls_and_only_with_a_trusted_certificate() {
    let (ca, good) = authority();
    let (_, stranger) = authority();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ca.pem"), ca).unwrap();
    // Nothing else runs yet in this process.
    unsafe { std::env::set_var("SSL_CERT_FILE", dir.path().join("ca.pem")) };
    tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap().block_on(async {
        let mut srv = Server::start(&[]);
        let plain = srv.base.clone();

        let bad = proxy(&plain, stranger).await;
        let e = account::request_code(&bad, "a@example.test").await.unwrap_err();
        assert!(e.downcast_ref::<Unreachable>().is_some(), "{e:?}");

        srv.base = proxy(&plain, good).await;
        let mut a = Client::signup(&srv, "a@example.test", "a").await;
        a.create_local();
        let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
        let nb = a.publish().await;
        a.start(nb).await;
        let mut b = Client::another_device(&srv, &a, "b").await;
        b.join(nb).await;
        b.start(nb).await;
        a.edit(|s| s.insert_block(&page, None, None, &block("x", "paragraph", "over TLS")).unwrap());
        converge(&[&a, &b], nb, Duration::from_secs(30)).await;
        // The same name without TLS is not taken as good: the address says `https`.
        let e = account::request_code(&plain.replace("http://", "https://"), "a@example.test").await.unwrap_err();
        assert!(e.downcast_ref::<Unreachable>().is_some(), "{e:?}");
    });
}

fn the_limits_count_who_calls_and_not_the_proxy() {
    let ask = |srv: &Server, n: usize, from: &str| {
        let body = wire::encode(&EmailStart { email: format!("p{n}@example.test") });
        let r = soft::agent().post(&format!("{}/auth/email/start", srv.base)).header("X-Forwarded-For", from).send(&body[..]).unwrap();
        r.status().as_u16()
    };
    let srv = Server::start(&["--codes-per-ip", "2", "--trusted-proxy", "private"]);
    let got: Vec<u16> = ["198.51.100.1", "198.51.100.1", "198.51.100.1", "198.51.100.2", "203.0.113.5, 198.51.100.1"].iter().enumerate().map(|(n, a)| ask(&srv, n, a)).collect();
    assert_eq!(got, [200, 200, 429, 200, 429]);
    // With no proxy named, what the caller says is nothing.
    let srv = Server::start(&["--codes-per-ip", "2"]);
    let got: Vec<u16> = (0..3).map(|n| ask(&srv, n, &format!("198.51.100.{n}"))).collect();
    assert_eq!(got, [200, 200, 429]);
}
