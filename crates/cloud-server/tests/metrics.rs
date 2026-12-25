//! `/metrics` and the terminal's commands, next to the running server.

mod common;

use std::process::Command;
use std::time::Duration;

use common::*;
use folio_sync::Rejected;

fn terminal(srv: &Server, args: &[&str]) -> Result<String, String> {
    let o = Command::new(env!("CARGO_BIN_EXE_folio-cloud")).arg("admin").args(args).arg("--data-dir").arg(srv.dir.path()).output().unwrap();
    let text = |b| String::from_utf8(b).unwrap();
    if o.status.success() { Ok(text(o.stdout)) } else { Err(text(o.stderr)) }
}

fn metric(text: &str, name: &str) -> u64 {
    let key = format!("folio_cloud_{name} ");
    text.lines().find_map(|l| l.strip_prefix(&key)).unwrap_or_else(|| panic!("no {name} in {text}")).parse().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metrics_count_and_name_nobody() {
    let srv = Server::start(&["--metrics-listen", "127.0.0.1:0"]);
    let url = srv.metrics.clone().expect("its address");
    let read = || ureq::get(&url).call().unwrap().into_body().read_to_string().unwrap();
    assert_eq!((metric(&read(), "accounts"), metric(&read(), "batches_stored_total")), (0, 0));

    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    a.start(nb).await;
    a.edit(|s| s.create_page(None, "Uno").unwrap());
    wait_until(Duration::from_secs(20), "something is stored", || metric(&read(), "batches_stored_total") > 0).await;
    let m = read();
    assert_eq!((metric(&m, "accounts"), metric(&m, "notebooks"), metric(&m, "connections"), metric(&m, "errors_total")), (1, 1, 1, 0));
    assert!(metric(&m, "batch_bytes_total") > 0 && metric(&m, "resident_memory_bytes") > 0);
    for private in ["ana", "example", &nb.to_string()] {
        assert!(!m.contains(private), "{m}");
    }
    // Not on the address everybody reaches.
    assert!(matches!(ureq::get(&format!("{}/metrics", srv.base)).call(), Err(ureq::Error::StatusCode(404))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_from_the_terminal() {
    let srv = Server::start(&[]);
    let mail = "ana@example.test";
    let mut a = Client::signup(&srv, mail, "a").await;
    a.create_local();
    a.publish().await;
    let stats = terminal(&srv, &["stats"]).unwrap();
    assert!(stats.contains("accounts\t1\n") && stats.contains("notebooks\t1\n"), "{stats}");
    let shown = terminal(&srv, &["account", "show", mail]).unwrap();
    assert!(shown.contains("state\tactive") && shown.contains("notebook\t"), "{shown}");

    assert!(terminal(&srv, &["account", "limit", mail, "5"]).unwrap().contains("of 5000000 bytes"));
    assert_eq!(a.acct.info().await.unwrap().quota_bytes, 5_000_000);
    assert!(terminal(&srv, &["account", "limit", mail, "default"]).unwrap().contains("of 1000000000 bytes"));

    assert!(terminal(&srv, &["account", "suspend", mail]).unwrap().contains("state\tsuspended"));
    assert!(a.acct.info().await.unwrap_err().is::<Rejected>());
    assert!(terminal(&srv, &["account", "resume", mail]).unwrap().contains("state\tactive"));
    a.acct.info().await.unwrap();

    let gone = terminal(&srv, &["account", "delete", mail]).unwrap();
    assert!(gone.contains("state\tdeleting") && gone.contains("deleted in\t"), "{gone}");
    assert!(terminal(&srv, &["account", "keep", mail]).unwrap().contains("state\tactive"));

    for bad in [&["account", "show", "nobody@example.test"][..], &["account", "limit", mail, "much"], &["account", "limit", mail], &["account", "burn", mail], &["account", "show", mail, "5"]] {
        assert!(terminal(&srv, bad).is_err(), "{bad:?}");
    }
    let log = srv.db().admin_log(None, None).unwrap().0;
    assert_eq!(log.len(), 6, "what changed something is in the log: {log:?}");
}
