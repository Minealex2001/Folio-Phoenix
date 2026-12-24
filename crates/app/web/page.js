// Folio's page: it downloads Folio, says how it goes and starts it. Everything else is Folio itself (crates/app).
import init, { back, pasted, start, swiped } from './folio.js';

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

// A finger has no right button, and what opens with it would be out of reach: held still for a while, it is one.
function held() {
  let from, timer;
  const over = () => clearTimeout(timer);
  addEventListener('pointerdown', (e) => {
    if (!e.isTrusted) return;
    over();
    if (e.pointerType !== 'touch' || !e.isPrimary) return;
    from = e;
    timer = setTimeout(() => {
      const say = (type, more) => e.target.dispatchEvent(new PointerEvent(type, { clientX: e.clientX, clientY: e.clientY, bubbles: true, cancelable: true, ...more }));
      say('pointercancel', { pointerId: e.pointerId, pointerType: 'touch' });
      const right = { pointerId: 1, pointerType: 'mouse', button: 2 };
      say('pointerdown', { ...right, buttons: 2 });
      say('pointerup', right);
    }, 500);
  }, true);
  addEventListener('pointermove', (e) => { if (from && e.pointerId === from.pointerId && Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY) > 10) over(); }, true);
  for (const t of ['pointerup', 'pointercancel']) addEventListener(t, (e) => { if (e.isTrusted) over(); }, true);
}

// What a phone has and a computer does not: the finger that goes sideways (Folio knows what that means where it started) and
// the system's own «back», which must not leave Folio while there is somewhere to go back to in it.
function phone() {
  let from;
  addEventListener('pointerdown', (e) => { from = e.pointerType === 'touch' && e.isPrimary && e.isTrusted ? e : undefined; }, true);
  addEventListener('pointercancel', (e) => { if (e.isTrusted) from = undefined; }, true);
  addEventListener('pointerup', (e) => {
    if (!from || e.pointerId !== from.pointerId) return;
    const { clientX: x, clientY: y, timeStamp } = from, dx = e.clientX - x, dy = e.clientY - y;
    from = undefined;
    if (Math.abs(dx) > 60 && Math.abs(dx) > 2 * Math.abs(dy) && e.timeStamp - timeStamp < 600) setTimeout(() => swiped(x, y, dx));
  }, true);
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
  held();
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
