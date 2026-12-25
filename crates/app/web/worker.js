// Keeps the last Folio that started, so that it opens without a connection. With one, the page's files are always asked
// for: nobody is left with last month's Folio. What is not one of the page's files is none of this one's business.
const HERE = new URL('./', self.location).href;

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

// From the page, once Folio is running: which one it is, and its files.
self.addEventListener('message', (e) => {
  const { program, files } = e.data ?? {};
  if (!program || !files) return;
  e.waitUntil((async () => {
    if (await caches.has(program)) return;
    // Whole or not at all: it gets its name when the last file is in.
    const all = await Promise.all(files.filter((f) => f.startsWith(HERE)).map(async (f) => {
      const r = await fetch(f, { cache: 'no-cache' });
      if (!r.ok) throw new Error(`${f}: ${r.status}`);
      return [f, r];
    }));
    // A newer one was put there meanwhile: this is not all of the same.
    const page = await all.find(([f]) => f === HERE)?.[1].clone().text();
    if (!page?.includes(`"${program}"`)) return;
    const kept = await caches.open('coming');
    for (const [f, r] of all) await kept.put(f, r);
    const mine = await caches.open(program);
    for (const [f] of all) await mine.put(f, await kept.match(f));
    for (const name of await caches.keys()) if (name !== program) await caches.delete(name);
  })());
});

self.addEventListener('fetch', (e) => {
  const { method, mode, url } = e.request;
  if (method !== 'GET' || !url.startsWith(HERE)) return;
  const at = url.split(/[?#]/)[0];
  if (mode === 'navigate' && at !== HERE) return;
  e.respondWith((async () => {
    // The parts are called by what is in them: those kept are the ones.
    if (at.endsWith('.bin')) return await caches.match(at) ?? fetch(e.request);
    try {
      return await fetch(e.request);
    } catch (error) {
      const kept = await caches.match(at);
      if (kept) return kept;
      throw error;
    }
  })());
});
