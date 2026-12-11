//! A tiny HTTP/1.1 server on 127.0.0.1 for the download tests (one thread per connection).

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use crate::download::Fetcher;

#[derive(Clone, Copy, Debug)]
pub enum Behaviour {
    /// 200, or 206 for a `Range` request.
    Normal,
    /// The first request announces the whole length and drops the connection after n bytes; later
    /// requests behave normally.
    CutAfter(usize),
    /// Always 200 with the whole body.
    IgnoreRange,
    /// 302 to the body (as the Location).
    Redirect,
}

struct Route {
    path: String,
    body: Vec<u8>,
    how: Behaviour,
    hits: usize,
}

#[derive(Default)]
struct Shared {
    routes: Vec<Route>,
    ranges: Vec<Option<u64>>,
}

pub struct TestServer {
    port: u16,
    shared: Arc<Mutex<Shared>>,
}

impl TestServer {
    pub fn start(routes: Vec<(String, Vec<u8>, Behaviour)>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Mutex::new(Shared {
            routes: routes.into_iter().map(|(path, body, how)| Route { path, body, how, hits: 0 }).collect(),
            ranges: Vec::new(),
        }));
        let s = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let s = s.clone();
                std::thread::spawn(move || {
                    let _ = serve(stream, &s);
                });
            }
        });
        TestServer { port, shared }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn fetcher(&self) -> Fetcher {
        Fetcher::for_tests(&["127.0.0.1"])
    }

    /// The `Range` start of every request so far (None: no Range).
    pub fn ranges(&self) -> Vec<Option<u64>> {
        self.shared.lock().unwrap().ranges.clone()
    }

    pub fn add_route(&self, path: &str, body: Vec<u8>, how: Behaviour) {
        self.shared.lock().unwrap().routes.push(Route { path: path.into(), body, how, hits: 0 });
    }

    pub fn body_of(&self, path: &str) -> Vec<u8> {
        self.shared.lock().unwrap().routes.iter().find(|r| r.path == path).map(|r| r.body.clone()).unwrap_or_default()
    }

    pub fn hits(&self, path: &str) -> usize {
        self.shared.lock().unwrap().routes.iter().find(|r| r.path == path).map_or(0, |r| r.hits)
    }
}

fn serve(stream: TcpStream, shared: &Mutex<Shared>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
        let mut range: Option<u64> = None;
        loop {
            let mut h = String::new();
            reader.read_line(&mut h)?;
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':')
                && k.eq_ignore_ascii_case("range")
            {
                range = v.trim().strip_prefix("bytes=").and_then(|r| r.trim_end_matches('-').parse().ok());
            }
        }
        let (body, how, first) = {
            let mut g = shared.lock().unwrap();
            g.ranges.push(range);
            match g.routes.iter_mut().find(|r| r.path == path) {
                Some(r) => {
                    r.hits += 1;
                    (r.body.clone(), r.how, r.hits == 1)
                }
                None => {
                    out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
                    continue;
                }
            }
        };
        match how {
            Behaviour::Redirect => {
                let loc = String::from_utf8(body).unwrap();
                write!(out, "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\n\r\n")?;
            }
            Behaviour::CutAfter(n) if first => {
                write!(out, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len())?;
                out.write_all(&body[..n])?;
                out.flush()?;
                return Ok(()); // drop the connection mid-body
            }
            _ => {
                let honour = !matches!(how, Behaviour::IgnoreRange);
                match range {
                    Some(start) if honour && start as usize >= body.len() => {
                        write!(out, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n\r\n", body.len())?;
                    }
                    Some(start) if honour => {
                        let rest = &body[start as usize..];
                        write!(
                            out,
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\n\r\n",
                            body.len() - 1,
                            body.len(),
                            rest.len()
                        )?;
                        out.write_all(rest)?;
                    }
                    _ => {
                        write!(out, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len())?;
                        out.write_all(&body)?;
                    }
                }
            }
        }
        out.flush()?;
    }
}
