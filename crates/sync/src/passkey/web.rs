//! The browser's own dialog, for Folio in the browser (`web.js`). It is asked for from the page itself, so nothing has to
//! be sealed or go round by the server as in `page.rs`.

use folio_cloud_proto::account::CredId;
use folio_cloud_proto::prf::PrfOutput;
use js_sys::{Array, Uint8Array};
use tokio::sync::oneshot;
use wasm_bindgen::prelude::*;

use super::{PasskeyAnswer, PasskeyError, PasskeyProvider, PasskeyRequest};

#[wasm_bindgen(module = "/src/passkey/web.js")]
extern "C" {
    fn available() -> bool;
    async fn ask(create: bool, options: &str) -> JsValue;
}

/// Folio's website and the server whose passkeys are also its: both are under the domain they belong to
/// (`--rp-id folio.com.es`).
const WEBSITE: (&str, &str) = ("https://app.folio.com.es", "https://api.folio.com.es");

/// A passkey is of a domain: a browser only uses it from a page of that domain.
pub fn usable(base: &str) -> bool {
    let here = js_sys::Reflect::get(&js_sys::global(), &"origin".into()).ok().and_then(|o| o.as_string()).unwrap_or_default();
    available() && (super::same_server(base, &here) || (super::same_server(WEBSITE.0, &here) && super::same_server(WEBSITE.1, base)))
}

/// The browser answers later, and there is only one thread to wait in: it is asked with [`answer`].
pub(super) struct Browser;

impl PasskeyProvider for Browser {
    fn create(&self, _: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError> {
        Err(PasskeyError::Failed("a browser cannot be waited for".into()))
    }

    fn get(&self, _: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError> {
        Err(PasskeyError::Failed("a browser cannot be waited for".into()))
    }
}

/// What JavaScript gives stays out of this future, which has to be `Send` like the others.
pub(crate) fn answer(req: PasskeyRequest, create: bool) -> impl Future<Output = Result<PasskeyAnswer, PasskeyError>> + Send {
    let (tx, rx) = oneshot::channel();
    wasm_bindgen_futures::spawn_local(async move {
        tx.send(read(ask(create, &req.options).await)).ok();
    });
    async move { rx.await.unwrap_or(Err(PasskeyError::Cancelled)) }
}

fn read(v: JsValue) -> Result<PasskeyAnswer, PasskeyError> {
    if let Some(error) = v.as_string() {
        return Err(match error.as_str() {
            "NotAllowedError" | "AbortError" => PasskeyError::Cancelled,
            "InvalidStateError" => PasskeyError::AlreadyThere,
            _ => PasskeyError::Failed(error),
        });
    }
    let a = Array::from(&v);
    let id = CredId::from_bytes(&Uint8Array::new(&a.get(0)).to_vec()).ok_or_else(|| PasskeyError::Failed("a bad credential id".into()))?;
    let credential = a.get(1).as_string().unwrap_or_default();
    let prf = a.get(3).dyn_into::<Uint8Array>().ok().and_then(|p| {
        let out = zeroize::Zeroizing::new(p.to_vec());
        p.fill(0, 0, p.length());
        PrfOutput::from_slice(&out).ok()
    });
    Ok(PasskeyAnswer { id, credential, prf_enabled: a.get(2).is_truthy(), prf })
}
