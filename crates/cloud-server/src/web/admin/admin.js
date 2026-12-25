// The administration panel of Folio Cloud. Contract: docs/FOLIO_CLOUD_PANEL.md. Look: crates/ui/mockup/admin/.
// No dependencies. The CSP allows no inline script, style or handler: widths are set from here after painting.
// Everything that comes from the server is escaped. Texts live in es.js and en.js.
"use strict";

// Lucide (ISC, crates/ui/assets/LUCIDE_LICENSE).
const ICONS = {
  'activity': '<path d="M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2"/>',
  'arrow-down': '<path d="M12 5v14"/> <path d="m19 12-7 7-7-7"/>',
  'arrow-up': '<path d="m5 12 7-7 7 7"/> <path d="M12 19V5"/>',
  'ban': '<circle cx="12" cy="12" r="10"/><path d="m4.9 4.9 14.2 14.2"/>',
  'book-open': '<path d="M12 7v14"/> <path d="M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z"/>',
  'check': '<path d="M20 6 9 17l-5-5"/>',
  'chevron-down': '<path d="m6 9 6 6 6-6"/>',
  'chevron-left': '<path d="m15 18-6-6 6-6"/>',
  'chevron-right': '<path d="m9 18 6-6-6-6"/>',
  'chevron-up': '<path d="m18 15-6-6-6 6"/>',
  'circle-alert': '<circle cx="12" cy="12" r="10"/> <line x1="12" x2="12" y1="8" y2="12"/> <line x1="12" x2="12.01" y1="16" y2="16"/>',
  'circle-check': '<circle cx="12" cy="12" r="10"/> <path d="m9 12 2 2 4-4"/>',
  'cloud-off': '<path d="m2 2 20 20"/> <path d="M5.782 5.782A7 7 0 0 0 9 19h8.5a4.5 4.5 0 0 0 1.307-.193"/> <path d="M21.532 16.5A4.5 4.5 0 0 0 17.5 10h-1.79A7.008 7.008 0 0 0 10 5.07"/>',
  'download': '<path d="M12 15V3"/> <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/> <path d="m7 10 5 5 5-5"/>',
  'hard-drive': '<path d="M22 12H2"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><path d="M6 16h.01"/><path d="M10 16h.01"/>',
  'history': '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/> <path d="M3 3v5h5"/> <path d="M12 7v5l4 2"/>',
  'house': '<path d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8"/> <path d="M3 10a2 2 0 0 1 .709-1.528l7-6a2 2 0 0 1 2.582 0l7 6A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  'key-round': '<path d="M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z"/> <circle cx="16.5" cy="7.5" r=".5" fill="currentColor"/>',
  'layers': '<path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z"/> <path d="M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12"/> <path d="M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17"/>',
  'leaf': '<path d="M11 20A7 7 0 0 1 9.8 6.1C15.5 5 17 4.48 19 2c1 2 2 4.18 2 8 0 5.5-4.78 10-10 10Z"/> <path d="M2 21c0-3 1.85-5.36 5.08-6C9.5 14.52 12 13 13 12"/>',
  'loader-circle': '<path d="M21 12a9 9 0 1 1-6.219-8.56"/>',
  'log-out': '<path d="m16 17 5-5-5-5"/> <path d="M21 12H9"/> <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>',
  'mail': '<path d="m22 7-8.991 5.727a2 2 0 0 1-2.009 0L2 7"/><rect x="2" y="4" width="20" height="16" rx="2"/>',
  'monitor': '<rect width="20" height="14" x="2" y="3" rx="2"/> <line x1="8" x2="16" y1="21" y2="21"/> <line x1="12" x2="12" y1="17" y2="21"/>',
  'moon': '<path d="M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401"/>',
  'plus': '<path d="M5 12h14"/> <path d="M12 5v14"/>',
  'refresh-cw': '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/> <path d="M21 3v5h-5"/> <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/> <path d="M8 16H3v5"/>',
  'search': '<path d="m21 21-4.34-4.34"/> <circle cx="11" cy="11" r="8"/>',
  'send': '<path d="M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z"/> <path d="m21.854 2.147-10.94 10.939"/>',
  'server': '<rect width="20" height="8" x="2" y="2" rx="2" ry="2"/><rect width="20" height="8" x="2" y="14" rx="2" ry="2"/><line x1="6" x2="6.01" y1="6" y2="6"/><line x1="6" x2="6.01" y1="18" y2="18"/>',
  'shield-check': '<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/> <path d="m9 12 2 2 4-4"/>',
  'sun': '<circle cx="12" cy="12" r="4"/> <path d="M12 2v2"/> <path d="M12 20v2"/> <path d="m4.93 4.93 1.41 1.41"/> <path d="m17.66 17.66 1.41 1.41"/> <path d="M2 12h2"/> <path d="M20 12h2"/> <path d="m6.34 17.66-1.41 1.41"/> <path d="m19.07 4.93-1.41 1.41"/>',
  'trash-2': '<path d="M10 11v6"/> <path d="M14 11v6"/> <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/> <path d="M3 6h18"/> <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  'tag': '<path d="M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z"/><circle cx="7.5" cy="7.5" r=".5" fill="currentColor"/>',
  'pencil': '<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>',
  'flag': '<path d="M4 22V4a1 1 0 0 1 .4-.8A6 6 0 0 1 8 2c3 0 5 2 7.333 2q2 0 3.067-.8A1 1 0 0 1 20 4v10a1 1 0 0 1-.4.8A6 6 0 0 1 16 16c-3 0-5-2-8-2a6 6 0 0 0-4 1.528"/>',
  'link': '<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/> <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>',
  'external-link': '<path d="M15 3h6v6"/> <path d="M10 14 21 3"/> <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
  'gift': '<rect x="3" y="8" width="18" height="4" rx="1"/><path d="M12 8v13"/><path d="M19 12v7a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2v-7"/><path d="M7.5 8a2.5 2.5 0 0 1 0-5A4.8 8 0 0 1 12 8a4.8 8 0 0 1 4.5-5 2.5 2.5 0 0 1 0 5"/>',
  'triangle-alert': '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/> <path d="M12 9v4"/> <path d="M12 17h.01"/>',
  'undo-2': '<path d="M9 14 4 9l5-5"/> <path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/>',
  'user': '<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/> <circle cx="12" cy="7" r="4"/>',
  'user-plus': '<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M19 8v6"/><path d="M22 11h-6"/>',
  'users': '<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/> <path d="M16 3.128a4 4 0 0 1 0 7.744"/> <path d="M22 21v-2a4 4 0 0 0-3-3.87"/> <circle cx="9" cy="7" r="4"/>',
  'x': '<path d="M18 6 6 18"/> <path d="m6 6 12 12"/>',
};

const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = s => String(s).replace(/[&<>"']/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'}[c]));
const ic = (n, z = 16, c = '') => `<svg class="ic ${c}" width="${z}" height="${z}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[n] || ''}</svg>`;
const wait = ms => new Promise(r => setTimeout(r, ms));
const store = (k, v) => { try { return v === undefined ? localStorage.getItem('folio-admin-' + k) : localStorage.setItem('folio-admin-' + k, v); } catch { return null; } };

const MIN = 6e4, DAY = 864e5, KB = 1e3, MB = 1e6, GB = 1e9, REFRESH = 30000, INVITE_DAYS = 14, GRACE_DAYS = 30;
const calm = matchMedia('(prefers-reduced-motion:reduce)');
// The edition somebody hosts at home has its own screens, in own.js (docs/FOLIO_CLOUD_PROPIO.md).
const own = () => S.me?.edition === 'own';
// A panel opened with a password and not with a passkey, and the first run of its server.
const pw = () => S.me?.password !== undefined;
const firstRun = () => pw() && !(S.me.password && S.me.signed_in && S.me.ready);
const setKey = () => pw() ? 'own' : 'settings';

const S = {
  me: null, boot: '', route: '', arg: '', lang: '', theme: '', after: '',
  d: {}, busy: new Set(), fresh: new Set(), damaged: new Set(), copying: false, refreshed: 0,
  invF: 0, accF: 0, logF: 0, q: '', sort: 'last', desc: true, openErr: '',
  step: 'code', code: '', setup: null, gateErr: '',
};
{ const l = store('lang'), th = store('theme');
  S.lang = l === 'es' || l === 'en' ? l : (navigator.language || '').toLowerCase().startsWith('es') ? 'es' : 'en';
  S.theme = th === 'dark' || th === 'light' ? th : matchMedia('(prefers-color-scheme:light)').matches ? 'light' : 'dark'; }
function applyLook() { const r = document.documentElement; r.dataset.theme = S.theme; r.lang = S.lang; r.classList.toggle('reduce', calm.matches); }
applyLook(); // before the first paint: this script runs in the head

// ---------- texts and formats ----------
// t() gives plain text: whoever puts it in HTML escapes it.
function t(k, v = {}) {
  let s = (S.lang === 'es' ? T_ES : T_EN)[k];
  if (s === undefined) return k;
  if (typeof s === 'object') s = s[new Intl.PluralRules(S.lang).select(v.n)] ?? s.other;
  return s.replace(/\{(\w+)\}/g, (_, x) => typeof v[x] === 'number' ? num(v[x]) : v[x] ?? '');
}
const T = (k, v) => esc(t(k, v));
const num = (n, d = 0) => new Intl.NumberFormat(S.lang, {maximumFractionDigits: d}).format(n);
const date = (at, long) => new Intl.DateTimeFormat(S.lang, {day: 'numeric', month: long ? 'long' : 'short', ...(new Date(at).getFullYear() === new Date().getFullYear() ? {} : {year: 'numeric'})}).format(at);
const time = at => new Intl.DateTimeFormat(S.lang, {hour: '2-digit', minute: '2-digit'}).format(at);
const stamp = at => t('time.at', {date: date(at), time: time(at)});
const old = at => Date.now() - at >= 13.5 * DAY;
function ago(at) {
  if (at == null) return t('acc.never');
  const m = Math.round((Date.now() - at) / MIN), rel = (n, unit, style) => new Intl.RelativeTimeFormat(S.lang, {numeric: 'auto', style}).format(-n, unit);
  if (m < 1) return t('time.now');
  if (m < 60) return rel(m, 'minute', 'short');
  if (m < 1440) return rel(Math.round(m / 60), 'hour', 'short');
  return old(at) ? date(at) : rel(Math.round(m / 1440), 'day', 'long');
}
function size(b) {
  if (b >= 1000 * GB) return num(b / GB / 1000, 1) + ' TB';
  if (b >= 1000 * MB) return num(b / GB, b < 10 * GB ? 1 : 0) + ' GB';
  return b > 0 && b < MB ? num(Math.max(1, b / KB)) + ' kB' : num(b / MB) + ' MB';
}
const frac = a => a.limit > 0 ? a.used / a.limit : 1;
const near = a => frac(a) >= .8;
const tone = p => p >= 1 ? 'dang' : p >= .8 ? 'warn' : '';

// ---------- the server ----------
class Fail extends Error { constructor(code, status = 0) { super(code); this.code = code; this.status = status; } }
const BY_STATUS = {400: 'bad', 401: 'signed_out', 403: 'origin', 404: 'gone', 409: 'conflict', 410: 'code_gone', 429: 'wait'};

// Set while the page asks on its own: that does not keep the session alive.
let alone = false;

async function send(method, path, body) {
  let r;
  try {
    r = await fetch('/api' + path, method === 'GET' ? {signal: AbortSignal.timeout(20000), headers: alone ? {'X-Folio-Alone': '1'} : {}}
      : {method, headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body ?? {})});
  } catch { throw new Fail('offline'); }
  let j = null; try { j = await r.json(); } catch { /* an empty or broken body */ }
  if (r.ok) return j ?? {};
  const e = new Fail(j?.code || BY_STATUS[r.status] || 'internal', r.status); e.detail = j?.message;
  if (r.status === 401 && e.code !== 'refused') { e.code = 'signed_out'; if (S.me?.signed_in) signedOut(); }
  throw e;
}
async function api(method, path, body, signal) {
  try { return await send(method, path, body); } catch (e) {
    if (e.code !== 'confirm') throw e;
    await confirmMe(signal);
    return send(method, path, body);
  }
}
const SAID = {offline: 'err.offline', wait: 'err.wait', gone: 'err.gone', conflict: 'err.conflict', bad: 'err.bad', origin: 'err.origin', confirm: 'err.confirm',
  cancelled: 'err.confirm', refused: 'login.refused', unsupported: 'err.unsupported', wrong_code: 'first.wrong', code_gone: 'first.gone', no_admin: 'first.no_admin', exists: 'make.exists', shared: 'err.shared', signed_out: 'err.signed_out'};
const said = e => t(pw() && e.code === 'refused' ? 'own.wrong_password' : SAID[e.code] || 'err.internal');

const PATHS = {own: '/own', settings: '/settings', codes: '/own/codes', restorable: '/own/restorable', license: '/own/license', overview: '/overview', invites: '/invites', accounts: '/accounts', plans: '/plans', billing: '/billing', discounts: '/discounts', subs: '/subscriptions', licenses: '/licenses', ink: '/ink', schools: '/schools', pages: '/pages', server: '/server'};
const pathOf = k => PATHS[k] || (k.startsWith('account/') ? '/accounts/' + encodeURIComponent(k.slice(8)) : '/log?kind=' + k.slice(4));
const data = k => S.d[k]?.v;
// Keeps what is on screen while it asks again; only the last answer counts.
async function load(k) {
  const all = S.d, e = all[k] ??= {seq: 0}, seq = ++e.seq, first = !e.v;
  if (first) e.st = 'loading';
  try {
    const v = await api('GET', pathOf(k));
    if (all !== S.d || seq !== e.seq) return;
    e.v = v; e.st = 'ok'; watchCopy(k, v);
  } catch (err) {
    if (all !== S.d || seq !== e.seq || err.code === 'signed_out') return;
    if (err.code === 'gone') { e.v = null; e.st = 'gone'; } else if (first) e.st = 'error';
  }
  render(first && needs()[0] === k ? 'fresh' : '');
}
const drop = (...ks) => ks.forEach(k => { if (S.d[k]) S.d[k].seq++; });
const needs = () => own() || S.route === 'setup' ? OWN.needs() : ({home: [...(pw() ? ['overview', 'own', 'codes'] : ['overview']), 'subs', 'schools', 'licenses'], invites: ['invites', 'overview', 'accounts'], accounts: ['accounts', 'overview'], account: ['account/' + S.arg, 'overview', 'accounts', 'subs', 'licenses'], ...BILL.needs, ink: INK.needs(), pages: ['pages', 'overview', setKey()], server: S.arg ? [setKey(), 'server', 'overview'] : ['server', 'overview', setKey()], log: ['log/' + LOGS[S.logF]]}[S.route] || []);
const reload = () => Promise.all(needs().map(load));
const inNet = () => S.me?.signed_in;

function signedOut(quiet) {
  if (!S.me) return;
  S.after = S.route === 'login' || S.route === 'first' ? '' : location.hash; S.me.signed_in = false; S.me.email = null; S.d = {}; S.busy.clear(); S.copying = false; S.q = '';
  history.replaceState(null, '', '#/login'); route(quiet ? '' : t('err.signed_out'));
}

// A backup is running: the screens that show it ask every second, and the end is told once.
const running = () => S.copying || !!data('server')?.backup.running || !!data('overview')?.backup.running;
function watchCopy(k, v) {
  if (k !== 'server' && k !== 'overview') return;
  if (v.backup.running) { S.copying = true; return; }
  if (!S.copying) return;
  S.copying = false;
  for (const x of ['server', 'overview']) if (x !== k && data(x)) { data(x).backup.running = false; load(x); }
  load(setKey());
  v.backup.failed ? toast(t('srv.not_done'), {bad: 1}) : toast(t('srv.done'));
}
let asking = false;
async function tick(slow) {
  if (document.hidden || !inNet() || asking) return;
  if (S.restarting) return;
  const live = S.route === 'home' || S.route === 'server' || (own() && S.route === 'settings' && S.arg === 'backup');
  if (!live || !(slow || running())) return slow ? render() : undefined;
  asking = true; S.refreshed = Date.now();
  alone = true; // read by send() before its first await
  const p = slow ? reload() : load(needs()[0]);
  alone = false;
  try { await p; } finally { asking = false; }
}
setInterval(() => tick(Date.now() - S.refreshed >= REFRESH), 1000);
document.addEventListener('visibilitychange', () => { if (!document.hidden && Date.now() - S.refreshed >= REFRESH) tick(true); });

// ---------- passkeys (WebAuthn) ----------
const b64 = b => { let s = ''; for (const x of new Uint8Array(b)) s += String.fromCharCode(x); return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, ''); };
const unb64 = s => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));
function decode(options) {
  const o = structuredClone(options.publicKey);
  o.challenge = unb64(o.challenge); if (o.user) o.user.id = unb64(o.user.id);
  for (const c of [...(o.excludeCredentials ?? []), ...(o.allowCredentials ?? [])]) c.id = unb64(c.id);
  return o;
}
function encode(c) { // the shape of PublicKeyCredential.toJSON(), which not every browser has
  const r = c.response, response = {clientDataJSON: b64(r.clientDataJSON)}, props = c.getClientExtensionResults().credProps;
  if (r.attestationObject) { response.attestationObject = b64(r.attestationObject); response.transports = r.getTransports?.() ?? []; }
  else { response.authenticatorData = b64(r.authenticatorData); response.signature = b64(r.signature); response.userHandle = r.userHandle ? b64(r.userHandle) : null; }
  return {id: c.id, rawId: b64(c.rawId), type: c.type, response, clientExtensionResults: props ? {credProps: props} : {}, authenticatorAttachment: c.authenticatorAttachment ?? null};
}
async function webauthn(what, options, signal) {
  if (!window.PublicKeyCredential || !navigator.credentials) throw new Fail('unsupported');
  try {
    const c = await navigator.credentials[what]({publicKey: decode(options), signal});
    if (!c) throw new Fail('cancelled');
    return c;
  } catch (e) {
    throw e instanceof Fail ? e : new Fail(e?.name === 'InvalidStateError' ? 'exists' : e?.name === 'NotSupportedError' || e?.name === 'SecurityError' ? 'unsupported' : 'cancelled');
  }
}
async function prove(route, signal) {
  const {challenge, options} = await send('POST', route + '/start');
  const c = await webauthn('get', options, signal);
  await send('POST', route + '/finish', {challenge, credential: encode(c)});
}
const confirmMe = signal => pw() ? OWN.confirm(signal) : prove('/confirm', signal);
function keyName(c) { // what to call it in the list
  const via = c.response.getTransports?.() ?? [], ua = navigator.userAgent;
  if (via.includes('hybrid') && !via.includes('internal')) return t('keys.phone');
  if (c.authenticatorAttachment === 'cross-platform') return t(via.includes('hybrid') ? 'keys.phone' : 'keys.security');
  return t(/iPhone|iPad/.test(ua) ? 'keys.ios' : /Android/.test(ua) ? 'keys.android' : /Windows/.test(ua) ? 'keys.windows' : /Mac/.test(ua) ? 'keys.mac' : 'keys.default');
}

// ---------- pieces: they take plain text and escape it; names in …H take HTML ----------
// A busy button keeps its focus: `aria-disabled`, and the click handler ignores it.
const btn = (label, a, o = {}) => `<button type="button" class="btn ${o.v || ''}"${a ? ` data-act="${a}"` : ''}${o.arg != null ? ` data-arg="${esc(o.arg)}"` : ''}${o.id ? ` id="${o.id}"` : ''}${o.dis ? ' disabled' : ''}${o.busy ? ' aria-disabled="true"' : ''}${o.al ? ` aria-label="${esc(o.al)}"` : ''}>${o.busy || o.icon ? ic(o.busy ? 'loader-circle' : o.icon, o.v?.includes('sm') ? 14 : 16, o.busy ? 'spin' : '') : ''}<span class="${o.hidem ? 'hidem' : ''}">${esc(label)}</span></button>`;
const row = (title, desc, ctlH = '', o = {}) => { const E = o.href ? 'a' : 'div';
  return `<${E} class="row ${o.cls || ''}"${o.href ? ` href="${esc(o.href)}"` : ''}${o.id ? ` data-row="${esc(o.id)}"` : ''}><div class="row-h">${o.icon ? ic(o.icon, 18, 'lead') : ''}<div class="row-t"><div class="row-title"><span>${esc(title)}</span>${o.badgeH || ''}</div>${desc ? `<div class="row-d">${esc(desc)}</div>` : ''}</div><div class="row-c">${ctlH}${o.href ? ic('chevron-right', 16, 'go') : ''}</div></div>${o.belowH || ''}</${E}>`; };
const val = v => `<span class="row-v">${esc(v)}</span>`;
const grp = rows => `<div class="grp">${rows.join('')}</div>`;
const sec = (l, inner) => `<section class="sec"><h2 class="sec-l">${esc(l)}</h2>${inner}</section>`;
const chip = (x, c = '') => `<span class="chip ${c}">${esc(x)}</span>`;
const bar = (f, c = '') => `<div class="bar ${c}"><i data-w="${Math.min(100, f * 100).toFixed(2)}"></i></div>`;
const link = (label, href, sm) => `<a class="btn ${sm ? 'sm' : ''}" href="${esc(href)}">${esc(label)}</a>`;
const seg = (key, opts, sel) => `<div class="seg" data-seg="${key}" role="group"><span class="thumb"></span>${opts.map((o, i) => `<button type="button" class="${i === sel ? 'on' : ''}" aria-pressed="${i === sel}" data-act="seg" data-arg="${key}:${i}">${esc(o[0])}${o[1] != null ? `<small class="num">${num(o[1])}</small>` : ''}</button>`).join('')}</div>`;
const callout = (c, icon, b, p, ctlH = '', id = '') => `<div class="callout ${c}"${id ? ` data-row="${id}"` : ''}>${ic(icon, 20)}<div class="cb"><b>${esc(b)}</b>${p ? `<p>${esc(p)}</p>` : ''}</div>${ctlH}</div>`;
const top_ = (title, rightH = '', sub = '') => `<header class="top"><div class="tt"><h1 tabindex="-1">${esc(title)}</h1>${sub ? `<div class="sub">${esc(sub)}</div>` : ''}</div>${rightH}</header>`;
const empty = (icon, text, ctlH = '') => `<div class="grp"><div class="empty">${ic(icon, 28)}<div>${esc(text)}</div>${ctlH}</div></div>`;
const skeleton = n => `<div class="grp" role="status"><span class="sr">${T('state.loading')}</span>${Array.from({length: n}, (_, i) => `<div class="row"><div class="sk w${i % 4 + 1}"></div><div class="sk s${i % 3 + 1}"></div></div>`).join('')}</div>`;
const failed = () => empty('cloud-off', t('state.failed'), btn(t('do.retry'), 'retry', {icon: 'refresh-cw'}));
const guard = (k, n, f) => data(k) ? f(data(k)) : S.d[k]?.st === 'error' ? failed() : skeleton(n);
const select = (label, a, id, al, c = '') => `<button type="button" class="select ${c}" id="${id}" data-act="${a}" aria-haspopup="menu" aria-expanded="false"${al ? ` aria-label="${esc(al)}"` : ''}>${esc(label)}${ic('chevron-down', 14)}</button>`;
const inviteBtn = () => btn(t('invite.do'), 'invite', {v: 'pri', icon: 'user-plus'});
const copyBtn = () => btn(t(running() ? 'srv.going' : 'srv.go'), 'backup', {busy: running() || S.busy.has('backup')});
const mailBtn = () => pw() ? link(t('own.test_go'), '#/server/mail') : btn(t(S.busy.has('mail') ? 'srv.mail_going' : 'srv.mail_go'), 'mail', {busy: S.busy.has('mail')});
const errLine = (m, id = '') => `<div class="err" role="alert"${id ? ` id="${id}"` : ''}>${ic('circle-alert', 14)}<span>${esc(m)}</span></div>`;
const gerr = () => S.gateErr ? errLine(S.gateErr) : '';
const gate = (h, p, inner) => `<div class="gate-in"><div class="hd">${ic('leaf', 34)}<h1 tabindex="-1">${esc(h)}</h1><p>${esc(p)}</p></div>${inner}</div>`;

// ---------- screens ----------
const NAV = [['home', 'house'], ['invites', 'mail'], ['accounts', 'users'], ['plans', 'tag'], ['ink', 'feather'], ['subs', 'credit-card'], ['licenses', 'shield-check'], ['pages', 'globe'], ['server', 'server'], ['log', 'history']];
const LOGS = ['', 'acc', 'inv', 'plan', 'page', 'srv'];
const SORTS = ['last', 'email', 'used', 'devices', 'books'];
const INV = {sent: ['inv.sent', ''], accepted: ['inv.accepted', 'acc'], expired: ['inv.expired', 'warn'], failed: ['inv.failed', 'dang']};
const mailBad = () => !!data('overview')?.problems.includes('mail');
const badge = a => a.state === 'deleting' ? chip(t('one.deleting', {date: date(a.delete_at)}), 'dang') : a.state === 'suspended' ? chip(t('one.suspended'), 'warn') : '';

function backupCallout(b) {
  if (!b.configured) return callout('warn', 'download', t('home.backup_unset'), t('srv.unset'), '', 'b-backup');
  const when = k => t(old(b.last) ? k + '_date' : k, {ago: ago(b.last)});
  const title = b.failed ? t('home.backup_failed') : b.last ? when('home.backup_old') : t('home.backup_never');
  return callout('warn', 'download', title, b.failed && b.last ? when('home.backup_prev') : t('home.backup_now'), copyBtn(), 'b-backup');
}

const pagesWarn = () => data('overview')?.problems.includes('pages') ? callout('warn', 'flag', t('page.warn'), t('page.warn_text'), link(t('page.see'), '#/pages'), 'b-pages') : '';

const V = {
  boot: () => S.boot === 'home' ? `<div class="gate-in">${empty('house', t('own.home_only'))}</div>` : S.boot === 'error' ? `<div class="gate-in">${failed()}</div>` : `<div role="status">${ic('loader-circle', 24, 'spin')}<span class="sr">${T('state.loading')}</span></div>`,
  login: () => pw() ? OWN.login() : gate('Folio Cloud', t('login.sub'), `${btn(t(S.busy.has('gate') ? 'login.busy' : 'login.go'), 'enter', {v: 'pri lg', icon: 'key-round', busy: S.busy.has('gate')})}${gerr()}<button type="button" class="link" data-act="lost">${T('login.lost')}</button>`),
  first: () => S.step === 'code'
    ? gate(t('first.title'), t('first.text'), `<label class="field code ${S.gateErr ? 'bad' : ''}"><span class="sr">${T('first.field')}</span><input id="fc" maxlength="9" placeholder="····-····" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false"></label>${gerr()}${btn(t(S.busy.has('gate') ? 'first.busy' : 'first.go'), 'code', {v: 'pri lg', id: 'fcGo', dis: S.code.length < 8, busy: S.busy.has('gate')})}<button type="button" class="link" data-act="again">${T('first.again')}</button>${S.me.has_admin ? `<a class="link" href="#/login">${T('first.have')}</a>` : ''}`)
    : gate(t('make.title'), t('make.text', {email: S.setup.email}), `${btn(t(S.busy.has('gate') ? 'make.busy' : 'make.go'), 'register', {v: 'pri lg', icon: 'key-round', busy: S.busy.has('gate')})}${gerr()}`),

  home() {
    if (own()) return OWN.home();
    const o = data('overview');
    if (!o) return top_(t('nav.home')) + (S.d.overview?.st === 'error' ? failed() : skeleton(4) + skeleton(3));
    const n = o.problems.length, has = x => o.problems.includes(x), b = o.backup, bad = x => has(x) ? 'bad' : '';
    const details = [o.suspended && t('home.suspended', {n: o.suspended}), o.near_limit && t('home.near', {n: o.near_limit})].filter(Boolean).join(' · ');
    const copy = running() ? t('srv.going') : !b.configured ? t('home.backup_unset_v') : b.last ? ago(b.last) : t('home.backup_none');
    return `<header class="top"><div class="tt"><div class="status ${n ? 'warn' : ''}">${ic(n ? 'triangle-alert' : 'circle-check', 30)}<h1 tabindex="-1">${n ? T('home.problems', {n}) : T('home.ok')}</h1></div>
      <div class="sub"><span>${T('home.checked', {ago: ago(o.checked)})}</span><button type="button" class="ib" data-act="check" aria-label="${T('home.check')}" title="${T('home.check')}">${ic('refresh-cw', 14, S.busy.has('check') ? 'spin' : '')}</button></div></div>${inviteBtn()}</header>`
      + (has('disk') ? callout('warn', 'hard-drive', t('home.disk_title'), t('home.disk_text'), link(t('home.disk_see'), '#/server'), 'b-disk') : '')
      + (has('backup') ? backupCallout(b) : '')
      + OWN.keyWarn()
      + (has('mail') ? callout('warn', 'mail', t('home.mail_title'), t('home.mail_text'), link(t('inv.mail_see'), '#/server/mail'), 'b-mail') : '')
      + pagesWarn()
      + OWN.byHand()
      + sec(t('nav.server'), grp([
        row(t('home.disk'), '', val(t('size.of', {a: size(o.disk.used), b: size(o.disk.total)})), {href: '#/server', icon: 'hard-drive', cls: bad('disk'), belowH: bar(o.disk.used / o.disk.total, has('disk') ? 'warn' : '')}),
        row(t('home.backup'), '', val(copy), {href: '#/server', icon: 'download', cls: bad('backup')}),
        row(t('home.mail'), '', val(t(has('mail') ? 'home.mail_bad' : o.mail.ok == null ? 'home.mail_unknown' : 'home.mail_ok')), {href: '#/server', icon: 'mail', cls: bad('mail')}),
        row(t('home.version'), '', val(o.version), {href: '#/server', icon: 'server'}),
        ...(pw() ? [row(t('own.set.net'), '', val(data('own')?.address.url || ''), {href: '#/server/net', icon: 'globe'})] : [])]))
      + sec(t('home.people'), grp([
        row(t('home.connected'), '', val(num(o.connected)), {href: '#/accounts', icon: 'activity'}),
        row(t('nav.accounts'), details, val(num(o.accounts)), {href: '#/accounts', icon: 'users'}),
        row(t('home.pending'), o.open ? t('home.open') : '', val(num(o.pending_invites)), {href: '#/invites', icon: 'user-plus'}), ...BILL.homeRow()]));
  },

  invites() {
    const F = [null, ['sent', 'failed'], ['accepted'], ['expired']];
    return top_(t('nav.invites'), inviteBtn()) + guard('invites', 4, d => {
      const I = d.invites, c = f => I.filter(i => f.includes(i.state)).length, list = I.filter(i => !F[S.invF] || F[S.invF].includes(i.state));
      return grp([row(t('reg.title'), t(d.open ? 'reg.open' : 'reg.closed'), `<button type="button" class="sw ${d.open ? 'on' : ''}" role="switch" aria-checked="${!!d.open}" aria-label="${T('reg.title')}" data-act="openReg"><i></i></button>`)])
        + (mailBad() ? callout('warn', 'mail', t('home.mail_title'), t('inv.mail_text'), link(t('inv.mail_see'), '#/server'), 'i-mail') : '')
        + (!I.length ? empty('mail', t('inv.empty'), inviteBtn())
          : seg('invF', [[t('inv.all'), I.length], [t('inv.f_sent'), c(F[1])], [t('inv.f_ok'), c(F[2])], [t('inv.f_old'), c(F[3])]], S.invF)
          + (list.length ? grp(list.map(i => {
            const busy = S.busy.has('resend' + i.id), left = Math.max(1, Math.ceil((i.at + INVITE_DAYS * DAY - Date.now()) / DAY));
            const desc = i.state === 'sent' ? `${ago(i.at)} · ${t('inv.expires', {n: left})}` : i.state === 'failed' ? t('inv.waits') : ago(i.at);
            return row(i.email, desc, i.state === 'accepted' ? (i.account ? link(t('inv.account'), '#/account/' + i.account, 1) : '')
              : btn(t('inv.resend'), 'resend', {v: 'sm', arg: i.id, icon: 'send', busy, hidem: 1, al: t('inv.resend_to', {email: i.email})}) + `<button type="button" class="ib" data-act="uninvite" data-arg="${esc(i.id)}" aria-label="${T('inv.remove_of', {email: i.email})}" title="${T('inv.remove')}">${ic('x')}</button>`,
              {id: i.id, badgeH: chip(t(INV[i.state][0]), INV[i.state][1]), cls: S.fresh.has(i.email) ? 'born' : ''}); })) : empty('mail', t('state.none_here')))); });
  },

  accounts() {
    return top_(t('nav.accounts')) + guard('accounts', 6, d => {
      const A = d.accounts, c = f => A.filter(f).length, F = ACC_FILTERS;
      return (!A.length ? empty('users', t('acc.empty')) : `<div class="tools"><label class="field">${ic('search')}<span class="sr">${T('acc.search')}</span><input id="q" placeholder="${T('acc.search')}" autocomplete="off" autocapitalize="off" spellcheck="false"><button type="button" class="ib" id="qx" data-act="clearQ" aria-label="${T('acc.clear')}"${S.q ? '' : ' hidden'}>${ic('x', 14)}</button></label>
        ${select(t('sort.' + S.sort), 'sortMenu', 'sortB', t('acc.sort', {what: t('sort.' + S.sort)}), 'phone')}</div>`
      + seg('accF', [[t('acc.all'), A.length], [t('acc.active'), c(F[1])], [t('acc.f_suspended'), c(F[2])], [t('acc.near'), c(F[3])]], S.accF)
      + V.alist(A, d)); });
  },
  alist(A, d) {
    const q = S.q.trim().toLowerCase(), by = a => a[S.sort] ?? 0;
    const L = A.filter(a => ACC_FILTERS[S.accF](a) && a.email.toLowerCase().includes(q)).sort((a, b) => { const x = by(a), y = by(b); return (x < y ? -1 : x > y ? 1 : 0) * (S.desc ? -1 : 1); });
    if (!L.length) return q ? empty('search', t('acc.nobody', {q: S.q.trim()}), btn(t('acc.clear'), 'clearQ')) : empty('users', t('state.none_here'));
    const H = (k, label, r) => `<button type="button" data-act="sort" data-arg="${k}" class="${S.sort === k ? 'on' : ''} ${r ? 'r' : ''}" aria-label="${T('acc.sort', {what: label})}">${esc(label)}${S.sort === k ? ic(S.desc ? 'arrow-down' : 'arrow-up', 12) : ''}</button>`;
    return `<div class="grp"><div class="acols">${H('email', t('sort.email'))}${H('last', t('col.last'))}${H('devices', t('sort.devices'), 1)}${H('books', t('sort.books'), 1)}${H('used', t('sort.used'))}</div>${L.map(a => { const p = frac(a), seen = ago(a.last);
      return `<a class="arow" data-row="${esc(a.id)}" href="#/account/${encodeURIComponent(a.id)}"><span class="em"><span>${esc(a.email)}</span>${badge(a)}${a.plan === 'free' ? '' : chip(planName(d.plans[a.plan]), 'acc')}</span><span class="c">${esc(seen)}</span><span class="c r num">${num(a.devices)}</span><span class="c r num">${num(a.books)}</span><span class="mm">${esc([seen, t('n.devices', {n: a.devices}), t('n.books', {n: a.books})].join(' · '))}</span><span class="sp num"><span>${T('size.of', {a: size(a.used), b: size(a.limit)})}</span>${bar(p, tone(p))}</span></a>`; }).join('')}</div>`;
  },

  account() {
    const k = 'account/' + S.arg, a = data(k), back = `<a class="back" href="#/${own() ? 'home' : 'accounts'}">${ic('chevron-left')}${T(own() ? 'nav.home' : 'nav.accounts')}</a>`;
    if (!a) return back + (S.d[k]?.st === 'gone' ? empty('user', t('one.gone')) : S.d[k]?.st === 'error' ? failed() : skeleton(2) + skeleton(3));
    const p = frac(a), del = a.state === 'deleting', id = a.id, shared = a.books.filter(b => b.shared).length;
    return back + `<header class="top"><span class="avatar lg">${esc([...a.email][0].toUpperCase())}</span><div class="tt"><h1 class="mail" tabindex="-1">${esc(a.email)}</h1><div class="sub">${badge(a) || chip(t('one.active'), 'acc')}<span>${T('one.since', {date: date(a.since)})}</span></div></div></header>`
      + (del ? callout('dang', 'trash-2', t('one.deleting', {date: date(a.delete_at, 1)}), t('one.deleting_text'), btn(t('one.undelete'), 'undelete', {arg: id, busy: S.busy.has('undelete')}), 'del') : '')
      + sec(t('one.space'), grp([row(t('size.of', {a: size(a.used), b: size(a.limit)}), p >= 1 ? t('one.full') : '', btn(t('one.limit'), 'limit', {arg: id}), {belowH: bar(p, tone(p))}),
        row(t('one.attachments'), '', val(size(a.attachments)))]))
      + (own() ? '' : V.accPlan(a))
      + (!a.books.length ? '' : sec(t('n.books', {n: a.books.length}), grp(a.books.map((b, i) => row(t('one.book', {i: i + 1}), b.shared ? t('one.book_shared', {ago: ago(b.last)}) : ago(b.last), val(size(b.bytes)), {icon: 'book-open'})))))
      + sec(t('one.devices'), a.devices.length ? grp(a.devices.map(d => row(d.label, d.connected ? t('one.connected') : ago(d.last), btn(t('one.sign_out'), 'kick', {v: 'sm', arg: d.id, al: t('one.sign_out_of', {device: d.label})}), {icon: 'monitor', id: d.id}))
        .concat(a.devices.length > 1 ? [row(t('one.all_devices'), '', btn(t('one.sign_out_all'), 'kickAll', {v: 'sm'}))] : [])) : empty('monitor', t('one.no_devices')))
      + (a.admin || del ? '' : sec(t('one.section'), grp([
        a.state === 'suspended' ? row(t('one.resume'), t('one.resume_text'), btn(t('one.resume'), 'resume', {busy: S.busy.has('resume')})) : row(t('one.suspend'), t('one.suspend_text'), btn(t('one.suspend_do'), 'suspend')),
        shared ? row(t('one.delete'), t('one.delete_shared', {n: shared})) : row(t('one.delete'), t('one.delete_text'), btn(t('one.delete_do'), 'del', {v: 'dan'}))])));
  },

  accPlan(a) {
    const names = data('accounts')?.plans || {}, name = planName(names[a.plan]), g = a.grant && a.grant.plan === a.plan ? a.grant : null;
    return sec(t('one.plan'), grp([g
      ? row(name, g.until ? t('one.plan_until', {date: date(g.until, 1)}) : t('one.plan_no_end'), btn(t('one.plan_change'), 'give') + btn(t('one.plan_take'), 'ungive'), {icon: 'gift', badgeH: chip(t('one.plan_given'), 'acc')})
      : BILL.subOf(a) ? '' : row(name, '', btn(t('one.plan_give'), 'give'), {icon: 'tag'}), ...BILL.accRows(a, !g)].filter(Boolean))) + BILL.accLicenses(a);
  },

  plans() {
    return top_(t('nav.plans'), select(t('plan.new_any'), 'newMenu', 'newB', '')) + BILL.tabs(0) + BILL.till() + guard('plans', 3, d => {
      const ds = d.plans.filter(p => p.draft), of = f => d.plans.filter(p => f(planNow(p))), L = of(x => x.license), I = of(x => x.pack);
      const one = p => { const x = planNow(p), price = planPrice(x);
        return row(planName(x.name), [...planLine(x, d.default_space), held(p, x)].filter(Boolean).join(' \u00b7 '), price && `<span class="row-v pv">${price.map((c, i) => i ? `<small>${esc(c)}</small>` : `<span>${esc(c)}</span>`).join('')}</span>`,
          {href: '#/plan/' + encodeURIComponent(p.id), icon: x.license ? 'shield-check' : x.pack ? 'feather' : 'tag', id: p.id, badgeH: (p.draft ? chip(t('plan.draft'), 'warn') : '') + (x.on_sale ? chip(t('plan.on_sale'), 'acc') : '') + BILL.offChip(p)}); };
      return (ds.length ? callout('info', 'pencil', t('plan.drafts', {n: ds.length}), ds.map(p => planName(p.draft.name)).join(', '), btn(t('plan.review'), 'publish', {v: 'pri'}), 'b-draft') : '')
        + sec(t('plan.section'), grp(of(x => !thing(x)).map(one))) + (I.length ? sec(t('ink.packs'), grp(I.map(one))) : '') + (L.length ? sec(t('plan.licenses'), grp(L.map(one))) : ''); });
  },
  plan() {
    const back = `<a class="back" href="#/plans">${ic('chevron-left')}${T('nav.plans')}</a>`, d = data('plans');
    if (!d) return back + (S.d.plans?.st === 'error' ? failed() : skeleton(2) + skeleton(3));
    const p = d.plans.find(x => x.id === S.arg);
    if (!p) return back + empty('tag', t('plan.gone'));
    const e = editing(p, d), x = e.form, bad = wrong(x), lic = thing(e.was), free = p.id === 'free';
    const fld = (f, label, o = {}) => `<label class="fl"><span class="lbl">${T(label)}</span><span class="field ${bad[f] ? 'bad' : ''}"><input data-f="${f}" value="${esc(x[f])}"${o.num ? ' inputmode="decimal"' : ` maxlength="${o.max}"`}${o.ph ? ` placeholder="${T(o.ph)}"` : ''} autocomplete="off" spellcheck="${!o.num}">${o.suf ? `<span class="note suf">${T(o.suf)}</span>` : ''}</span></label>`;
    const box = (inner, f = []) => { const m = f.map(k => bad[k]).find(Boolean); return `<div class="grp"><div class="row"><div class="two">${inner}</div>${m ? errLine(t(m)) : ''}</div></div>`; };
    const sw = (f, label, text = '') => row(t(label), text && t(text), `<button type="button" class="sw ${x[f] ? 'on' : ''}" role="switch" aria-checked="${!!x[f]}" aria-label="${T(label)}" data-act="planSet" data-arg="${f}"><i></i></button>`);
    const space = gb(x.space), over = p.over && !bad.space ? `<div class="note">${T('plan.over', {n: p.over})}</div>` : '';
    return back + `<header class="top"><div class="tt"><h1 tabindex="-1">${esc(planName(x))}</h1><div class="sub">${p.draft ? chip(t('plan.draft'), 'warn') : chip(t('plan.live'), 'acc')}<span>${esc(held(p, planNow(p)))}</span></div></div>${p.draft && p.published ? btn(t('plan.discard'), 'discard', {busy: S.busy.has('discard')}) : ''}${p.draft ? btn(t('plan.review'), 'publish', {v: 'pri', dis: Object.keys(bad).length > 0}) : ''}</header>`
      + '<div class="pgrid"><div>' + sec(t('plan.name'), box(fld('es', 'plan.es', {max: 40}) + fld('en', 'plan.en', {max: 40}), ['es', 'en']))
      + sec(t('plan.about'), box(fld('aboutEs', 'plan.es', {max: 200}) + fld('aboutEn', 'plan.en', {max: 200})))
      + (free ? '' : lic ? sec(t('plan.price'), box(fld('once', 'plan.once', {num: 1, suf: 'plan.eur', ph: 'plan.no_price'}), ['once']))
          + (e.was.pack ? sec(t('ink.ink'), box(fld('pack', 'ink.drops_word', {num: 1}), ['pack'])) : sec(t('plan.license'), p.published ? grp([row(t('plan.editors'), '', val(editors(e.was.license))), row(t('plan.major'), t('plan.major_text'), val(e.was.license.major + '.x'))])
            : box(fld('editors', 'plan.editors', {num: 1, ph: 'plan.no_limit'}) + fld('major', 'plan.major', {num: 1}), ['editors', 'major'])))
        : sec(t('plan.price'), box(fld('month', 'plan.month', {num: 1, suf: x.team ? 'plan.eur_seat' : 'plan.eur', ph: 'plan.no_price'}) + fld('year', 'plan.year', {num: 1, suf: x.team ? 'plan.eur_seat' : 'plan.eur', ph: 'plan.no_price'}), ['month', 'year'])))
      + (free ? '' : sec(t('plan.sale'), grp([sw('on_sale', 'plan.on_sale'), ...(lic ? [] : [sw('student', 'plan.student', 'plan.student_text')])])))
      + (lic ? '' : sec(t('one.space'), box(fld('space', 'plan.per_account', {num: 1, suf: 'plan.gb'}), ['space']) + (space ? over : ''))
      + sec(t('nav.ink'), box(fld('drops', 'ink.drops_month', {num: 1, suf: x.team ? 'ink.each_editor' : ''}), ['drops']))
      + sec(t('plan.history'), box(fld('history', 'plan.kept', {num: 1, suf: 'plan.days'}), ['history']))
      + sec(t('plan.teams'), grp([sw('team', 'plan.has_team', 'plan.team_text')]))
      + sec(t('plan.pages'), grp([sw('publish', 'plan.has_publish')]))
      + sec(t('plan.backups'), `<div class="grp">${sw('backups', 'plan.has_backups', 'plan.backups_text')}<div class="fold ${x.backups ? 'open' : ''}"><div><div class="row"><div class="two">${fld('keep', 'plan.keep', {num: 1, suf: 'plan.copies'})}${fld('lock', 'plan.lock', {num: 1, suf: 'plan.days'})}</div>${bad.keep || bad.lock ? errLine(t(bad.keep || bad.lock)) : ''}</div></div></div></div>`))
      + (p.id === 'free' ? '' : sec(t('one.section_plan'), grp([row(t('one.delete'), p.deletable ? t('plan.nobody') : held(p, planNow(p)) || t('plan.somebody'), btn(t('one.delete_do'), 'delPlan', {v: 'dan', dis: !p.deletable}))])))
      + `</div>${BILL.onWeb(p.id, planOf(e), d.default_space)}</div>`;
  },

  pages() {
    return (own() ? `<a class="back" href="#/home">${ic('chevron-left')}${T('nav.home')}</a>` : '') + guard('pages', 3, d => {
      const at = p => p.open && d.base ? d.base + p.slug : p.texts.find(x => x.link)?.link;
      const one = p => { const url = at(p), busy = S.busy.has('page' + p.id), rest = p.texts.slice(1);
        const say = p.withdrawn ? t('page.gone_at', {ago: ago(p.withdrawn)}) : [t('page.reports', {n: p.reports}), p.texts[0] && `«${p.texts[0].text}»`, !p.open && t(url ? 'page.sealed_given' : 'page.sealed')].filter(Boolean).join(' · ');
        return row('/' + p.slug, say, p.withdrawn ? btn(t('page.restore'), 'pageBack', {arg: p.id, busy})
          : (url ? `<a class="btn" href="${esc(url)}" target="_blank" rel="noopener noreferrer">${ic('external-link')}<span class="hidem">${T('page.open')}</span></a>` : '') + btn(t('page.dismiss'), 'pageFine', {arg: p.id, busy}) + btn(t('page.withdraw'), 'pageOut', {v: 'dan', arg: p.id}),
          {id: p.id, icon: p.withdrawn ? 'ban' : p.open ? 'flag' : 'link', belowH: !p.withdrawn && rest.length ? `<div class="lines">${rest.map(x => `<div class="note">«${esc(x.text)}»</div>`).join('')}</div>` : ''}); };
      const R = d.pages.filter(p => !p.withdrawn), W = d.pages.filter(p => p.withdrawn);
      return top_(t('nav.pages'), '', [t('page.open_n', {n: d.open}), t('page.sealed_n', {n: d.sealed})].join(' · '))
        + sec(t('page.warned'), R.length ? grp(R.map(one)) : empty('circle-check', t('page.none')))
        + (W.length ? sec(t('page.withdrawn'), grp(W.map(one))) : '')
        + sec(t('page.name'), grp([`<div class="row" data-row="pname"><label class="fl"><span class="lbl">${T('page.name_text')}</span><span class="field"><input id="pagesName" value="${esc(d.name)}" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="pages.example.org"></span></label></div>`])); });
  },

  server() {
    if (S.arg) return OWN.page(S.arg);
    const s = data('server'); if (!s) return top_(t('nav.server')) + guard('server', 5);
    const d = s.disk, b = s.backup, used = d.total - d.free, full = used / d.total >= .9, bm = s.mail.ok === false || s.mail.none;
    const parts = [['srv.attachments', d.attachments, 'c1'], ['srv.notebooks', d.notebooks, 'c2'], ['srv.system', d.system, 'c3'], ['srv.free', d.free, '']], part = x => T('srv.part', {name: t(x[0]), size: size(x[1])});
    const nothing = b.configured && !b.list.length && !running();
    return top_(t('nav.server'), '', s.version)
      + sec(t('srv.disk'), grp([`<div class="row"><div class="row-h"><div class="row-t"><div class="row-title"><span class="num">${T('size.of', {a: size(used), b: size(d.total)})}</span>${full ? chip(t('srv.disk_full'), 'warn') : ''}</div></div></div>
          <div class="stack" aria-hidden="true">${parts.map(x => x[2] ? `<i class="${x[2]}" data-w="${(x[1] / d.total * 100).toFixed(2)}" title="${part(x)}"></i>` : `<i title="${part(x)}"></i>`).join('')}</div>
          <div class="legend">${parts.map(x => `<div><span><i class="${x[2]}"></i>${T(x[0])}</span><b>${esc(size(x[1]))}</b></div>`).join('')}</div></div>`]))
      + sec(t('srv.backups'), grp([
        b.configured ? row(t('srv.new'), t(b.failed && !running() ? 'srv.failed' : nothing ? 'home.backup_never' : 'srv.nightly', {when: OWN.nightly()}), copyBtn(), {icon: b.failed ? 'triangle-alert' : 'download', cls: b.failed ? 'bad' : '', belowH: running() ? bar(b.progress || 0) : ''})
          : row(t('home.backup_unset'), t('srv.unset'), '', {icon: 'triangle-alert', cls: 'bad'}),
        ...(b.configured ? [row(t('srv.keep'), '', select(t('srv.keep_n', {n: b.keep}), 'keepMenu', 'keepB', ''), {icon: 'layers'})] : []),
        ...b.list.slice(0, 4).map(c => { const busy = S.busy.has('verify' + c.id);
          return row(stamp(c.at), size(c.bytes), S.damaged.has(c.id) ? chip(t('srv.damaged'), 'dang') : c.checked ? chip(t('srv.verified'), 'acc') : btn(t(busy ? 'srv.verifying' : 'srv.verify'), 'verify', {v: 'sm', arg: c.id, busy, al: t('srv.verify_of', {date: stamp(c.at)})}), {id: c.id}); }),
        `<div class="lrow">${ic('key-round')}<span class="w">${T('srv.key')}</span>${btn(t('own.download'), 'oKey', {v: 'sm', busy: S.busy.has('key')})}</div>`]))
      + sec(t('srv.mail'), grp([row(t(bm ? 'srv.mail_bad' : s.mail.ok == null ? 'home.mail_unknown' : 'home.mail_ok'), s.mail.none ? t('own.mail_needed') : s.mail.dev ? t('srv.mail_dev') : bm ? t('srv.mail_fix') : s.mail.last ? t('srv.mail_last', {ago: ago(s.mail.last)}) : t('srv.mail_none'), s.mail.none ? link(t('srv.mail_set'), '#/server/mail') : mailBtn(), {icon: bm ? 'triangle-alert' : 'mail', cls: bm ? 'bad' : ''})]))
      + sec(t('srv.errors'), s.errors.length ? grp(s.errors.map(e => { const o = S.openErr === e.kind, x = T_EN['e.' + e.kind] ? 'e.' + e.kind : 'e.other';
        return `<div data-row="${esc(e.kind)}"><button type="button" class="row ${o ? 'open' : ''}" data-act="err" data-arg="${esc(e.kind)}" aria-expanded="${o}"><span class="row-h">${ic('circle-alert', 18, 'lead')}<span class="row-t"><span class="row-title"><span>${T(x)}</span></span><span class="row-d">${T('srv.times', {n: e.count})} · ${esc(ago(e.last))}</span></span>${ic('chevron-down', 16, 'chev')}</span></button>
          <div class="fold ${o ? 'open' : ''}"><div><div class="in"><span>${T(x + '_fix')}</span><dl class="kv">${e.detail ? `<dt>${T('srv.code')}</dt><dd><code>${esc(e.detail)}</code></dd>` : ''}<dt>${T('srv.since')}</dt><dd>${esc(stamp(e.first))}</dd>${e.accounts == null ? '' : `<dt>${T('srv.accounts')}</dt><dd>${num(e.accounts)}</dd>`}</dl>${btn(t('srv.seen'), 'seen', {v: 'sm', arg: e.kind, busy: S.busy.has('seen' + e.kind)})}</div></div></div></div>`; })) : empty('circle-check', t('srv.no_errors')))
      + OWN.folio();
  },

  log() {
    const k = needs()[0], today = new Date().toDateString(), yest = new Date(Date.now() - DAY).toDateString();
    const kinds = [[t('log.all')], [t('nav.accounts')], [t('nav.invites')], [t('nav.plans')], [t('nav.pages')], [t('nav.server')]].filter((_, i) => !own() || i !== 3);
    return (own() ? OWN.back() : '') + top_(t('nav.log')) + seg('logF', kinds, S.logF) + guard(k, 6, d => {
      const days = []; d.entries.forEach(l => { const key = new Date(l.at).toDateString(); if (days.at(-1)?.key !== key) days.push({key, at: l.at, L: []}); days.at(-1).L.push(l); });
      return (days.length ? days.map(g => sec(g.key === today ? t('time.today') : g.key === yest ? t('time.yesterday') : date(g.at, 1),
        grp(g.L.map(l => { const [icon, text] = phrase(l), who = l.who === 'terminal' || l.who === 'server' ? t('who.' + l.who) : l.who;
          return `<div class="lrow" data-row="${esc(l.id)}">${ic(icon)}<span class="w">${esc(text)}<small>${esc(who)}</small></span><time>${esc(time(l.at))}</time></div>`; })))).join('') : empty('history', t('log.empty')))
        + (d.more ? btn(t('log.more'), 'more', {v: 'more', busy: S.busy.has('more')}) : ''); });
  },
};
// ---------- plans ----------
const heldBy = n => n ? t('plan.holders', {n}) : t('plan.nobody').replace(/\.$/, '');
const planName = n => n?.[S.lang]?.trim() || n?.es?.trim() || n?.en?.trim() || t('plan.unnamed');
const planNow = p => p.draft || p.published;
// Something paid once, and not a plan.
const thing = x => !!(x.license || x.pack);
const held = (p, x) => x.pack ? '' : x.license ? BILL.sold(p.id) : heldBy(p.holders);
const editors = l => l.max_editors ? t('plan.up_to', {n: l.max_editors}) : t('plan.any_editors');
const planPrice = x => [['once', x.once], ['year', x.year], ['month', x.month]].filter(([k, c]) => c != null && (k === 'once') === thing(x)).map(([k, c]) => perText(c, k) + (x.team ? ' ' + t('plan.per_seat') : ''));
const planLine = (x, def) => x.pack ? [t('ink.drops', {n: x.pack})] : x.license ? [editors(x.license), x.license.major + '.x'] : [size(x.space ?? def), t('plan.line_history', {n: x.history_days}), x.backups ? t('plan.line_backups', {n: x.backup_keep, days: t('plan.n_days', {n: x.backup_days})}) : t('plan.line_no_backups'), ...(x.drops ? [t('ink.line_drops', {n: x.drops})] : []), ...(x.team ? [t('plan.line_team')] : []), ...(x.publish ? [] : [t('plan.line_no_publish')]), ...(x.student ? [t('plan.student')] : [])];
const plain = n => new Intl.NumberFormat(S.lang, {maximumFractionDigits: 6, useGrouping: false}).format(n);
const gb = s => { s = String(s).trim().replace(',', '.'); return /^\d+(\.\d*)?$|^\.\d+$/.test(s) ? Math.round(+s * GB) : 0; };
const whole = (s, lo, hi) => { s = String(s).trim(); return /^\d{1,5}$/.test(s) && +s >= lo && +s <= hi ? +s : null; };
// What is being typed of a plan: it stays as typed until another plan is opened or the draft goes.
function editing(p, d) {
  if (S.edit?.id === p.id) return S.edit;
  const x = p.draft || p.published;
  S.edit = {id: p.id, was: x, form: {es: x.name.es, en: x.name.en, aboutEs: x.about.es, aboutEn: x.about.en, space: plain((x.space ?? d.default_space) / GB), history: String(x.history_days), backups: x.backups, keep: String(x.backup_keep), lock: String(x.backup_days), team: !!x.team, publish: !!x.publish,
    month: euros(x.month), year: euros(x.year), once: euros(x.once), on_sale: !!x.on_sale, student: !!x.student, drops: String(x.drops || 0), pack: String(x.pack ?? ''), editors: String(x.license?.max_editors ?? ''), major: String(x.license?.major ?? '')}};
  S.edit.first = S.edit.form.space;
  return S.edit;
}
function wrong(x) {
  const w = {};
  if (!x.es.trim() || !x.en.trim()) w[x.es.trim() ? 'en' : 'es'] = 'plan.need_name';
  const prices = thing(S.edit?.was || {}) ? ['once'] : ['month', 'year'];
  for (const k of prices) if (cents(x[k]) === undefined) w[k] = 'plan.need_price';
  if (x.on_sale && prices.every(k => cents(x[k]) === null)) w[prices[0]] = 'plan.need_any_price';
  const drops = (k, lo) => { if (!/^\d{1,7}$/.test(x[k].trim()) || +x[k] < lo || +x[k] > 1e6) w[k] = 'limit.number'; };
  if (S.edit?.was.pack) { drops('pack', 1); return w; }
  if (S.edit?.was.license) {
    if (x.editors.trim() && whole(x.editors, 1, 99999) === null) w.editors = 'plan.need_editors';
    if (whole(x.major, 1, 999) === null) w.major = 'plan.need_major';
    return w;
  }
  drops('drops', 0);
  if (gb(x.space) < 1048576) w.space = 'limit.number';
  if (whole(x.history, 0, 3650) === null) w.history = 'plan.need_history';
  if (x.backups && whole(x.keep, 1, 100) === null) w.keep = 'plan.need_keep';
  if (x.backups && whole(x.lock, 0, 365) === null) w.lock = 'plan.need_lock';
  return w;
}
function planOf(e) { // the plan as it goes to the server; a number that is not one keeps what there was
  const x = e.form, was = e.was;
  const price = k => { const c = cents(x[k]); return c === undefined ? was[k] ?? null : c; }, l = was.license;
  const n = (s, old) => /^\d{1,7}$/.test(s.trim()) && +s <= 1e6 ? +s : old;
  return {...was, drops: n(x.drops, was.drops || 0), pack: was.pack ? n(x.pack, 0) || was.pack : null, name: {es: x.es.trim(), en: x.en.trim()}, about: {es: x.aboutEs.trim(), en: x.aboutEn.trim()}, space: x.space === e.first ? was.space : gb(x.space) || was.space,
    history_days: whole(x.history, 0, 3650) ?? was.history_days, backups: x.backups, backup_keep: whole(x.keep, 1, 100) ?? was.backup_keep, backup_days: whole(x.lock, 0, 365) ?? was.backup_days, team: x.team, publish: x.publish,
    month: price('month'), year: price('year'), once: price('once'), on_sale: x.on_sale, student: x.student,
    license: l && {major: whole(x.major, 1, 999) ?? l.major, max_editors: x.editors.trim() ? whole(x.editors, 1, 99999) ?? l.max_editors : null}};
}
let saving = null;
function savePlan() { // a moment after the last key
  const e = S.edit; clearTimeout(saving);
  e.dirty = true;
  saving = setTimeout(() => flushPlan(e), 500);
}
async function flushPlan(e) {
  clearTimeout(saving);
  if (!e?.dirty) return true;
  e.dirty = false;
  try { await api('PUT', `/plans/${encodeURIComponent(e.id)}/draft`, planOf(e)); await load('plans'); return true; } catch (x) { e.dirty = true; if (x.code !== 'signed_out') toast(said(x), {bad: 1}); return false; }
}
function changes(p, d) { // what publishing changes of a plan, in words
  const a = p.published, b = p.draft, out = [], ch = (k, x, y) => { if (x !== y) out.push(t('plan.change', {what: t(k), from: x, to: y})); };
  if (!a) return [t(b.pack ? 'ink.is_pack' : b.license ? 'plan.is_license' : 'plan.is_new'), ...planLine(b, d.default_space), ...planPrice(b), t(b.on_sale ? 'plan.on_sale' : 'plan.off_sale')];
  ch('plan.name', planName(a.name), planName(b.name));
  if (a.name.es !== b.name.es || a.name.en !== b.name.en) { if (!out.length) out.push(t('plan.name')); }
  if (a.about.es !== b.about.es || a.about.en !== b.about.en) out.push(t('plan.about'));
  const yes = v => t(v ? 'plan.yes' : 'plan.no'), eur = c => c == null ? t('plan.no_price') : money(c);
  for (const k of ['month', 'year', 'once']) ch('plan.' + (k === 'once' ? 'price' : k), eur(a[k]), eur(b[k]));
  if (['month', 'year'].some(k => a[k] != null && a[k] !== b[k])) out.push(t('plan.keeps_price'));
  ch('plan.on_sale', yes(a.on_sale), yes(b.on_sale)); ch('plan.student', yes(a.student), yes(b.student));
  if (b.pack) ch('ink.ink', t('ink.drops', {n: a.pack || 0}), t('ink.drops', {n: b.pack}));
  if (thing(b)) return out;
  ch('nav.ink', t('ink.drops', {n: a.drops || 0}), t('ink.drops', {n: b.drops || 0}));
  ch('one.space', size(a.space ?? d.default_space), size(b.space ?? d.default_space));
  ch('plan.history', t('plan.n_days', {n: a.history_days}), t('plan.n_days', {n: b.history_days}));
  const c = x => x.backups ? t('plan.line_backups', {n: x.backup_keep, days: t('plan.n_days', {n: x.backup_days})}) : t('plan.no');
  ch('plan.backups', c(a), c(b));
  ch('plan.teams', yes(a.team), yes(b.team));
  ch('plan.pages', yes(a.publish), yes(b.publish));
  return out;
}

const ACC_FILTERS = [() => true, a => a.state === 'active', a => a.state === 'suspended', near];

const LOG_ICONS = {ink: 'feather', billing: 'credit-card', discount_new: 'percent', discount_edit: 'percent', discount_stop: 'ban', discount_delete: 'trash-2', school_yes: 'check', school_no: 'x', page_withdraw: 'ban', page_restore: 'undo-2', page_dismiss: 'check', invite: 'mail', invite_resend: 'send', invite_remove: 'x', registration: 'users', limit: 'hard-drive', default_limit: 'hard-drive', plan_publish: 'tag', plan_delete: 'trash-2', plan_give: 'gift', plan_take: 'undo-2', suspend: 'ban', resume: 'check', delete: 'trash-2', undelete: 'undo-2', deleted: 'trash-2', delete_own: 'trash-2', keep_own: 'undo-2', email_own: 'mail',
  sign_out: 'log-out', backup: 'download', backup_check: 'check', keep: 'layers', mail_test: 'send', passkey_add: 'key-round', passkey_remove: 'key-round', admin_new: 'user-plus', web_add: 'key-round', web_remove: 'key-round', sign_in: 'shield-check', settings: 'sliders', key: 'key-round', password: 'key-round'};
function phrase(l) { // icon and sentence of one entry of the log
  const a = l.args || {}, no = a.ok === false ? '_bad' : '';
  const k = {registration: a.open ? 'registration_open' : 'registration_shut', limit: a.bytes == null ? 'limit_all' : 'limit', sign_out: a.device == null ? 'sign_out_all' : 'sign_out', plan_give: a.until ? 'plan_give_until' : 'plan_give'}[l.action] || l.action + no;
  if (l.action === 'ink') return ['feather', INK.log(a)];
  if (!LOG_ICONS[l.action] || !T_EN['log.' + k]) return ['activity', t('log.other')];
  return [no ? 'circle-alert' : LOG_ICONS[l.action], t('log.' + k, {...a, size: a.bytes == null ? '' : size(a.bytes), plan: a.plan ? planName(a.plan) : '', plans: (a.names || []).map(planName).join(', '), name: a.name?.es !== undefined ? planName(a.name) : a.name, until: a.until ? date(a.until) : ''})];
}

// ---------- painting ----------
// Changes only what differs, so a refresh keeps focus, scroll, open menus and what is being typed.
function morph(el, html) { const n = el.cloneNode(false); n.innerHTML = html; kids(el, n); }
function kids(o, n) {
  const key = x => x.dataset?.row, want = new Set([...n.children].map(key).filter(Boolean)), have = new Map();
  for (const c of [...o.children]) if (key(c)) want.has(key(c)) && !c.classList.contains('collapse') ? have.set(key(c), c) : c.remove();
  let at = o.firstChild;
  for (const c of [...n.childNodes]) {
    let m = key(c) ? have.get(key(c)) : at && !key(at) && at.nodeName === c.nodeName ? at : null;
    if (!m || m.nodeName !== c.nodeName) { o.insertBefore(c, at); continue; }
    if (m === at) at = at.nextSibling; else o.insertBefore(m, at);
    if (m.nodeType !== 1) { if (m.nodeValue !== c.nodeValue) m.nodeValue = c.nodeValue; continue; }
    for (const a of [...m.attributes]) if (a.name !== 'style' && !c.hasAttribute(a.name)) m.removeAttribute(a.name);
    for (const a of c.attributes) if (m.getAttribute(a.name) !== a.value) m.setAttribute(a.name, a.value);
    kids(m, c);
  }
  while (at) { const x = at.nextSibling; at.remove(); at = x; }
}
const widths = r => $$('[data-w]', r).forEach(e => { e.style.width = e.dataset.w + '%'; }); // the CSP allows no style attributes

const segPos = {};
function placeSegs() {
  $$('.seg').forEach(s => { const on = $('.on', s), th = $('.thumb', s), k = s.dataset.seg, to = [on.offsetLeft, on.offsetWidth], from = segPos[k];
    const set = v => { th.style.transform = `translateX(${v[0]}px)`; th.style.width = v[1] + 'px'; };
    if (from && from + '' !== to + '') { th.style.transition = 'none'; set(from); th.offsetWidth; th.style.transition = ''; }
    set(to); segPos[k] = to; });
}
// how: 'enter' for a new screen, 'fresh' when its data arrives, '' for the rest.
function render(how = '') {
  const v = $('#view'), f = document.activeElement, mine = f && f !== document.body && v.contains(f), screen = !S.me ? 'boot' : S.route;
  const sel = !mine ? '' : f.dataset.f ? `[data-f="${f.dataset.f}"]` : f.dataset.act ? `[data-act="${f.dataset.act}"]${f.dataset.arg ? `[data-arg="${CSS.escape(f.dataset.arg)}"]` : ''}` : f.id ? '#' + CSS.escape(f.id) : f.matches('a[href]') ? `a[href="${CSS.escape(f.getAttribute('href'))}"]` : '';
  $('#app').classList.toggle('out', ['boot', 'login', 'first', 'setup', 'restart'].includes(screen));
  $('#app').classList.toggle('wiz', screen === 'setup');
  if (how === 'enter') { for (const k in segPos) delete segPos[k]; v.innerHTML = V[screen](); } else morph(v, V[screen]());
  if (how) v.className = how;
  BILL.after(v); INK.after(v); widths(v); placeSegs(); renderNav();
  if (pw() || (S.route === 'server' && S.arg)) OWN.after(how);
  const q = $('#q'); if (q && q.value !== S.q) q.value = S.q;
  if (menu?.at.isConnected) { menu.at.classList.add('open'); menu.at.setAttribute('aria-expanded', 'true'); } else closeMenu();
  if (mine && !v.contains(document.activeElement) && !$('#layers .backdrop:not(.leaving)')) ((sel && $(sel, v)) || $('h1', v))?.focus({preventScroll: true});
}
const navName = k => k === 'ink' && own() ? 'ink.own' : 'nav.' + k;
function renderNav() {
  const el = $('#nav'), cur = S.route === 'account' ? 'accounts' : BILL.navOn[S.route] || S.route, look = data('overview')?.problems.some(p => p !== 'pages');
  el.setAttribute('aria-label', t('nav.label')); el.classList.toggle('many', !own()); $('#host').textContent = S.me?.host || '';
  morph(el, '<span class="nav-pill"></span>' + (own() ? OWN.nav : NAV).map(([k, i]) => `<a class="navi ${k === (own() ? OWN.navOn() : cur) ? 'on' : ''}" href="#/${k}" data-row="${k}"${k === (own() ? OWN.navOn() : cur) ? ' aria-current="page"' : ''} aria-label="${T(navName(k))}">${ic(i)}<span class="t">${T(navName(k))}</span>${k === 'server' && look || k === 'pages' && data('overview')?.problems.includes('pages') || k === 'plans' && BILL.waiting() ? `<span class="dot" title="${T('nav.look')}"></span>` : ''}</a>`).join(''));
  const mail = S.me?.email || '', me = $('#me'); me.setAttribute('aria-label', mail);
  morph(me, `<span class="avatar">${esc(([...mail][0] || '').toUpperCase())}</span><span>${esc(mail)}</span>${ic('chevron-up', 14)}`);
  if (pw()) OWN.who(me);
  const on = $('.navi.on', el), p = $('.nav-pill', el);
  if (on?.offsetWidth) { const first = !p.style.width; if (first) p.style.transition = 'none'; p.style.width = on.offsetWidth + 'px'; p.style.height = on.offsetHeight + 'px'; p.style.transform = `translate(${on.offsetLeft}px,${on.offsetTop}px)`; if (first) { p.offsetWidth; p.style.transition = ''; } }
}
const go = r => { location.hash = '#/' + r; };
function route(err = '') {
  closeMenu(); $$('.backdrop').forEach(b => b._close?.(null));
  if (!S.me || S.restarting) return render('enter');
  if (own() || firstRun() || (pw() && /^#\/setup\/(address|mail)$/.test(location.hash))) return OWN.route(err);
  const [r, a] = location.hash.replace(/^#\//, '').split('/');
  let to = [...NAV.map(n => n[0]), 'account', 'plan', 'discounts', 'discount', 'students', 'login', 'first'].includes(r) ? r : 'home';
  const out = to === 'login' || to === 'first';
  if (!inNet() && !out) { S.after = location.hash; to = 'login'; }
  if (!inNet() && !S.me.has_admin) to = 'first';
  if (inNet() && out) to = 'home';
  if (to !== r) history.replaceState(null, '', '#/' + to);
  if (to !== S.route) { S.openErr = ''; S.fresh.clear(); }
  if (S.edit) { flushPlan(S.edit); S.edit = null; }
  let arg = ''; try { arg = to === 'account' || to === 'plan' || to === 'discount' || to === 'ink' ? decodeURIComponent(a || '') : to === 'server' && OWN.has(a) ? a : ''; } catch { /* a broken address: no such account */ }
  if (to !== S.route || arg !== S.arg) OWN.reset();
  S.route = to; S.arg = arg; S.gateErr = err;
  if (to === 'first') { S.step = 'code'; S.setup = null; S.code = ''; }
  title(); render('enter'); $('#main').scrollTop = 0; S.refreshed = Date.now();
  ($('#fc') || $('#view h1'))?.focus({preventScroll: true});
  if (inNet()) reload();
}
const title = () => { document.title = `${t(BILL.titles[S.route] ? BILL.titles[S.route] : S.route === 'server' && S.arg ? 'own.set.' + S.arg : NAV.some(n => n[0] === S.route) ? 'nav.' + S.route : 'title.' + S.route)} · Folio Cloud`; };
async function boot() {
  S.me = null; S.boot = ''; render('enter');
  try { S.me = await send('GET', '/state'); } catch (e) { S.boot = e.code === 'home_only' ? 'home' : 'error'; return render('enter'); }
  if (inNet() && S.after) { history.replaceState(null, '', S.after); S.after = ''; }
  route();
}
async function fold(id) { const e = $(`#view [data-row="${CSS.escape(id)}"], #layers [data-row="${CSS.escape(id)}"]`); if (!e) return; e.style.maxHeight = e.offsetHeight + 'px'; e.classList.add('collapse'); await wait(calm.matches ? 90 : 240); }

// ---------- layers ----------
function toast(m, o = {}) {
  const x = document.createElement('div'); x.className = 'toast ' + (o.bad ? 'bad' : '');
  x.innerHTML = `${ic(o.bad ? 'circle-alert' : 'circle-check')}<span class="m">${esc(m)}</span>${o.undo ? `<button type="button" class="u">${T('do.undo')}</button>` : ''}<button type="button" class="ib x" aria-label="${T('do.close')}">${ic('x', 14)}</button>`;
  const close = () => { if (x.gone) return; x.gone = 1; x.classList.add('leaving'); setTimeout(() => x.remove(), 200); };
  $('.x', x).onclick = close; if (o.undo) $('.u', x).onclick = () => { close(); run('undo', o.undo); };
  let h = setTimeout(close, o.undo ? 8000 : 5000); x.onmouseenter = () => clearTimeout(h); x.onmouseleave = () => { h = setTimeout(close, 3000); };
  // On a phone a pile would cover the last buttons of the page.
  $('#toasts').append(x); while ($$('.toast:not(.leaving)').length > (innerWidth > 760 ? 3 : 1)) $('.toast:not(.leaving) .x').click();
}
function layer(innerH, setup) { // a promise of the result; Esc, the backdrop and [data-x] close with null
  return new Promise(res => {
    const b = document.createElement('div'), prev = document.activeElement, stop = new AbortController(); b.className = 'backdrop'; b.innerHTML = `<div class="dlg" role="dialog" aria-modal="true" tabindex="-1">${innerH}</div>`;
    const d = b.firstElementChild, h = $('h2', d); if (h) { h.id = 'dt' + Math.round(performance.now()); d.setAttribute('aria-labelledby', h.id); }
    const close = r => { if (b.gone) return; b.gone = 1; stop.abort(); b.classList.add('leaving'); setTimeout(() => b.remove(), calm.matches ? 90 : 160);
      let p = prev; if (!p?.isConnected) p = (p?.dataset?.act && $(`[data-act="${p.dataset.act}"]`)) || $('#view h1'); p?.focus?.({preventScroll: true}); res(r); };
    b._close = close;
    b.addEventListener('mousedown', e => { if (e.target === b) close(null); });
    b.addEventListener('keydown', e => { e.stopPropagation();
      if (e.key === 'Escape') close(null);
      if (e.key === 'Tab') { const f = $$('button:not(:disabled),input,a[href]', d); if (!f.length) return; const i = f.indexOf(document.activeElement);
        if (e.shiftKey && i <= 0) { e.preventDefault(); f.at(-1).focus(); } else if (!e.shiftKey && i === f.length - 1) { e.preventDefault(); f[0].focus(); } } });
    d.addEventListener('click', e => { if (e.target.closest('[data-x]')) close(null); });
    $('#layers').append(b); setup?.(d, close, stop.signal); if (!d.contains(document.activeElement)) ($('[data-af]', d) || $('button:not(:disabled)', d) || d).focus();
  });
}
const head = (icon, title, s, dang) => `<div class="dlg-head"><span class="tile ${dang ? 'dang' : ''}">${ic(icon, 20)}</span><div><h2>${esc(title)}</h2>${s ? `<div class="dlg-sub">${esc(s)}</div>` : ''}</div></div>`;
// The main button of a dialog: it works inside, and what fails is said there.
function working(d, close, signal, work) {
  const ok = $('#ok', d), was = ok.innerHTML, at = $('.dlg-actions', d);
  return async () => {
    if (ok.getAttribute('aria-disabled')) return;
    $('#derr', d)?.remove(); ok.setAttribute('aria-disabled', 'true'); ok.innerHTML = ic('loader-circle', 16, 'spin') + `<span>${esc(ok.textContent)}</span>`;
    try { await work(); close(true); } catch (e) {
      ok.removeAttribute('aria-disabled'); ok.innerHTML = was;
      if (!signal.aborted) { at.insertAdjacentHTML('beforebegin', errLine(said(e), 'derr')); ok.focus(); }
    }
  };
}
// o.key: an action that cannot be undone; it asks for the passkey first.
// The own edition asks for the password only when the server does (api()).
const ask = o => layer(`${head(o.icon, o.title, o.text, o.dang)}${o.bodyH || ''}<div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn ${o.dang ? 'dan' : 'pri'}" id="ok">${o.key ? ic('key-round') : ''}<span>${esc(o.ok)}</span></button></div>`,
  (d, close, signal) => { $('#ok', d).onclick = working(d, close, signal, async () => { if (o.key && !pw()) await confirmMe(signal); if (signal.aborted) return; await o.run(signal); }); });

let menu = null;
function closeMenu(back) { if (!menu) return; const m = menu; menu = null; m.el.classList.add('leaving'); m.at.classList.remove('open'); m.at.setAttribute('aria-expanded', 'false'); setTimeout(() => m.el.remove(), 160); if (back) m.at.focus(); }
function showMenu(at, items, pick) {
  if (menu && menu.at === at) return closeMenu(true); closeMenu();
  const el = document.createElement('div'); el.className = 'menu'; el.setAttribute('role', 'menu');
  el.innerHTML = items.map((i, n) => i === '-' ? '<div class="ms"></div>' : i.head ? `<div class="ml">${esc(i.head)}</div>` : `<button type="button" role="${i.on === undefined ? 'menuitem' : 'menuitemradio'}"${i.on === undefined ? '' : ` aria-checked="${i.on}"`} data-i="${n}">${i.icon ? ic(i.icon) : ''}<span>${esc(i.t)}</span>${i.on ? ic('check', 14, 'ck') : ''}</button>`).join('');
  $('#layers').append(el); const r = at.getBoundingClientRect(), w = Math.max(el.offsetWidth, r.width), h = el.offsetHeight;
  el.style.width = w + 'px'; el.style.left = Math.max(8, Math.min(r.right - w, innerWidth - w - 8)) + 'px'; el.style.top = Math.max(8, r.bottom + h + 12 > innerHeight ? r.top - h - 6 : r.bottom + 6) + 'px';
  menu = {el, at}; at.classList.add('open'); at.setAttribute('aria-expanded', 'true');
  el.onclick = e => { const b = e.target.closest('button'); if (!b) return; closeMenu(true); pick(items[+b.dataset.i]); };
  el.onkeydown = e => { const f = $$('button', el), i = f.indexOf(document.activeElement), to = {ArrowDown: (i + 1) % f.length, ArrowUp: (i - 1 + f.length) % f.length, Home: 0, End: f.length - 1}[e.key];
    if (to !== undefined) { e.preventDefault(); f[to].focus(); }
    if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); closeMenu(true); } };
  $('button', el).focus();
}

// ---------- invite ----------
const mailOk = s => /^[^\s@,;<>]+@[^\s@,;<>]+\.[^\s@,;<>.]{2,}$/.test(s);
function inviteDlg() {
  const L = [], known = new Set([...(data('accounts')?.accounts || []), ...(data('invites')?.invites || []).filter(i => i.state !== 'expired')].map(x => x.email.toLowerCase()));
  const kind = m => !mailOk(m) ? 'bad' : known.has(m) ? 'dup' : 'ok';
  return layer(`${head('user-plus', t('invite.do'), t('invite.text'))}<div class="chips" id="cs"><input id="ci" type="text" inputmode="email" placeholder="${T('invite.sample')}" aria-label="${T('invite.field')}" autocomplete="off" autocapitalize="off" spellcheck="false" data-af></div><div id="cm" class="note" role="status"></div><div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok" disabled>${T('invite.do')}</button></div>`, (d, close, signal) => {
    const inp = $('#ci', d), ok = $('#ok', d), msg = $('#cm', d), count = k => L.filter(m => kind(m) === k).length;
    const upd = () => { const typed = inp.value.trim().toLowerCase(), g = count('ok') + (kind(typed) === 'ok' && !L.includes(typed) ? 1 : 0), b = count('bad'), u = count('dup');
      if (ok.getAttribute('aria-disabled')) return;
      ok.disabled = !g || b > 0; ok.textContent = g > 1 ? t('invite.do_n', {n: g}) : t('invite.do');
      msg.innerHTML = (b ? errLine(t('invite.bad', {n: b})) : '') + (u ? T('invite.dup', {n: u}) : ''); };
    const paint = (born = 0) => {
      $$('.tok', d).forEach(x => x.remove());
      L.forEach((m, i) => { const k = kind(m); inp.insertAdjacentHTML('beforebegin', `<span class="tok ${k} ${i < L.length - born ? 'still' : ''}">${k === 'bad' ? `<button type="button" data-e="${i}" aria-label="${T('invite.fix', {email: m})}">${esc(m)}</button>` : `<span>${esc(m)}</span>`}<button type="button" class="x" data-r="${i}" aria-label="${T('invite.drop', {email: m})}">${ic('x', 12)}</button></span>`); });
      inp.placeholder = L.length ? '' : t('invite.sample'); upd(); };
    const add = s => { const n = [...new Set(s.split(/[\s,;<>]+/).map(x => x.trim().toLowerCase()).filter(Boolean))].filter(x => !L.includes(x)); L.push(...n); inp.value = ''; paint(n.length); };
    inp.oninput = () => { if (/[\s,;]/.test(inp.value)) add(inp.value); else upd(); };
    inp.onpaste = e => { const p = e.clipboardData.getData('text'); if (/[\s,;]/.test(p.trim())) { e.preventDefault(); add(inp.value + p); } };
    inp.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); if (inp.value.trim()) add(inp.value); else if (!ok.disabled) ok.click(); } if (e.key === 'Backspace' && !inp.value && L.length) { L.pop(); paint(); } };
    $('#cs', d).onclick = e => { const r = e.target.closest('[data-r]'), x = e.target.closest('[data-e]'); if (r) { L.splice(+r.dataset.r, 1); paint(); } else if (x) { const v = L.splice(+x.dataset.e, 1)[0]; paint(); inp.value = v; upd(); } inp.focus(); };
    ok.onclick = () => { if (inp.value.trim()) { add(inp.value); if (ok.disabled) return; } ok.textContent = t('invite.busy');
      const back = () => { if (!ok.getAttribute('aria-disabled')) upd(); };
      return working(d, close, signal, () => invite(L.filter(m => kind(m) === 'ok')))().then(back); };
  });
}
async function invite(emails, quiet) {
  const r = await api('POST', '/invites', quiet ? {emails, quiet} : {emails}), skip = new Set([...r.already, ...r.bad]), done = emails.filter(m => !skip.has(m));
  if (!quiet) S.invF = 0;
  S.fresh = new Set(done);
  await Promise.all([load('invites'), load('overview')]);
  if (quiet) return;
  if (own()) return OWN.invited(done, r);
  if (S.route !== 'invites') go('invites');
  const kept = mailBad() || data('invites')?.invites.some(i => done.includes(i.email) && i.state === 'failed'), n = done.length;
  if (r.bad.length) toast(t('invite.bad', {n: r.bad.length}), {bad: 1});
  if (n) toast(kept ? t('invite.kept', {n}) : n === 1 ? t('invite.sent_one', {email: done[0]}) : t('invite.sent', {n}), {bad: kept}); else if (!r.bad.length) toast(t('invite.none'));
}

// ---------- passkeys dialog ----------
function keysDlg() {
  layer(`${head('key-round', t('keys.title'), t('keys.text'))}<div id="kb">${skeleton(1)}</div><div id="ks" class="note fixed" role="status"></div><div class="dlg-actions"><button type="button" class="btn" id="add">${ic('plus')}<span>${T('keys.add')}</span></button><span class="gap"></span><button type="button" class="btn pri" data-x data-af>${T('do.done')}</button></div>`, (d, close, signal) => {
    const box = $('#kb', d), note = $('#ks', d), add = $('#add', d); let ready = null; // a new passkey already allowed, not made yet
    const list = async () => {
      try { const {passkeys: P} = await api('GET', '/passkeys');
        morph(box, grp(P.map(p => row(p.label, [t('keys.made', {date: date(p.created)}), p.last_used ? t('keys.used', {ago: ago(p.last_used)}) : ''].filter(Boolean).join(' · '),
          P.length > 1 ? `<button type="button" class="ib" data-k="${esc(p.id)}" aria-label="${T('keys.remove', {name: p.label})}" title="${T('keys.remove_go')}">${ic('trash-2')}</button>` : '', {icon: 'key-round', id: p.id, badgeH: p.current ? chip(t('keys.current'), 'acc') : ''}))));
      } catch (e) { if (!signal.aborted) morph(box, `<div class="grp"><div class="empty">${ic('cloud-off', 28)}<div>${esc(said(e))}</div><button type="button" class="btn" data-again>${ic('refresh-cw')}<span>${T('do.retry')}</span></button></div></div>`); }
    };
    box.onclick = e => {
      if (e.target.closest('[data-again]')) { morph(box, skeleton(1)); return list(); }
      const b = e.target.closest('[data-k]'); if (!b) return; const name = $('.row-title span', b.closest('.row')).textContent, id = b.dataset.k;
      ask({icon: 'trash-2', dang: 1, key: 1, title: t('keys.remove_title', {name}), text: t('keys.remove_text'), ok: t('keys.remove_go'),
        run: async s => { await api('DELETE', '/passkeys/' + encodeURIComponent(id), {}, s); toast(t('keys.removed')); if (signal.aborted) return; await fold(id); await list(); } }).then(r => { if (r && !signal.aborted) add.focus(); });
    };
    add.onclick = async () => {
      if (add.getAttribute('aria-disabled')) return; add.setAttribute('aria-disabled', 'true');
      const say = m => { note.textContent = m; };
      try {
        if (!ready) { say(t('keys.confirm')); await confirmMe(signal); ready = await api('POST', '/passkeys/start', {}, signal); }
        say(t('keys.create')); const c = await webauthn('create', ready.options, signal), {setup} = ready; ready = null;
        await api('POST', '/passkeys/finish', {setup, credential: encode(c), label: keyName(c)}, signal);
        say(''); toast(t('make.done')); await list();
      } catch (e) { if (!signal.aborted) note.innerHTML = errLine(e.code === 'cancelled' && ready ? t('make.failed') : said(e)); }
      add.removeAttribute('aria-disabled');
    };
    list();
  });
}

// ---------- actions ----------
// Runs something once at a time and says what went wrong.
async function run(key, work) {
  if (S.busy.has(key)) return;
  const busy = S.busy; busy.add(key); render();
  try { await work(); } catch (e) { if (e.code !== 'signed_out') toast(said(e), {bad: 1}); if (e.code === 'gone' || e.code === 'conflict') reload(); }
  finally { busy.delete(key); render(); }
}
async function pass(work, failText) { // the signing-in screens: what fails is said there
  if (S.busy.has('gate')) return; S.busy.add('gate'); S.gateErr = ''; render();
  try { await work(); } catch (e) { S.gateErr = e.code === 'cancelled' ? t(failText) : said(e); if (S.route === 'first' && S.step === 'key' && ['code_gone', 'gone', 'wrong_code'].includes(e.code)) { S.step = 'code'; S.code = ''; S.gateErr = t('first.gone'); } }
  S.busy.delete('gate'); render();
}
const acct = () => data('account/' + S.arg);
const onAccount = (method, tail, body, signal) => api(method, '/accounts/' + encodeURIComponent(S.arg) + tail, body, signal);

const ACT = {
  invite: inviteDlg,
  retry() { if (!S.me) return boot(); for (const k of needs()) if (S.d[k]?.st === 'error') delete S.d[k]; render(); reload(); $('#view h1')?.focus({preventScroll: true}); },
  check: () => run('check', () => Promise.all([load('overview'), wait(400)])),
  seg(a) { const [k, i] = a.split(':'); if (k === 'mailBy') return OWN.mailBy(+i); if (k === 'plT') return go(BILL.TABS[i]); S[k] = +i; if (k === 'logF') load(needs()[0]); render(); },
  openReg() {
    const set = async open => { await api('PUT', '/registration', {open}); await reload(); toast(t(open ? 'reg.opened' : 'reg.shut')); };
    if (data('invites').open) return run('reg', () => set(false));
    ask({icon: 'users', title: t('reg.ask'), text: t('reg.ask_text'), ok: t('reg.ask_go'), run: () => set(true)}); },
  resend: id => run('resend' + id, async () => { const i = await api('POST', `/invites/${encodeURIComponent(id)}/resend`); await reload();
    i.state === 'failed' ? toast(t('inv.resend_bad'), {bad: 1}) : toast(t('invite.sent_one', {email: i.email})); }),
  uninvite: id => run('uninvite' + id, async () => { const i = data('invites').invites.find(x => x.id === id); await api('DELETE', '/invites/' + encodeURIComponent(id)); drop('invites'); await fold(id);
    data('invites').invites = data('invites').invites.filter(x => x.id !== id); render(); reload();
    toast(t('inv.removed', {email: i.email}), {undo: () => invite([i.email], true)}); }),

  clearQ() { S.q = ''; render(); $('#q')?.focus(); },
  sort(k) { if (S.sort === k) S.desc = !S.desc; else { S.sort = k; S.desc = k !== 'email'; } render(); },
  sortMenu(_, b) { showMenu(b, SORTS.map(k => ({k, t: t('sort.' + k), on: S.sort === k})), i => { S.sort = i.k; S.desc = i.k !== 'email'; render(); }); },
  limit() {
    const a = acct(), def = a.plan_limit, max = data('overview')?.disk.total, was = a.own_limit ? a.limit : null;
    const inGb = b => new Intl.NumberFormat(S.lang, {maximumFractionDigits: 3, useGrouping: false}).format(b / GB), set = async (bytes, s) => { await onAccount('PUT', '/limit', {bytes}, s); await reload(); };
    layer(`${head('hard-drive', t('limit.title'), t('limit.text', {size: size(a.used)}))}<label class="lbl" for="lg">${T('limit.field')}</label><div class="field"><input id="lg" inputmode="decimal" value="${esc(inGb(a.limit))}" autocomplete="off" data-af><span class="note suf">GB</span></div><div class="tools">${def ? `<button type="button" class="btn sm" data-g="${esc(inGb(def))}">${T('limit.default', {size: size(def)})}</button>` : ''}${[1, 5, 10, 25].map(g => `<button type="button" class="btn sm" data-g="${g}">${g} GB</button>`).join('')}</div><div class="note fixed" id="lm" role="status"></div><div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok">${T('do.save')}</button></div>`, (d, close, signal) => {
      const i = $('#lg', d), ok = $('#ok', d), bytes = () => { const s = i.value.trim().replace(',', '.'); return /^\d+(\.\d*)?$|^\.\d+$/.test(s) ? Math.round(+s * GB) : 0; };
      const upd = () => { const n = bytes(), good = n > 0 && (!max || n <= max); ok.disabled = !good; $('.field', d).classList.toggle('bad', !good);
        $('#lm', d).textContent = !(n > 0) ? t('limit.number') : !good ? t('limit.disk', {size: size(max)}) : n < a.used ? t('limit.below') : ''; };
      i.oninput = upd; i.onkeydown = e => { if (e.key === 'Enter' && !ok.disabled) ok.click(); }; $$('[data-g]', d).forEach(b => { b.onclick = () => { i.value = b.dataset.g; upd(); }; });
      ok.onclick = working(d, close, signal, async () => {
        const to = def && i.value.trim() === inGb(def) ? null : bytes(); if (to === was || (to !== null && was !== null && i.value.trim() === inGb(was))) return;
        await set(to, signal); const id = S.arg; toast(t('limit.done', {size: size(to ?? def)}), {undo: async () => { await api('PUT', `/accounts/${encodeURIComponent(id)}/limit`, {bytes: was}); await reload(); }}); });
      i.select(); }); },
  kick(id) { const dv = acct().devices.find(x => x.id === id);
    ask({icon: 'log-out', title: t('out.title', {device: dv.label}), text: t('out.text'), ok: t('one.sign_out'), run: async s => { await onAccount('DELETE', '/devices/' + encodeURIComponent(id), {}, s); await fold(id); await reload(); toast(t('out.done')); }}); },
  kickAll() { ask({icon: 'log-out', title: t('outall.title'), text: t('outall.text', {n: acct().devices.length}), ok: t('outall.go'), run: async s => { await onAccount('DELETE', '/devices', {}, s); await reload(); toast(t('outall.done')); }}); },
  suspend() { ask({icon: 'ban', title: t('suspend.title', {email: acct().email}), text: t('suspend.text'), ok: t('one.suspend'), run: async s => { await onAccount('POST', '/suspend', {}, s); await reload(); toast(t('one.suspend_done')); }}); },
  resume: () => run('resume', async () => { await onAccount('POST', '/resume'); await reload(); toast(t('one.resumed')); }),
  del() { const a = acct(), line = (k, x, c = '') => `<div class="${c}">${ic(x)}<span>${k}</span></div>`;
    ask({icon: 'trash-2', dang: 1, key: 1, title: t('delete.title', {email: a.email}), text: t('delete.text', {date: date(Date.now() + GRACE_DAYS * DAY, 1)}), ok: t('one.delete'),
      bodyH: `<div class="lines">${line(T('delete.copy', {books: t('n.books', {n: a.books.length}), size: size(a.used)}), 'x')}${line(T('delete.kept'), 'check', 'keep')}</div>`,
      run: async s => { const r = await onAccount('DELETE', '', {}, s); await reload(); toast(t('one.deleting', {date: date(r.delete_at, 1)})); $('#main').scrollTo({top: 0, behavior: calm.matches ? 'auto' : 'smooth'}); }}); },
  undelete: () => run('undelete', async () => { await onAccount('POST', '/undelete'); await fold('del'); await reload(); toast(t('one.undeleted')); }),

  newMenu(_, b) { showMenu(b, [{icon: 'tag', t: t('one.plan')}, {icon: 'feather', kind: 'pack', t: t('ink.pack')}, {icon: 'shield-check', kind: 'lic', t: t('plan.license')}], i => ACT.newPlan(i.kind)); },
  newPlan: kind => run('newPlan', async () => { const lic = kind === 'lic', pack = kind === 'pack' ? 1000 : null, P = data('plans').plans, f = P.find(p => p.id === 'free').published, {default_space} = data('plans');
    const license = lic ? {major: Math.max(1, ...P.map(p => planNow(p).license?.major || 0)), max_editors: 10} : null;
    const {id} = await api('POST', '/plans', {...f, name: {es: '', en: ''}, about: {es: '', en: ''}, space: f.space ?? default_space, license, pack, drops: pack || lic ? 0 : f.drops || 0, month: null, year: null, once: null, on_sale: false, student: false}); await load('plans'); go('plan/' + id); }),
  planSet(f) { S.edit.form[f] = !S.edit.form[f]; savePlan(); render(); },
  pageOut(id) { const p = data('pages').pages.find(x => x.id === id);
    ask({icon: 'ban', dang: 1, key: 1, title: t('page.ask', {slug: p.slug}), text: t('page.ask_text'), ok: t('page.withdraw_do'), run: async s => { await api('POST', `/pages/${encodeURIComponent(id)}/withdraw`, {}, s); await reload(); toast(t('page.done')); }}); },
  pageBack: id => run('page' + id, async () => { await api('POST', `/pages/${encodeURIComponent(id)}/restore`, {}); await reload(); render(); toast(t('page.back')); }),
  pageFine: id => run('page' + id, async () => { await api('DELETE', `/pages/${encodeURIComponent(id)}/reports`); await reload(); render(); toast(t('page.dismissed')); }),
  discard: () => run('discard', async () => { clearTimeout(saving); S.edit.dirty = false; await api('DELETE', `/plans/${encodeURIComponent(S.arg)}/draft`); S.edit = null; await load('plans'); render('enter'); toast(t('plan.discarded')); }),
  delPlan() { const p = data('plans').plans.find(x => x.id === S.arg);
    ask({icon: 'trash-2', dang: 1, key: 1, title: t('plan.delete', {name: planName((p.draft || p.published).name)}), text: t('plan.delete_text'), ok: t('one.delete'),
      run: async s => { S.edit = null; await api('DELETE', '/plans/' + encodeURIComponent(p.id), {}, s); await load('plans'); go('plans'); toast(t('plan.deleted')); }}); },
  async publish() {
    if (S.edit && !await flushPlan(S.edit)) return;
    const d = data('plans'), ds = d.plans.filter(p => p.draft), noPrice = x => x.on_sale && planPrice(x).length === 0, broken = ds.find(p => !p.draft.name.es || !p.draft.name.en || noPrice(p.draft));
    if (broken) { toast(t(noPrice(broken.draft) ? 'plan.need_any_price' : 'plan.need_name'), {bad: 1}); return go('plan/' + broken.id); }
    ask({icon: 'tag', key: 1, title: t('plan.publish_title'), text: t('plan.publish_text'), ok: t('plan.publish'),
      bodyH: `<div class="grp scroll">${ds.map(p => `<div class="row"><div class="row-title"><span>${esc(planName(p.draft.name))}</span></div><div class="row-d">${changes(p, d).map(esc).join('<br>')}</div><div class="note">${esc(held(p, p.draft))}</div>${p.over && !p.draft.license ? errLine(t('plan.over', {n: p.over})) : ''}</div>`).join('')}</div>`,
      run: async s => { await api('POST', '/plans/publish', {drafts: Object.fromEntries(ds.map(p => [p.id, p.draft]))}, s); S.edit = null; await reload(); render(); toast(t('plan.published')); }}); },
  async give() {
    if (!data('plans')) await load('plans');
    const a = acct(), P = (data('plans')?.plans || []).filter(p => p.published && !thing(p.published)), g = a.grant && a.grant.plan === a.plan ? a.grant : null;
    if (!P.length) return toast(t('state.failed'), {bad: 1});
    let to = a.plan, months = g ? g.until ? -1 : 0 : 0;
    const end = m => { if (m === -1) return g.until; if (!m) return null; const x = new Date(); x.setMonth(x.getMonth() + m); return x.getTime(); };
    layer(`${head('gift', t('give.title', {email: a.email}), t('give.text'))}<span class="lbl">${T('one.plan')}</span><div class="tools" id="gp"></div><span class="lbl">${T('give.until')}</span><div class="tools" id="gu"></div><div class="note fixed" id="gn" role="status"></div><div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok">${ic('key-round')}<span>${T('give.do')}</span></button></div>`, (d, close, signal) => {
      const opt = (label, k, on) => `<button type="button" class="btn sm" aria-pressed="${on}" data-k="${esc(k)}">${esc(label)}</button>`;
      const paint = () => { morph($('#gp', d), P.map(p => opt(planName(p.published.name), p.id, p.id === to)).join(''));
        morph($('#gu', d), [[0, t('give.no_end')], ...(g?.until ? [[-1, date(g.until)]] : []), [1, t('give.months', {n: 1})], [3, t('give.months', {n: 3})], [6, t('give.months', {n: 6})], [12, t('give.year')]].map(([m, l]) => opt(l, m, m === months)).join(''));
        const e = end(months); $('#gn', d).textContent = e ? t('give.then', {date: date(e, 1)}) : ''; };
      $('#gp', d).onclick = e => { const b = e.target.closest('[data-k]'); if (b) { to = b.dataset.k; paint(); } };
      $('#gu', d).onclick = e => { const b = e.target.closest('[data-k]'); if (b) { months = +b.dataset.k; paint(); } };
      paint();
      $('#ok', d).onclick = working(d, close, signal, async () => { await onAccount('PUT', '/plan', {plan: to, until: end(months)}, signal); await reload(); toast(t('give.done', {plan: planName(P.find(p => p.id === to).published.name)})); });
    }); },
  ungive() { ask({icon: 'undo-2', key: 1, title: t('take.title', {email: acct().email}), text: t('take.text'), ok: t('take.do'), run: async s => { await onAccount('DELETE', '/plan', {}, s); await reload(); toast(t('take.done')); }}); },

  backup: () => run('backup', async () => { await api('POST', '/backups'); drop('server', 'overview'); S.copying = true; render(); await load(needs()[0]); }),
  verify: id => run('verify' + id, async () => { const {ok} = await api('POST', `/backups/${encodeURIComponent(id)}/check`); ok ? S.damaged.delete(id) : S.damaged.add(id); await load('server'); ok ? toast(t('srv.good')) : toast(t('srv.wrong'), {bad: 1}); }),
  keepMenu(_, b) { const k = data('server').backup;
    showMenu(b, [7, 14, 30].map(n => ({n, t: t('srv.keep_n', {n}), on: k.keep === n})), ({n}) => { if (n === k.keep) return;
      const gone = n < k.keep ? k.list.length - n : 0, set = async s => { await api('PUT', '/backups/keep', {n}, s); await reload(); toast(t('keep.done', {n})); };
      gone > 0 ? ask({icon: 'trash-2', dang: 1, key: 1, title: t('keep.title', {n}), text: t('keep.text', {n: gone}), ok: t('keep.go'), run: set}) : run('keep', set); }); },
  mail: () => run('mail', async () => { const {ok} = await api('POST', '/mail/test'); if (ok && S.route === 'home') await fold('b-mail'); await reload(); ok ? toast(t('srv.mail_done', {email: S.me.email})) : toast(t('srv.mail_failed'), {bad: 1}); }),
  err(k) { S.openErr = S.openErr === k ? '' : k; render(); },
  seen: k => run('seen' + k, async () => { await api('POST', `/errors/${encodeURIComponent(k)}/seen`); await fold(k); if (S.openErr === k) S.openErr = ''; await reload(); }),
  more: () => run('more', async () => { const k = needs()[0], e = S.d[k], r = await api('GET', pathOf(k) + '&before=' + encodeURIComponent(e.v.entries.at(-1).id)); e.v = {entries: [...e.v.entries, ...r.entries], more: r.more}; }),

  me(_, b) { showMenu(b, [...(pw() ? [] : [{head: S.me.email}, {k: 'keys', icon: 'key-round', t: t('me.passkeys')}]), {k: 'dark', icon: 'moon', t: t('me.dark'), on: S.theme === 'dark'}, {k: 'light', icon: 'sun', t: t('me.light'), on: S.theme === 'light'}, '-',
    {head: t('me.language')}, {k: 'es', t: T_ES['lang.name'], on: S.lang === 'es'}, {k: 'en', t: T_EN['lang.name'], on: S.lang === 'en'}, '-', {k: 'out', icon: 'log-out', t: t('me.out')}], i => {
    if (i.k === 'keys') return keysDlg();
    if (i.k === 'out') return run('out', async () => { await send('POST', '/logout'); signedOut(true); S.after = ''; });
    if (i.k === 'es' || i.k === 'en') store('lang', S.lang = i.k); else store('theme', S.theme = i.k);
    applyLook(); title(); render(); }); },
  enter: () => pass(async () => { await prove('/login'); await boot(); }, 'login.failed'),
  async lost() { if (await layer(`${head('key-round', t('lost.title'), t('lost.text'))}<div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok">${T('lost.go')}</button></div>`, (d, close) => { $('#ok', d).onclick = () => close(true); })) { go('first'); ACT.again(); } },
  async again() { try { await send('POST', '/first/ask'); toast(t('first.asked')); } catch (e) { toast(said(e), {bad: 1}); } },
  code: () => pass(async () => { try { S.setup = await send('POST', '/first/code', {code: $('#fc').value}); } catch (e) { $('#fc')?.focus(); throw e; } S.step = 'key'; S.busy.delete('gate'); render('enter'); $('#view h1').focus(); }, 'make.failed'),
  register: () => pass(async () => { const c = await webauthn('create', S.setup.options); await send('POST', '/first/finish', {setup: S.setup.setup, credential: encode(c), label: keyName(c)}); S.after = ''; await boot(); toast(t('make.done')); }, 'make.failed'),
};

// ---------- events ----------
document.addEventListener('click', e => {
  const b = e.target.closest('[data-act]'); if (menu && !menu.el.contains(e.target) && b !== menu.at) closeMenu();
  if (b && b.getAttribute('aria-disabled') !== 'true') ACT[b.dataset.act]?.(b.dataset.arg, b);
});
document.addEventListener('input', e => {
  if (e.target.id === 'q') { S.q = e.target.value; render(); }
  if (e.target.dataset.d) BILL.typed(e.target);
  if (e.target.dataset.k) INK.typed(e.target);
  if (e.target.dataset.f && S.edit) { S.edit.form[e.target.dataset.f] = e.target.value; savePlan(); render(); }
  if (e.target.id === 'fc') { const v = e.target.value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 8); e.target.value = v.length > 4 ? v.slice(0, 4) + '-' + v.slice(4) : v; S.code = v; render(); }
});
document.addEventListener('change', async e => {
  if (e.target.id !== 'pagesName') return;
  const v = e.target.value.trim().toLowerCase();
  try { await api('PUT', '/' + setKey(), {pages: v}); await load('pages'); toast(t('page.saved')); } catch (x) { if (x.code !== 'signed_out') toast(x.code === 'bad' ? t('page.name_bad') : said(x), {bad: 1}); }
});
document.addEventListener('keydown', e => { if (e.target.id === 'pagesName' && e.key === 'Enter') return e.target.blur(); if (e.target.id === 'fc' && e.key === 'Enter' && S.code.length === 8) ACT.code(); if (e.target.id === 'q' && e.key === 'Escape' && S.q) ACT.clearQ(); });
addEventListener('hashchange', () => route()); addEventListener('resize', () => { closeMenu(); placeSegs(); renderNav(); });
calm.addEventListener('change', applyLook);
document.addEventListener('DOMContentLoaded', () => {
  $('#brand').innerHTML = ic('leaf', 22) + '<b>Folio Cloud</b>';
  document.fonts.ready.then(() => { placeSegs(); renderNav(); });
  boot();
});
