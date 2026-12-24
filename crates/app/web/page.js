// Folio's page: it downloads Folio, says how it goes and starts it. Everything else is Folio itself (crates/app).
import init, { back, pasted, pen, pinched, start } from './folio.js';

const es = (navigator.language || '').toLowerCase().startsWith('es');
const wait = document.getElementById('wait'), say = document.getElementById('say');
const stop = (t) => { wait.classList.add('stopped'); say.textContent = t; };
document.documentElement.lang = es ? 'es' : 'en';

// It travels compressed and in parts (tools/web/build.sh), and both are undone here: the places that serve it limit how big
// a file can be, and this way none has to know how to compress it.
async function download() {
  const { program, parts, size } = document.documentElement.dataset;
  const got = Array(Number(parts)).fill(0);
  const show = () => wait.style.setProperty('--done', `${Math.min(100, got.reduce((a, b) => a + b) * 100 / size)}%`);
  // All are read as they come. One left for later fills what the browser keeps for the connection, and the others stop.
  const read = async (i) => {
    const name = `${program}-${String(i).padStart(2, '0')}.bin`, r = await fetch(new URL(name, import.meta.url));
    if (!r.ok) throw new Error(`${name}: ${r.status}`);
    const pieces = [], reader = r.body.getReader();
    got[i] = 0;
    for (let p; !(p = await reader.read()).done;) {
      pieces.push(p.value);
      got[i] += p.value.length;
      show();
    }
    return new Blob(pieces);
  };
  const all = await Promise.all(got.map((_, i) => read(i).catch(() => read(i))));
  const whole = new Blob(all).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Response(whole, { headers: { 'content-type': 'application/wasm' } });
}

// A browser only says what is in the clipboard with its own event, and Folio looks for it when the keys are pressed. So the
// keys wait for the event and then go on.
function clipboard() {
  let keys;
  addEventListener('keydown', (e) => {
    if (!e.isTrusted || !(e.ctrlKey || e.metaKey) || e.altKey || e.key.toLowerCase() !== 'v') return;
    keys = e;
    e.stopImmediatePropagation();
  }, true);
  addEventListener('paste', async (e) => {
    if (!keys) return;
    const k = keys, f = [...e.clipboardData.files].find((f) => f.type.startsWith('image/'));
    keys = undefined;
    e.preventDefault();
    e.stopImmediatePropagation();
    const text = e.clipboardData.getData('text/plain');
    pasted(text, f?.type, f && new Uint8Array(await f.arrayBuffer()));
    k.target.dispatchEvent(new KeyboardEvent('keydown', { key: k.key, code: k.code, ctrlKey: k.ctrlKey, metaKey: k.metaKey, shiftKey: k.shiftKey, bubbles: true, cancelable: true }));
  }, true);
}

// One finger is Folio's (crates/ui/src/touch.rs). Two are for the page to put together: it takes the first one away from
// Folio and says how far they open and where they go. And a pen is only told apart from a mouse here.
function two() {
  const at = new Map();
  let was;
  const now = () => {
    const [a, b] = [...at.values()];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, far: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)) };
  };
  // The system can take a finger away without a word (another app comes forward, the gesture that goes to the home screen).
  // To Folio it would still be down, and it would take no other.
  const forget = () => {
    const [first] = at.keys();
    if (first !== undefined && !was) document.querySelector('canvas')?.dispatchEvent(new PointerEvent('pointercancel', { pointerId: first, pointerType: 'touch', bubbles: true, cancelable: true }));
    at.clear();
    was = undefined;
  };
  document.addEventListener('visibilitychange', () => { if (document.hidden) forget(); });
  addEventListener('blur', forget);
  addEventListener('pointerdown', (e) => {
    if (e.pointerType === 'pen') pen();
    if (e.pointerType !== 'touch' || !e.isTrusted) return;
    if (e.isPrimary && at.size) forget();
    at.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (at.size === 1) return;
    e.stopImmediatePropagation();
    e.preventDefault();
    if (at.size > 2) return;
    const [first] = at.keys();
    e.target.dispatchEvent(new PointerEvent('pointercancel', { pointerId: first, pointerType: 'touch', clientX: e.clientX, clientY: e.clientY, bubbles: true, cancelable: true }));
    was = now();
  }, true);
  addEventListener('pointermove', (e) => {
    if (e.pointerType !== 'touch' || !at.has(e.pointerId)) return;
    at.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (!was) return;
    e.stopImmediatePropagation();
    if (at.size !== 2) return;
    const is = now();
    pinched(is.x, is.y, is.far / was.far - 1, is.x - was.x, is.y - was.y);
    was = is;
  }, true);
  for (const t of ['pointerup', 'pointercancel']) {
    addEventListener(t, (e) => {
      if (e.pointerType !== 'touch' || !e.isTrusted || !at.delete(e.pointerId) || !was) return;
      // Until the last one leaves, none of them is a touch.
      e.stopImmediatePropagation();
      e.preventDefault();
      if (!at.size) was = undefined;
    }, true);
  }
}

// The system's own «back» on a phone must not leave Folio while there is somewhere to go back to in it.
function phone() {
  if (innerWidth >= 600) return;
  const stay = () => history.pushState('folio', '');
  stay();
  addEventListener('popstate', () => { if (back()) stay(); else history.back(); });
}

// Folio as an app of its own: the browser says when it can be (never on an iPhone, where it is «Share › Add to Home Screen»),
// and Folio's menu offers it (crates/app/src/web.rs).
addEventListener('beforeinstallprompt', (e) => {
  window.folioInstall = () => { window.folioInstall = undefined; e.prompt(); };
});
addEventListener('appinstalled', () => { window.folioInstall = undefined; });

// The next time it opens even without a connection (worker.js).
async function keep() {
  const at = new URL('./', location).href;
  await navigator.serviceWorker.register('worker.js');
  const { active } = await navigator.serviceWorker.ready;
  const files = performance.getEntriesByType('resource').map((r) => r.name.split(/[?#]/)[0]).filter((f) => /\.(js|css|bin|png|webmanifest)$/.test(f));
  active.postMessage({ program: document.documentElement.dataset.program, files: [...new Set([at, `${at}folio.webmanifest`, `${at}icon-192.png`, ...files])] });
}

try {
  if (!isSecureContext) throw 'https';
  await init({ module_or_path: download() });
  clipboard();
  await start();
  two();
  phone();
  // The browser's own Tab leaves Folio, and what is typed next is lost. Folio is what has the keys, from the start.
  addEventListener('keydown', (e) => { if (e.key === 'Tab') e.preventDefault(); });
  // (Its canvas and its text field are made a little later: ask for them when they are needed.)
  const keys = () => document.querySelector('textarea')?.focus();
  addEventListener('focus', keys);
  keys();
  keep().catch((e) => console.warn(e));
} catch (e) {
  console.error(e);
  if (e === 'tab') stop(es ? 'Folio está abierto en otra pestaña.' : 'Folio is open in another tab.');
  else if (e === 'https') stop(es ? 'Abre esta dirección con https://' : 'Open this address with https://');
  else stop(es ? 'Folio no ha podido abrirse en este navegador.' : 'Folio could not open in this browser.');
}
