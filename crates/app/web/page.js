// Folio's page: it downloads Folio, says how it goes and starts it. Everything else is Folio itself (crates/app).
import init, { pasted, start } from './folio.js';

const es = (navigator.language || '').toLowerCase().startsWith('es');
const wait = document.getElementById('wait'), say = document.getElementById('say');
const stop = (t) => { wait.classList.add('stopped'); say.textContent = t; };
document.documentElement.lang = es ? 'es' : 'en';

// It travels compressed and in parts (tools/web/build.sh), and both are undone here: the places that serve it limit how big
// a file can be, and this way none has to know how to compress it.
async function download() {
  const { program, parts, size } = document.documentElement.dataset, total = Number(size);
  const all = await Promise.all(Array.from({ length: Number(parts) }, async (_, i) => {
    const name = `${program}-${String(i).padStart(2, '0')}.bin`, r = await fetch(new URL(name, import.meta.url));
    if (!r.ok) throw new Error(`${name}: ${r.status}`);
    return r.body;
  }));
  const { readable, writable } = new TransformStream();
  (async () => {
    for (const part of all) await part.pipeTo(writable, { preventClose: true });
    await writable.close();
  })().catch((e) => writable.abort(e).catch(() => {}));
  let got = 0;
  const seen = new TransformStream({ transform(part, out) {
    got += part.length;
    if (total) wait.style.setProperty('--done', `${Math.min(100, got * 100 / total)}%`);
    out.enqueue(part);
  } });
  const whole = readable.pipeThrough(seen).pipeThrough(new DecompressionStream('gzip'));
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

try {
  if (!isSecureContext) throw 'https';
  await init({ module_or_path: download() });
  clipboard();
  await start();
  // The browser's own Tab leaves Folio, and what is typed next is lost. Folio is what has the keys, from the start.
  addEventListener('keydown', (e) => { if (e.key === 'Tab') e.preventDefault(); });
  const keys = document.querySelector('textarea');
  addEventListener('focus', () => keys?.focus());
  keys?.focus();
} catch (e) {
  console.error(e);
  if (e === 'tab') stop(es ? 'Folio está abierto en otra pestaña.' : 'Folio is open in another tab.');
  else if (e === 'https') stop(es ? 'Abre esta dirección con https://' : 'Open this address with https://');
  else stop(es ? 'Folio no ha podido abrirse en este navegador.' : 'Folio could not open in this browser.');
}
