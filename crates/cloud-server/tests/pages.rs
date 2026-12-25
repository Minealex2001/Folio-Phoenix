//! Published pages (C8) against the real server: publish, read without an account, update, take out.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use common::*;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::page::{About, FileCard, HTML, Manifest, PageCard, random_slug};
use folio_cloud_proto::wire::Role;
use folio_sync::{AccountError, Found, ToPublish, http_status};

fn page(nb: Uuid, slug: &str, open: bool) -> ToPublish {
    let card = |title: &str, parent, file| PageCard { title: title.into(), parent, file, ..Default::default() };
    let file = |name: &str, mime: &str| FileCard { name: name.into(), mime: mime.into() };
    ToPublish {
        id: Uuid::new_v4(),
        notebook: nb,
        slug: slug.into(),
        open,
        find: open,
        about: About { title: "Viaje".into(), page: "p".into(), copy: true, key: if open { vec![] } else { folio_cloud_proto::crypto::random::<32>().to_vec() }, ..Default::default() },
        manifest: Manifest {
            lang: "es".into(),
            author: Some("Ana <b>".into()),
            copy: Some(4),
            pages: vec![card("Viaje & <más>", None, 1), card("Día 1", Some(0), 2)],
            files: vec![file("", HTML), file("", HTML), file("fo\"to.png", "image/png"), file("", "application/json")],
        },
    }
}

const HTMLS: [&str; 2] = [r#"<p>Hola <a href="page-1">día</a></p><figure><img alt="" src="file-3"></figure>"#, r#"<p>Sol. <a href="file-3">foto</a></p>"#];

fn read(first: &'static str) -> folio_sync::pages::Read {
    Arc::new(move |n| Ok([first.as_bytes(), HTMLS[1].as_bytes(), b"\x89PNG", br#"{"pages":[]}"#][n as usize - 1].to_vec()))
}

fn quiet() -> folio_sync::space::Progress {
    Arc::new(|_, _| {})
}

fn why(e: &anyhow::Error) -> Option<&AccountError> {
    e.downcast_ref()
}

struct Got {
    status: u16,
    csp: String,
    robots: Option<String>,
    to: Option<String>,
    body: String,
}

/// As a browser with no session.
async fn get(url: &str, host: Option<&str>) -> Got {
    let (url, host) = (url.to_string(), host.map(str::to_string));
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).proxy(None).build().into();
        let mut r = agent.get(&url).header("accept-language", "es");
        if let Some(h) = host {
            r = r.header("host", h);
        }
        let mut r = r.call().unwrap();
        let h = |k: &str| r.headers().get(k).map(|v| v.to_str().unwrap().to_string());
        let (csp, robots, to) = (h("content-security-policy").unwrap_or_default(), h("x-robots-tag"), h("location"));
        Got { status: r.status().as_u16(), csp, robots, to, body: String::from_utf8_lossy(&r.body_mut().read_to_vec().unwrap()).into_owned() }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_page_is_read_by_anybody_until_it_is_taken_out() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let used = a.acct.space().await.unwrap().used_bytes;
    let mut p = page(nb, "viaje-a-lisboa", true);
    let id = p.id;
    a.acct.publish_page(p, read(HTMLS[0]), quiet()).await.unwrap();
    let list = a.acct.pages().await.unwrap();
    assert!(list.allowed && list.pages.len() == 1 && list.pages[0].about.as_ref().unwrap().title == "Viaje");
    let link = list.pages[0].link.clone().unwrap();
    assert_eq!(a.acct.space().await.unwrap().used_bytes, used + list.pages[0].bytes);
    assert_eq!(a.acct.space().await.unwrap().published, list.pages[0].bytes);

    let g = get(&link, None).await;
    assert_eq!((g.status, g.robots), (200, None));
    assert!(g.csp.contains("sandbox") && !g.csp.contains("allow-scripts") && !g.csp.contains("allow-same-origin") && !g.body.contains("<script"), "{}", g.csp);
    for there in ["<title>Viaje &amp; &lt;más&gt;</title>", "Ana &lt;b&gt;", "href=\"/p/viaje-a-lisboa/1\"", "src=\"/p/viaje-a-lisboa/f/3\"", "Duplicar en mi Folio", "Hecho con Folio"] {
        assert!(g.body.contains(there), "{there}: {}", g.body);
    }
    // This server has no Folio for the browser: Folio's website takes the copy.
    assert!(get(&format!("{link}/copy"), None).await.body.contains("href=\"https://app.folio.com.es/\""));
    let g = get(&format!("{link}/1"), None).await;
    assert!(g.status == 200 && g.body.contains("Sol.") && g.body.contains("class=\"crumbs\""));
    // Never a page by itself.
    assert!(get(&format!("{link}/f/1"), None).await.csp.contains("sandbox"));
    assert_eq!(get(&format!("{link}/9"), None).await.status, 404);

    // Somebody else, with another account: the address is taken, and the page is not theirs.
    let mut b = Client::signup(&srv, "leo@example.test", "b").await;
    b.create_local();
    let nb2 = b.publish().await;
    let e = b.acct.publish_page(page(nb2, "viaje-a-lisboa", true), read(HTMLS[0]), quiet()).await.unwrap_err();
    assert_eq!(why(&e), Some(&AccountError::PageTaken));
    assert_eq!(why(&b.acct.publish_page(page(nb2, "admin", true), read(HTMLS[0]), quiet()).await.unwrap_err()), Some(&AccountError::PageTaken));
    assert_eq!(http_status(&b.acct.unpublish_page(id).await.unwrap_err()), Some(404));
    let e = b.acct.publish_page(page(nb, "otra-cosa", true), read(HTMLS[0]), quiet()).await.unwrap_err();
    assert!(matches!(e.downcast_ref::<folio_sync::Rejected>(), Some(folio_sync::Rejected(folio_cloud_proto::wire::Reject::NotMember))), "{e:#}");
    // What Folio does not write is not taken, and what there was stays.
    p = page(nb, "viaje-a-lisboa", true);
    p.id = id;
    assert_eq!(http_status(&a.acct.publish_page(p, read("<p onclick=\"x\">a</p>"), quiet()).await.unwrap_err()), Some(400));
    assert!(get(&link, None).await.body.contains("Hola"));

    // Another version, at another address: only what changed is sent.
    p = page(nb, "lisboa", true);
    p.id = id;
    p.find = false;
    let sent = Arc::new(AtomicU64::new(0));
    let s = sent.clone();
    a.acct.publish_page(p, read("<p>Adiós</p>"), Arc::new(move |_, all| s.store(all, Ordering::Relaxed))).await.unwrap();
    assert_eq!(sent.load(Ordering::Relaxed), 1);
    assert_eq!(get(&link, None).await.status, 404);
    let link = a.acct.pages().await.unwrap().pages[0].link.clone().unwrap();
    let g = get(&link, None).await;
    assert!(g.body.contains("Adiós") && g.robots.is_some());
    let f = Found::look(&link, None).await.unwrap();
    let (copy, files) = f.copy(|_| Ok(vec![3, 99]), quiet()).await.unwrap();
    assert_eq!((copy.as_slice(), files.len(), files[0].2.as_slice()), (&br#"{"pages":[]}"#[..], 1, &b"\x89PNG"[..]));

    // It goes in the server's backups, and comes back from them whole.
    let (db, blobs, kept) = (srv.dir.path().join("folio-cloud.db"), srv.dir.path().join("blobs"), tempfile::tempdir().unwrap());
    let backup = kept.path().join("backups");
    folio_cloud::admin::backup::Backups::new(backup.clone()).unwrap().make(&db, &blobs, &|_| {}).unwrap();
    let back = kept.path().join("back");
    folio_cloud::admin::backup::restore(&backup, None, &back).unwrap();
    let pages = |d: &std::path::Path| {
        let mut v: Vec<_> = walk(&d.join("blobs")).iter().filter_map(|f| f.split_once("/page/").map(|(_, f)| f.to_string())).collect();
        v.sort();
        v
    };
    assert_eq!(pages(&back), pages(srv.dir.path()));
    assert!(!pages(&back).is_empty());

    a.acct.unpublish_page(id).await.unwrap();
    assert_eq!(get(&link, None).await.status, 404);
    assert_eq!(why(&Found::look(&link, None).await.err().unwrap()), Some(&AccountError::PageGone));
    assert_eq!(a.acct.space().await.unwrap().used_bytes, used);
    assert!(!walk(srv.dir.path()).iter().any(|f| f.contains("/page/")), "its files are gone");
}

fn walk(d: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        if e.path().is_dir() { out.extend(walk(&e.path())) } else { out.push(e.path().to_string_lossy().replace('\\', "/")) }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_page_never_reaches_the_server() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    a.acct.publish_page(page(nb, &random_slug(), false), read(HTMLS[0]), quiet()).await.unwrap();
    let p = a.acct.pages().await.unwrap().pages.remove(0);
    let link = p.link.unwrap();
    let (bare, key) = link.split_once('#').unwrap();
    let g = get(bare, None).await;
    assert!(g.status == 200 && !g.body.contains("Viaje") && g.robots.is_some() && g.csp.contains("sandbox allow-scripts") && !g.csp.contains("allow-same-origin"));
    let sealed = get(&format!("{bare}/f/1"), None).await.body;
    assert!(!sealed.contains("Hola"));
    for f in walk(srv.dir.path()) {
        let b = std::fs::read(&f).unwrap_or_default();
        for secret in [key.as_bytes(), b"Viaje &", b"Ana <b>", b"Hola <a"] {
            assert!(!b.windows(secret.len()).any(|w| w == secret), "{f}");
        }
    }
    let f = Found::look(&link, None).await.unwrap();
    assert_eq!((f.manifest.pages[1].title.as_str(), f.manifest.author.as_deref()), ("Día 1", Some("Ana <b>")));
    assert!(f.copy(|_| Ok(vec![3]), quiet()).await.is_ok());
    // Another key opens nothing.
    let other = folio_cloud_proto::crypto::b64url(&folio_cloud_proto::crypto::random::<32>()[..]);
    assert_eq!(why(&Found::look(&format!("{bare}#{other}"), None).await.err().unwrap()), Some(&AccountError::PageGone));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_edits_publishes_and_who_leads_sees_it() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let b = Client::signup(&srv, "leo@example.test", "b").await;
    let c = Client::signup(&srv, "eva@example.test", "c").await;
    a.add_member(nb, &b, Role::Editor).await;
    a.add_member(nb, &c, Role::Reader).await;
    let e = c.acct.publish_page(page(nb, "de-eva", true), read(HTMLS[0]), quiet()).await.unwrap_err();
    assert!(matches!(e.downcast_ref::<folio_sync::Rejected>(), Some(folio_sync::Rejected(folio_cloud_proto::wire::Reject::ReadOnly))), "{e:#}");
    let e = b.acct.publish_page(page(nb, "de-leo", true), read(HTMLS[0]), quiet()).await.unwrap_err();
    assert_eq!(http_status(&e), Some(403));
    assert!(b.acct.let_editors_publish(nb, true).await.is_err());
    a.acct.let_editors_publish(nb, true).await.unwrap();
    assert_eq!(b.acct.pages().await.unwrap().editors, [nb]);
    b.acct.publish_page(page(nb, "de-leo", true), read(HTMLS[0]), quiet()).await.unwrap();
    assert!(c.acct.pages().await.unwrap().pages.is_empty());
    let seen = a.acct.pages().await.unwrap().pages;
    assert_eq!((seen.len(), seen[0].by.as_deref(), &seen[0].about), (1, Some("leo@example.test"), &None));
    a.acct.unpublish_page(seen[0].id).await.unwrap();
    assert!(b.acct.pages().await.unwrap().pages.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_with_its_own_web_takes_the_copy_there() {
    let web = tempfile::tempdir().unwrap();
    std::fs::write(web.path().join("index.html"), "<!doctype html>").unwrap();
    let srv = Server::start(&["--web-dir", web.path().to_str().unwrap()]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    a.acct.publish_page(page(nb, "viaje", true), read(HTMLS[0]), quiet()).await.unwrap();
    let g = get(&format!("{}/p/viaje/copy", srv.base), None).await;
    assert!(g.status == 200 && g.body.contains("id=\"web\" class=\"button\" href=\"/\""), "{}", g.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pages_have_a_name_of_their_own() {
    let srv = Server::start(&["--pages-domain", "pages.example.test"]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    a.acct.publish_page(page(nb, "viaje", true), read(HTMLS[0]), quiet()).await.unwrap();
    assert_eq!(a.acct.pages().await.unwrap().pages[0].link.as_deref(), Some("https://pages.example.test/viaje"));
    let there = Some("pages.example.test");
    let g = get(&format!("{}/viaje", srv.base), there).await;
    assert!(g.status == 200 && g.body.contains("href=\"/viaje/1\"") && g.body.contains("\"/_/page.css\""), "{}", g.body);
    assert_eq!(get(&format!("{}/_/page.css", srv.base), there).await.status, 200);
    // Nothing else of the server answers there.
    for p in ["/status", "/auth/desktop", "/p/viaje", "/dev/last-code?email=ana@example.test", "/", "//status"] {
        assert_eq!(get(&format!("{}{p}", srv.base), there).await.status, 404, "{p}");
    }
    let g = get(&format!("{}/p/viaje/1", srv.base), None).await;
    assert_eq!((g.status, g.to.as_deref()), (308, Some("https://pages.example.test/viaje/1")));
}
