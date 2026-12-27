//! What a server of one's own asks outside, and only if its owner left it on: whether there is a newer version,
//! and its notices by ntfy or a webhook. Nothing about the people or what they keep goes in it.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result};
use folio_update::channel::identity_of;
use folio_update::download::Fetcher;
use folio_update::index::current_platform;
use folio_update::updater::INDEX_BASE_URL;
use folio_update::{Decision, Edition, InstallKind, TrustedKeys, UpdateError, Updater, Version};

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).user_agent("folio-cloud").build().into()
}

/// What there is in this server's channel: a Nightly looks at Nightlies; a Beta or a stable one, at both of those.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Newer(String),
    Latest,
    /// Nothing has been published in it yet.
    Nothing,
}

/// The same signed lists and rules as Folio on a computer and on a phone (`folio-update`). `lists`: in the tests, where
/// they are and whose signature is good.
pub fn look(data_dir: &Path, current: &str, lists: Option<&(String, String)>) -> Result<Found, UpdateError> {
    let edition = if current.contains("-nightly.") { Edition::Nightly } else { Edition::Main };
    let (base, keys, get) = match lists {
        Some((base, key)) => (base.clone(), TrustedKeys::from_constant(key)?, Fetcher::for_tests(&["127.0.0.1"])),
        None => (INDEX_BASE_URL.into(), TrustedKeys::release()?, Fetcher::github()),
    };
    let u = Updater::with(
        data_dir,
        identity_of(edition),
        Version::parse(current).unwrap_or_else(folio_update::current_version),
        Some(keys),
        get,
        base,
        format!("cloud-{}", current_platform()),
        InstallKind::Unsupported(String::new()),
    )
    .of_the_server();
    Ok(match u.check(crate::db::now_ms())? {
        Decision::Available(o) => Found::Newer(o.version.to_string()),
        Decision::NothingPublished => Found::Nothing,
        Decision::UpToDate | Decision::WaitForChannel { .. } | Decision::NoAssetForPlatform { .. } => Found::Latest,
    })
}

/// Is `a` a later version than `b`?
pub fn newer(a: &str, b: &str) -> bool {
    matches!((Version::parse(a), Version::parse(b)), (Some(a), Some(b)) if a > b)
}

/// A notice: ntfy takes the text as it is, a webhook a JSON with `text` (what chat services read).
pub fn notify(url: &str, ntfy: bool, title: &str, text: &str) -> Result<()> {
    let a = agent();
    let r = if ntfy {
        // A header has no accents; ntfy also reads the title from here, encoded as RFC 2047.
        a.post(url).header("title", format!("=?UTF-8?B?{}?=", b64(title.as_bytes()))).send(text)
    } else {
        a.post(url).header("content-type", "application/json").send(serde_json::json!({ "title": title, "text": format!("{title}\n{text}") }).to_string())
    }
    .context("the notice")?;
    anyhow::ensure!(r.status().is_success(), "status {}", r.status());
    Ok(())
}

fn b64(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            (0..4).map(move |i| if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
        })
        .collect()
}

/// Does the server's name lead to a Folio server through the proxy in front?
pub fn answers(domain: &str) -> Result<bool> {
    let mut r = agent().get(format!("https://{domain}/status")).call()?;
    Ok(r.status().is_success() && r.body_mut().read_to_string()?.contains("\"folio-cloud\""))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};

    use folio_update::index::{Asset, INDEX_FORMAT, INDEX_FORMAT_VERSION, sign};
    use folio_update::{Channel, ReleaseIndex, SecretKey};

    use super::*;

    #[test]
    fn versions_are_compared_whole() {
        assert!(newer("1.10.0", "1.9.9") && newer("2.0.0-beta.1", "1.0.0"));
        assert!(newer("0.1.0-nightly.202612270400", "0.1.0-nightly.202612260957+abc1234"));
        // The list has no commit; the server says its own.
        assert!(!newer("0.1.0-nightly.202612260957", "0.1.0-nightly.202612260957+abc1234"));
        assert!(!newer("1.0.0", "1.0.0") && !newer("0.9.0", "1.0.0") && !newer("-", "1.0.0") && !newer("", "1.0.0"));
    }

    /// A place with these lists, signed: (file, channel, version).
    fn lists(key: &SecretKey, all: &[(&str, Channel, &str)]) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let files: Vec<(String, Vec<u8>)> = all
            .iter()
            .map(|(file, channel, version)| {
                let i = ReleaseIndex {
                    format: INDEX_FORMAT.into(),
                    format_version: INDEX_FORMAT_VERSION,
                    channel: *channel,
                    version: version.to_string(),
                    date: "2026-12-27T04:00:00Z".into(),
                    published_ms: 1,
                    notes: String::new(),
                    notebook_format: 1,
                    assets: [(format!("cloud-{}", current_platform()), Asset { url: format!("{base}/f"), size: 1, sha256: "0".repeat(64) })].into(),
                };
                (format!("/{file}"), sign(&i.to_json(), key).unwrap())
            })
            .collect();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut asked = String::new();
                for line in BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()) {
                    if asked.is_empty() {
                        asked = line.split(' ').nth(1).unwrap_or_default().into();
                    }
                }
                let f = files.iter().find(|f| f.0 == asked);
                let _ = write!(s, "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if f.is_some() { "200 OK" } else { "404 Not Found" }, f.map_or(0, |f| f.1.len()));
                let _ = s.write_all(f.map_or(&[][..], |f| &f.1));
            }
        });
        base
    }

    #[test]
    fn each_server_looks_in_its_own_channel() {
        const NIGHT: &str = "0.1.0-nightly.202612260957+abc1234";
        let key = SecretKey::generate();
        let public = key.public().to_base64();
        let ask = |all: &[(&str, Channel, &str)], current: &str| look(tempfile::tempdir().unwrap().path(), current, Some(&(lists(&key, all), public.clone())));
        let night = ("folio-cloud-update-nightly.json", Channel::Nightly, "0.1.0-nightly.202612270400");
        let beta = ("folio-cloud-update-beta.json", Channel::Beta, "0.2.0-beta.1");
        let stable = ("folio-cloud-update-stable.json", Channel::Stable, "0.2.0");
        assert_eq!(ask(&[night, beta, stable], NIGHT).unwrap(), Found::Newer(night.2.into()));
        assert_eq!(ask(&[night], "0.1.0-nightly.202612270400+abc1234").unwrap(), Found::Latest);
        assert_eq!(ask(&[beta, stable], NIGHT).unwrap(), Found::Nothing);
        // A beta or a stable one: the later of both, and never a Nightly.
        assert_eq!(ask(&[night, beta], "0.1.0").unwrap(), Found::Newer(beta.2.into()));
        assert_eq!(ask(&[night, beta, stable], "0.2.0-beta.1").unwrap(), Found::Newer(stable.2.into()));
        assert_eq!(ask(&[night, beta, stable], "0.2.0").unwrap(), Found::Latest);
        assert_eq!(ask(&[night], "0.1.0").unwrap(), Found::Nothing);
        // The app's list says nothing of the server.
        assert_eq!(ask(&[("folio-update-nightly.json", Channel::Nightly, night.2)], NIGHT).unwrap(), Found::Nothing);
        // Signed by somebody else, and with nobody there.
        let other = SecretKey::generate().public().to_base64();
        assert!(look(tempfile::tempdir().unwrap().path(), NIGHT, Some(&(lists(&key, &[night]), other))).is_err());
        assert!(matches!(look(tempfile::tempdir().unwrap().path(), NIGHT, Some(&("http://127.0.0.1:1".into(), public.clone()))), Err(UpdateError::Network(_))));
    }

    #[test]
    fn base64_as_everybody_writes_it() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| b64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
