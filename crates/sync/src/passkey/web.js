// The browser's own passkey dialog (web.rs). The PRF output opens the account's keys: it goes to Folio, in this same
// page, and never in what is sent to the server.

export function available() {
  return typeof PublicKeyCredential === 'function' && !!navigator.credentials;
}

function b64url(bytes) {
  let s = '';
  for (const b of new Uint8Array(bytes)) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

const unb64url = (s) => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));

function publicKey(options) {
  const o = JSON.parse(options).publicKey;
  o.challenge = unb64url(o.challenge);
  if (o.user) o.user.id = unb64url(o.user.id);
  for (const c of [...(o.excludeCredentials ?? []), ...(o.allowCredentials ?? [])]) c.id = unb64url(c.id);
  const first = o.extensions?.prf?.eval?.first;
  if (first) o.extensions.prf.eval.first = unb64url(first);
  return o;
}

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

// `[id, credential, whether it can do PRF, the PRF output or undefined]`, or the name of the error.
export async function ask(create, options) {
  try {
    const publicKeyOptions = { publicKey: publicKey(options) };
    const c = await (create ? navigator.credentials.create(publicKeyOptions) : navigator.credentials.get(publicKeyOptions));
    const { enabled, results } = c.getClientExtensionResults().prf ?? {};
    return [new Uint8Array(c.rawId), toJson(c), !!enabled, results?.first && new Uint8Array(results.first)];
  } catch (e) {
    return e?.name || 'Error';
  }
}
