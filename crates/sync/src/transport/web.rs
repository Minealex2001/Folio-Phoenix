//! The network in a browser: `fetch` for HTTP and its own WebSocket. The browser checks the certificates, so a
//! server known by its fingerprint is not for here. What JavaScript gives never leaves the task that made it: the
//! futures the engine sees only wait on a channel, and are `Send` as those of a computer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use futures_util::{Sink, Stream, sink, stream};
use js_sys::{Reflect, Uint8Array};
use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, BinaryType, Headers, MessageEvent, ReadableStreamDefaultReader, Request, RequestCache, RequestCredentials, RequestInit, RequestRedirect, Response, WebSocket};

use super::{Call, Flow, Frame, Got, MAX_HTTP_BODY, PROBE, Unreachable};
use crate::rt;

#[wasm_bindgen]
extern "C" {
    fn fetch(r: &Request) -> js_sys::Promise;
}

/// The slowest line a big upload is given time for: `fetch` does not say how it goes.
const SLOWEST: u64 = 16 * 1024;

fn js(e: JsValue) -> String {
    let text = Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string());
    text.or_else(|| e.as_string()).unwrap_or_else(|| "failed".into())
}

#[derive(Clone)]
pub(super) struct Net {
    base: String,
    stall: Duration,
}

/// `GET /status`: is there a server?
pub(crate) async fn probe(base: &str) -> Result<(u16, Vec<u8>)> {
    let net = Net::new(base, PROBE);
    let r = net.call(Call { method: "GET", path: "/status", body: None, token: None, got: None });
    rt::timeout(PROBE, r).await.map_err(|_| Unreachable("GET /status: no answer".into()))?
}

impl Net {
    pub(super) fn new(base: &str, stall: Duration) -> Net {
        Net { base: base.trim_end_matches('/').to_string(), stall }
    }

    pub(super) fn call(&self, c: Call<'_>) -> impl Future<Output = Result<(u16, Vec<u8>)>> + Send + use<> {
        let rx = self.begin(c, None);
        async move { rx.await.context("HTTP task")? }
    }

    /// Whoever reads it gone, it is given up.
    pub(super) fn flow(&self, c: Call<'_>, to: Flow) -> (oneshot::Receiver<Result<(u16, Vec<u8>)>>, Box<dyn Send>) {
        (self.begin(c, Some(to)), Box::new(()))
    }

    fn begin(&self, c: Call<'_>, flow: Option<Flow>) -> oneshot::Receiver<Result<(u16, Vec<u8>)>> {
        let Call { method, path, body, token, got } = c;
        let url = format!("{}{}", self.base, path);
        let stall = self.stall;
        let (mut tx, rx) = oneshot::channel();
        rt::spawn(async move {
            // Aborted on the way out, whichever way that is: after a whole answer it does nothing.
            struct Stop(AbortController);
            impl Drop for Stop {
                fn drop(&mut self) {
                    self.0.abort();
                }
            }
            let r = async {
                let stop = Stop(AbortController::new().map_err(|e| anyhow::anyhow!("{}", js(e)))?);
                exchange(method, &url, body, token, got, flow, stall, &stop.0).await
            };
            tokio::select! {
                r = r => drop(tx.send(r)),
                _ = tx.closed() => {}
            }
        });
        rx
    }

    /// A new WebSocket: where its messages go, and what arrives.
    pub(super) fn socket(&self) -> impl Future<Output = Result<(impl Sink<Vec<u8>> + Unpin + use<>, impl Stream<Item = Frame> + Unpin + use<>)>> + Send + use<> {
        let url = format!("{}/ws", self.base.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1));
        let (mut ready, is_ready) = oneshot::channel::<Result<()>>();
        let (to_socket, mut outgoing) = mpsc::channel::<Vec<u8>>(1);
        let (incoming, mut arrived) = mpsc::unbounded_channel::<Frame>();
        rt::spawn(async move {
            let socket = match Socket::open(&url, incoming) {
                Ok(s) => s,
                Err(e) => return drop(ready.send(Err(e))),
            };
            tokio::select! {
                r = socket.opened() => drop(ready.send(r)),
                _ = ready.closed() => return,
            }
            while let Some(b) = outgoing.recv().await {
                if socket.send(&b).await.is_err() {
                    break;
                }
            }
        });
        async move {
            is_ready.await.context("the connection's task")??;
            let sink = sink::unfold(to_socket, |tx, b| async move { tx.send(b).await.map(|()| tx).map_err(drop) });
            let stream = stream::poll_fn(move |cx| arrived.poll_recv(cx));
            Ok((Box::pin(sink), stream))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn exchange(method: &str, url: &str, body: Option<(&'static str, Vec<u8>)>, token: Option<String>, got: Option<Got>, flow: Option<Flow>, stall: Duration, stop: &AbortController) -> Result<(u16, Vec<u8>)> {
    let what = |e: String| Unreachable(format!("{method} {}: {e}", url.rsplit_once("//").map_or(url, |x| x.1)));
    let asked = |e: JsValue| anyhow::anyhow!("{method}: {}", js(e));
    let headers = Headers::new().map_err(asked)?;
    headers.set("Accept-Language", folio_i18n::lang().code()).map_err(asked)?;
    if let Some(t) = &token {
        headers.set("Authorization", t).map_err(asked)?;
    }
    let init = RequestInit::new();
    init.set_method(method);
    init.set_signal(Some(&stop.signal()));
    // Nothing sends it elsewhere, nothing keeps it, and the browser adds nothing of its own.
    init.set_redirect(RequestRedirect::Error);
    init.set_cache(RequestCache::NoStore);
    init.set_credentials(RequestCredentials::Omit);
    let mut wait = stall * 2;
    if !matches!(method, "GET" | "DELETE") {
        let (kind, bytes) = body.unwrap_or(("application/octet-stream", Vec::new()));
        headers.set("Content-Type", kind).map_err(asked)?;
        wait += Duration::from_secs(bytes.len() as u64 / SLOWEST);
        init.set_body(&Uint8Array::from(&bytes[..]));
    }
    init.set_headers(&headers);
    let request = Request::new_with_str_and_init(url, &init).map_err(asked)?;
    let slow = || what("no answer for too long".into());
    let r = rt::timeout(wait, JsFuture::from(fetch(&request))).await.map_err(|_| slow())?.map_err(|e| what(js(e)))?;
    let r: Response = r.unchecked_into();
    let status = r.status();
    let got = got.filter(|_| status == 200);
    let flow = flow.filter(|_| status == 200);
    let mut bytes = Vec::new();
    let Some(body) = r.body() else { return Ok((status, bytes)) };
    let reader: ReadableStreamDefaultReader = body.get_reader().unchecked_into();
    loop {
        let part = rt::timeout(stall, JsFuture::from(reader.read())).await.map_err(|_| slow())?.map_err(|e| what(js(e)))?;
        let value = Reflect::get(&part, &"value".into()).map_err(asked)?;
        if value.is_undefined() {
            return Ok((status, bytes));
        }
        let value: Uint8Array = value.unchecked_into();
        if (bytes.len() as u64).saturating_add(u64::from(value.length())) > MAX_HTTP_BODY {
            bail!("the answer is too big");
        }
        if let Some(f) = &flow {
            if f.send(value.to_vec()).is_err() {
                bail!("the call was given up");
            }
            continue;
        }
        let at = bytes.len();
        bytes.resize(at + value.length() as usize, 0);
        value.copy_to(&mut bytes[at..]);
        if let Some(got) = &got {
            got(u64::from(value.length()));
        }
    }
}

/// A browser's WebSocket. Closed when dropped.
struct Socket {
    ws: WebSocket,
    opened: RefCell<Option<oneshot::Receiver<()>>>,
    _on: [Closure<dyn FnMut(JsValue)>; 3],
}

/// What the browser may hold unsent before the next message waits.
const HELD: u32 = 4 << 20;

impl Socket {
    fn open(url: &str, incoming: mpsc::UnboundedSender<Frame>) -> Result<Socket> {
        let ws = WebSocket::new(url).map_err(|e| Unreachable(js(e)))?;
        ws.set_binary_type(BinaryType::Arraybuffer);
        let (tx, opened) = oneshot::channel();
        let tx = Rc::new(RefCell::new(Some(tx)));
        let tx2 = tx.clone();
        let on_open = Closure::<dyn FnMut(JsValue)>::new(move |_| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(());
            }
        });
        let from = incoming.clone();
        let on_message = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
            let data = e.unchecked_into::<MessageEvent>().data();
            // Text is nothing of ours, and says that it is there.
            let _ = from.send(if data.is_instance_of::<js_sys::ArrayBuffer>() { Frame::Data(Uint8Array::new(&data).to_vec()) } else { Frame::Alive });
        });
        // An error is always followed by this.
        let on_close = Closure::<dyn FnMut(JsValue)>::new(move |_| {
            tx2.take();
            let _ = incoming.send(Frame::End);
        });
        ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        Ok(Socket { ws, opened: RefCell::new(Some(opened)), _on: [on_open, on_message, on_close] })
    }

    async fn opened(&self) -> Result<()> {
        let rx = self.opened.take().context("asked twice")?;
        rx.await.map_err(|_| Unreachable("the WebSocket did not open".into()).into())
    }

    async fn send(&self, b: &[u8]) -> Result<(), ()> {
        while self.ws.buffered_amount() > HELD {
            rt::sleep(Duration::from_millis(50)).await;
        }
        if self.ws.ready_state() != WebSocket::OPEN {
            return Err(());
        }
        self.ws.send_with_u8_array(b).map_err(drop)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.ws.set_onopen(None);
        self.ws.set_onmessage(None);
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}
