//! «Folio en el navegador»: whether the page a server gives is the one Folio made and signed. The page cannot say so
//! itself, so it is asked from a computer.

use std::time::Duration;

use anyhow::{Result, ensure};
use folio_update::page::{self, Page};
use folio_update::{Edition, TrustedKeys};

use super::Server;

const WAIT: Duration = Duration::from_secs(120);
/// No file of the page is over 8 MiB (tools/web/build.sh).
const BIGGEST: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Signed by Folio, and every file is what it signed.
    Good { version: String },
    /// There is a page, and nobody vouches for it.
    Unsigned,
    /// Signed, and not like that.
    Altered,
    NoPage,
}

/// Where the page of `server` is.
pub fn address(server: &Server) -> &str {
    match server {
        Server::Own(b) => b,
        Server::Folio if folio_update::identity().edition == Edition::Main => "https://app.folio.com.es",
        Server::Folio => "https://nightly.folio-web-6wm.pages.dev",
    }
}

async fn get(base: &str, path: &str) -> Result<Option<Vec<u8>>> {
    let (status, body) = folio_sync::public(base, path, BIGGEST, WAIT).await?;
    ensure!(status == 200 || status == 404, "GET {path}: {status}");
    Ok(body.filter(|_| status == 200))
}

pub async fn check(base: &str, keys: &TrustedKeys) -> Result<Verdict> {
    let is_page = |b: &[u8]| b.windows(12).any(|w| w == b"data-program");
    let Some(home) = get(base, "/").await?.filter(|b| is_page(b)) else { return Ok(Verdict::NoPage) };
    // Where there is no such file Cloudflare answers with the page itself.
    let Some(signed) = get(base, &format!("/{}", page::FILE)).await?.filter(|b| !is_page(b)) else { return Ok(Verdict::Unsigned) };
    let page: Page = match page::verify(&signed, keys) {
        Ok(p) => p,
        Err(e) => {
            crate::diag::warn("cloud: the signature of the web page is not good", &[("error", crate::diag::text(e.to_string()))]);
            return Ok(Verdict::Altered);
        }
    };
    if !page.is("index.html", &home) {
        return Ok(Verdict::Altered);
    }
    for f in page.files.keys().filter(|f| *f != "index.html") {
        if !get(base, &format!("/{f}")).await?.is_some_and(|b| page.is(f, &b)) {
            crate::diag::warn("cloud: a file of the web page is not what was signed", &[("file", crate::diag::text(f))]);
            return Ok(Verdict::Altered);
        }
    }
    Ok(Verdict::Good { version: page.version })
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_update::SecretKey;
    use folio_update::channel::Channel;
    use sha2::{Digest as _, Sha256};
    use std::collections::HashMap;
    use std::io::{BufRead as _, BufReader, Write as _};

    /// A server with these files, on a port of its own.
    fn serve(files: HashMap<&'static str, Vec<u8>>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming().map_while(Result::ok) {
                let mut lines = BufReader::new(&s).lines().map_while(Result::ok);
                let first = lines.next().unwrap_or_default();
                lines.take_while(|l| !l.is_empty()).for_each(drop);
                let body = first.split(' ').nth(1).and_then(|p| files.get(p));
                let (status, body) = body.map_or(("404 Not Found", &b""[..]), |b| ("200 OK", b));
                let _ = write!(&s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|()| (&s).write_all(body));
            }
        });
        base
    }

    #[test]
    fn a_page_is_only_good_as_it_was_signed() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).build().unwrap();
        let look = |files, keys: &TrustedKeys| rt.block_on(check(&serve(files), keys)).unwrap();
        let sum = |b: &[u8]| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
        let (home, js) = (b"<html data-program=\"x\">".to_vec(), b"folio()".to_vec());
        let key = SecretKey::generate();
        let keys = TrustedKeys::new(vec![key.public()]);
        let p = Page { version: "1.2.3".into(), channel: Channel::Beta, files: [("index.html".into(), sum(&home)), ("folio.js".into(), sum(&js))].into() };
        let signed = page::sign(&p, &key).unwrap();
        let files = |js: &[u8], list: &[u8]| HashMap::from([("/", home.clone()), ("/folio.js", js.to_vec()), ("/folio-web.json", list.to_vec())]);
        assert_eq!(look(files(&js, &signed), &keys), Verdict::Good { version: "1.2.3".into() });
        assert_eq!(look(files(b"other()", &signed), &keys), Verdict::Altered);
        let other = TrustedKeys::new(vec![SecretKey::generate().public()]);
        assert_eq!(look(files(&js, &signed), &other), Verdict::Altered);
        assert_eq!(look(files(&js, &home), &keys), Verdict::Unsigned);
        assert_eq!(look(HashMap::from([("/", home.clone())]), &keys), Verdict::Unsigned);
        assert_eq!(look(HashMap::new(), &keys), Verdict::NoPage);
        assert!(rt.block_on(check("http://127.0.0.1:9", &keys)).is_err());
    }
}
