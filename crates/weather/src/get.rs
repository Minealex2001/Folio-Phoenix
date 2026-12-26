//! Asking, only when it is time to, and what is kept in between.

use std::time::Duration;

use serde_json::{Value, json};

use crate::{Forecast, Place};

const MIN: i64 = 60_000;
/// Never sooner than this, whatever `Expires` says.
const LEAST: i64 = 30 * MIN;

/// The last answer, for the place it was asked for. It goes to a file: closing Folio does not make it ask again.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub place: Place,
    pub forecast: Forecast,
    text: String,
    changed: String,
    until: i64,
}

impl Kept {
    /// When it may be asked for again.
    pub fn until(&self) -> i64 {
        self.until
    }

    pub fn to_json(&self) -> Value {
        json!({ "place": self.place.to_json(), "text": self.text, "changed": self.changed, "until": self.until })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let text = v.get("text")?.as_str()?.to_string();
        Some(Self { place: Place::from_json(v.get("place")?)?, forecast: Forecast::parse(&text)?, text, changed: v.get("changed").and_then(Value::as_str).unwrap_or("").into(), until: v.get("until")?.as_i64()? })
    }
}

/// It could not be; not to be asked again for `wait_ms`. `status`: 0, nobody answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed {
    pub status: u16,
    pub wait_ms: i64,
}

impl Failed {
    fn of(status: u16) -> Self {
        // They go too fast, or are not wanted: much less.
        let wait = if matches!(status, 403 | 429) { 120 } else { 10 };
        Self { status, wait_ms: wait * MIN }
    }
}

struct Answer {
    status: u16,
    text: String,
    expires: String,
    changed: String,
}

fn address(p: &Place) -> String {
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    let host = std::env::var("FOLIO_TEST_WEATHER").ok();
    #[cfg(not(all(debug_assertions, not(target_arch = "wasm32"))))]
    let host: Option<String> = None;
    let host = host.unwrap_or_else(|| "https://api.met.no".into());
    let up = p.metres.map(|m| format!("&altitude={}", m.clamp(-500, 9000))).unwrap_or_default();
    format!("{host}/weatherapi/locationforecast/2.0/compact?lat={:.2}&lon={:.2}{up}", p.lat, p.lon)
}

/// The forecast of `place`: the one kept while it holds, or another. On a computer it blocks, whoever calls is on a
/// thread of its own; in a browser it waits.
pub async fn get(place: &Place, kept: Option<Kept>, now: i64) -> Result<Kept, Failed> {
    let kept = kept.filter(|k| k.place == *place);
    if let Some(k) = &kept
        && now < k.until
        && k.until < now + 24 * 60 * MIN
    {
        return Ok(k.clone());
    }
    let a = ask(&address(place), kept.as_ref().map(|k| k.changed.as_str()).filter(|c| !c.is_empty())).await.ok_or(Failed::of(0))?;
    let expires = httpdate::parse_http_date(&a.expires).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
    // Not all of Folio at the same instant.
    let until = expires.clamp(now + LEAST, now + 12 * 60 * MIN) + now.rem_euclid(7 * MIN);
    match (a.status, kept) {
        (304, Some(k)) => Ok(Kept { until, ..k }),
        (200 | 203, _) => {
            let forecast = Forecast::parse(&a.text).ok_or(Failed::of(a.status))?;
            Ok(Kept { place: place.clone(), forecast, text: a.text, changed: a.changed, until })
        }
        (s, _) => Err(Failed::of(s)),
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn ask(url: &str, changed: Option<&str>) -> Option<Answer> {
    let who = concat!("Folio/", env!("CARGO_PKG_VERSION"), " github.com/Minealex2001/Folio-Phoenix");
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(20))).user_agent(who).build().into();
    let mut r = agent.get(url);
    if let Some(c) = changed {
        r = r.header("If-Modified-Since", c);
    }
    let mut r = r.call().ok()?;
    let of = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (status, expires, changed) = (r.status().as_u16(), of("expires"), of("last-modified"));
    let text = r.body_mut().with_config().limit(2 << 20).read_to_string().ok()?;
    Some(Answer { status, text, expires, changed })
}

/// The browser says which page asks, and looks by itself at whether what it kept is still good: a header of ours would
/// make it ask for permission first, which they do not answer.
#[cfg(target_arch = "wasm32")]
async fn ask(url: &str, _: Option<&str>) -> Option<Answer> {
    use wasm_bindgen::{JsCast, prelude::*};
    use wasm_bindgen_futures::JsFuture;
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = fetch)]
        fn fetch(r: &web_sys::Request) -> js_sys::Promise;
        #[wasm_bindgen(js_name = setTimeout)]
        fn set_timeout(f: &js_sys::Function, ms: i32) -> JsValue;
    }
    let init = web_sys::RequestInit::new();
    init.set_credentials(web_sys::RequestCredentials::Omit);
    let request = web_sys::Request::new_with_str_and_init(url, &init).ok()?;
    let late = js_sys::Promise::new(&mut |_, no| drop(set_timeout(&no, Duration::from_secs(20).as_millis() as i32)));
    let r: web_sys::Response = JsFuture::from(js_sys::Promise::race(&js_sys::Array::of2(&fetch(&request), &late))).await.ok()?.unchecked_into();
    let of = |k: &str| r.headers().get(k).ok().flatten().unwrap_or_default();
    let (status, expires, changed) = (r.status(), of("expires"), of("last-modified"));
    let text = JsFuture::from(r.text().ok()?).await.ok()?.as_string()?;
    Some(Answer { status, text, expires, changed })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    /// Whoever asks says who it is, does not ask again before time, and then only for what changed.
    #[test]
    fn asks_as_they_want_it() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // SAFETY: the only test of this crate that looks at the environment.
        unsafe { std::env::set_var("FOLIO_TEST_WEATHER", format!("http://{}", l.local_addr().unwrap())) };
        let now = 20_000 * 24 * 60 * MIN;
        let body = crate::forecast::tests::sample(now, 10);
        let date = |ms: i64| httpdate::fmt_http_date(std::time::UNIX_EPOCH + Duration::from_millis(ms as u64));
        let (e1, e2) = (date(now + 60 * MIN), date(now + 180 * MIN));
        let h = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for r in [
                format!("200 OK\r\nExpires: {e1}\r\nLast-Modified: then\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
                format!("304 Not Modified\r\nExpires: {e2}\r\n\r\n"),
                "429 Too Many\r\nContent-Length: 0\r\n\r\n".into(),
            ] {
                let (mut s, _) = l.accept().unwrap();
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap();
                heads.push(String::from_utf8_lossy(&b[..n]).to_lowercase());
                write!(s, "HTTP/1.1 {}", r.replacen("\r\n", "\r\nConnection: close\r\n", 1)).unwrap();
            }
            heads
        });
        let place = Place { name: "Aquí".into(), region: String::new(), country: "ES".into(), lat: 40.416_77, lon: -3.703_79, metres: Some(655) };
        let get = |k: Option<Kept>, now: i64| futures::executor::block_on(super::get(&place, k, now));
        let a = get(None, now).unwrap();
        assert!(a.until >= now + 60 * MIN);
        assert_eq!(Kept::from_json(&a.to_json()), Some(a.clone()));
        // (nobody is asked here)
        assert_eq!(get(Some(a.clone()), now + 59 * MIN).unwrap(), a);
        let b = get(Some(a.clone()), now + 90 * MIN).unwrap();
        assert!(b.until >= now + 180 * MIN && b.forecast == a.forecast);
        assert_eq!(get(Some(b), now + 300 * MIN), Err(Failed { status: 429, wait_ms: 120 * MIN }));
        let heads = h.join().unwrap();
        assert!(heads[0].contains("lat=40.42&lon=-3.70&altitude=655"), "{}", heads[0]);
        assert!(heads[0].contains("user-agent: folio/") && !heads[0].contains("if-modified"));
        assert!(heads[1].contains("if-modified-since: then"));
    }
}
