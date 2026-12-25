// What Folio asks of the browser that needs its own dialogs.

export function choose(folder, many) {
  const i = document.createElement('input');
  i.type = 'file'; i.multiple = many; i.webkitdirectory = folder; i.style.display = 'none';
  document.body.append(i);
  return new Promise((ok, no) => {
    const end = async () => {
      try { ok(await Promise.all([...i.files].map(async (f) => [f.webkitRelativePath || f.name, new Uint8Array(await f.arrayBuffer())]))); } catch (e) { no(e); }
      i.remove();
    };
    i.onchange = end; i.oncancel = end;
    i.click();
  });
}

export function give(name, bytes) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([bytes.slice()])); a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
}

export function vibrate() {
  navigator.vibrate?.(12);
}

// Somebody else's computer: leaving asks if something would be lost, ends the session, and coming back with the browser's
// «back» finds nothing.
let end;
export function away(asks) {
  addEventListener('beforeunload', (e) => { if (asks()) e.preventDefault(); });
  addEventListener('pagehide', () => { if (end) fetch(end.url, { method: 'POST', keepalive: true, headers: { authorization: `Bearer ${end.token}` } }).catch(() => {}); });
  addEventListener('pageshow', (e) => { if (e.persisted) location.reload(); });
  const here = new URL('./', location).href;
  navigator.serviceWorker?.getRegistrations().then((all) => all.filter((r) => r.scope === here).forEach((r) => r.unregister())).catch(() => {});
  globalThis.caches?.keys().then((all) => all.forEach((n) => caches.delete(n))).catch(() => {});
}
export function ends(url, token) { end = url ? { url, token } : undefined; }
export function again() { location.reload(); }

// The system's bars, over and under Folio: they are its colour.
let bars;
export function frame(top, bottom) {
  if (bars === top + bottom) return;
  bars = top + bottom;
  document.querySelector('meta[name=theme-color]').content = top;
  document.documentElement.style.background = document.body.style.background = bottom;
}
