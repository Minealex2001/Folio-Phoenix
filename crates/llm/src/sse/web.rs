//! The same requests from a browser: its `fetch`, waited for without stopping the page. The key goes from the browser
//! to the provider and nowhere else.

use std::io::{self, BufRead};

use js_sys::{Array, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, Headers, ReadableStreamDefaultReader, Request, RequestCache, RequestCredentials, RequestInit, RequestRedirect, Response};

use super::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = fetch)]
    fn fetch(r: &Request) -> Promise;
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(f: &js_sys::Function, ms: i32) -> JsValue;
}

/// How often a wait looks at whether it was cancelled.
const LOOK: i32 = 100;
/// The longest answer read whole.
const MAX_BODY: usize = 16 * 1024 * 1024;

fn js(e: &JsValue) -> String {
    let text = Reflect::get(e, &"message".into()).ok().and_then(|m| m.as_string());
    text.or_else(|| e.as_string()).unwrap_or_else(|| "failed".into())
}

/// What came of waiting for something of the browser's.
enum Waited {
    Got(JsValue),
    Failed(String),
    Late,
    Cancelled,
}

async fn wait(p: &Promise, at_most: Duration, cancel: Option<&CancelToken>) -> Waited {
    let started = Instant::now();
    loop {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            return Waited::Cancelled;
        }
        // `undefined`: only the time went by. Neither an answer nor a part of one is ever that.
        let tick = Promise::new(&mut |done, _| drop(set_timeout(&done, LOOK)));
        match JsFuture::from(Promise::race(&Array::of2(p, &tick))).await {
            Ok(v) if v.is_undefined() => {
                if started.elapsed() > at_most {
                    return Waited::Late;
                }
            }
            Ok(v) => return Waited::Got(v),
            Err(e) => return Waited::Failed(js(&e)),
        }
    }
}

/// A request on its way. Dropped, it stops.
struct Going {
    stop: AbortController,
    status: u16,
    body: Option<ReadableStreamDefaultReader>,
}

impl Drop for Going {
    fn drop(&mut self) {
        self.stop.abort();
    }
}

struct Net<'a> {
    who: &'a Who,
    timeout: Duration,
    cancel: Option<&'a CancelToken>,
}

impl Net<'_> {
    fn cannot(&self, why: String) -> LlmError {
        self.who.base(ErrorKind::Network, folio_i18n::tr!("net-llm-provider-cannot-connect", label = self.who.label), "could not connect", Some(&why))
    }

    async fn wait(&self, p: &Promise) -> Result<Result<JsValue, String>, LlmError> {
        match wait(p, self.timeout, self.cancel).await {
            Waited::Got(v) => Ok(Ok(v)),
            Waited::Failed(e) => Ok(Err(e)),
            Waited::Late => Err(self.who.timed_out_by(&"no answer for too long")),
            Waited::Cancelled => Err(LlmError::cancelled()),
        }
    }

    async fn send(&self, method: &str, url: &str, headers: &[(&'static str, String)], body: Option<&[u8]>) -> Result<Going, LlmError> {
        let asked = |e: JsValue| self.cannot(js(&e));
        let h = Headers::new().map_err(asked)?;
        for (k, v) in headers {
            h.set(k, v).map_err(asked)?;
        }
        let stop = AbortController::new().map_err(asked)?;
        let init = RequestInit::new();
        init.set_method(method);
        init.set_signal(Some(&stop.signal()));
        init.set_redirect(RequestRedirect::Error);
        init.set_cache(RequestCache::NoStore);
        init.set_credentials(RequestCredentials::Omit);
        // Who is asked does not learn from which page.
        init.set_referrer("");
        if let Some(b) = body {
            h.set("content-type", "application/json").map_err(asked)?;
            h.set("accept", "text/event-stream").map_err(asked)?;
            init.set_body(&Uint8Array::from(b));
        }
        init.set_headers(&h);
        let request = Request::new_with_str_and_init(url, &init).map_err(asked)?;
        let mut going = Going { stop, status: 0, body: None };
        let r: Response = self.wait(&fetch(&request)).await?.map_err(|e| self.cannot(e))?.unchecked_into();
        going.status = r.status();
        going.body = r.body().map(|b| b.get_reader().unchecked_into());
        Ok(going)
    }

    /// The next part of the answer; `None` at its end.
    async fn part(&self, g: &Going) -> Result<Option<Vec<u8>>, LlmError> {
        let Some(body) = &g.body else { return Ok(None) };
        let part = self.wait(&body.read()).await?.map_err(|e| self.who.cut_by(&e))?;
        let value = Reflect::get(&part, &"value".into()).unwrap_or(JsValue::UNDEFINED);
        Ok((!value.is_undefined()).then(|| value.unchecked_into::<Uint8Array>().to_vec()))
    }

    /// The rest of the answer, up to `most`.
    async fn text(&self, g: &Going, most: usize) -> Result<String, LlmError> {
        let mut all = Vec::new();
        while all.len() < most
            && let Some(p) = self.part(g).await?
        {
            all.extend(p);
        }
        all.truncate(most);
        Ok(String::from_utf8_lossy(&all).into_owned())
    }
}

pub(crate) async fn get_json(who: &Who, timeout: Duration, url: &str, headers: &[(&'static str, String)]) -> Result<serde_json::Value, LlmError> {
    let net = Net { who, timeout, cancel: None };
    let g = net.send("GET", url, headers, None).await?;
    let ok = (200..300).contains(&g.status);
    let text = net.text(&g, if ok { MAX_BODY } else { MAX_ERROR_BODY as usize }).await?;
    if !ok {
        return Err(who.http_error(g.status, &text));
    }
    serde_json::from_str(&text).map_err(|e| who.garbled_by(&e))
}

/// What has arrived and was not read, for [`SseReader`]. It gives whole lines only: halfway one it says `WouldBlock`,
/// and the reader has lost nothing when more comes.
#[derive(Default)]
struct Arrived {
    bytes: Vec<u8>,
    read: usize,
    ended: bool,
}

impl Arrived {
    fn add(&mut self, more: &[u8]) {
        self.bytes.drain(..std::mem::take(&mut self.read));
        self.bytes.extend_from_slice(more);
    }
}

impl io::Read for Arrived {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.fill_buf()?.read(out)?;
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Arrived {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let rest = &self.bytes[self.read..];
        let whole = if self.ended { rest.len() } else { rest.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1) };
        if whole == 0 && !self.ended {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(&rest[..whole])
    }

    fn consume(&mut self, n: usize) {
        self.read += n;
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_stream(
    who: Who,
    timeout: Duration,
    post: HttpPost,
    retry: Option<Retry>,
    mut parser: Box<dyn StreamParser>,
    cancel: &CancelToken,
    on_event: &mut dyn FnMut(ChatEvent),
) -> Result<ChatDone, LlmError> {
    let started = Instant::now();
    let net = Net { who: &who, timeout, cancel: Some(cancel) };
    let mut g = net.send("POST", &post.url, &post.headers, Some(&post.body)).await?;
    if !(200..300).contains(&g.status) {
        let said = net.text(&g, MAX_ERROR_BODY as usize).await?;
        let Some(again) = retry.as_ref().and_then(|r| r(g.status, &said)) else { return Err(who.http_error(g.status, &said)) };
        g = net.send("POST", &post.url, &post.headers, Some(&again)).await?;
        if !(200..300).contains(&g.status) {
            return Err(who.http_error(g.status, &net.text(&g, MAX_ERROR_BODY as usize).await?));
        }
    }
    let mut ttft_ms = None;
    let mut emit = |ev: ChatEvent| {
        if ttft_ms.is_none() && matches!(ev, ChatEvent::Token(_)) {
            ttft_ms = Some(started.elapsed().as_millis() as u64);
        }
        on_event(ev);
    };
    let mut sse = SseReader::new(Arrived::default(), Some(cancel.clone()));
    let stopped = loop {
        match sse.next_event() {
            Ok(Some(ev)) => {
                if let Flow::Stop = parser.on_event(ev, &mut emit)? {
                    break true;
                }
            }
            Ok(None) => break false,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => match net.part(&g).await? {
                Some(p) => sse.inner.add(&p),
                None => sse.inner.ended = true,
            },
            Err(_) if cancel.is_cancelled() => return Err(LlmError::cancelled()),
            Err(e) => return Err(who.cut_by(&e)),
        }
    };
    Ok(parser.finish(!stopped)?.into_done(ttft_ms))
}
