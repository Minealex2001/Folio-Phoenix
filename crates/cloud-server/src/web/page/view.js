// Opens a private page (pages.rs, `folio_cloud_proto::page`): fetches its sealed files and opens them here with the key
// that goes after the `#`, which the browser never sends. `#KEY`, `#KEY.3` (its page 3), `#KEY.3.anchor`.
// What it opens is not trusted: it is built again piece by piece, with the same few tags the server takes.
"use strict";

const body = document.body;
const { at, slug } = body.dataset;
const main = document.getElementById("page");
const foot = document.querySelector("footer");
const TAGS = new Set("p h1 h2 h3 div span br hr strong em s u code pre mark small a img figure figcaption blockquote table tbody tr th td ul li".split(" "));
const PICTURES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif", "image/bmp", "image/svg+xml"]);

let word = "";
let key = null;
let manifest = null;
let showing = -1;
let urls = [];

const make = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};

function stop(title, how, again) {
  const d = make("div", "stop");
  d.append(make("h1", "title", title));
  if (how) d.append(make("p", "wait", how));
  if (again) {
    const b = make("button", "", body.dataset.again);
    b.addEventListener("click", start);
    d.append(b);
  }
  foot.hidden = true;
  main.replaceChildren(d);
}

class Gone extends Error {}
class Cut extends Error {}

async function file(n) {
  const r = await fetch(`${at}/f/${n}`, { credentials: "omit" });
  if (r.status === 404) throw new Gone();
  if (!r.ok) throw new Error(String(r.status));
  const b = await r.arrayBuffer();
  const ad = new TextEncoder().encode(`folio-cloud/page/v1\0${slug}\0${n}`);
  try {
    return await crypto.subtle.decrypt({ name: "AES-GCM", iv: new Uint8Array(b, 0, 12), additionalData: ad }, key, new Uint8Array(b, 12));
  } catch {
    throw new Cut();
  }
}

const text = async (n) => new TextDecoder().decode(await file(n));
const page = (n, id) => `#${word}${n || id ? "." + n : ""}${id ? "." + id : ""}`;

async function picture(img, n) {
  const f = manifest.files[n - 1];
  if (!f || !PICTURES.has(f.mime)) return;
  try {
    const u = URL.createObjectURL(new Blob([await file(n)], { type: f.mime }));
    if (!img.isConnected) return URL.revokeObjectURL(u);
    urls.push(u);
    img.src = u;
  } catch { /* its description is there */ }
}

async function download(n) {
  const f = manifest.files[n - 1];
  if (!f) return;
  try {
    const u = URL.createObjectURL(new Blob([await file(n)], { type: "application/octet-stream" }));
    const a = make("a");
    a.href = u;
    a.download = f.name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(u), 60000);
  } catch { /* the next click tries again */ }
}

const pictures = [];

function link(a, href) {
  let m;
  if ((m = /^page-(\d{1,6})(?:#([\w.:-]{1,200}))?$/.exec(href)) && manifest.pages[+m[1]]) {
    a.href = page(+m[1], m[2]);
  } else if ((m = /^file-(\d{1,6})$/.exec(href)) && manifest.files[+m[1] - 1]) {
    a.href = "#";
    a.addEventListener("click", (e) => { e.preventDefault(); download(+m[1]); });
  } else if (/^(https?:\/\/|mailto:)/i.test(href)) {
    a.href = href;
    a.target = "_blank";
    a.rel = "noreferrer nofollow ugc";
  }
}

function build(from, to) {
  for (const n of from.childNodes) {
    if (n.nodeType === Node.TEXT_NODE) {
      to.append(n.data);
      continue;
    }
    if (n.nodeType !== Node.ELEMENT_NODE) continue;
    const tag = n.localName;
    if (!TAGS.has(tag)) continue;
    const e = document.createElement(tag);
    const cls = n.getAttribute("class");
    if (cls && /^[a-z0-9 -]{1,100}$/.test(cls)) e.className = cls;
    if (tag === "a") {
      if (n.id && /^[\w.:-]{1,200}$/.test(n.id)) e.id = n.id;
      const href = n.getAttribute("href");
      if (href) link(e, href);
    } else if (tag === "img") {
      e.alt = n.getAttribute("alt") || "";
      for (const k of ["width", "height"]) if (/^\d{1,6}$/.test(n.getAttribute(k) || "")) e.setAttribute(k, n.getAttribute(k));
      const m = /^file-(\d{1,6})$/.exec(n.getAttribute("src") || "");
      if (m) pictures.push([e, +m[1]]);
    }
    build(n, e);
    to.append(e);
  }
}

function go(id) {
  if (id) document.getElementById(id)?.scrollIntoView();
  else scrollTo(0, 0);
}

async function show(n, id) {
  if (n === showing) return go(id);
  const card = manifest.pages[n];
  if (!card) return stop(body.dataset.gone);
  const html = new DOMParser().parseFromString(await text(card.file), "text/html");
  showing = n;
  for (const u of urls) URL.revokeObjectURL(u);
  urls = [];
  pictures.length = 0;
  document.title = card.title;
  const out = [];
  if (card.toc.length > 1) {
    const t = make("nav", "toc");
    t.setAttribute("aria-label", body.dataset.toc);
    t.append(make("b", "", body.dataset.toc));
    for (const h of card.toc) {
      const a = make("a", `t${Math.min(3, h.level | 0)}`, h.text);
      a.href = page(n, h.id);
      t.append(a);
    }
    out.push(t);
  }
  const art = make("article");
  if (/^[a-z-]{2,8}$/.test(manifest.lang)) art.lang = manifest.lang;
  const up = [];
  for (let p = card.parent; p != null && up.length < 100; p = manifest.pages[p]?.parent) up.unshift(p);
  if (up.length) {
    const c = make("nav", "crumbs");
    for (const p of up) {
      const a = make("a", "", manifest.pages[p]?.title);
      a.href = page(p);
      c.append(a, make("span", "", "›"));
    }
    art.append(c);
  }
  if (card.emoji) art.append(make("span", "emoji", card.emoji));
  art.append(make("h1", "title", card.title));
  if (manifest.author && !n) art.append(make("p", "author", manifest.author));
  build(html.body, art);
  const kids = manifest.pages.map((k, i) => [k, i]).filter(([k]) => k.parent === n);
  if (kids.length) {
    const nav = make("nav", "kids");
    nav.append(make("h2", "", body.dataset.pages));
    for (const [k, i] of kids) {
      const a = make("a");
      a.href = page(i);
      a.append(make("span", "", k.emoji || "›"), k.title);
      nav.append(a);
    }
    art.append(nav);
  }
  out.push(art);
  main.replaceChildren(...out);
  foot.hidden = false;
  const copy = foot.querySelector("[data-copy]");
  copy.hidden = manifest.copy == null;
  for (const a of [copy, foot.querySelector("[data-report]")]) a.href = a.getAttribute("href").split("#")[0] + "#" + word;
  go(id);
  // A few at a time.
  const all = pictures.slice();
  await Promise.all([1, 2, 3, 4].map(async () => { for (let p; showing === n && (p = all.shift());) await picture(...p); }));
}

function where() {
  const [k, n, ...id] = location.hash.slice(1).split(".");
  return [k, +(n || 0), id.join(".")];
}

async function start() {
  const [k, n, id] = where();
  if (!/^[\w-]{43}$/.test(k)) return stop(body.dataset.cut, body.dataset.cutHow);
  if (!globalThis.crypto?.subtle) return stop(body.dataset.insecure, body.dataset.insecureHow);
  try {
    if (k !== word) {
      word = k;
      showing = -1;
      const raw = Uint8Array.from(atob(k.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
      key = await crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["decrypt"]);
      manifest = JSON.parse(await text(0));
    }
    await show(n, id);
  } catch (e) {
    word = "";
    if (e instanceof Gone) stop(body.dataset.gone, body.dataset.goneHow);
    else if (e instanceof Cut || e instanceof DOMException) stop(body.dataset.cut, body.dataset.cutHow);
    else stop(body.dataset.failed, "", true);
  }
}

addEventListener("hashchange", start);
start();
