// Folio's files in IndexedDB. `files`: id -> { name, size }; `parts`: [id, n] -> bytes.
const done = (r) => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
let db;

// One tab at a time: it answers false if another one has it, and holds it until the page goes away.
export function claim(name) {
  if (!navigator.locks) return Promise.resolve(true);
  return new Promise((ok, no) => {
    navigator.locks.request(name, { ifAvailable: true }, (lock) => { ok(!!lock); return lock ? new Promise(() => {}) : undefined; }).catch(no);
  });
}

export async function open(name) {
  const r = indexedDB.open(name, 1);
  r.onupgradeneeded = () => { r.result.createObjectStore('files'); r.result.createObjectStore('parts'); r.result.createObjectStore('keys'); };
  db = await done(r);
  // Asks the browser not to throw it away when space runs short. It may say no.
  navigator.storage?.persist?.().catch(() => {});
  const s = db.transaction('files').objectStore('files');
  const [keys, vals] = await Promise.all([done(s.getAllKeys()), done(s.getAll())]);
  return keys.map((k, i) => [k, vals[i].name, vals[i].size]);
}

export async function parts(id) {
  const s = db.transaction('parts').objectStore('parts');
  const all = IDBKeyRange.bound([id], [id, []]);
  const [keys, vals] = await Promise.all([done(s.getAllKeys(all)), done(s.getAll(all))]);
  return keys.map((k, i) => [k[1], vals[i]]);
}

// All of it or nothing. `files`: [id, name, size]; `parts`: [id, n, bytes]; `cut`: [id, parts it keeps]; `gone`: ids.
export function commit(files, parts, cut, gone) {
  if (!db) return Promise.resolve();
  return new Promise((ok, no) => {
    const tx = db.transaction(['files', 'parts'], 'readwrite', { durability: 'strict' });
    tx.oncomplete = () => ok();
    tx.onabort = () => no(tx.error);
    const f = tx.objectStore('files'), p = tx.objectStore('parts');
    for (const [id, name, size] of files) f.put({ name, size }, id);
    for (const [id, n] of cut) p.delete(IDBKeyRange.bound([id, n], [id, []]));
    for (const [id, n, bytes] of parts) p.put(bytes, [id, n]);
    for (const id of gone) { f.delete(id); p.delete(IDBKeyRange.bound([id], [id, []])); }
  });
}

// Small secrets, encrypted with a key of the browser's that no script can read (WebCrypto, not extractable).
async function key() {
  let k = await done(db.transaction('keys').objectStore('keys').get('key'));
  if (!k) {
    k = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
    const tx = db.transaction('keys', 'readwrite');
    await done(tx.objectStore('keys').put(k, 'key'));
  }
  return k;
}

export async function secrets() {
  const v = await done(db.transaction('keys').objectStore('keys').get('secrets'));
  if (!v) return undefined;
  try {
    return new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: v.iv }, await key(), v.data));
  } catch { return undefined; }
}

export async function keep(bytes) {
  if (!db) return;
  const iv = crypto.getRandomValues(new Uint8Array(12));
  try {
    const data = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, await key(), bytes);
    const tx = db.transaction('keys', 'readwrite', { durability: 'strict' });
    tx.objectStore('keys').put({ iv, data }, 'secrets');
    await new Promise((ok, no) => { tx.oncomplete = () => ok(); tx.onabort = () => no(tx.error); });
  } catch (e) {
    // Everything went meanwhile (`erase`): there is nowhere to keep it, and that is what was asked.
    if (db) throw e;
  }
}

// Everything goes, and from now on nothing is written: somebody else's computer.
export async function erase() {
  if (!db) return;
  const old = db, name = old.name;
  db = undefined;
  await new Promise((ok, no) => {
    const all = ['files', 'parts', 'keys'], tx = old.transaction(all, 'readwrite', { durability: 'strict' });
    tx.oncomplete = () => ok();
    tx.onabort = () => no(tx.error);
    for (const s of all) tx.objectStore(s).clear();
  });
  old.close();
  indexedDB.deleteDatabase(name);
}

export const soon = (f) => { setTimeout(f, 0); };
// Leaving with something still being saved: the browser asks first.
export function guard(busy) {
  addEventListener('beforeunload', (e) => { if (busy()) e.preventDefault(); });
}
