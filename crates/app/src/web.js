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

// The system's bars, over and under Folio: they are its colour.
let bars;
export function frame(top, bottom) {
  if (bars === top + bottom) return;
  bars = top + bottom;
  document.querySelector('meta[name=theme-color]').content = top;
  document.documentElement.style.background = document.body.style.background = bottom;
}
