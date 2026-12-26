//! Backups on a WebDAV server: `folio_store::backup_far::Place` over HTTP. Blocking, for a background thread.
//! The password goes only to the address the person typed: a redirect is not followed.

use std::io::Read;

use anyhow::Result;
use folio_core::webdav::{self, LISTING};
use folio_store::backup_far::{Item, Place};
use web_time::Duration;
use zeroize::Zeroizing;

/// What the server answered, when it is not what was asked for.
#[derive(Debug)]
pub struct Refused(pub u16);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.0)
    }
}

impl std::error::Error for Refused {}

const LIST_MAX: u64 = 64 << 20;

pub struct Dav {
    agent: ureq::Agent,
    /// Ends in `/`.
    folder: String,
    auth: Zeroizing<String>,
}

impl Dav {
    pub fn new(folder: &str, user: &str, password: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .timeout_connect(Some(Duration::from_secs(15)))
            // (a disk of a NAS that sleeps takes its time; what is sent and received has no limit)
            .timeout_recv_response(Some(Duration::from_secs(90)))
            .user_agent("Folio")
            .build()
            .into();
        Self { agent, folder: folder.to_string(), auth: Zeroizing::new(webdav::basic_auth(user, password)) }
    }

    fn run(&self, method: &str, rel: &str, dir: bool, headers: &[(&str, &str)], body: ureq::SendBody) -> Result<ureq::http::Response<ureq::Body>> {
        let mut b = ureq::http::Request::builder().method(method).uri(webdav::inside(&self.folder, rel, dir)).header("Authorization", self.auth.as_str());
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        Ok(self.agent.run(b.body(body)?)?)
    }
}

fn status(r: &ureq::http::Response<ureq::Body>) -> u16 {
    r.status().as_u16()
}

impl Place for Dav {
    fn list(&self, dir: &str) -> Result<Vec<Item>> {
        // (its size said, as in `put`)
        let mut r = self.run("PROPFIND", dir, true, &[("Content-Length", &LISTING.len().to_string()), ("Depth", "1"), ("Content-Type", "application/xml; charset=utf-8")], ureq::SendBody::from_reader(&mut LISTING.as_bytes()))?;
        match status(&r) {
            207 => {}
            404 if !dir.is_empty() => return Ok(Vec::new()),
            s => return Err(Refused(s).into()),
        }
        let xml = r.body_mut().with_config().limit(LIST_MAX).read_to_string()?;
        let l = webdav::listing(&xml, &webdav::inside(&self.folder, dir, true)).map_err(|e| anyhow::anyhow!("{}", e.message))?;
        Ok(l.into_iter().map(|(name, size, dir)| Item { name, size, dir }).collect())
    }

    fn make_dir(&self, dir: &str) -> Result<()> {
        match status(&self.run("MKCOL", dir, true, &[], ureq::SendBody::none())?) {
            // 405: it is there (RFC 4918, 9.3.1).
            200..=299 | 405 => Ok(()),
            s => Err(Refused(s).into()),
        }
    }

    fn put(&self, path: &str, mut from: &mut (dyn Read + Send), size: u64) -> Result<()> {
        // With its size said first: many servers do not take a body in pieces.
        let r = self.run("PUT", path, false, &[("Content-Length", &size.to_string()), ("Content-Type", "application/octet-stream")], ureq::SendBody::from_reader(&mut from))?;
        match status(&r) {
            200..=299 => Ok(()),
            s => Err(Refused(s).into()),
        }
    }

    fn get(&self, path: &str) -> Result<Box<dyn Read + Send>> {
        let r = self.run("GET", path, false, &[("Accept-Encoding", "identity")], ureq::SendBody::none())?;
        match status(&r) {
            200 => Ok(Box::new(r.into_body().into_reader())),
            s => Err(Refused(s).into()),
        }
    }

    fn delete(&self, path: &str) -> Result<()> {
        match status(&self.run("DELETE", path, false, &[], ureq::SendBody::none())?) {
            200..=299 | 404 | 410 => Ok(()),
            s => Err(Refused(s).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};

    /// What a server has: folders (`None`) and files, by path.
    type Disk = Arc<Mutex<BTreeMap<String, Option<Vec<u8>>>>>;

    /// A WebDAV server with one folder, `/dav`, that takes one user.
    fn server(auth: String) -> (String, Disk) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/dav/", l.local_addr().unwrap());
        let disk: Disk = Arc::new(Mutex::new([("/dav".to_string(), None)].into()));
        let d = disk.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let (d, auth) = (d.clone(), auth.clone());
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    let mut s = s;
                    loop {
                        let mut first = String::new();
                        if r.read_line(&mut first).unwrap_or(0) == 0 {
                            return;
                        }
                        let (mut len, mut ok, mut chunked) = (0, false, false);
                        loop {
                            let mut h = String::new();
                            r.read_line(&mut h).unwrap();
                            let Some((k, v)) = h.trim().split_once(": ") else { break };
                            match k.to_ascii_lowercase().as_str() {
                                "content-length" => len = v.parse().unwrap(),
                                "authorization" => ok = v == auth,
                                "transfer-encoding" => chunked = true,
                                _ => {}
                            }
                        }
                        let mut body = vec![0; len];
                        r.read_exact(&mut body).unwrap();
                        let mut w = first.split(' ');
                        let (method, path) = (w.next().unwrap(), w.next().unwrap().trim_end_matches('/').to_string());
                        let mut d = d.lock().unwrap();
                        let parent = path.rsplit_once('/').unwrap().0;
                        let mut out = Vec::new();
                        let code = match method {
                            _ if chunked => 411,
                            _ if !ok => 401,
                            "PROPFIND" if d.contains_key(&path) => {
                                let mut x = String::from(r#"<D:multistatus xmlns:D="DAV:">"#);
                                for (p, f) in d.iter().filter(|(p, _)| **p == path || p.strip_prefix(&path).is_some_and(|n| n.starts_with('/') && !n[1..].contains('/'))) {
                                    let what = f.as_ref().map_or("<D:resourcetype><D:collection/></D:resourcetype>".into(), |f| format!("<D:getcontentlength>{}</D:getcontentlength>", f.len()));
                                    x += &format!("<D:response><D:href>{p}</D:href><D:propstat><D:prop>{what}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>");
                                }
                                out = (x + "</D:multistatus>").into_bytes();
                                207
                            }
                            "MKCOL" if d.contains_key(&path) => 405,
                            "MKCOL" | "PUT" if !d.contains_key(parent) => 409,
                            "MKCOL" => {
                                d.insert(path, None);
                                201
                            }
                            "PUT" => {
                                d.insert(path, Some(body));
                                201
                            }
                            "GET" if d.get(&path).is_some_and(|f| f.is_some()) => {
                                out = d[&path].clone().unwrap();
                                200
                            }
                            "DELETE" if d.remove(&path).is_some() => 204,
                            _ => 404,
                        };
                        let len = if code == 204 { String::new() } else { format!("Content-Length: {}\r\n", out.len()) };
                        s.write_all(format!("HTTP/1.1 {code} x\r\n{len}\r\n").as_bytes()).unwrap();
                        s.write_all(&out).unwrap();
                    }
                });
            }
        });
        (at, disk)
    }

    #[test]
    fn a_backup_goes_to_a_server_and_comes_back() {
        use folio_store::backup::{self, BackupSource};
        use folio_store::{Store, StoreOptions, backup_far};
        // (any will do; made here, never written down)
        let pass = format!("{:x}", std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), 0));
        let (at, disk) = server(webdav::basic_auth("ana", &pass));
        let refused = |r: Result<()>| r.unwrap_err().downcast_ref::<Refused>().map(|r| r.0);
        assert_eq!(refused(backup_far::try_out(&Dav::new(&at, "ana", "x"))), Some(401));
        assert_eq!(refused(backup_far::try_out(&Dav::new(&at.replace("/dav/", "/otra/"), "ana", &pass))), Some(409));
        let place = Dav::new(&at, "ana", &pass);
        backup_far::try_out(&place).unwrap();
        assert_eq!(disk.lock().unwrap().len(), 2, "the test file is gone");

        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("nb.db");
        let mut s = Store::create(&db, StoreOptions::default()).unwrap();
        s.create_page(None, "Página").unwrap();
        s.add_attachment_bytes(&vec![5u8; 3 << 20], Some("a.bin"), None).unwrap();
        s.checkpoint().unwrap();
        let src = BackupSource { db: &db, dek: None, notebook_id: "nb", notebook_name: "x", app_version: "0" };
        let (stop, quiet) = (std::sync::atomic::AtomicBool::new(false), |_: backup::Phase, _: u64, _: u64| {});
        let now = folio_store::notebooks::now_ms() as i64;
        backup_far::send(&src, "dev", &place, d.path(), now + 5000, 3, &quiet, &stop).unwrap();
        let second = backup_far::send(&src, "dev", &place, d.path(), now + 6000, 3, &quiet, &stop).unwrap();
        assert!(second.bytes < 3 << 20);
        let l = backup_far::list(&place, Some("nb")).unwrap();
        assert_eq!(l.len(), 2);
        let file = d.path().join("b.foliobackup");
        backup_far::bring(&place, &l[1], &file, &quiet, &stop).unwrap();
        backup::verify_file(&file, &quiet, &stop).unwrap();
    }
}
