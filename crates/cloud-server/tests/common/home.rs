//! A server of one's own, started as its program, and its panel as the page calls it.
#![allow(dead_code)]

use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud_proto::crypto::{hex, random};
use serde_json::Value;

pub struct Home {
    pub child: Child,
    pub folio: String,
    pub panel: String,
    pub cookie: Option<String>,
    /// What Docker would keep as its log.
    pub said: Arc<Mutex<Vec<String>>>,
    /// The times [`Home::back`] has seen it start again.
    pub again: usize,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn new_password() -> String {
    hex(&random::<12>()[..])
}

pub fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().disable_verification(true).build();
    ureq::Agent::config_builder().http_status_as_error(false).tls_config(tls).timeout_global(Some(Duration::from_secs(20))).build().into()
}

impl Home {
    pub fn start(data: &Path, backups: &Path) -> Home {
        Home::start_as("home", data, backups)
    }

    pub fn start_as(edition: &str, data: &Path, backups: &Path) -> Home {
        Home::start_with(edition, data, backups, &[])
    }

    pub fn start_with(edition: &str, data: &Path, backups: &Path, more: &[String]) -> Home {
        let mut child = Command::new(env!("CARGO_BIN_EXE_folio-cloud"))
            .args([edition, "--listen", "127.0.0.1:0", "--admin-listen", "127.0.0.1:0", "--data-dir"])
            .arg(data)
            .arg("--backup-dir")
            .arg(backups)
            .args(more)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut panel = String::new();
        let folio = loop {
            let l = lines.next().expect("it starts").unwrap();
            if let Some(a) = l.strip_prefix("administration panel at ") {
                panel = a.trim().replace("localhost", "127.0.0.1");
            }
            if let Some(a) = l.strip_prefix("listening on ") {
                break a.trim().to_string();
            }
        };
        let said = Arc::new(Mutex::new(Vec::new()));
        let to = said.clone();
        std::thread::spawn(move || lines.map_while(Result::ok).for_each(|l| to.lock().unwrap().push(l)));
        Home { child, folio, panel, cookie: None, said, again: 0 }
    }

    pub fn raw(&mut self, method: &str, path: &str, body: Value, headers: &[(&str, &str)]) -> (u16, Vec<u8>) {
        let mut r = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.panel));
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        if let Some(c) = &self.cookie {
            r = r.header("Cookie", c);
        }
        let r = if matches!(method, "GET" | "DELETE") { agent().run(r.body(()).unwrap()) } else { agent().run(r.body(body.to_string()).unwrap()) };
        let Ok(r) = r else { return (0, Vec::new()) };
        if let Some(c) = r.headers().get("set-cookie") {
            self.cookie = Some(c.to_str().unwrap().split(';').next().unwrap().into());
        }
        (r.status().as_u16(), r.into_body().read_to_vec().unwrap())
    }

    pub fn call(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let origin = self.panel.clone();
        let (s, b) = self.raw(method, path, body, &[("Origin", &origin), ("Content-Type", "application/json")]);
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    #[track_caller]
    pub fn ok(&mut self, method: &str, path: &str, body: Value) -> Value {
        let (mut s, mut v) = self.call(method, path, body.clone());
        // The first backup is made on its own just after the start, and on a slow computer it is still going.
        for _ in 0..100 {
            if s != 409 || v["message"] != "a backup is being made" {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            (s, v) = self.call(method, path, body.clone());
        }
        assert_eq!(s, 200, "{method} {path}: {v}");
        v
    }

    #[track_caller]
    pub fn no(&mut self, method: &str, path: &str, body: Value, code: &str) {
        let (s, v) = self.call(method, path, body);
        assert!(s >= 400 && v["code"] == code, "{method} {path}: {s} {v}, not {code}");
    }

    /// After something that starts it again. It says so when it has: until then, who answers is the one that is leaving.
    #[track_caller]
    pub fn back(&mut self) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        let starts = loop {
            let n = self.said.lock().unwrap().iter().filter(|l| l.starts_with("listening on ")).count();
            if n > self.again {
                break n;
            }
            assert!(Instant::now() < until, "it does not start again");
            std::thread::sleep(Duration::from_millis(20));
        };
        self.again = starts;
        loop {
            let (s, v) = self.call("GET", "/api/state", Value::Null);
            if s == 200 {
                return v;
            }
            assert!(Instant::now() < until, "it does not come back");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn status(&self, scheme: &str) -> Option<Value> {
        let r = agent().get(format!("{scheme}://{}/status", self.folio)).call().ok()?;
        serde_json::from_str(&r.into_body().read_to_string().ok()?).ok()
    }
}
