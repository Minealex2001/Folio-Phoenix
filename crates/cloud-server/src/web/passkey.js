// What the pages that use a passkey share: WebAuthn's binary fields to and from JSON. No dependencies.
"use strict";

function b64url(bytes) {
  let s = "";
  for (const b of new Uint8Array(bytes)) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function unb64url(s) {
  return Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
}

function publicKey(options) {
  const o = structuredClone(options.publicKey);
  o.challenge = unb64url(o.challenge);
  if (o.user) o.user.id = unb64url(o.user.id);
  for (const c of [...(o.excludeCredentials ?? []), ...(o.allowCredentials ?? [])]) c.id = unb64url(c.id);
  const first = o.extensions?.prf?.eval?.first;
  if (first) o.extensions.prf.eval.first = unb64url(first);
  return o;
}

// What the server checks. The extension results stay here: they may hold the PRF output.
function toJson(c) {
  const r = c.response;
  const response = { clientDataJSON: b64url(r.clientDataJSON) };
  if (r.attestationObject) {
    response.attestationObject = b64url(r.attestationObject);
    response.transports = r.getTransports?.() ?? [];
  } else {
    response.authenticatorData = b64url(r.authenticatorData);
    response.signature = b64url(r.signature);
    response.userHandle = r.userHandle ? b64url(r.userHandle) : null;
  }
  return JSON.stringify({ id: c.id, rawId: b64url(c.rawId), type: c.type, response, clientExtensionResults: {} });
}
