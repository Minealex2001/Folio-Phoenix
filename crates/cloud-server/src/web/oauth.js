// The page where people sign in to the website with their Folio account (oauth/mod.rs). No dependencies.
// It never asks for the password: it opens the notes.
"use strict";

const flow = document.body.dataset.flow;
const $ = (id) => document.getElementById(id);

class Failed extends Error {
  constructor(status) { super(String(status)); this.status = status; }
}

async function call(what, body) {
  const r = await fetch("/oauth/page/" + what, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ flow, ...body }),
    credentials: "omit",
  });
  if (!r.ok) throw new Failed(r.status);
  return r.json();
}

function say(error) {
  for (const p of document.querySelectorAll("[data-error]")) p.hidden = p.dataset.error !== error;
}

function view(v) {
  document.body.dataset.view = v;
  $({ start: "email", code: "code" }[v])?.focus();
}

function follow(r) {
  if (r.redirect) location.replace(r.redirect);
  else view(r.view);
  return Boolean(r.redirect);
}

// What each answer means depends on what was asked.
async function busy(errors, work) {
  const buttons = [...document.querySelectorAll("button")];
  say(null);
  for (const b of buttons) b.disabled = true;
  let leaving = false;
  try {
    leaving = await work();
  } catch (e) {
    if (e instanceof Failed) {
      if (e.status === 410) view("expired");
      else say(errors[e.status] ?? (e.status === 429 ? "too_many" : "failed"));
    } else if (e instanceof TypeError) say("offline");
    else say(e?.name === "NotSupportedError" ? "unsupported" : "no_passkey");
  } finally {
    if (!leaving) {
      for (const b of buttons) b.disabled = false;
      ready();
    }
  }
}

const digits = () => $("code").value.replace(/\D/g, "").slice(0, 8);

function ready() {
  $("verify").disabled = digits().length !== 8;
  if (!window.PublicKeyCredential) $("passkey").disabled = true;
}

function send(done) {
  const email = $("email").value.trim();
  return busy({ 400: "bad_email", 502: "not_sent" }, async () => {
    const r = await call("email", { email });
    for (const a of document.querySelectorAll(".address")) a.textContent = email;
    $("code").value = "";
    follow(r);
    done?.();
  });
}

$("ask").addEventListener("submit", (e) => { e.preventDefault(); send(); });
$("resend").addEventListener("click", () => send(() => say("sent")));

$("code").addEventListener("input", () => {
  const d = digits();
  // Only at the end: writing in the middle must not move the cursor.
  if ($("code").selectionStart === $("code").value.length) $("code").value = d.length > 4 ? d.slice(0, 4) + " " + d.slice(4) : d;
  ready();
});

$("check").addEventListener("submit", (e) => {
  e.preventDefault();
  busy({ 401: "wrong_code", 404: "old_code" }, async () => follow(await call("code", { code: digits() })));
});

for (const b of document.querySelectorAll(".change")) b.addEventListener("click", () => { say(null); view("start"); });
$("create").addEventListener("click", () => busy({}, async () => follow(await call("create", {}))));
$("back").addEventListener("click", () => busy({}, async () => follow(await call("cancel", {}))));

$("passkey").addEventListener("click", () => busy({ 401: "refused", 400: "refused" }, async () => {
  const options = await call("passkey/options", {});
  const c = await navigator.credentials.get({ publicKey: publicKey(options) });
  return follow(await call("passkey/finish", { credential: toJson(c) }));
}));

ready();
if (document.body.dataset.view === "start") $("email").focus();
