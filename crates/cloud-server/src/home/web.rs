//! What a server of one's own asks outside, and only if its owner left it on: whether there is a newer version,
//! and its notices by ntfy or a webhook. Nothing about the people or what they keep goes in it.

use std::time::Duration;

use anyhow::{Context as _, Result};

const RELEASES: &str = "https://api.github.com/repos/Minealex2001/Folio-Phoenix/releases/latest";

pub(super) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).user_agent("folio-cloud").build().into()
}

/// The last version published, without its `v`. `None`: there is none yet.
pub fn latest_version() -> Result<Option<String>> {
    let mut r = agent().get(RELEASES).header("accept", "application/vnd.github+json").call()?;
    if r.status() == 404 {
        return Ok(None);
    }
    anyhow::ensure!(r.status().is_success(), "status {}", r.status());
    let v: serde_json::Value = serde_json::from_str(&r.body_mut().read_to_string()?)?;
    Ok(v["tag_name"].as_str().map(|t| t.trim_start_matches('v').to_string()))
}

/// Is `a` a later version than `b`?
pub fn newer(a: &str, b: &str) -> bool {
    let n = |s: &str| -> Option<Vec<u64>> { s.split(['-', '+']).next()?.split('.').map(|p| p.parse().ok()).collect() };
    matches!((n(a), n(b)), (Some(a), Some(b)) if a > b)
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
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        assert!(newer("1.10.0", "1.9.9") && newer("1.0.1", "1.0.0") && newer("2.0.0-beta.1", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0") && !newer("0.9.0", "1.0.0") && !newer("nightly", "1.0.0"));
    }

    #[test]
    fn base64_as_everybody_writes_it() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| b64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
