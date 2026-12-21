// The browser side of a passkey for the desktop app (desktop.rs). No dependencies.
// The PRF output opens the account's keys: it leaves this page only sealed to the app's one-use key.
"use strict";

const RELAY_INFO = "folio-cloud/prf-relay/v1";
const flow = new URLSearchParams(location.search).get("flow");
const mode = document.body.dataset.mode;
const $ = (id) => document.getElementById(id);
const text = (s) => new TextEncoder().encode(s);

function concat(...parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

function b64url(bytes) {
  let s = "";
  for (const b of new Uint8Array(bytes)) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function unb64url(s) {
  return Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
}

// ---- HPKE base mode, one message: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, AES-128-GCM (RFC 9180)

async function hmac(key, data) {
  const k = await crypto.subtle.importKey("raw", key, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return new Uint8Array(await crypto.subtle.sign("HMAC", k, data));
}

function labeled(suite) {
  const v1 = text("HPKE-v1");
  return {
    extract: (salt, label, ikm) => hmac(salt.length ? salt : new Uint8Array(32), concat(v1, suite, text(label), ikm)),
    // Never more than one block of SHA-256.
    expand: async (prk, label, info, n) =>
      (await hmac(prk, concat(new Uint8Array([n >> 8, n & 255]), v1, suite, text(label), info, new Uint8Array([1])))).slice(0, n),
  };
}

async function hpkeSeal(recipient, info, aad, plain) {
  const none = new Uint8Array(0);
  const pair = await crypto.subtle.generateKey({ name: "X25519" }, false, ["deriveBits"]);
  const enc = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  const pub = await crypto.subtle.importKey("raw", recipient, { name: "X25519" }, false, []);
  const dh = new Uint8Array(await crypto.subtle.deriveBits({ name: "X25519", public: pub }, pair.privateKey, 256));

  const kem = labeled(concat(text("KEM"), new Uint8Array([0x00, 0x20])));
  const shared = await kem.expand(await kem.extract(none, "eae_prk", dh), "shared_secret", concat(enc, recipient), 32);

  const hpke = labeled(concat(text("HPKE"), new Uint8Array([0x00, 0x20, 0x00, 0x01, 0x00, 0x01])));
  const context = concat(new Uint8Array([0]), await hpke.extract(none, "psk_id_hash", none), await hpke.extract(none, "info_hash", info));
  const secret = await hpke.extract(shared, "secret", none);
  const key = await crypto.subtle.importKey("raw", await hpke.expand(secret, "key", context, 16), "AES-GCM", false, ["encrypt"]);
  const nonce = await hpke.expand(secret, "base_nonce", context, 12);
  const ct = await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce, additionalData: aad }, key, plain);
  return concat(enc, new Uint8Array(ct));
}

// null if this browser cannot (no X25519 in WebCrypto): the passkey signs in without opening keys.
async function sealPrf(recipient, credential, output) {
  try {
    const aad = text(flow + "\0" + b64url(credential.rawId));
    return b64url(await hpkeSeal(unb64url(recipient), text(RELAY_INFO), aad, new Uint8Array(output)));
  } catch {
    return null;
  }
}

// ---- WebAuthn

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

const prf = (c) => c.getClientExtensionResults().prf ?? {};

// ---- the page

class Gone extends Error {}
class Refused extends Error {}

async function call(what, body) {
  const r = await fetch("/auth/desktop/" + what, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ flow, ...body }),
    credentials: "omit",
  });
  if (r.status === 410 || r.status === 429) throw new Gone();
  if (!r.ok) throw new Refused();
  return r.json();
}

function view(v) {
  document.body.dataset.view = v;
}

function say(error) {
  for (const p of document.querySelectorAll("[data-error]")) p.hidden = p.dataset.error !== error;
}

function explain(e) {
  if (e instanceof Gone) view("expired");
  else if (e instanceof Refused) say("refused");
  else if (e instanceof TypeError) say("offline");
  else if (e?.name === "InvalidStateError") say("already");
  else if (e?.name === "NotSupportedError") say("unsupported");
  else say("no_passkey");
}

async function busy(work) {
  const buttons = document.querySelectorAll("button");
  say(null);
  for (const b of buttons) b.disabled = true;
  try {
    await work();
  } catch (e) {
    explain(e);
  } finally {
    for (const b of buttons) b.disabled = false;
  }
}

let created = null;

async function send(credential, sealed) {
  const r = await call("finish", { credential: toJson(credential), sealed_prf: sealed });
  view("done");
  location.replace(r.redirect);
}

async function go() {
  const { options, recipient } = await call("options", {});
  const pk = publicKey(options);
  if (mode === "login") {
    const c = await navigator.credentials.get({ publicKey: pk });
    const out = prf(c).results?.first;
    return send(c, out ? await sealPrf(recipient, c, out) : null);
  }
  const c = await navigator.credentials.create({ publicKey: pk });
  const { enabled, results } = prf(c);
  if (results?.first) return send(c, await sealPrf(recipient, c, results.first));
  if (!enabled) return send(c, null);
  // Many authenticators give the output only when the passkey is used, not when it is made.
  created = { credential: c, recipient, first: pk.extensions.prf.eval.first, rpId: pk.rp.id };
  view("again");
}

async function again() {
  const { credential, recipient, first, rpId } = created;
  const c = await navigator.credentials.get({
    publicKey: {
      // Nobody checks this signature; only the PRF output is wanted.
      challenge: crypto.getRandomValues(new Uint8Array(32)),
      rpId,
      userVerification: "required",
      allowCredentials: [{ type: "public-key", id: credential.rawId, transports: credential.response.getTransports?.() ?? [] }],
      extensions: { prf: { eval: { first } } },
    },
  });
  const out = prf(c).results?.first;
  await send(credential, out ? await sealPrf(recipient, credential, out) : null);
}

$("go").addEventListener("click", () => busy(go));
$("again").addEventListener("click", () => busy(again));
$("skip").addEventListener("click", () => busy(() => send(created.credential, null)));
$("cancel").addEventListener("click", () => busy(async () => {
  const r = await call("cancel", {});
  view("stopped");
  location.replace(r.redirect);
}));

if (document.body.dataset.view === "start" && !window.PublicKeyCredential) {
  say("unsupported");
  $("go").disabled = true;
}
